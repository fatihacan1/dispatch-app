//! A tool's own page on a paired phone. The phone opens a door of its own (127.0.0.1 there); what comes in goes through the encrypted
//! channel of that phone to this one tool here, byte for byte, so its page works as it is. A pass is needed: 15 minutes, for one phone and
//! one tool, renewed while the page is open. Nothing of it is written to disk; without a pass nothing is reached.
use super::js;
use anyhow::{Result, anyhow, bail};
use base64::Engine as _;
use serde_json::{Value, json};
use std::{collections::{BTreeMap, HashMap}, io::{Read as _, Write as _}, net::{Shutdown, SocketAddr, TcpStream}, sync::{Arc, Condvar, Mutex}, time::{Duration, Instant}};

pub const TERM: Duration = Duration::from_secs(15 * 60);
const CHUNK: usize = 30 * 1024; // One message of the channel, sealed.
const WINDOW: u64 = 384 * 1024; // On its way and not yet taken by the phone.
const LINES: usize = 32;
pub type Send = Arc<dyn Fn(Value) -> bool + std::marker::Send + Sync>;

#[derive(Default)]
struct Up { sock: Option<TcpStream>, next: u64, early: BTreeMap<u64, (Vec<u8>, bool)>, dead: bool }
#[derive(Default)]
struct Line { up: Mutex<Up>, taken: Mutex<(u64, bool)>, moved: Condvar }
impl Line {
    fn shut(&self) { let mut u = self.up.lock().unwrap(); u.dead = true; if let Some(s) = u.sock.take() { let _ = s.shutdown(Shutdown::Both); } drop(u); self.taken.lock().unwrap().1 = true; self.moved.notify_all(); }
}
struct Pass { device: String, tool: String, port: u16, until: Instant, lines: HashMap<String, Arc<Line>> }
#[derive(Default)]
pub struct Lines { passes: Mutex<HashMap<String, Pass>> }

/// The port of a page on this computer; no other address is ever reached.
pub fn port_of(page: &str) -> Option<u16> {
    let u = url::Url::parse(page).ok()?; if u.scheme() != "http" || !matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) { return None } u.port_or_known_default()
}
impl Lines {
    fn sweep(&self) { let gone: Vec<Pass> = { let mut p = self.passes.lock().unwrap(); let old: Vec<String> = p.iter().filter(|(_, x)| x.until <= Instant::now()).map(|(k, _)| k.clone()).collect(); old.iter().filter_map(|k| p.remove(k)).collect() }; for p in gone { for l in p.lines.values() { l.shut(); } } }
    pub fn open(&self, device: &str, tool: &str, port: u16) -> Value {
        self.sweep(); let pass = js::hex(24); self.passes.lock().unwrap().insert(pass.clone(), Pass { device: device.into(), tool: tool.into(), port, until: Instant::now() + TERM, lines: HashMap::new() }); json!({ "pass": pass, "ms": TERM.as_millis() as u64, "port": port })
    }
    /// The tool of a pass that still holds for this phone.
    pub fn tool(&self, device: &str, pass: &str) -> Result<String> { self.sweep(); self.passes.lock().unwrap().get(pass).filter(|p| p.device == device).map(|p| p.tool.clone()).ok_or_else(|| anyhow!("The permission has run out")) }
    pub fn renew(&self, device: &str, pass: &str) -> Result<Value> { self.tool(device, pass)?; if let Some(p) = self.passes.lock().unwrap().get_mut(pass) { p.until = Instant::now() + TERM; } Ok(json!({ "ms": TERM.as_millis() as u64 })) }
    pub fn close(&self, device: &str, pass: &str) { if self.tool(device, pass).is_ok() && let Some(p) = self.passes.lock().unwrap().remove(pass) { for l in p.lines.values() { l.shut(); } } }
    /// A phone was removed, or a tool may not be opened any more.
    pub fn end(&self, which: impl Fn(&str, &str) -> bool) { let gone: Vec<Pass> = { let mut p = self.passes.lock().unwrap(); let ids: Vec<String> = p.iter().filter(|(_, x)| which(&x.device, &x.tool)).map(|(k, _)| k.clone()).collect(); ids.iter().filter_map(|k| p.remove(k)).collect() }; for p in gone { for l in p.lines.values() { l.shut(); } } }
    pub fn busy(&self) -> bool { let now = Instant::now(); self.passes.lock().unwrap().values().any(|p| p.until > now) }
    pub fn took(&self, device: &str, pass: &str, id: &str, total: u64) { let l = self.passes.lock().unwrap().get(pass).filter(|p| p.device == device).and_then(|p| p.lines.get(id).cloned()); if let Some(l) = l { let mut t = l.taken.lock().unwrap(); t.0 = t.0.max(total); l.moved.notify_all(); } }
    /// Bytes from the phone for one connection. They may arrive out of turn: `n` counts them.
    pub fn data(self: &Arc<Self>, device: &str, pass: &str, id: &str, n: u64, bytes: &str, end: bool, send: Send) -> Result<()> {
        self.tool(device, pass)?; if id.is_empty() || id.len() > 40 { bail!("bad line") } let bytes = base64::engine::general_purpose::STANDARD.decode(bytes)?;
        let (line, port) = { let mut p = self.passes.lock().unwrap(); let p = p.get_mut(pass).ok_or_else(|| anyhow!("The permission has run out"))?; if !p.lines.contains_key(id) { if p.lines.len() >= LINES { bail!("too many connections") } p.lines.insert(id.into(), Arc::default()); } (p.lines[id].clone(), p.port) };
        let mut u = line.up.lock().unwrap(); if u.dead { bail!("closed") }
        if u.sock.is_none() {
            let sock = [SocketAddr::from(([127, 0, 0, 1], port)), SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], port))].iter().find_map(|a| TcpStream::connect_timeout(a, Duration::from_secs(4)).ok());
            let Some(sock) = sock else { u.dead = true; drop(u); self.forget(pass, id); bail!("The tool does not answer") };
            let _ = sock.set_nodelay(true); let down = sock.try_clone()?; u.sock = Some(sock); let (me, line, pass, id) = (self.clone(), line.clone(), pass.to_string(), id.to_string()); std::thread::spawn(move || me.down(down, line, pass, id, send));
        }
        if n < u.next || u.early.len() > 256 { return Ok(()) } u.early.insert(n, (bytes, end));
        loop { let next = u.next; let Some((b, end)) = u.early.remove(&next) else { break }; u.next += 1; let ok = u.sock.as_mut().is_some_and(|s| s.write_all(&b).is_ok()); if end || !ok { drop(u); line.shut(); self.forget(pass, id); break } } Ok(())
    }
    fn forget(&self, pass: &str, id: &str) { if let Some(p) = self.passes.lock().unwrap().get_mut(pass) { p.lines.remove(id); } }
    fn down(&self, mut sock: TcpStream, line: Arc<Line>, pass: String, id: String, send: Send) {
        let (mut sent, mut n, mut buf) = (0u64, 0u64, vec![0u8; CHUNK]);
        let holds = || self.passes.lock().unwrap().get(&pass).is_some_and(|p| p.until > Instant::now());
        'all: loop {
            // What belongs together goes together: the first bytes, then whatever follows within a few milliseconds.
            let _ = sock.set_read_timeout(Some(Duration::from_secs(1))); let mut have = 0; let mut over = false;
            loop { match sock.read(&mut buf[have..]) { Ok(0) => { over = true; break } Ok(k) => { have += k; if have == CHUNK { break } let _ = sock.set_read_timeout(Some(Duration::from_millis(8))); } Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => { if have > 0 { break } if !holds() { over = true; break } } Err(_) => { over = true; break } } }
            if have > 0 {
                let mut t = line.taken.lock().unwrap(); while sent - t.0.min(sent) > WINDOW { if t.1 { break 'all } let (g, late) = line.moved.wait_timeout(t, Duration::from_secs(2)).unwrap(); t = g; if late.timed_out() && !holds() { break 'all } } if t.1 { break } drop(t);
                if !holds() || !send(json!({ "pass": pass, "c": id, "n": n, "d": base64::engine::general_purpose::STANDARD.encode(&buf[..have]) })) { break } n += 1; sent += have as u64;
            }
            if over { break }
        }
        send(json!({ "pass": pass, "c": id, "n": n, "end": true })); line.shut(); self.forget(&pass, &id);
    }
}

#[test]
fn a_phone_reaches_the_tool_it_may_open_and_nothing_else() {
    use std::io::{BufRead as _, BufReader};
    assert_eq!(port_of("http://127.0.0.1:3280/x"), Some(3280)); assert_eq!(port_of("http://localhost"), Some(80)); for bad in ["https://example.com", "http://192.168.1.2:80", "file:///etc/passwd", ""] { assert_eq!(port_of(bad), None, "{bad}"); }
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || for c in l.incoming().flatten() { std::thread::spawn(move || { let mut r = BufReader::new(c.try_clone().unwrap()); let mut line = String::new(); r.read_line(&mut line).unwrap(); let mut c = c; let big = line.contains("big"); let _ = c.write_all(if big { vec![b'x'; 1_000_000] } else { format!("got {line}").into_bytes() }.as_slice()); let _ = c.shutdown(std::net::Shutdown::Write); let _ = std::io::copy(&mut r, &mut std::io::sink()); }); });
    let got: Arc<Mutex<Vec<Value>>> = Arc::default(); let g = got.clone(); let send: Send = Arc::new(move |v| { g.lock().unwrap().push(v); true }); let b = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
    let lines = Arc::new(Lines::default()); let pass = lines.open("phone", "warden", port)["pass"].as_str().unwrap().to_string();
    assert!(lines.data("other phone", &pass, "a", 0, &b("x\n"), false, send.clone()).is_err()); assert!(lines.data("phone", "wrong", "a", 0, &b("x\n"), false, send.clone()).is_err()); assert_eq!(lines.tool("phone", &pass).unwrap(), "warden");
    // The second half comes first.
    lines.data("phone", &pass, "a", 1, &b("lo\n"), false, send.clone()).unwrap(); lines.data("phone", &pass, "a", 0, &b("hel"), false, send.clone()).unwrap();
    let whole = |id: &str| { let l = got.lock().unwrap(); let mut out = vec![]; let mut end = false; for v in l.iter().filter(|v| v["c"] == id) { if v["end"] == true { end = true } else { out.extend(base64::engine::general_purpose::STANDARD.decode(v["d"].as_str().unwrap()).unwrap()); } } (out, end) };
    let until = |f: &dyn Fn() -> bool| { for _ in 0..200 { if f() { return true } std::thread::sleep(Duration::from_millis(20)); } false };
    assert!(until(&|| whole("a").1)); assert_eq!(whole("a").0, b"got hello\n");
    // A phone that takes nothing is not flooded; what it took lets more come.
    lines.data("phone", &pass, "b", 0, &b("big\n"), false, send.clone()).unwrap(); std::thread::sleep(Duration::from_millis(400)); let first = whole("b").0.len() as u64; assert!(first > WINDOW && first <= WINDOW + 2 * CHUNK as u64, "{first}");
    assert!(until(&|| { lines.took("phone", &pass, "b", whole("b").0.len() as u64); whole("b").1 })); assert_eq!(whole("b").0.len(), 1_000_000);
    lines.end(|d, _| d == "phone"); assert!(lines.renew("phone", &pass).is_err()); assert!(!lines.busy());
}
