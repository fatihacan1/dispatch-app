//! A film or a sound an agent made, played on a paired phone. It is read here piece by piece as the phone asks for it, and goes through the
//! encrypted line of tool_line.rs: nothing is uploaded, nothing is kept anywhere else. Only this computer reaches the server, and only
//! with the word that belongs to the file.
use super::js;
use anyhow::{Result, bail};
use std::{collections::HashMap, io::{BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _}, net::{TcpListener, TcpStream}, path::{Path, PathBuf}, sync::{Arc, Mutex, OnceLock}, time::Duration};

type Files = Arc<Mutex<HashMap<String, PathBuf>>>;
static DOOR: OnceLock<Option<(u16, Files)>> = OnceLock::new();
const MOST: usize = 40;

fn kind_of(f: &Path) -> &'static str {
    match f.extension().map(|x| x.to_string_lossy().to_lowercase()).as_deref() { Some("mp4" | "m4v") => "video/mp4", Some("mov") => "video/quicktime", Some("webm") => "video/webm", Some("mp3") => "audio/mpeg", Some("wav") => "audio/wav", Some("m4a") => "audio/mp4", _ => "application/octet-stream" }
}
/// The port and the address of the page that plays this file.
pub fn offer(file: &Path) -> Result<(u16, String)> {
    if !file.is_file() { bail!("This file is not there any more") }
    let Some((port, files)) = DOOR.get_or_init(|| {
        let l = TcpListener::bind("127.0.0.1:0").ok()?; let port = l.local_addr().ok()?.port(); let files: Files = Arc::default(); let f = files.clone();
        std::thread::spawn(move || for c in l.incoming().flatten() { let f = f.clone(); std::thread::spawn(move || { let whole = c.try_clone(); let _ = serve(c, &f); if let Ok(w) = whole { part_well(w); } }); }); Some((port, files))
    }) else { bail!("The file could not be opened for the phone") };
    let mut m = files.lock().unwrap(); if let Some((k, _)) = m.iter().find(|(_, p)| p.as_path() == file) { return Ok((*port, format!("/{k}/"))) }
    if m.len() >= MOST { m.clear(); } let word = js::hex(24); m.insert(word.clone(), file.into()); Ok((*port, format!("/{word}/")))
}
/// A film with more in it than the line carries while it plays is made smaller first, where the system can do that (the mac). The small one
/// lies with the temporary files and goes after a day. One that takes too long to make is there the next time; until then it is the film itself.
pub fn light(file: &Path) -> PathBuf {
    #[cfg(target_os = "macos")] if kind_of(file).starts_with("video") && let Some(p) = small(file, &std::env::temp_dir().join("dispatch-phone-films"), Duration::from_secs(11)) { return p }
    file.into()
}
#[cfg(target_os = "macos")]
fn small(file: &Path, dir: &Path, wait: Duration) -> Option<PathBuf> {
    static MAKING: Mutex<Vec<PathBuf>> = Mutex::new(vec![]); const DAY: Duration = Duration::from_secs(86_400);
    std::fs::create_dir_all(dir).ok()?; for e in std::fs::read_dir(dir).ok()?.flatten() { if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > DAY)) { let _ = std::fs::remove_file(e.path()); } }
    let m = std::fs::metadata(file).ok()?; if m.len() < 2 * 1024 * 1024 { return None } let made = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    let name = super::engine_agent::sha1_lite::digest(&format!("{}|{made}|{}", file.display(), m.len())); let out = dir.join(format!("{name}.mp4")); let part = dir.join(format!("{name}-part.mp4"));
    let good = |out: &Path| std::fs::metadata(out).is_ok_and(|s| s.len() > 0 && s.len() < m.len() * 7 / 10);
    if out.exists() { return good(&out).then_some(out) }
    let mine = { let mut l = MAKING.lock().unwrap(); let new = !l.contains(&out); if new { l.push(out.clone()); } new };
    if mine {
        let (file, out) = (file.to_path_buf(), out.clone());
        std::thread::spawn(move || {
            let q = std::process::Stdio::null; let ok = std::process::Command::new("/usr/bin/avconvert").args(["--preset", "Preset960x540", "--replace", "--source"]).arg(&file).arg("--output").arg(&part).stdin(q()).stdout(q()).stderr(q()).status().is_ok_and(|s| s.success());
            if ok { let _ = std::fs::rename(&part, &out); } else { let _ = std::fs::remove_file(&part); } MAKING.lock().unwrap().retain(|x| x != &out);
        });
    }
    let from = std::time::Instant::now(); while from.elapsed() < wait { if out.exists() { return good(&out).then_some(out) } if !MAKING.lock().unwrap().contains(&out) { break } std::thread::sleep(Duration::from_millis(100)); } None
}
/// The first and the last byte that are asked for. None: more than there is.
fn range(h: &str, size: u64) -> Option<(u64, u64)> {
    let (a, b) = h.trim().strip_prefix("bytes=")?.split(',').next()?.split_once('-')?; let last = size.checked_sub(1)?;
    let r = if a.is_empty() { (size.saturating_sub(b.parse().ok()?), last) } else { (a.parse().ok()?, b.parse::<u64>().map_or(last, |b| b.min(last))) }; (r.0 <= r.1).then_some(r)
}
/// Says that this was all and waits until the other side has it. Closed at once, Windows may break the line off instead, and
/// the player takes a film that came whole for a broken one.
fn part_well(mut c: TcpStream) {
    if c.shutdown(std::net::Shutdown::Write).is_err() { return } let _ = c.set_read_timeout(Some(Duration::from_secs(1))); let end = std::time::Instant::now() + Duration::from_secs(20); let mut b = [0u8; 1024];
    while std::time::Instant::now() < end { match c.read(&mut b) { Ok(0) => break, Ok(_) => {} Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {} Err(_) => break } }
}
fn serve(mut c: TcpStream, files: &Files) -> Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(20)))?; c.set_write_timeout(Some(Duration::from_secs(120)))?; let _ = c.set_nodelay(true);
    let mut r = BufReader::new(c.try_clone()?.take(32 * 1024)); let mut first = String::new(); r.read_line(&mut first)?; let mut want = None;
    loop { let mut l = String::new(); if r.read_line(&mut l)? == 0 || l.trim().is_empty() { break } if let Some((k, v)) = l.split_once(':') && k.eq_ignore_ascii_case("range") { want = Some(v.trim().to_string()); } }
    let mut p = first.split(' '); let (how, path) = (p.next().unwrap_or(""), p.next().unwrap_or("").split('?').next().unwrap_or("").to_string()); let mut parts = path.trim_start_matches('/').splitn(2, '/');
    let file = files.lock().unwrap().get(parts.next().unwrap_or("")).cloned(); let what = parts.next().unwrap_or("-");
    let plain = |c: &mut TcpStream, code: &str, more: &str, body: &str| -> Result<()> { c.write_all(format!("HTTP/1.1 {code}\r\n{more}Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())?; Ok(()) };
    let Some(file) = file.filter(|_| how == "GET" || how == "HEAD") else { return plain(&mut c, "404 Not Found", "", "") };
    let kind = kind_of(&file);
    if what.is_empty() { let tag = if kind.starts_with("audio") { "audio" } else { "video" }; return plain(&mut c, "200 OK", "Content-Type: text/html; charset=utf-8\r\n", &PAGE.replace("TAG", tag)) }
    if what != "file" { return plain(&mut c, "404 Not Found", "", "") }
    let mut f = std::fs::File::open(&file)?; let size = f.metadata()?.len(); let part = want.as_deref().map(|w| range(w, size));
    if part == Some(None) { return plain(&mut c, "416 Range Not Satisfiable", &format!("Content-Range: bytes */{size}\r\n"), "") }
    let (a, len) = match part.flatten() { Some((a, b)) => (a, b - a + 1), None => (0, size) };
    let mut head = format!("HTTP/1.1 {}\r\nContent-Type: {kind}\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nCache-Control: no-store\r\nConnection: close\r\n", if part.is_some() { "206 Partial Content" } else { "200 OK" });
    if part.is_some() { head += &format!("Content-Range: bytes {a}-{}/{size}\r\n", a + len - 1); } c.write_all(format!("{head}\r\n").as_bytes())?;
    if how == "GET" { f.seek(SeekFrom::Start(a))?; std::io::copy(&mut f.take(len), &mut c)?; } Ok(())
}
/// Tells the app that it plays, where it is, and when it cannot be played. "?t=12" goes on at the twelfth second.
const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1"><style>html,body{margin:0;height:100%;background:#000;overflow:hidden}body{display:flex;align-items:center;justify-content:center}video{width:100%;height:100%;object-fit:contain}audio{width:88%}</style><TAG id="m" controls autoplay playsinline webkit-playsinline preload="auto" src="file"></TAG><script>
const m=document.getElementById("m"),say=x=>window.ReactNativeWebView&&window.ReactNativeWebView.postMessage(JSON.stringify(x)),t=Number(new URLSearchParams(location.search).get("t"))||0;
m.addEventListener("loadedmetadata",()=>{if(t)m.currentTime=t;if(m.tagName=="AUDIO")say({at:"ready"})});m.addEventListener("loadeddata",()=>say({at:"ready"}));m.addEventListener("waiting",()=>say({at:"dry"}));for(const e of["playing","pause","ended","seeked"])m.addEventListener(e,()=>say({at:"flows"}));m.addEventListener("canplay",()=>{m.play().catch(()=>{})},{once:true});
m.addEventListener("timeupdate",()=>say({at:"time",t:m.currentTime}));m.addEventListener("error",()=>say({at:"error",code:m.error?m.error.code:0}));
</script>"#;

#[test]
fn a_film_is_read_in_pieces_and_only_with_its_word() {
    assert_eq!(range("bytes=0-1", 10), Some((0, 1))); assert_eq!(range("bytes=4-", 10), Some((4, 9))); assert_eq!(range("bytes=-3", 10), Some((7, 9))); assert_eq!(range("bytes=2-99", 10), Some((2, 9))); for bad in ["bytes=10-", "bytes=5-2", "x", "bytes=-"] { assert_eq!(range(bad, 10), None, "{bad}"); } assert_eq!(range("bytes=0-", 0), None);
    let f = std::env::temp_dir().join(format!("dispatch-film-{}.mp4", js::uuid())); let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect(); std::fs::write(&f, &data).unwrap();
    let (port, path) = offer(&f).unwrap(); assert_eq!(offer(&f).unwrap(), (port, path.clone()));
    let ask = |what: &str, more: &str| { let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap(); c.write_all(format!("GET {what} HTTP/1.1\r\nHost: x\r\n{more}\r\n").as_bytes()).unwrap(); let mut b = vec![]; c.read_to_end(&mut b).unwrap(); let i = b.windows(4).position(|w| w == b"\r\n\r\n").unwrap(); (String::from_utf8(b[..i].to_vec()).unwrap(), b[i + 4..].to_vec()) };
    let (h, b) = ask(&format!("{path}?t=3"), ""); assert!(h.contains("200 OK") && h.contains("text/html") && String::from_utf8(b).unwrap().contains("<video"));
    let (h, b) = ask(&format!("{path}file"), ""); assert!(h.contains("200 OK") && h.contains("video/mp4")); assert_eq!(b, data);
    let (h, b) = ask(&format!("{path}file"), "Range: bytes=100-299\r\n"); assert!(h.contains("206") && h.contains("bytes 100-299/200000")); assert_eq!(b, data[100..300]);
    assert!(ask(&format!("{path}file"), "Range: bytes=999999-\r\n").0.contains("416")); for bad in ["/", "/wrong/file", "/../etc/passwd", &format!("{path}../x")] { assert!(ask(bad, "").0.contains("404"), "{bad}"); }
    std::fs::remove_file(&f).unwrap(); assert!(offer(&f).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn a_small_film_is_left_as_it_is_and_old_ones_go() {
    let d = std::env::temp_dir().join(format!("dispatch-films-{}", js::uuid())); std::fs::create_dir_all(&d).unwrap(); let f = d.join("a.mp4"); std::fs::write(&f, b"short").unwrap(); let kept = d.join("kept"); std::fs::create_dir_all(&kept).unwrap();
    let old = kept.join("old.mp4"); std::fs::write(&old, b"x").unwrap(); std::fs::File::open(&old).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(90_000)).unwrap(); let new = kept.join("new.mp4"); std::fs::write(&new, b"x").unwrap();
    assert_eq!(small(&f, &kept, Duration::from_secs(1)), None); assert!(!old.exists() && new.exists());
    // Not a film at all: the file itself is given, and nothing is left behind.
    std::fs::write(&f, vec![1u8; 3 << 20]).unwrap(); assert_eq!(small(&f, &kept, Duration::from_secs(20)), None); assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 1); let _ = std::fs::remove_dir_all(d);
}
