//! SSH servers: a saved list the user opens as terminals and agents use through the "servers" tool. Work goes through the computer's
//! own ssh.exe and scp.exe, so ~/.ssh counts as always. A saved password and a key passphrase (both optional, sealed) are typed when
//! ssh asks for them. Agents per server: off (not seen), ask (each command waits for the user), on.
use super::js::{self, len, lit, read_json, trim, truthy};
use super::seal::Seal;
use anyhow::{Result, anyhow, bail};
use regex::Regex;
use serde_json::{Value, json};
use std::{path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Arc, LazyLock, Mutex, mpsc}, time::{Duration, Instant}};

const LIMIT: usize = 30_000;
pub struct Servers<'a> { file: PathBuf, vault: Option<&'a Seal> }
/// What ssh may ask for.
#[derive(Clone, Default)]
pub struct Secrets { pub password: String, pub passphrase: String }
impl Secrets { fn any(&self) -> bool { !self.password.is_empty() || !self.passphrase.is_empty() } }

fn number(v: &Value) -> f64 { match v { Value::Number(n) => n.as_f64().unwrap_or(0.), Value::String(s) => trim(s).parse().unwrap_or(0.), Value::Bool(b) => f64::from(*b), _ => 0. } }
fn clean(s: &Value, secret: String, pass: String) -> Result<Value> {
    let word = |k: &str, n: usize| if s[k].is_null() { String::new() } else { js::cut(trim(&lit(Some(&s[k]))), n) }; let odd = |t: &str, more: &str| t.chars().any(|c| js::space(c) || "'\"`;|&$<>".contains(c) || more.contains(c));
    let (id, name, host, user) = (word("id", 40), word("name", 40), word("host", 255), word("user", 64)); let port = match number(&s["port"]) { n if n == 0. || n.is_nan() => 22., n => n };
    let icon = s["icon"].as_str().filter(|i| i.starts_with("data:image/") && len(i) < 400_000).unwrap_or(""); let access = s["access"].as_str().filter(|a| ["off", "ask", "on"].contains(a)).unwrap_or("off");
    if name.is_empty() { bail!("Give the server a name") } if host.is_empty() || odd(&host, "") { bail!("Enter a valid host") } if odd(&user, "@") { bail!("Enter a valid user name") } if !(1. ..=65535.).contains(&port) { bail!("Port must be 1-65535") }
    let port: Value = if port.fract() == 0. { (port as i64).into() } else { port.into() };
    Ok(json!({ "id": if id.is_empty() { js::uuid() } else { id }, "name": name, "host": host, "port": port, "user": user, "key": word("key", 1000), "note": word("note", 500), "icon": icon, "access": access, "vpnId": word("vpnId", 40), "secret": secret, "passSecret": pass }))
}
impl<'a> Servers<'a> {
    pub fn new(file: &Path, vault: Option<&'a Seal>) -> Self { Self { file: file.into(), vault } }
    fn read(&self) -> Vec<Value> { match read_json(&self.file) { Some(Value::Array(a)) => a, _ => vec![] } }
    fn write(&self, all: Vec<Value>) -> Result<Vec<Value>> { js::write_json(&self.file, &json!(all))?; Ok(all) }
    /// The window never sees a password, only whether one is saved.
    pub fn list(&self) -> Vec<Value> {
        self.read().into_iter().map(|mut s| { let has = |k: &str| truthy(&s[k]); let (a, b) = (has("secret"), has("passSecret")); if let Some(o) = s.as_object_mut() { o.shift_remove("secret"); o.shift_remove("passSecret"); } s["hasPassword"] = a.into(); s["hasPassphrase"] = b.into(); s }).collect()
    }
    pub fn secrets(&self, s: &Value) -> Secrets { let open = |k: &str| s[k].as_str().filter(|v| !v.is_empty()).and_then(|v| self.vault?.open(v).ok()).unwrap_or_default(); Secrets { password: open("secret"), passphrase: open("passSecret") } }
    /// By id, or by name whatever its capitals.
    pub fn get(&self, id: &str) -> Option<Value> { self.read().into_iter().find(|s| s["id"] == id || lit(s.get("name")).to_lowercase() == id.to_lowercase()) }
    /// password and passphrase: typed text is sealed, empty text forgets the saved one, nothing keeps it.
    pub fn save(&self, s: &Value) -> Result<Value> {
        let mut all = self.read(); let old = all.iter().find(|x| x.get("id") == s.get("id")).cloned().unwrap_or_default();
        let seal = |typed: &Value, kept: &Value| -> Result<String> { Ok(match typed.as_str() { Some("") => String::new(), Some(t) => self.vault.ok_or_else(|| anyhow!("This computer cannot store passwords securely"))?.seal(t)?, None => kept.as_str().unwrap_or("").into() }) };
        let item = clean(s, seal(&s["password"], &old["secret"])?, seal(&s["passphrase"], &old["passSecret"])?)?;
        match all.iter().position(|x| x["id"] == item["id"]) { Some(i) => all[i] = item.clone(), None => all.push(item.clone()) } self.write(all)?; Ok(item)
    }
    pub fn remove(&self, id: &str) -> Result<Vec<Value>> { self.write(self.read().into_iter().filter(|s| s["id"] != id).collect()) }
    pub fn clear_vpn(&self, vpn: &str) -> Result<Vec<Value>> { let mut all = self.read(); let mut any = false; for s in &mut all { if s["vpnId"] == vpn { s["vpnId"] = "".into(); any = true; } } if any { self.write(all) } else { Ok(all) } }
    pub fn order(&self, ids: &[String]) -> Result<Vec<Value>> {
        let mut rest = self.read(); let mut out = vec![]; for id in ids { if let Some(i) = rest.iter().position(|s| s["id"] == id.as_str()) { out.push(rest.remove(i)); } } out.extend(rest); self.write(out)
    }
}

/// The way to a server behind a VPN. proxy: the command that carries the connection, without host and port.
#[derive(Clone, Default)]
pub struct Way { pub vpn: Value, pub tunnel: Option<(String, u16)>, pub proxy: String, pub env: Vec<(String, String)> }
impl Way {
    fn wire(&self) -> Option<&(String, u16)> { self.tunnel.as_ref().filter(|_| self.vpn["type"] == "wireguard") }
    fn args(&self, s: &Value) -> Vec<String> {
        let v = &self.vpn; let t = |k: &str| js::text(&v[k]); if self.wire().is_some() { return vec!["-o".into(), format!("HostKeyAlias={}", js::text(&s["host"]))] }
        if v["type"] == "proxy" && !self.proxy.is_empty() { return vec!["-o".into(), format!("ProxyCommand={} %h %p", self.proxy)] }
        if v["type"] == "jump" && truthy(&v["host"]) { let user = if truthy(&v["user"]) { t("user") + "@" } else { String::new() }; let port = if truthy(&v["port"]) && number(&v["port"]) != 22. { format!(":{}", t("port")) } else { String::new() }; return vec!["-J".into(), format!("{user}{}{port}", t("host"))] }
        vec![]
    }
    fn host(&self, s: &Value) -> String { self.wire().map(|t| t.0.clone()).unwrap_or_else(|| js::text(&s["host"])) }
    fn port(&self, s: &Value) -> String { self.wire().map(|t| t.1.to_string()).unwrap_or_else(|| if truthy(&s["port"]) { js::text(&s["port"]) } else { "22".into() }) }
}
fn prompts(password: bool) -> [&'static str; 4] { ["-o", if password { "NumberOfPasswordPrompts=1" } else { "BatchMode=yes" }, "-o", "StrictHostKeyChecking=accept-new"] }
fn key(a: &mut Vec<String>, s: &Value) { if truthy(&s["key"]) { a.extend(["-i".into(), js::text(&s["key"])]); } }
/// batch: no questions (agents and tests).
pub fn ssh_args(s: &Value, batch: bool, password: bool, way: &Way) -> Vec<String> {
    let mut a = vec!["-p".into(), way.port(s)]; a.extend(way.args(s)); a.extend(["-o", "ServerAliveInterval=30", "-o", "ConnectTimeout=10"].map(String::from));
    if batch { a.extend(prompts(password).map(String::from)); } key(&mut a, s); a.push(format!("{}{}", if truthy(&s["user"]) { js::text(&s["user"]) + "@" } else { String::new() }, way.host(s))); a
}
pub fn scp_args(s: &Value, password: bool, way: &Way) -> Vec<String> { let mut a = vec!["-P".into(), way.port(s)]; a.extend(way.args(s)); a.extend(prompts(password).map(String::from)); a.extend(["-o", "ConnectTimeout=10", "-r"].map(String::from)); key(&mut a, s); a }
pub fn remote_spec(s: &Value, path: &str, way: &Way) -> String { format!("{}{}:{path}", if truthy(&s["user"]) { js::text(&s["user"]) + "@" } else { String::new() }, way.host(s)) }

/// Watches what ssh prints for a password or passphrase question and answers it, each once: asked again means it was wrong.
pub struct Answerer { secrets: Secrets, tail: String, sent: [u8; 2] }
#[derive(PartialEq, Debug)]
pub enum Say { Nothing, Type(String), Wrong }
impl Answerer {
    pub fn new(secrets: Secrets) -> Self { Self { secrets, tail: String::new(), sent: [0; 2] } }
    pub fn hear(&mut self, data: &str) -> Say {
        static ASKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(password|passphrase)[^\n]*:[\s\x{FEFF}]*$").unwrap()); if !self.secrets.any() { return Say::Nothing }
        self.tail.push_str(data); self.tail = js::last(&self.tail, 300).into(); // A terminal may paint its title or its cursor right after the question.
        let seen = super::custom_tools::strip(&self.tail); let Some(m) = ASKS.captures(&seen) else { return Say::Nothing }; let phrase = m[1].eq_ignore_ascii_case("passphrase"); self.tail.clear();
        let (a, b) = if phrase { (&self.secrets.passphrase, &self.secrets.password) } else { (&self.secrets.password, &self.secrets.passphrase) }; let value = if a.is_empty() { b } else { a };
        self.sent[phrase as usize] += 1; if self.sent[phrase as usize] > 1 { Say::Wrong } else { Say::Type(format!("{value}\r")) }
    }
}
pub struct Done { pub code: i64, pub output: String }
fn shorten(t: String) -> String { if js::len(&t) <= LIMIT { t } else { format!("[earlier output cut]\n{}", js::last(&t, LIMIT)) } }
fn keep(all: &Mutex<Vec<u8>>, new: &[u8]) { let mut a = all.lock().unwrap(); a.extend(new); if a.len() > LIMIT * 8 { let n = a.len() - LIMIT * 6; a.drain(..n); } }
fn late(limit: Duration) -> String { format!("\n[stopped after {} s]", (limit.as_secs_f64()).round()) }
/// With a password: through a terminal of its own, since ssh reads passwords only from one.
fn run_terminal(file: &str, args: &[String], secrets: &Secrets, limit: Duration, env: &[(String, String)]) -> Done {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap()); use super::pty::{Said, Start, spawn};
    let (tx, rx) = mpsc::channel(); let mut e = env.to_vec(); e.push(("TERM".into(), "dumb".into())); let start = Start { file: if cfg!(windows) { format!("{file}.exe") } else { format!("/usr/bin/{file}") }, args: args.to_vec(), env: e, cols: 200, rows: 50, ..Default::default() };
    let term = match spawn(&start, move |s| { let _ = tx.send(s); }) { Ok(t) => t, Err(e) => return Done { code: -1, output: if e.to_string().starts_with("File not found") { format!("{file} was not found. Install OpenSSH.") } else { e.to_string() } } };
    let (end, mut out, mut answer) = (Instant::now() + limit, String::new(), Answerer::new(secrets.clone()));
    let code = loop { match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        Ok(Said::Text(t)) => { out.push_str(&t); if out.len() > LIMIT * 8 { out = js::last(&out, LIMIT * 2).into(); } match answer.hear(&t) { Say::Type(p) => term.write(&p), Say::Wrong => { out.push_str("\n[the saved password was rejected]"); break 255 } Say::Nothing => {} } }
        Ok(Said::Exit(c)) => break c, Err(_) => { out.push_str(&late(limit)); break -1 }
    } };
    if !term.ended() { term.kill(); } Done { code, output: shorten(MARKS.replace_all(&out, "").replace('\r', "")) }
}
fn run_plain(file: &str, args: &[String], limit: Duration, env: &[(String, String)]) -> Done {
    use crate::back::js::Quiet as _; let mut c = Command::new(file); c.args(args).envs(env.iter().cloned()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(0x0800_0000);
    let mut p = match c.spawn() { Ok(p) => p, Err(e) => return Done { code: -1, output: if e.kind() == std::io::ErrorKind::NotFound { format!("{file} was not found. Install OpenSSH.") } else { e.to_string() } } };
    let out = Arc::new(Mutex::new(vec![])); let pipes: [Box<dyn std::io::Read + Send>; 2] = [Box::new(p.stdout.take().unwrap()), Box::new(p.stderr.take().unwrap())];
    let readers = pipes.map(|mut r| { let all = out.clone(); std::thread::spawn(move || { let mut b = [0u8; 8192]; while let Ok(n) = r.read(&mut b) { if n == 0 { break } keep(&all, &b[..n]); } }) });
    let end = Instant::now() + limit; let (code, more) = loop { match p.try_wait() { Ok(Some(s)) => break (s.code().map_or(-1, i64::from), String::new()), _ if Instant::now() > end => { let _ = p.kill(); let _ = p.wait(); break (-1, late(limit)) } _ => std::thread::sleep(Duration::from_millis(10)) } };
    // Something it left running may hold the pipes; what it said is already here.
    let until = Instant::now() + Duration::from_secs(2); while !readers.iter().all(|r| r.is_finished()) && Instant::now() < until { std::thread::sleep(Duration::from_millis(5)); }
    let text = String::from_utf8_lossy(&out.lock().unwrap()).into_owned() + &more; Done { code, output: shorten(text) }
}
fn run(file: &str, args: Vec<String>, secrets: &Secrets, limit: Duration, way: &Way) -> Done { if secrets.any() { run_terminal(file, &args, secrets, limit, &way.env) } else { run_plain(file, &args, limit, &way.env) } }
pub fn exec(s: &Value, command: &str, limit: Duration, secrets: &Secrets, way: &Way) -> Done { let mut a = ssh_args(s, true, secrets.any(), way); a.push(command.into()); run("ssh", a, secrets, limit, way) }
/// Only reads. Two looks at the processor a second apart, memory, the main disk, and what was put there last:
/// Swarm services, containers of their own, and the running ReplicaSets of Kubernetes.
const LOOK: &str = r#"export LC_ALL=C; echo "cpu0 $(head -1 /proc/stat)"; sleep 1; echo "cpu1 $(head -1 /proc/stat)"; echo "cores $(nproc)"; echo "load $(cat /proc/loadavg)"; echo "up $(cat /proc/uptime)"; grep -E '^(MemTotal|MemAvailable):' /proc/meminfo; echo "disk $(df -Pk / | tail -1)"; { if command -v docker >/dev/null; then docker service ls -q | head -60 | xargs -r timeout 6 docker service inspect --format 'put {{json .UpdatedAt}}|{{.Spec.Name}}|'; docker ps -q | head -80 | xargs -r timeout 6 docker inspect --format '{{if not (index .Config.Labels "com.docker.swarm.service.name")}}put {{json .Created}}|{{.Name}}|{{end}}'; fi; if command -v kubectl >/dev/null; then kubectl --request-timeout=5s get rs -A -o jsonpath='{range .items[?(@.status.replicas>0)]}put {.metadata.creationTimestamp}|{.metadata.ownerReferences[0].name}|{.metadata.namespace}{"\n"}{end}' | grep -v '|kube-system$'; fi; } 2>/dev/null; echo looked"#;
/// What LOOK said, as numbers. What a server does not tell (no /proc, no Docker) is left out.
pub fn read_look(said: &str) -> Value {
    let line = |k: &str| said.lines().find_map(|l| l.trim().strip_prefix(k)).map(|l| l.split_whitespace().map(String::from).collect::<Vec<_>>()).unwrap_or_default();
    let num = |l: &[String], i: usize| l.get(i).and_then(|x| x.parse::<f64>().ok());
    let mut o = json!({});
    let ticks = |k: &str| { let l = line(k); let n: Vec<f64> = l.iter().skip(1).take(8).filter_map(|x| x.parse().ok()).collect(); (n.len() >= 5).then(|| (n.iter().sum::<f64>(), n[3] + n[4])) };
    if let (Some(a), Some(b)) = (ticks("cpu0 "), ticks("cpu1 ")) && b.0 > a.0 { o["cpu"] = json!((100. * (1. - (b.1 - a.1) / (b.0 - a.0))).clamp(0., 100.).round()); }
    if let Some(n) = num(&line("cores "), 0) { o["cores"] = json!(n); }
    if let Some(n) = num(&line("load "), 0) { o["load"] = json!(n); }
    if let Some(n) = num(&line("up "), 0) { o["upSeconds"] = json!(n.floor()); }
    if let (Some(all), Some(free)) = (num(&line("MemTotal:"), 0), num(&line("MemAvailable:"), 0)) && all > 0. { o["ramTotal"] = json!(all * 1024.); o["ramUsed"] = json!((all - free) * 1024.); o["ram"] = json!((100. * (all - free) / all).round()); }
    let d = line("disk "); if let (Some(used), Some(free)) = (num(&d, 2), num(&d, 3)) && used + free > 0. { o["diskTotal"] = json!((used + free) * 1024.); o["diskUsed"] = json!(used * 1024.); o["disk"] = json!((100. * used / (used + free)).round()); }
    let mut put: Vec<(String, String, String)> = said.lines().filter_map(|l| { let mut p = l.trim().strip_prefix("put ")?.split('|'); let at = p.next()?.trim_matches('"').get(..19)?.to_string(); let name = p.next()?.trim_start_matches('/').to_string(); (!name.is_empty() && at.as_bytes()[10] == b'T').then(|| (at + "Z", name, p.next().unwrap_or("").to_string())) }).collect();
    put.sort_by(|a, b| b.cmp(a)); put.truncate(5);
    o["deploys"] = put.into_iter().map(|(at, name, place)| json!({ "at": at, "name": name, "place": place })).collect::<Vec<_>>().into(); o
}
fn shut(s: &Value, open: &Secrets) -> bool { (truthy(&s["secret"]) && open.password.is_empty()) || (truthy(&s["passSecret"]) && open.passphrase.is_empty()) }
/// Why a look failed. A saved password that does not open here is only the reason once the server refused: a key in ~/.ssh may get in without it.
fn trouble(said: &str, shut: bool) -> &'static str { if !said.contains("Permission denied") && !said.contains("password was rejected") { "silent" } else if shut { "locked" } else { "signin" } }
/// How a server is doing. A sign-in it refuses is told apart from silence, so nobody waits for a server that wants another key.
pub fn look(s: &Value, secrets: &Secrets, way: &Way) -> Value {
    let r = exec(s, LOOK, Duration::from_secs(17), secrets, way);
    if r.output.lines().any(|l| l.trim() == "looked") { return read_look(&r.output) }
    json!({ "error": trouble(&r.output, shut(s, secrets)) })
}
#[test]
fn a_look_at_a_server_becomes_numbers() {
    let v = read_look("Warning: known hosts\r\ncpu0 cpu  100 0 100 800 0 0 0 0 0 0\r\ncpu1 cpu  130 0 120 850 0 0 0 0 0 0\r\ncores 2\r\nload 0.50 0.42 0.43 1/605 21\r\nup 86400.55 1.0\r\nMemTotal:        4000 kB\r\nMemAvailable:    1000 kB\r\ndisk /dev/sda1 1000 650 350 65% /\r\nput 2026-03-29T13:22:09Z|worker|jobs\r\nput \"2026-12-02T12:42:53.123456789Z\"|/api|\r\nput |x|\r\nlooked\r\n");
    assert_eq!((&v["cpu"], &v["ram"], &v["disk"], &v["cores"], &v["upSeconds"]), (&json!(50.), &json!(75.), &json!(65.), &json!(2.), &json!(86400.)));
    assert_eq!(v["deploys"], json!([{ "at": "2026-12-02T12:42:53Z", "name": "api", "place": "" }, { "at": "2026-03-29T13:22:09Z", "name": "worker", "place": "jobs" }]));
    let no = || Secrets { password: String::new(), passphrase: String::new() };
    assert!(shut(&json!({ "secret": "x" }), &no()) && !shut(&json!({ "key": "/k" }), &no()) && !shut(&json!({ "secret": "x" }), &Secrets { password: "p".into(), passphrase: String::new() }));
    assert_eq!((trouble("root@h: Permission denied (publickey,password).", true), trouble("root@h: Permission denied (publickey).", false), trouble("Connection timed out", true)), ("locked", "signin", "silent"));
    let none = read_look("looked"); assert!(none["cpu"].is_null() && none["ram"].is_null() && none["deploys"] == json!([]));
}
/// Whether the server answers, and what it said.
pub fn test(s: &Value, secrets: &Secrets, way: &Way) -> (bool, String) { let r = exec(s, "echo dispatch-ok", Duration::from_secs(15), secrets, way); (r.code == 0 && r.output.contains("dispatch-ok"), trim(&r.output).into()) }
pub fn upload(s: &Value, local: &str, remote: &str, limit: Duration, secrets: &Secrets, way: &Way) -> Done { let mut a = scp_args(s, secrets.any(), way); a.extend([local.into(), remote_spec(s, remote, way)]); run("scp", a, secrets, limit, way) }
pub fn download(s: &Value, remote: &str, local: &str, limit: Duration, secrets: &Secrets, way: &Way) -> Done { let mut a = scp_args(s, secrets.any(), way); a.extend([remote_spec(s, remote, way), local.into()]); run("scp", a, secrets, limit, way) }
