//! A Unix pty. The program leads a session of its own, so its whole tree can be ended with it, and closing Dispatch hangs it up.
use super::{Said, Start};
use anyhow::{Result, anyhow};
use std::{fs::File, io::{Read as _, Write as _}, os::{fd::{AsRawFd as _, FromRawFd as _, OwnedFd}, unix::process::{CommandExt as _, ExitStatusExt as _}}, process::{Command, Stdio}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, thread::JoinHandle, time::{Duration, Instant}};

pub struct Term { master: File, write: Mutex<File>, ended: Arc<AtomicBool>, pub pid: u32 }

fn size(cols: u16, rows: u16) -> libc::winsize { libc::winsize { ws_row: rows.max(1), ws_col: cols.max(1), ws_xpixel: 0, ws_ypixel: 0 } }
fn open(s: &Start) -> std::io::Result<(std::process::Child, File)> {
    let (mut m, mut sl) = (0, 0); let mut ws = size(s.cols, s.rows);
    if unsafe { libc::openpty(&mut m, &mut sl, std::ptr::null_mut(), std::ptr::null_mut(), &mut ws) } != 0 { return Err(std::io::Error::last_os_error()) }
    let (master, slave) = unsafe { libc::fcntl(m, libc::F_SETFD, libc::FD_CLOEXEC); libc::fcntl(sl, libc::F_SETFD, libc::FD_CLOEXEC); (File::from_raw_fd(m), OwnedFd::from_raw_fd(sl)) };
    let mut c = Command::new(&s.file); match &s.line { Some(l) => { c.args(["-c", l]); } None => { c.args(&s.args); } }
    for k in &s.without { c.env_remove(k); } c.env("TERM", "xterm-256color").env("COLORTERM", "truecolor").envs(s.env.iter().cloned());
    if !s.cwd.is_empty() { c.current_dir(&s.cwd); }
    c.stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave));
    // Below normal priority, as on Windows.
    unsafe { c.pre_exec(|| { if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 { return Err(std::io::Error::last_os_error()) } libc::nice(5); hear(); Ok(()) }) };
    Ok((c.spawn()?, master))
}
/// On a Mac the threads the system lends (Dispatch works on them) let no signal through, and a program inherits that: it never heard that its
/// terminal has another size and went on drawing for the first one, in a corner. Between fork and exec: only what is safe there.
fn hear() { unsafe { let mut none: libc::sigset_t = std::mem::zeroed(); libc::sigemptyset(&mut none); libc::pthread_sigmask(libc::SIG_SETMASK, &none, std::ptr::null_mut()); } }
/// `say` hears everything the program prints, then its exit code, on a thread of its own.
pub fn spawn(s: &Start, mut say: impl FnMut(Said) + Send + 'static) -> Result<Arc<Term>> {
    let (mut child, master) = open(s).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { anyhow!("File not found: {}", s.file) } else { anyhow!("{} could not start: {e}", s.file) })?;
    let pid = child.id(); let ended = Arc::new(AtomicBool::new(false)); let mut read = master.try_clone()?; let write = master.try_clone()?;
    let done = ended.clone(); let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let code = child.wait().ok().map_or(1, |x| x.code().unwrap_or_else(|| 128 + x.signal().unwrap_or(0))); done.store(true, Ordering::Relaxed); let _ = tx.send(i64::from(code)); });
    let over = ended.clone();
    std::thread::spawn(move || {
        let (mut b, mut left) = (vec![0u8; 65536], Vec::<u8>::new()); let mut since: Option<Instant> = None;
        loop {
            // After the program ends it gets a moment for its last lines, also when something it started still holds the terminal.
            if over.load(Ordering::Relaxed) && since.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(150) { break }
            let mut p = libc::pollfd { fd: read.as_raw_fd(), events: libc::POLLIN, revents: 0 }; if unsafe { libc::poll(&mut p, 1, 50) } <= 0 { continue }
            let Ok(n) = read.read(&mut b) else { break }; if n == 0 { break } left.extend(&b[..n]);
            // A letter cut in half waits for its other half.
            let whole = match std::str::from_utf8(&left) { Err(e) if e.error_len().is_none() => e.valid_up_to(), _ => left.len() }; if whole > 0 { let t = String::from_utf8_lossy(&left[..whole]).into_owned(); left.drain(..whole); say(Said::Text(t)); }
        }
        let code = rx.recv().unwrap_or(1); crate::back::js::kill_tree(pid); say(Said::Exit(code));
    });
    Ok(Arc::new(Term { master, write: Mutex::new(write), ended, pid }))
}
impl Term {
    pub fn write(&self, t: &str) { if !t.is_empty() { let _ = self.write.lock().unwrap().write_all(t.as_bytes()); } }
    pub fn resize(&self, cols: u16, rows: u16) { let ws = size(cols, rows); unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &ws) }; }
    pub fn ended(&self) -> bool { self.ended.load(Ordering::Relaxed) }
    /// Ends the program and everything that runs in its terminal. Join the handle where it has to be gone.
    pub fn kill(&self) -> JoinHandle<()> {
        let (pid, ended) = (self.pid, self.ended.clone());
        std::thread::spawn(move || if !ended.load(Ordering::Relaxed) { crate::back::js::kill_tree(pid) })
    }
}
/// Only Windows needs a second copy of Dispatch to end a console's programs.
pub fn end_console() -> Option<i32> { None }

#[cfg(test)]
mod tests {
    use super::*;
    /// As on the threads macOS lends: every signal is held back where the program is started, and it hears of its new size all the same.
    #[test]
    fn a_program_hears_that_its_terminal_has_another_size() {
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            unsafe { let mut all: libc::sigset_t = std::mem::zeroed(); libc::sigfillset(&mut all); libc::pthread_sigmask(libc::SIG_SETMASK, &all, std::ptr::null_mut()); }
            let line = "trap 'stty size' WINCH; echo ready; i=0; while [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done";
            spawn(&Start { file: "/bin/sh".into(), line: Some(line.into()), cols: 100, rows: 30, ..Default::default() }, move |s| if let Said::Text(t) = s { let _ = tx.send(t); }).unwrap()
        }).join().unwrap();
        let wait = |what: &str| { let (mut all, end) = (String::new(), Instant::now() + Duration::from_secs(8)); while !all.contains(what) && Instant::now() < end { if let Ok(t) = rx.recv_timeout(Duration::from_millis(200)) { all += &t; } } all };
        assert!(wait("ready").contains("ready")); t.resize(123, 38); let said = wait("38 123"); let _ = t.kill().join(); assert!(said.contains("38 123"), "{said:?}");
    }
}
