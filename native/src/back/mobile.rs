//! Dispatch Mobile (mobile/*.cjs): paired phones reach this desktop through the user's own Supabase project. Both sides only
//! dial out. Each phone has its own private Realtime channel "dispatch:<device>" and its own AES key from the pairing QR,
//! so messages are end-to-end encrypted on top; Supabase sees only ciphertext.
use super::js;
use aes_gcm::{Aes256Gcm, KeyInit as _, Nonce, aead::{Aead as _, Payload}};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use sha2::Digest as _;
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex, Weak, mpsc}, time::{Duration, Instant}};

pub const SETUP_SQL: &str = include_str!("../../assets/mobile/setup.sql");
/// How many messages come at once while somebody scrolls up in a chat on the phone.
const OLDER: usize = 40;

static PROTOCOL: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../../assets/mobile/protocol.json")).unwrap_or_default());
static MCP_ICONS: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../../assets/mcp-icons.json")).unwrap_or_default());
const PAIR_TTL: Duration = Duration::from_secs(600);
const SCHEMA: &str = "1";
/// So long an agent that was told to trust the folder may still show the question.
const TRUST_WAIT: i64 = 10_000;
const EVENT_GAP: Duration = Duration::from_millis(700);
fn s(v: &Value) -> String { js::text(v) }
fn str_or(v: &Value, d: &str) -> String { v.as_str().map(String::from).unwrap_or_else(|| d.into()) }
fn arg(a: &Value, i: usize) -> Value { a.get(i).cloned().unwrap_or(Value::Null) }

// ── The wire: AES-256-GCM envelopes with the channel topic as associated data, split into parts when big ──
pub mod wire {
    use super::*;
    pub const WIRE: i64 = 1; pub const PART: usize = 48 * 1024; const MAX_PARTS: usize = 256; const SKEW_MS: i64 = 600_000; const PART_TTL_MS: i64 = 60_000;
    pub fn b64u(b: &[u8]) -> String { use base64::Engine as _; base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b) }
    pub fn unb64u(s: &str) -> Vec<u8> { use base64::Engine as _; base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).unwrap_or_default() }
    pub fn seal(key: &[u8], topic: &str, text: &str) -> String {
        let nonce: [u8; 12] = rand_bytes(); let c = Aes256Gcm::new_from_slice(key).expect("key");
        let sealed = c.encrypt(Nonce::from_slice(&nonce), Payload { msg: text.as_bytes(), aad: topic.as_bytes() }).unwrap_or_default();
        let mut out = nonce.to_vec(); out.extend(sealed); b64u(&out)
    }
    pub fn open(key: &[u8], topic: &str, sealed: &str) -> Result<String> {
        let raw = unb64u(sealed); if raw.len() < 28 { bail!("short frame") } let c = Aes256Gcm::new_from_slice(key).map_err(|_| anyhow!("bad key"))?;
        let plain = c.decrypt(Nonce::from_slice(&raw[..12]), Payload { msg: &raw[12..], aad: topic.as_bytes() }).map_err(|_| anyhow!("Unsupported state or unable to authenticate data"))?; Ok(String::from_utf8(plain)?)
    }
    pub fn rand_bytes<const N: usize>() -> [u8; N] { let mut b = [0u8; N]; let h = js::hex(N); for (i, x) in b.iter_mut().enumerate() { *x = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap_or(0); } b }
    /// Envelope -> broadcast payloads ({ c } or { c, p: { id, i, n } }).
    pub fn encode(key: &[u8], topic: &str, msg: &Value) -> Result<Vec<Value>> {
        let mut m = msg.clone(); m["w"] = json!(WIRE); if m["ts"].is_null() { m["ts"] = json!(js::now()); } let text = m.to_string(); let bytes = text.as_bytes();
        if bytes.len() <= PART { return Ok(vec![json!({ "c": seal(key, topic, &text) })]) }
        let n = bytes.len().div_ceil(PART); if n > MAX_PARTS { bail!("message too large") } let id = js::uuid(); use base64::Engine as _;
        Ok((0..n).map(|i| json!({ "c": seal(key, topic, &base64::engine::general_purpose::STANDARD.encode(&bytes[i * PART..((i + 1) * PART).min(bytes.len())])), "p": { "id": id, "i": i, "n": n } })).collect())
    }
    struct Pending { at: i64, n: usize, parts: Vec<Option<Vec<u8>>>, got: usize }
    pub struct Decoder { key: Vec<u8>, topic: String, pending: HashMap<String, Pending> }
    impl Decoder {
        pub fn new(key: &[u8], topic: &str) -> Self { Self { key: key.into(), topic: topic.into(), pending: HashMap::new() } }
        /// The envelope once it is whole, else None; an error for a bad frame.
        pub fn feed(&mut self, payload: &Value) -> Result<Option<Value>> {
            let Some(c) = payload["c"].as_str() else { bail!("bad frame") }; let now = js::now();
            let text = if payload["p"].is_object() {
                let p = &payload["p"]; let (Some(id), Some(i), Some(n)) = (p["id"].as_str(), p["i"].as_u64(), p["n"].as_u64()) else { bail!("bad part") }; let (i, n) = (i as usize, n as usize);
                if n < 1 || n > MAX_PARTS || i >= n { bail!("bad part") }
                self.pending.retain(|_, v| now - v.at <= PART_TTL_MS);
                let e = self.pending.entry(id.into()).or_insert_with(|| Pending { at: now, n, parts: vec![None; n], got: 0 }); if e.n != n { bail!("bad part") }
                e.at = now; // Counted from the last part: a photo over a slow line takes its time.
                if e.parts[i].is_none() { use base64::Engine as _; e.parts[i] = Some(base64::engine::general_purpose::STANDARD.decode(open(&self.key, &self.topic, c)?)?); e.got += 1; }
                if e.got < n { return Ok(None) } let e = self.pending.remove(id).unwrap(); String::from_utf8(e.parts.into_iter().flatten().flatten().collect())?
            } else { open(&self.key, &self.topic, c)? };
            let m: Value = serde_json::from_str(&text)?; if !m.is_object() || m["w"].as_i64() != Some(WIRE) { bail!("unsupported wire version") }
            match m["ts"].as_f64() { Some(t) if (now as f64 - t).abs() <= SKEW_MS as f64 => Ok(Some(m)), _ => bail!("stale message") }
        }
    }
}

// ── Push notifications through the user's own Supabase Edge Function (dispatch-push) ──
const KINDS: [(&str, &str); 5] = [("approval", "notifyApproval"), ("boss", "notifyBossAsks"), ("done", "notifyMissionDone"), ("error", "notifyErrors"), ("output", "notifyNewOutput")];
fn clip(v: &str, n: usize) -> String { let t = regex::Regex::new(r"\s+").unwrap().replace_all(v, " ").trim().to_string(); if js::len(&t) > n { format!("{}…", js::cut(&t, n - 1)) } else { t } }
/// What a long answer comes down to on a lock screen: one or two plain sentences of at most `n` letters. A question at its end
/// comes first, for that is what the user is waited for; true when there is one.
fn gist(text: &str, n: usize) -> (String, bool) {
    static RE: std::sync::LazyLock<[regex::Regex; 4]> = std::sync::LazyLock::new(|| [r"^\s*\[via [^\]]*\]\s*", r"!\[[^\]]*\]\([^)]*\)", r"\s*\(?https?://[^\s)]+\)?", r"^\s*(?:[-*•]|\d{1,2}[.)])\s+(?:\[[ xX]\]\s+)?"].map(|r| regex::Regex::new(r).unwrap()));
    let text = RE[0].replace(super::telegram::asked_long(text).1, ""); let text = RE[1].replace_all(&text, ""); let mut code = false;
    let bare: Vec<&str> = text.lines().filter(|l| { let x = l.trim(); if x.starts_with("```") || x.starts_with("~~~") { code = !code; return false } !code && !x.starts_with('|') }).collect();
    let lines: Vec<String> = super::telegram::whole(&bare.join("\n")).lines().map(|l| RE[3].replace(&RE[2].replace_all(l, ""), "").trim().to_string()).filter(|l| l.chars().any(char::is_alphanumeric)).collect();
    let sentences = |l: &str| { let (mut out, mut from) = (vec![], 0); for (i, m) in l.match_indices(['.', '!', '?', '…']) { let e = i + m.len(); if l[e..].starts_with(' ') { out.push(l[from..e].trim().to_string()); from = e; } } out.push(l[from..].trim().to_string()); out.retain(|x| !x.is_empty()); out };
    let all: Vec<String> = lines.iter().flat_map(|l| sentences(l)).collect(); let tail: usize = lines.iter().rev().take(2).map(|l| sentences(l).len()).sum();
    if let Some(i) = (all.len() - tail..all.len()).rev().find(|i| all[*i].ends_with('?')) {
        // "Shall I?" alone says nothing: what it is about goes before it.
        let q = &all[i]; let room = n.saturating_sub(js::len(q) + 1); return (if js::len(q) < 25 && i > 0 { format!("{} {q}", short(&all[i - 1], room)) } else { short(q, n) }, true)
    }
    let mut out = String::new();
    for x in all {
        if out.is_empty() { out = x; } else if js::len(&out) >= 25 { break } else { out = format!("{}{} {x}", out.trim_end_matches(':'), if out.ends_with(['.', '!', '?', '…']) { "" } else { ":" }); }
    }
    (short(out.trim_end_matches(':'), n), false)
}
/// Cut at the end of a word.
fn short(v: &str, n: usize) -> String { let t = clip(v, usize::MAX); if js::len(&t) <= n { return t } let c = js::cut(&t, n - 1); format!("{}…", c.rfind(' ').filter(|i| *i > c.len() / 2).map_or(c.as_str(), |i| &c[..i]).trim_end_matches([',', ';', ':', ' ', '.'])) }
/// The most a notification says.
const NOTICE: usize = 90;
/// What an agent waits for, in words for a lock screen.
fn waits_for(reason: &str, tr: bool) -> String {
    let (en, t) = match reason { "Approve command" => ("Needs your OK to run a command", "Komut çalıştırmak için onayını bekliyor"), "Question" => ("Has a question for you", "Sana bir sorusu var"), "Sign in" => ("Needs you to sign in again", "Yeniden giriş yapman gerekiyor"),
        "Trust folder" => ("Asks whether to trust this folder", "Bu klasöre güvenilsin mi diye soruyor"), "Plugin question" => ("A connected app has a question for you", "Bağlı bir uygulama sana soru soruyor"), _ => return short(reason, NOTICE) };
    if tr { t } else { en }.into()
}
/// The question itself, never the command or the file an approval is about.
fn asks_for(q: &Value, tr: bool) -> String {
    match q["kind"].as_str() { Some("menu") => return waits_for(if js::truthy(&q["code"]) { "Approve command" } else { "Question" }, tr), Some("plugin") => return waits_for("Plugin question", tr), _ => {} }
    let all = q["questions"].as_array().map_or(0, Vec::len); let more = if all > 1 { format!(" (+{})", all - 1) } else { String::new() };
    let one = gist(&s(&q["questions"][0]["question"]), NOTICE - more.len()).0; if one.is_empty() { waits_for("Question", tr) } else { one + &more }
}
/// The computer's own note says it the same way.
pub fn finished(text: &str) -> String { let g = gist(text, NOTICE).0; if g.is_empty() { if crate::lang::turkish() { "Yeni mesaj" } else { "New message" }.into() } else { g } }
/// Seconds between the tries of a notification that did not go out.
const AGAIN: [u64; 5] = [4, 15, 60, 180, 600];
pub struct Push { file: PathBuf, data: Mutex<Value>, last: Mutex<HashMap<String, i64>>, disabled_until: Mutex<i64> }
impl Push {
    fn new(dir: &Path) -> Self { let file = dir.join("mobile-push.json"); Self { data: Mutex::new(js::read_json(&file).filter(Value::is_object).unwrap_or_else(|| json!({}))), file, last: Default::default(), disabled_until: Mutex::new(0) } }
    fn save(&self) { let d = self.data.lock().unwrap().clone(); let _ = std::fs::write(&self.file, serde_json::to_string_pretty(&d).unwrap_or_default()); }
    pub fn register(&self, device: &str, input: &Value) -> Result<Value> {
        if device.is_empty() { bail!("Unknown phone") } let mut data = self.data.lock().unwrap(); let mut rec = data[device].clone(); if !rec.is_object() { rec = json!({}); }
        if input["token"].is_null() && input.get("token").is_some() || input["token"] == json!("") { if let Some(o) = data.as_object_mut() { o.shift_remove(device); } drop(data); self.save(); return Ok(json!({ "ok": true, "registered": false })) }
        if let Some(t) = input.get("token") { let Some(t) = t.as_str().filter(|t| regex::Regex::new("^[0-9a-fA-F]{32,256}$").unwrap().is_match(t)) else { bail!("Invalid APNs device token") }; rec["token"] = json!(t); }
        if let Some(e) = input.get("env") { if e != "sandbox" && e != "production" { bail!("Invalid push env") } rec["env"] = e.clone(); }
        if !js::truthy(&rec["env"]) { rec["env"] = json!("production"); } if !js::truthy(&rec["token"]) { bail!("No push token") }
        if input["prefs"].is_object() { if !rec["prefs"].is_object() { rec["prefs"] = json!({}); } for (_, k) in KINDS { if let Some(b) = input["prefs"][k].as_bool() { rec["prefs"][k] = json!(b); } } }
        if let Some(f) = input["foreground"].as_bool() { rec["foreground"] = json!(f); } rec["updatedAt"] = json!(js::iso(js::now()));
        data[device] = rec; drop(data); self.save(); Ok(json!({ "ok": true, "registered": true }))
    }
    pub fn forget(&self, device: &str) { let had = self.data.lock().unwrap().as_object_mut().and_then(|o| o.shift_remove(device)).is_some(); if had { self.save(); } }
    pub fn registered(&self) -> usize { self.data.lock().unwrap().as_object().map_or(0, |o| o.len()) }
    /// What could not go out (no network for a moment, a computer that was falling asleep) is tried again for a while, unless the app was opened
    /// meanwhile: it shows the message itself. Runs on a thread of its own.
    fn notify(&self, kind: &str, msg: &Value, auth: &dyn Fn() -> Option<(String, String, String)>, live: &dyn Fn(&str) -> bool) -> usize { self.notify_in(kind, msg, auth, live, &AGAIN) }
    fn notify_in(&self, kind: &str, msg: &Value, auth: &dyn Fn() -> Option<(String, String, String)>, live: &dyn Fn(&str) -> bool, again: &[u64]) -> usize {
        let Some((_, sw)) = KINDS.iter().find(|(k, _)| *k == kind) else { return 0 }; let t = js::now(); if t < *self.disabled_until.lock().unwrap() { return 0 }
        let (mut pushes, mut devices) = (vec![], vec![]);
        for (device, rec) in self.data.lock().unwrap().as_object().cloned().unwrap_or_default() {
            if !js::truthy(&rec["token"]) || rec["prefs"][*sw] == json!(false) || (*sw == "notifyNewOutput" && rec["prefs"][*sw] != json!(true)) { continue }
            if rec["foreground"] == json!(true) && live(&device) { continue }
            let key = format!("{device}|{kind}"); { let mut l = self.last.lock().unwrap(); if t - l.get(&key).copied().unwrap_or(0) < 10_000 { continue } l.insert(key, t); }
            let mut data = json!({ "kind": kind }); if let Some(m) = msg["data"].as_object() { for (k, v) in m { data[k] = v.clone(); } }
            let mut p = json!({ "token": rec["token"], "env": if rec["env"] == "sandbox" { "sandbox" } else { "production" }, "title": clip(&s(&msg["title"]), 60), "body": clip(&s(&msg["body"]), 140), "data": data });
            if let Some(b) = msg["badge"].as_f64() { p["badge"] = json!(b.floor().max(0.) as i64); } pushes.push(p); devices.push(device);
        }
        let mut sent = 0;
        for wait in std::iter::once(0).chain(again.iter().copied()) {
            if wait > 0 {
                std::thread::sleep(Duration::from_secs(wait)); let now = self.data.lock().unwrap().clone();
                (pushes, devices) = pushes.into_iter().zip(devices).filter(|(p, d): &(Value, String)| now[d]["token"] == p["token"] && !(now[d]["foreground"] == json!(true) && live(d))).unzip();
            }
            if pushes.is_empty() || js::now() < *self.disabled_until.lock().unwrap() { break }
            let Some(auth) = auth() else { continue }; let (mut left, mut whose) = (vec![], vec![]);
            for (batch, devs) in pushes.chunks(20).zip(devices.chunks(20)) { match self.send(batch, devs, &auth) { Some(n) => sent += n, None => { left.extend_from_slice(batch); whose.extend_from_slice(devs); } } }
            (pushes, devices) = (left, whose);
        }
        sent
    }
    /// How many went out. None: the server was not reached or was busy, so it is worth another try.
    fn send(&self, batch: &[Value], devs: &[String], (url, token, anon): &(String, String, String)) -> Option<usize> {
        let mut req = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false).tls_config(super::net::tls()).build().new_agent().post(format!("{url}/functions/v1/dispatch-push")).header("content-type", "application/json").header("accept", "application/json").header("authorization", &format!("Bearer {token}"));
        if !anon.is_empty() { req = req.header("apikey", anon); }
        let mut r = match req.send(json!({ "pushes": batch }).to_string()) { Ok(r) => r, Err(e) => { eprintln!("push failed {e}"); return None } }; let code = r.status().as_u16();
        if code == 404 || code == 501 { *self.disabled_until.lock().unwrap() = js::now() + 3_600_000; return Some(0) } if code == 401 || code == 429 || code >= 500 { return None } if !(200..300).contains(&code) { return Some(0) }
        let body: Value = r.body_mut().read_to_string().ok().and_then(|b| serde_json::from_str(&b).ok()).unwrap_or(Value::Null); let results = body["results"].as_array().cloned().unwrap_or_default();
        for (i, x) in results.iter().enumerate() { if x["drop"] == json!(true) && let Some(d) = devs.get(i) { self.forget(d); } }
        Some(if results.is_empty() { batch.len() } else { results.iter().filter(|x| x["ok"] != json!(false)).count() })
    }
}

// ── Supabase: auth, tables, and Realtime broadcast over a websocket ──
struct Supa { url: String, key: String, session_file: PathBuf, session: Mutex<Value> }
impl Supa {
    fn storage_key(&self) -> String { let host = url::Url::parse(&self.url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default(); format!("sb-{}-auth-token", host.split('.').next().unwrap_or("")) }
    fn read_session(&self) -> Value { let all = js::read_json(&self.session_file).unwrap_or(Value::Null); let v = &all[self.storage_key()]; match v { Value::String(t) => serde_json::from_str(t).unwrap_or(Value::Null), Value::Object(_) => v.clone(), _ => Value::Null } }
    fn write_session(&self, v: &Value) { let mut all = js::read_json(&self.session_file).filter(Value::is_object).unwrap_or_else(|| json!({})); all[self.storage_key()] = json!(v.to_string()); let _ = std::fs::write(&self.session_file, serde_json::to_string_pretty(&all).unwrap_or_default()); *self.session.lock().unwrap() = v.clone(); }
    fn agent() -> ureq::Agent { ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false).tls_config(super::net::tls()).build().new_agent() }
    fn auth_post(&self, path: &str, body: Value) -> Result<Value> {
        let mut r = Self::agent().post(format!("{}/auth/v1/{path}", self.url)).header("apikey", &self.key).header("authorization", &format!("Bearer {}", self.key)).header("content-type", "application/json").send(body.to_string())?;
        let code = r.status().as_u16(); let v: Value = serde_json::from_str(&r.body_mut().read_to_string()?).unwrap_or(Value::Null);
        if !(200..300).contains(&code) { bail!("{}", [&v["msg"], &v["message"], &v["error_description"], &v["error"]].iter().map(|x| s(x)).find(|x| !x.is_empty()).unwrap_or_else(|| format!("HTTP {code}"))) }
        let mut v = v; if v["expires_at"].is_null() && let Some(e) = v["expires_in"].as_i64() { v["expires_at"] = json!(js::now() / 1000 + e); } Ok(v)
    }
    /// The signed-in session, refreshed when it is about to run out; None when there is none.
    fn session(&self) -> Result<Option<Value>> {
        let mut v = { let s = self.session.lock().unwrap().clone(); if s.is_object() { s } else { self.read_session() } }; if !v.is_object() || !js::truthy(&v["access_token"]) { return Ok(None) }
        if v["expires_at"].as_i64().unwrap_or(0) - js::now() / 1000 < 240 { v = self.auth_post("token?grant_type=refresh_token", json!({ "refresh_token": v["refresh_token"] }))?; self.write_session(&v); }
        *self.session.lock().unwrap() = v.clone(); Ok(Some(v))
    }
    fn token(&self) -> Result<String> { Ok(s(&self.session()?.ok_or_else(|| anyhow!("Not signed in"))?["access_token"])) }
    /// A table call: method, table and query (`select=id&id=eq.x`), and a body for insert/update.
    fn rest(&self, method: &str, table_query: &str, body: Option<Value>) -> Result<Value> {
        let url = format!("{}/rest/v1/{table_query}", self.url); let t = self.token()?;
        let req = Self::agent(); let mut r = match method { "GET" => req.get(&url).header("apikey", &self.key).header("authorization", &format!("Bearer {t}")).call()?, "DELETE" => req.delete(&url).header("apikey", &self.key).header("authorization", &format!("Bearer {t}")).call()?,
            m => { let b = match m { "PATCH" => req.patch(&url), _ => req.post(&url) }.header("apikey", &self.key).header("authorization", &format!("Bearer {t}")).header("content-type", "application/json").header("prefer", "return=representation"); b.send(body.unwrap_or(Value::Null).to_string())? } };
        let code = r.status().as_u16(); let text = r.body_mut().read_to_string().unwrap_or_default(); let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if !(200..300).contains(&code) { bail!("{}", if js::truthy(&v["message"]) { s(&v["message"]) } else { format!("HTTP {code}") }) } Ok(v)
    }
    fn first(&self, table_query: &str) -> Result<Value> { Ok(self.rest("GET", table_query, None)?.as_array().and_then(|a| a.first().cloned()).unwrap_or(Value::Null)) }
}

enum Out { Send(String), Close }
/// How long to wait before try `n`: 2, 4, 8, 16, then every 30 seconds.
fn pause(n: u32) -> Duration { Duration::from_secs((2u64 << n.min(4)).min(30)) }
/// `tick` is when the loop ran last (it runs all the time while the computer is awake), `heard` when the other end said something.
fn quiet(now: i64, tick: i64, heard: i64) -> bool { now - tick > 20_000 || now - heard > 65_000 }
struct Chan { key: Vec<u8>, topic: String, decoder: wire::Decoder, seen: HashMap<String, i64>, joined: bool, last_seen: i64, asked: String, again: bool }
struct Pairing { device: String, key: String, expires_at: String, link: String, qr: String, started: Instant, /// The phone that used the code. It gets in only when somebody at this computer allows it.
    asks: Option<Value> }
#[derive(Default)]
struct MSt { config: Value, state: String, error: String, schema_ok: bool, chans: HashMap<String, Chan>, pairing: Option<Pairing>, out: Option<mpsc::Sender<Out>>, refs: u64, era: u64, tries: u64, pending: HashMap<String, Arc<Mutex<Option<Lazy>>>> }
pub type Call = dyn Fn(&str, Value) -> Result<Value> + Send + Sync;
enum Lazy { Value(Value), Api(String, Value) }

/// In the place of a tool's id: a file is played. No tool has such an id.
const OUTPUT: &str = "output:";
pub struct Mobile { me: Weak<Mobile>, dir: PathBuf, file: PathBuf, st: Mutex<MSt>, supa: Mutex<Option<Arc<Supa>>>, call: Box<Call>, listeners: Mutex<Vec<Arc<dyn Fn(Value) + Send + Sync>>>, left: Mutex<Vec<Arc<dyn Fn(String) + Send + Sync>>>, pub push: Push, pushed: Mutex<HashMap<String, Vec<String>>>, lines: Arc<super::tool_line::Lines>,
    /// What a phone did a moment ago. One that heard no answer asks the same again, and two touches come right after each other: done once, it counts once.
    answers: Mutex<HashMap<String, i64>>, fresh: Mutex<HashMap<String, i64>>, trusted: Mutex<HashMap<String, (i64, Vec<String>)>> }
/// What a waiting agent asks, as a heading and a line below it.
fn question_words(q: &Value) -> (String, String) {
    let first = &q["questions"][0]; let pick = |l: &[&Value]| l.iter().map(|x| js::trim(&s(x)).to_string()).find(|x| !x.is_empty());
    let title = pick(&[&first["question"], &q["question"], &q["title"], &q["message"], &q["text"]]).unwrap_or_else(|| "Waiting for an answer".into());
    let text = pick(&[&q["code"], &q["about"], &q["message"], &q["note"], &first["header"]]).filter(|t| *t != title).unwrap_or_default(); (js::cut(&title, 400), js::cut(&text, 600))
}
/// The questions with their choices, the same shape for Claude's questions and for a menu in a terminal.
fn question_choices(q: &Value) -> Vec<Value> {
    if q["kind"] == "menu" { let l: Vec<Value> = q["options"].as_array().into_iter().flatten().map(|o| json!({ "label": s(o) })).collect(); return if l.is_empty() { vec![] } else { vec![json!({ "question": "", "multi": false, "free": false, "options": l })] } }
    q["questions"].as_array().into_iter().flatten().filter(|x| x["options"].is_array()).map(|x| json!({ "question": s(&x["question"]), "multi": js::truthy(&x["multiSelect"]), "free": true, "options": x["options"] })).collect()
}
/// The phone's answer as the desktop takes it. `picked` is one { picks, other } per question; phones from before that send only yes, always or no.
fn phone_answer(q: &Value, word: &str, picked: &Value) -> Result<Value> {
    if !q.is_object() { bail!("This was answered already.") }
    if q["kind"] == "plugin" { return Ok(json!({ "action": if word == "no" { "decline" } else { "accept" } })) }
    let labels = |o: &Value| -> Vec<String> { o.as_array().into_iter().flatten().map(|x| if x.is_string() { s(x) } else { s(&x["label"]) }).collect() };
    let by_word = |l: &[String]| { let low: Vec<String> = l.iter().map(|x| x.to_lowercase()).collect(); let lasting = |x: &String| x.contains("always") || x.contains("don't ask again") || x.contains("don’t ask again");
        match word { "always" => low.iter().position(lasting), "no" => low.iter().position(|x| x.starts_with("no") || x.starts_with("deny") || x.starts_with("cancel")), _ => low.iter().position(|x| x.starts_with("yes") && !lasting(x)) } };
    if q["kind"] == "menu" {
        let l = labels(&q["options"]); let at = if picked.is_array() { picked[0]["picks"][0].as_u64().map(|i| i as usize) } else { by_word(&l) };
        return Ok(json!({ "label": at.and_then(|i| l.get(i)).ok_or_else(|| anyhow!("Pick one of the choices."))? }))
    }
    if picked.is_array() { return Ok(picked.clone()) }
    q["questions"].as_array().into_iter().flatten().map(|x| Ok(json!({ "picks": [by_word(&labels(&x["options"])).ok_or_else(|| anyhow!("This question has its own choices. Update Dispatch on the phone, or answer on the computer."))?] }))).collect::<Result<Vec<_>>>().map(Value::from)
}

impl Mobile {
    pub fn new(dir: &Path, call: Box<Call>) -> Arc<Self> {
        let file = dir.join("mobile.json"); let config = js::read_json(&file).filter(Value::is_object).unwrap_or_else(|| json!({}));
        Arc::new_cyclic(|me| Self { me: me.clone(), dir: dir.into(), file, st: Mutex::new(MSt { config, state: "off".into(), ..Default::default() }), supa: Mutex::new(None), call, listeners: Default::default(), left: Default::default(), push: Push::new(dir), pushed: Default::default(), lines: Default::default(), answers: Default::default(), fresh: Default::default(), trusted: Default::default() })
    }
    /// Told with the name of a phone that signed out by itself.
    pub fn on_left(&self, f: impl Fn(String) + Send + Sync + 'static) { self.left.lock().unwrap().push(Arc::new(f)); }
    /// The phone said goodbye: it goes from the list here as if it was removed here. Not on the line's own thread, which has to send the answer.
    fn goodbye(&self, id: &str) {
        let name = { let mut st = self.st.lock().unwrap(); let Some(d) = st.config["devices"].as_object_mut().and_then(|o| o.shift_remove(id)) else { return }; if js::truthy(&d["name"]) { short(&s(&d["name"]), 60) } else { "Phone".into() } };
        let (me, id) = (self.me.clone(), id.to_string());
        std::thread::spawn(move || { let Some(m) = me.upgrade() else { return }; m.revoke(&id); for f in m.left.lock().unwrap().clone() { f(name.clone()); } });
    }
    pub fn on_status(&self, f: impl Fn(Value) + Send + Sync + 'static) { self.listeners.lock().unwrap().push(Arc::new(f)); }
    fn save(&self) { let c = self.st.lock().unwrap().config.clone(); let _ = std::fs::create_dir_all(&self.dir); let _ = std::fs::write(&self.file, serde_json::to_string_pretty(&c).unwrap_or_default()); }
    fn set_state(&self, state: Option<&str>, error: Option<&str>) { { let mut st = self.st.lock().unwrap(); if let Some(x) = state { st.state = x.into(); } if let Some(e) = error { st.error = e.into(); } } let v = self.status(); for f in self.listeners.lock().unwrap().clone() { f(v.clone()); } }
    /// The driver of the interface plays a phone line from a file.
    #[cfg(feature = "ui-driver")] fn acted() -> Option<Value> { std::env::var_os("DISPATCH_NATIVE_PHONE").and_then(|f| js::read_json(Path::new(&f))) }
    pub fn status(&self) -> Value {
        #[cfg(feature = "ui-driver")] if let Some(v) = Self::acted() { return v }
        let st = self.st.lock().unwrap(); let c = &st.config;
        json!({ "state": st.state, "error": st.error, "url": s(&c["url"]), "configured": js::truthy(&c["url"]) && js::truthy(&c["key"]), "schemaOk": st.schema_ok, "machineId": s(&c["machineId"]),
            "devices": c["devices"].as_object().into_iter().flatten().map(|(id, d)| json!({ "id": id, "name": if js::truthy(&d["name"]) { s(&d["name"]) } else { "Phone".into() }, "pairedAt": s(&d["pairedAt"]), "online": st.chans.get(id).is_some_and(|c| c.joined) })).collect::<Vec<_>>(),
            "pairing": st.pairing.as_ref().map(|p| json!({ "device": p.device, "link": p.link, "qr": p.qr, "expiresAt": p.expires_at, "phone": p.asks.as_ref().map(|r| short(&s(&r["name"]), 60)) })), "api": PROTOCOL["api"], "wire": PROTOCOL["wire"] })
    }
    fn supa(&self) -> Option<Arc<Supa>> { self.supa.lock().unwrap().clone() }
    fn auth(&self) -> Option<(String, String, String)> { let sp = self.supa()?; let t = sp.token().ok()?; Some((sp.url.clone(), t, sp.key.clone())) }
    fn machine_name() -> String {
        static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        NAME.get_or_init(|| {
            // The Mac keeps the name the user gave it in its settings.
            #[cfg(target_os = "macos")] if let Some(n) = std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|n| !n.is_empty()) { return n }
            std::env::var("COMPUTERNAME").ok().filter(|x| !x.is_empty()).unwrap_or_else(|| "Dispatch".into())
        }).clone()
    }

    pub fn connect(&self) -> Value {
        let c = self.st.lock().unwrap().config.clone(); if !js::truthy(&c["url"]) || !js::truthy(&c["key"]) { self.set_state(Some("off"), Some("")); return self.status() }
        self.set_state(Some("connecting"), Some(""));
        if let Err(e) = self.connect_once(&c) { self.set_state(Some("error"), Some(&e.to_string())); self.keep_trying(); }
        self.status()
    }
    /// No network yet, as right after the computer starts: tried again by itself, a little later each time.
    fn keep_trying(&self) {
        let run = { let mut st = self.st.lock().unwrap(); st.tries += 1; st.tries }; let me = self.me.clone();
        std::thread::spawn(move || { for n in 0.. {
            std::thread::sleep(pause(n)); let Some(m) = me.upgrade() else { return };
            let c = { let st = m.st.lock().unwrap(); if st.tries != run || st.state != "error" { return } st.config.clone() };
            match m.connect_once(&c) { Ok(()) => return, Err(e) => m.set_state(Some("error"), Some(&e.to_string())) }
        } });
    }
    /// The line to the phones broke: opened again as long as it takes, however long the network is away.
    fn reopen(&self, era: u64) {
        { let mut st = self.st.lock().unwrap(); if st.era != era { return } for c in st.chans.values_mut() { c.joined = false; } } self.set_state(Some("connecting"), None); let me = self.me.clone();
        std::thread::spawn(move || { for n in 0.. {
            std::thread::sleep(pause(n)); let Some(m) = me.upgrade() else { return }; if m.st.lock().unwrap().era != era { return } let Some(sp) = m.supa() else { return };
            if let Err(e) = m.open_socket(&sp) { eprintln!("mobile line is still down: {e}"); continue }
            let ids: Vec<String> = m.st.lock().unwrap().chans.keys().cloned().collect(); for id in ids { m.send_join(&id); } m.set_state(Some("online"), Some("")); return
        } });
    }
    fn connect_once(&self, c: &Value) -> Result<()> {
        let sp = Arc::new(Supa { url: s(&c["url"]), key: s(&c["key"]), session_file: self.dir.join("mobile-session.json"), session: Mutex::new(Value::Null) });
        if sp.session()?.is_none() { let r = sp.auth_post("signup", json!({ "data": {} })).map_err(|e| if e.to_string().to_lowercase().contains("anonymous") { anyhow!("Turn on anonymous sign-ins in Supabase: Authentication > Sign In / Providers.") } else { e })?; sp.write_session(&r); }
        *self.supa.lock().unwrap() = Some(sp.clone());
        let meta = sp.first("dispatch_meta?select=value&key=eq.schema"); let ok = meta.as_ref().is_ok_and(|m| s(&m["value"]) == SCHEMA); self.st.lock().unwrap().schema_ok = ok;
        if !ok { self.set_state(Some("needs-setup"), Some("Run the setup SQL in your Supabase project first.")); return Ok(()) }
        self.ensure_machine(&sp)?; self.open_socket(&sp)?; self.sync_devices(&sp)?; self.set_state(Some("online"), Some("")); Ok(())
    }
    fn ensure_machine(&self, sp: &Supa) -> Result<()> {
        let id = s(&self.st.lock().unwrap().config["machineId"]);
        if !id.is_empty() && sp.first(&format!("dispatch_machines?select=id&id=eq.{id}"))?.is_object() { sp.rest("PATCH", &format!("dispatch_machines?id=eq.{id}"), Some(json!({ "name": Self::machine_name() })))?; return Ok(()) }
        let r = sp.rest("POST", "dispatch_machines?select=id", Some(json!({ "name": Self::machine_name() })))?; let id = s(&r[0]["id"]); if id.is_empty() { bail!("Could not register this computer") }
        { let mut st = self.st.lock().unwrap(); st.config["machineId"] = json!(id); st.config["devices"] = json!({}); } self.save(); Ok(())
    }
    /// Paired devices are rows with a user; local keys whose row is gone (revoked elsewhere) are dropped, the rest joined.
    fn sync_devices(&self, sp: &Supa) -> Result<()> {
        let mid = s(&self.st.lock().unwrap().config["machineId"]); let rows = sp.rest("GET", &format!("dispatch_devices?select=id,name,paired_at,user_id&machine_id=eq.{mid}"), None)?;
        let rows: HashMap<String, Value> = rows.as_array().into_iter().flatten().filter(|d| js::truthy(&d["user_id"])).map(|d| (s(&d["id"]), d.clone())).collect();
        let ids: Vec<String> = { let mut st = self.st.lock().unwrap(); if !st.config["devices"].is_object() { st.config["devices"] = json!({}); } st.config["devices"].as_object().unwrap().keys().cloned().collect() };
        for id in &ids { if !rows.contains_key(id) { if let Some(o) = self.st.lock().unwrap().config["devices"].as_object_mut() { o.shift_remove(id); } self.leave(id); self.push.forget(id); } }
        for (id, row) in &rows { let known = { let mut st = self.st.lock().unwrap(); if st.config["devices"][id].is_object() { st.config["devices"][id]["name"] = row["name"].clone(); st.config["devices"][id]["pairedAt"] = row["paired_at"].clone(); true } else { false } }; if known { self.join(id); } }
        self.save(); Ok(())
    }
    // ── The websocket (Phoenix protocol, version 1.0.0) ──
    fn next_ref(&self) -> String { let mut st = self.st.lock().unwrap(); st.refs += 1; st.refs.to_string() }
    fn out(&self, v: Value) { if let Some(o) = &self.st.lock().unwrap().out { let _ = o.send(Out::Send(v.to_string())); } }
    fn open_socket(&self, sp: &Arc<Supa>) -> Result<()> {
        let ws = format!("{}/realtime/v1/websocket?apikey={}&vsn=1.0.0", sp.url.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1), sp.key);
        let (mut sock, _) = tungstenite::connect(ws.as_str())?;
        match sock.get_mut() { tungstenite::stream::MaybeTlsStream::Plain(t) => { let _ = t.set_read_timeout(Some(Duration::from_millis(200))); } tungstenite::stream::MaybeTlsStream::NativeTls(t) => { let _ = t.get_mut().set_read_timeout(Some(Duration::from_millis(200))); } _ => {} }
        let (tx, rx) = mpsc::channel::<Out>(); let era = { let mut st = self.st.lock().unwrap(); if let Some(o) = st.out.take() { let _ = o.send(Out::Close); } st.out = Some(tx); st.era += 1; for c in st.chans.values_mut() { c.joined = false; } st.era };
        let me = self.me.clone();
        std::thread::spawn(move || {
            let (mut beat, mut token_at, mut told) = (Instant::now(), Instant::now(), String::new()); let (mut heard, mut tick) = (js::now(), js::now()); let mut quick = false;
            loop {
                while let Ok(o) = rx.try_recv() { match o { Out::Send(t) => { if sock.send(tungstenite::Message::Text(t.into())).is_err() { break } } Out::Close => { let _ = sock.close(None); return } } }
                let Some(m) = me.upgrade() else { return };
                // A line that died quietly gives no error for many minutes: the computer slept, or every heartbeat stays without an answer.
                let now = js::now(); if quiet(now, tick, heard) { let _ = sock.close(None); m.reopen(era); return } tick = now;
                if beat.elapsed() > Duration::from_secs(25) { beat = Instant::now(); let r = m.next_ref(); let _ = sock.send(tungstenite::Message::Text(json!({ "topic": "phoenix", "event": "heartbeat", "payload": {}, "ref": r }).to_string().into())); }
                // The other end shuts a channel whose token has run out, so a new one is handed over minutes before that.
                if token_at.elapsed() > Duration::from_secs(60) { token_at = Instant::now(); if let Some(sp) = m.supa() && let Ok(t) = sp.token() && t != told { told = t.clone(); let topics: Vec<String> = m.st.lock().unwrap().chans.values().map(|c| c.topic.clone()).collect(); for tp in topics { let _ = sock.send(tungstenite::Message::Text(json!({ "topic": format!("realtime:{tp}"), "event": "access_token", "payload": { "access_token": t }, "ref": m.next_ref() }).to_string().into())); } } }
                // While a tool's page is open an answer must not wait for the next look at the line.
                if m.lines.busy() != quick { quick = !quick; let t = Some(Duration::from_millis(if quick { 12 } else { 200 })); match sock.get_mut() { tungstenite::stream::MaybeTlsStream::Plain(x) => { let _ = x.set_read_timeout(t); } tungstenite::stream::MaybeTlsStream::NativeTls(x) => { let _ = x.get_mut().set_read_timeout(t); } _ => {} } }
                match sock.read() {
                    Ok(tungstenite::Message::Text(t)) => { heard = js::now(); if let Ok(v) = serde_json::from_str::<Value>(&t) { let m2 = m.clone(); std::thread::spawn(move || m2.on_socket(v)); } }
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                    Err(_) => { m.reopen(era); return }
                }
            }
        });
        Ok(())
    }
    fn send_join(&self, id: &str) {
        let Some(sp) = self.supa() else { return }; let token = sp.token().unwrap_or_default(); let r = self.next_ref(); if let Some(c) = self.st.lock().unwrap().chans.get_mut(id) { c.asked = r.clone(); }
        self.out(json!({ "topic": format!("realtime:dispatch:{id}"), "event": "phx_join", "payload": { "config": { "broadcast": { "self": false, "ack": false }, "presence": { "key": "" }, "postgres_changes": [], "private": true }, "access_token": token }, "ref": r, "join_ref": r }));
    }
    fn join(&self, id: &str) {
        { let mut st = self.st.lock().unwrap(); if st.chans.contains_key(id) { return } let key = hex_to(&s(&st.config["devices"][id]["key"])); let topic = format!("dispatch:{id}"); st.chans.insert(id.into(), Chan { decoder: wire::Decoder::new(&key, &topic), key, topic, seen: HashMap::new(), joined: false, last_seen: 0, asked: String::new(), again: false }); }
        self.send_join(id);
    }
    /// The channel of one phone was shut while the line itself holds: asked for again until it is open.
    fn join_again(&self, id: &str) {
        let era = { let mut st = self.st.lock().unwrap(); let era = st.era; let Some(c) = st.chans.get_mut(id) else { return }; if c.again { return } c.again = true; era }; let (me, id) = (self.me.clone(), id.to_string());
        std::thread::spawn(move || { for n in 0.. {
            std::thread::sleep(if n == 0 { Duration::from_millis(600) } else { pause(n) }); let Some(m) = me.upgrade() else { return };
            { let mut st = m.st.lock().unwrap(); let same = st.era == era; let Some(c) = st.chans.get_mut(&id) else { return }; if c.joined || !same { c.again = false; return } } m.send_join(&id);
        } });
    }
    fn leave(&self, id: &str) { if self.st.lock().unwrap().chans.remove(id).is_some() { let r = self.next_ref(); self.out(json!({ "topic": format!("realtime:dispatch:{id}"), "event": "phx_leave", "payload": {}, "ref": r })); } }
    fn on_socket(&self, v: Value) {
        let topic = s(&v["topic"]); let Some(id) = topic.strip_prefix("realtime:dispatch:").map(String::from) else { return };
        match s(&v["event"]).as_str() {
            // Only what is said about the latest request to join counts: a new one makes the other end close the one before.
            what @ ("phx_reply" | "phx_close" | "phx_error") => {
                let r = s(&v["ref"]); let ok = what == "phx_reply" && v["payload"]["status"] == "ok";
                { let mut st = self.st.lock().unwrap(); let Some(c) = st.chans.get_mut(&id) else { return }; if c.asked != r && !(r.is_empty() && what != "phx_reply") { return } c.joined = ok; }
                if !ok { eprintln!("mobile channel {what} {id}"); self.join_again(&id); } self.set_state(None, None);
            }
            "broadcast" if v["payload"]["event"] == "m" => self.on_frame(&id, &v["payload"]["payload"]),
            _ => {}
        }
    }
    fn send_to(&self, id: &str, msg: &Value) -> Result<()> {
        let (key, topic) = { let st = self.st.lock().unwrap(); let c = st.chans.get(id).ok_or_else(|| anyhow!("gone"))?; (c.key.clone(), c.topic.clone()) };
        for payload in wire::encode(&key, &topic, msg)? { let r = self.next_ref(); self.out(json!({ "topic": format!("realtime:{topic}"), "event": "broadcast", "payload": { "type": "broadcast", "event": "m", "payload": payload }, "ref": r })); } Ok(())
    }
    fn on_frame(&self, id: &str, payload: &Value) {
        let msg = { let mut st = self.st.lock().unwrap(); let Some(c) = st.chans.get_mut(id) else { return }; match c.decoder.feed(payload) { Ok(Some(m)) => { c.last_seen = js::now(); m } Ok(None) => return, Err(e) => { eprintln!("mobile frame dropped {e}"); return } } };
        if msg["t"] == "hello" { let _ = self.send_to(id, &json!({ "t": "welcome", "id": msg["id"], "wire": PROTOCOL["wire"], "api": PROTOCOL["api"], "minApi": PROTOCOL["minApi"], "channels": PROTOCOL["channels"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()), "events": PROTOCOL["events"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()), "app": env!("CARGO_PKG_VERSION"), "machine": Self::machine_name() })); return }
        let (Some(mid), Some(ch)) = (msg["id"].as_str(), msg["ch"].as_str()) else { return }; if msg["t"] != "req" { return }
        { let now = js::now(); let mut st = self.st.lock().unwrap(); let Some(c) = st.chans.get_mut(id) else { return }; c.seen.retain(|_, at| now - *at <= 11 * 60_000); if c.seen.contains_key(mid) { return } c.seen.insert(mid.into(), now); }
        let reply = match self.api(ch, &msg["args"], id) { Ok(v) => json!({ "t": "res", "id": mid, "ok": true, "data": v }), Err(e) => json!({ "t": "res", "id": mid, "ok": false, "err": e.to_string() }) };
        if let Err(e) = self.send_to(id, &reply) { eprintln!("mobile reply failed {e}"); }
        if ch == "phone:leave" { self.goodbye(id); }
    }
    /// A phone has the app open right now.
    pub fn in_use(&self) -> bool { let l: Vec<String> = self.st.lock().unwrap().chans.keys().cloned().collect(); l.iter().any(|d| self.live(d)) }
    fn live(&self, id: &str) -> bool { self.st.lock().unwrap().chans.get(id).is_some_and(|c| c.joined && js::now() - c.last_seen < 45_000) }
    /// An event for every paired phone. Bursts of the same event collapse into one, sent with the latest data.
    fn event_lazy(&self, ch: &str, key: &str, data: Lazy) {
        if !PROTOCOL["events"].as_object().is_some_and(|o| o.contains_key(ch)) { return }
        let slot = { let mut st = self.st.lock().unwrap(); if st.chans.is_empty() { return } if let Some(p) = st.pending.get(key) { *p.lock().unwrap() = Some(data); return } let slot = Arc::new(Mutex::new(Some(data))); st.pending.insert(key.into(), slot.clone()); slot };
        let (me, key, ch) = (self.me.clone(), key.to_string(), ch.to_string());
        std::thread::spawn(move || { std::thread::sleep(EVENT_GAP); let Some(m) = me.upgrade() else { return }; m.st.lock().unwrap().pending.remove(&key);
            let value = match slot.lock().unwrap().take() { Some(Lazy::Value(v)) => v, Some(Lazy::Api(c, a)) => match m.api(&c, &a, "") { Ok(v) => v, Err(_) => return }, None => return };
            let ids: Vec<String> = m.st.lock().unwrap().chans.iter().filter(|(_, c)| c.joined).map(|(i, _)| i.clone()).collect(); for id in ids { let _ = m.send_to(&id, &json!({ "t": "evt", "ch": ch, "data": value })); } });
    }
    pub fn event(&self, ch: &str, data: Value) { self.event_lazy(ch, ch, Lazy::Value(data)) }
    pub fn event_api(&self, ch: &str, key: &str, api: &str, args: Value) { self.event_lazy(ch, key, Lazy::Api(api.into(), args)) }
    /// A tab's event: what the phones show changes.
    pub fn tab_event(&self, project: &str, open: bool, channel: &str, value: &Value) {
        if !open || self.st.lock().unwrap().chans.is_empty() { return }
        let (from, to) = (s(&value["from"]), s(&value["to"]));
        if channel == "message" && ((from == "boss" && to == "you") || (["you", "user"].contains(&from.as_str()) && to == "boss")) { self.event_api("chat:update", &format!("chat:{project}"), "chat:update", json!([project])); }
        // A new chat, started here or on another phone.
        if channel == "operation-reset" || channel == "operation-started" { self.event_api("chat:update", &format!("chat:{project}"), "chat:update", json!([project])); self.event_lazy("approvals:changed", &format!("approvals:{project}"), Lazy::Value(json!({ "projectId": project }))); }
        if channel == "accounts-changed" { self.event("accounts:changed", json!({ "provider": s(value) })); }
        if ["agent-action", "starting", "enlisted", "attention", "question", "activity", "operation-reset", "operation-started"].contains(&channel) { self.event_lazy("agents:changed", &format!("agents:{project}"), Lazy::Value(json!({ "projectId": project }))); }
        if channel == "attention" || channel == "question" || channel == "servers-log" { self.event_lazy("approvals:changed", &format!("approvals:{project}"), Lazy::Value(json!({ "projectId": project }))); }
        if self.push.registered() > 0 && let Some(me) = self.me.upgrade() { let (p, c, v) = (project.to_string(), channel.to_string(), value.clone()); std::thread::spawn(move || me.push_for(&p, &c, &v)); }
    }
    /// Pushes to paired phones. Short plain text only: names and a few words, never file contents.
    fn push_for(&self, project_id: &str, channel: &str, value: &Value) {
        let b = js::basename(project_id); let project = if b.is_empty() { "Dispatch".to_string() } else { b }; let data = json!({ "projectId": project_id }); let live = |d: &str| self.live(d);
        let with = |screen: &str| { let mut d = data.clone(); d["screen"] = json!(screen); d };
        let approvals = || self.api("approvals:list", &json!(["all"]), "").ok().and_then(|l| l.as_array().map(|a| a.len()));
        let text = s(&value["text"]); let tr = crate::lang::turkish(); let who = { let n = s(&value["name"]); format!("{} · {project}", if n == "boss" { "Boss".into() } else { n }) };
        if channel == "message" && value["from"] == "boss" && value["to"] == "you" {
            let kind = if gist(&text, NOTICE).1 { "boss" } else { "done" };
            self.push.notify(kind, &json!({ "title": format!("Boss · {project}"), "body": finished(&text), "data": with("chat") }), &|| self.auth(), &live);
        } else if channel == "message" && value["from"] == "dispatch" && value["to"] == "you" && text.contains("exited unexpectedly") {
            self.push.notify("error", &json!({ "title": format!("{} · {project}", text.split(" exited unexpectedly").next().unwrap_or("Dispatch")), "body": if tr { "Beklenmedik şekilde durdu" } else { "Stopped unexpectedly" }, "data": with("agents") }), &|| self.auth(), &live);
        } else if channel == "question" && js::truthy(&value["question"]) && value["question"]["again"] != true {
            self.push.notify("approval", &json!({ "title": who, "body": asks_for(&value["question"], tr), "badge": approvals(), "data": with("approvals") }), &|| self.auth(), &live);
        } else if channel == "attention" && js::truthy(&value["reason"]) && value["reason"] != "Exited" {
            std::thread::sleep(Duration::from_millis(1500)); // The question itself comes about now and says more: it goes first, and this one is then left out.
            self.push.notify("approval", &json!({ "title": who, "body": waits_for(&s(&value["reason"]), tr), "badge": approvals(), "data": with("approvals") }), &|| self.auth(), &live);
        } else if channel == "servers-log" && value["status"] == "waiting" {
            let n = s(&value["agent"]); let sv = s(&value["server"]);
            self.push.notify("approval", &json!({ "title": format!("{} · {project}", if n == "boss" { "Boss".into() } else { n }), "body": if tr { format!("{sv} sunucusunu kullanmak için onayını bekliyor") } else { format!("Needs your OK to use the server {sv}") }, "badge": approvals(), "data": with("approvals") }), &|| self.auth(), &live);
        } else if channel == "outputs" && let Some(list) = value.as_array() {
            let ids: Vec<String> = list.iter().map(|o| [&o["id"], &o["file"], &o["path"]].iter().map(|x| s(x)).find(|x| !x.is_empty()).unwrap_or_default()).collect();
            let seen = self.pushed.lock().unwrap().insert(project_id.into(), ids.clone()); let Some(seen) = seen else { return };
            let fresh: Vec<&Value> = list.iter().zip(&ids).filter(|(_, id)| !seen.contains(id)).map(|(o, _)| o).collect();
            if !fresh.is_empty() { let one = &fresh[0]; let name = if js::truthy(&one["name"]) { s(&one["name"]) } else { js::basename(&[&one["file"], &one["path"]].iter().map(|x| s(x)).find(|x| !x.is_empty()).unwrap_or_default()) };
                self.push.notify("output", &json!({ "title": project, "body": match (fresh.len(), tr) { (1, false) => format!("New file: {}", short(&name, 70)), (1, true) => format!("Yeni dosya: {}", short(&name, 70)), (n, false) => format!("{n} new files"), (n, true) => format!("{n} yeni dosya") }, "data": with("outputs") }), &|| self.auth(), &live); }
        }
    }
    pub fn pair(&self) -> Result<Value> {
        #[cfg(feature = "ui-driver")] if Self::acted().is_some() { let me = self.me.clone(); std::thread::spawn(move || for _ in 0..200 { std::thread::sleep(Duration::from_millis(100)); if let Some(m) = me.upgrade() { m.set_state(None, None); } }); return Ok(self.status()) }
        if self.st.lock().unwrap().state != "online" { bail!("Connect to Supabase first") }
        self.end_pairing(); let sp = self.supa().ok_or_else(|| anyhow!("Connect to Supabase first"))?;
        let code = wire::b64u(&wire::rand_bytes::<18>()); let key = wire::rand_bytes::<32>(); let expires_at = js::iso(js::now() + PAIR_TTL.as_millis() as i64);
        let mid = s(&self.st.lock().unwrap().config["machineId"]); let hash = hex(&sha2::Sha256::digest(code.as_bytes()));
        let r = sp.rest("POST", "dispatch_devices?select=id", Some(json!({ "machine_id": mid, "code_hash": hash, "expires_at": expires_at })))?; let device = s(&r[0]["id"]);
        let c = self.st.lock().unwrap().config.clone();
        let q: String = url::form_urlencoded::Serializer::new(String::new()).append_pair("u", &s(&c["url"])).append_pair("k", &s(&c["key"])).append_pair("d", &device).append_pair("c", &code).append_pair("e", &wire::b64u(&key)).append_pair("m", &Self::machine_name()).append_pair("v", &PROTOCOL["wire"].to_string()).append_pair("a", "1").finish();
        let link = format!("dispatch-mobile://pair?{q}");
        self.st.lock().unwrap().pairing = Some(Pairing { device: device.clone(), key: hex(&key), expires_at, qr: qr_png(&link).unwrap_or_default(), link, started: Instant::now(), asks: None });
        let me = self.me.clone(); std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(2)); let Some(m) = me.upgrade() else { return }; let Some(sp) = m.supa() else { return };
            let (dev, started) = match m.st.lock().unwrap().pairing.as_ref() { Some(p) if p.device == device => (p.device.clone(), p.started), _ => return };
            if started.elapsed() > PAIR_TTL { m.cancel_pairing(); return }
            if let Ok(row) = sp.first(&format!("dispatch_devices?select=id,name,paired_at,user_id&id=eq.{dev}")) && js::truthy(&row["user_id"]) { m.phone_asks(row); return m.wait_for_word(&dev) }
        });
        self.set_state(Some("online"), None); Ok(self.status())
    }
    /// A phone used the code: the computer asks, and until it is allowed the phone has no key here and no line.
    fn phone_asks(&self, row: Value) { { let mut st = self.st.lock().unwrap(); match st.pairing.as_mut() { Some(p) if p.device == s(&row["id"]) => { p.asks = Some(row); p.qr.clear(); p.link.clear(); p.started = Instant::now(); } _ => return } } self.set_state(None, None); }
    /// Nobody answers within the time of a code: the phone is refused.
    fn wait_for_word(&self, dev: &str) { loop {
        match self.st.lock().unwrap().pairing.as_ref() { Some(p) if p.device == dev => if p.started.elapsed() > PAIR_TTL { break }, _ => return }
        std::thread::sleep(Duration::from_secs(1));
    } self.cancel_pairing(); }
    /// The answer to "this phone wants to connect". Only the phone that was shown can be allowed.
    pub fn allow(&self, dev: &str, yes: bool) -> Value {
        if !yes { if self.st.lock().unwrap().pairing.as_ref().is_some_and(|p| p.device == dev) { return self.cancel_pairing() } return self.status() }
        let ok = { let mut st = self.st.lock().unwrap(); if st.pairing.as_ref().is_some_and(|p| p.device == dev && p.asks.is_some()) {
            let p = st.pairing.take().unwrap(); let row = p.asks.unwrap(); if !st.config["devices"].is_object() { st.config["devices"] = json!({}); }
            st.config["devices"][dev] = json!({ "key": p.key, "name": row["name"], "pairedAt": row["paired_at"] }); true } else { false } };
        if ok { self.save(); self.join(dev); self.set_state(None, None); } self.status()
    }
    /// Forgets the open code. Its row goes too, also when a phone has claimed it: without the row Supabase lets that phone in nowhere.
    fn end_pairing(&self) { let dead = self.st.lock().unwrap().pairing.take().map(|p| p.device); if let (Some(d), Some(sp)) = (dead, self.supa()) { let _ = sp.rest("DELETE", &format!("dispatch_devices?id=eq.{d}"), None); } }
    pub fn cancel_pairing(&self) -> Value {
        self.end_pairing();
        self.set_state(None, None); self.status()
    }
    pub fn revoke(&self, id: &str) -> Value {
        self.lines.end(|d, _| d == id); self.leave(id); self.push.forget(id); if let Some(o) = self.st.lock().unwrap().config["devices"].as_object_mut() { o.shift_remove(id); } self.save();
        if let Some(sp) = self.supa() { let _ = sp.rest("DELETE", &format!("dispatch_devices?id=eq.{id}"), None); }
        self.set_state(None, None); self.status()
    }
    pub fn setup(&self, url: &str, key: &str) -> Result<Value> {
        let url = js::trim(url).trim_end_matches('/').to_string(); let key = js::trim(key).to_string();
        if !regex::Regex::new(r"^https://[\w.-]+(:\d+)?$").unwrap().is_match(&url) && !regex::Regex::new(r"^http://(127\.0\.0\.1|localhost)(:\d+)?$").unwrap().is_match(&url) { bail!("Enter your project URL, like https://abcd.supabase.co") }
        if key.len() < 20 { bail!("Enter the project's anon or publishable key") }
        let role = key.split('.').nth(1).and_then(|p| { use base64::Engine as _; base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(p.trim_end_matches('=')).or_else(|_| base64::engine::general_purpose::STANDARD.decode(p)).ok() }).and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| s(&v["role"])).unwrap_or_default();
        if key.contains("service_role") || key.starts_with("sb_secret_") || role == "service_role" { bail!("That is the secret key. Use the anon or publishable key: the secret key must never leave the server.") }
        let same = s(&self.st.lock().unwrap().config["url"]) == url;
        if !same { self.stop(); self.st.lock().unwrap().config = json!({ "url": url, "key": key }); let _ = std::fs::remove_file(self.dir.join("mobile-session.json")); } else { self.st.lock().unwrap().config["key"] = json!(key); }
        self.save(); Ok(self.connect())
    }
    pub fn stop(&self) { let mut st = self.st.lock().unwrap(); st.pairing = None; st.chans.clear(); st.era += 1; st.tries += 1; if let Some(o) = st.out.take() { let _ = o.send(Out::Close); } drop(st); *self.supa.lock().unwrap() = None; }
    pub fn forget(&self) -> Value { self.stop(); self.st.lock().unwrap().config = json!({}); self.save(); let _ = std::fs::remove_file(self.dir.join("mobile-session.json")); self.st.lock().unwrap().schema_ok = false; self.set_state(Some("off"), Some("")); self.status() }

    // ── The API a phone may call (protocol.json), each mapped onto the desktop's own channels ──
    fn tab_id(&self, project: &Value) -> Option<u64> { let p = s(project); if p.is_empty() { return None } (self.call)("tabs:list", json!([])).ok()?["tabs"].as_array()?.iter().find(|t| s(&t["path"]) == p)?["id"].as_u64() }
    fn on(&self, project: &Value, ch: &str, args: Value) -> Result<Value> { match self.tab_id(project) { Some(id) => (self.call)(&format!("tab:{id}|{ch}"), args), None if s(project).is_empty() || s(project).starts_with("/Users/demo/") => (self.call)(ch, args), None => bail!("This project is not open on the computer.") } }
    fn map_tabs(raw: &Value) -> Value {
        let list: Vec<&Value> = raw["tabs"].as_array().into_iter().flatten().filter(|t| js::truthy(&t["path"])).collect();
        json!({ "open": list.iter().map(|t| { let p = s(&t["path"]); json!({ "path": p, "name": if js::truthy(&t["name"]) { s(&t["name"]) } else { p.split(['\\', '/']).next_back().filter(|x| !x.is_empty()).unwrap_or("project").to_string() }, "agentsWorking": t["working"].as_i64().unwrap_or(0) }) }).collect::<Vec<_>>(),
            "active": list.iter().find(|t| t["active"] == json!(true)).or(list.first()).map(|t| s(&t["path"])).unwrap_or_default(), "recent": [] })
    }
    /// The projects that are open, and under "recent" the folders opened before (the list behind the + of the window), the last one first.
    fn tabs(&self) -> Result<Value> { let mut v = Self::map_tabs(&(self.call)("tabs:list", json!([]))?); v["recent"] = Self::before(&js::read_json(&self.dir.join("workspaces.json")).unwrap_or_default(), &v["open"]); Ok(v) }
    fn before(kept: &Value, open: &Value) -> Value {
        let here: Vec<String> = open.as_array().into_iter().flatten().map(|t| s(&t["path"]).to_lowercase()).collect();
        kept.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|p| !here.contains(&p.to_lowercase()) && !super::engine::Engine::is_mock(p) && std::path::Path::new(p).is_dir()).take(12)
            .map(|p| json!({ "path": p, "name": p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(p) })).collect::<Vec<_>>().into()
    }
    fn hhmm(t: &Value) -> String { let ms = t.as_f64().or_else(|| t.as_str().and_then(|x| x.parse::<jiff::Timestamp>().ok()).map(|x| x.as_millisecond() as f64)).unwrap_or(js::now() as f64); jiff::Timestamp::from_millisecond(ms as i64).ok().map(|x| x.to_zoned(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string()).unwrap_or_default() }
    fn ago(t: &Value) -> String { let ms = t.as_f64().or_else(|| t.as_str().and_then(|x| x.parse::<jiff::Timestamp>().ok()).map(|x| x.as_millisecond() as f64)); let Some(ms) = ms else { return "now".into() }; let s = ((js::now() as f64 - ms) / 1000.).max(0.); if s < 60. { "now".into() } else if s < 3600. { format!("{}m", (s / 60.).round()) } else if s < 86400. { format!("{}h", (s / 3600.).round()) } else { format!("{}d", (s / 86400.).round()) } }
    fn map_chat(m: &Value) -> Value { json!({ "id": if m["id"].is_string() { s(&m["id"]) } else { js::lit(m.get("time")) }, "sender": if m["from"] == "boss" { "boss" } else { "user" }, "time": Self::hhmm(&m["time"]), "text": regex::Regex::new(r"^\[via (?:Telegram|Mobile)[^\]]*\]\s*").unwrap().replace(&s(&m["text"]), "").to_string() }) }
    fn map_schedules(raw: &Value) -> Value { raw.as_array().into_iter().flatten().map(|x| { let paused = x["paused"].as_bool().unwrap_or(x["status"] == "paused"); let mut o = json!({ "id": s(&x["id"]), "title": if js::truthy(&x["title"]) { s(&x["title"]) } else { s(&x["name"]) }, "cron": if js::truthy(&x["cron"]) { s(&x["cron"]) } else { s(&x["every"]) }, "paused": paused, "nextRun": str_or(&x["nextRun"], if paused { "Paused" } else { "Soon" }) }); if js::truthy(&x["lastRun"]) { o["lastRun"] = json!(js::lit(x.get("lastRun"))); } if x["runs"].is_number() { o["runs"] = x["runs"].clone(); } o }).collect::<Vec<_>>().into() }
    fn map_outputs(raw: &Value, most: usize) -> Vec<Value> {
        let media = regex::Regex::new(r"(?i)\.(png|jpe?g|webp|gif|mp4|mov|mp3|wav|m4a)$").unwrap();
        let l: Vec<&Value> = raw.as_array().into_iter().flatten().filter(|o| ["image", "video", "audio"].contains(&s(&o["kind"]).as_str()) || (o["kind"] == "file" && media.is_match(&s(&o["file"])))).collect();
        l[l.len().saturating_sub(most)..].iter().rev().enumerate().map(|(i, o)| { let file = if js::truthy(&o["file"]) { s(&o["file"]) } else { s(&o["path"]) }; let ext = js::ext(&file).to_lowercase(); let k = s(&o["kind"]);
            let kind = if ["image", "video", "audio"].contains(&k.as_str()) { k } else if regex::Regex::new(r"\.(png|jpe?g|webp|gif)$").unwrap().is_match(&ext) { "image".into() } else if regex::Regex::new(r"\.(mp4|mov)$").unwrap().is_match(&ext) { "video".into() } else { "audio".into() };
            json!({ "id": if js::truthy(&o["id"]) { s(&o["id"]) } else if !file.is_empty() { file.clone() } else { i.to_string() }, "agentName": str_or(&o["agent"], "boss"), "title": if js::truthy(&o["name"]) { s(&o["name"]) } else { let b = js::basename(&file); if b.is_empty() { "Output".into() } else { b } }, "kind": kind, "assetKey": file, "stamp": js::lit(o.get("time")), "createdAt": if js::truthy(&o["time"]) { Self::ago(&o["time"]) } else { String::new() } }) }).collect()
    }
    fn small_icon(v: &Value) -> Value { let Some(x) = v.as_str() else { return if js::truthy(v) { v.clone() } else { json!("") } }; if x.starts_with("data:image/") || x.to_lowercase().starts_with("https://") { return json!(x) } match std::fs::metadata(x) { Ok(m) if m.is_file() && m.len() <= 2 * 1024 * 1024 => json!(super::app::image_url(x, 96).unwrap_or_default()), _ => json!("") } }
    /// The icon a tool has in the rail, small enough for the phone, and what it is doing right now (its dispatch.json) while it runs.
    fn tool_face(t: &Value) -> (Value, Value) {
        let page = [&t["pageUrl"], &t["page"]].iter().map(|x| s(x)).find(|x| x.starts_with("http")).unwrap_or_default(); let origin = page.splitn(4, '/').take(3).collect::<Vec<_>>().join("/"); let up = js::truthy(&t["running"]) && !origin.is_empty();
        let get = |path: &str| super::net::local(&format!("{origin}{path}"), "*/*", Duration::from_millis(700), 256 * 1024).ok().filter(|r| r.ok());
        let mut icon = Self::phone_icon(&s(&t["iconData"]));
        if icon.is_null() && up { for (p, kind) in [("/favicon.svg", "image/svg+xml"), ("/favicon.png", "image/png")] { if let Some(r) = get(p) && r.kind.starts_with("image/") { use base64::Engine as _; icon = Self::phone_icon(&format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(&r.body))); if !icon.is_null() { break } } } }
        let live = if up { get("/dispatch.json").and_then(|r| serde_json::from_slice::<Value>(&r.body).ok()).map(|v| v["live"].clone()).filter(|v| v.is_object()).map(|v| { let l = [s(&v["step"]), s(&v["title"])].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "); js::cut(&l, 80).to_string() }).filter(|x| !x.is_empty()) } else { None };
        (icon, live.into())
    }
    fn phone_icon(data: &str) -> Value {
        use base64::Engine as _; let Some((head, body)) = data.split_once(";base64,") else { return Value::Null }; if !head.starts_with("data:image/") { return Value::Null }
        if head.contains("svg") { return if data.len() <= 64 * 1024 { json!(data) } else { Value::Null } }
        let Some(img) = base64::engine::general_purpose::STANDARD.decode(body).ok().and_then(|b| image::load_from_memory(&b).ok()) else { return Value::Null }; let img = if img.width() > 96 || img.height() > 96 { img.thumbnail(96, 96) } else { img };
        let mut out = std::io::Cursor::new(vec![]); if img.write_to(&mut out, image::ImageFormat::Png).is_err() { return Value::Null } json!(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(out.get_ref())))
    }
    fn svg_uri(svg: &str) -> Value { if svg.is_empty() { Value::Null } else { use base64::Engine as _; json!(format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg))) } }
    fn plugin_icon(key: &str) -> Value { if key.is_empty() { return Value::Null } let m = &MCP_ICONS[key]; if !m.is_object() { return Value::Null } if js::truthy(&m["src"]) { return m["src"].clone() } if js::truthy(&m["svg"]) { return Self::svg_uri(&s(&m["svg"])) } if js::truthy(&m["d"]) { return Self::svg_uri(&format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"{}\" d=\"{}\"/></svg>", if js::truthy(&m["color"]) { s(&m["color"]) } else { "#F5F5F7".into() }, s(&m["d"]))) } Value::Null }
    fn agents(&self, p: &Value) -> Result<Value> {
        let info = self.on(p, "info", json!([]))?; let ops = info["operations"].as_array().cloned().unwrap_or_default(); let op = ops.iter().find(|o| !js::truthy(&o["ended"])).or(ops.first()).cloned().unwrap_or(Value::Null);
        let mut live: HashMap<String, &str> = HashMap::new(); if let Ok(att) = self.on(p, "attention:list", json!([])) { for n in att.as_object().into_iter().flatten().map(|(k, _)| k.clone()) { live.insert(n, "attention"); } }
        let list = op["agents"].as_array().cloned().unwrap_or_default();
        // A notice on its screen does not mean that it stopped: the phone hears both, or it would have no way to stop it.
        let busy: std::collections::HashSet<String> = list.iter().filter(|a| !js::truthy(&a["stopped"])).map(|a| s(&a["name"])).filter(|n| self.on(p, "agent:working", json!([n])).is_ok_and(|w| js::truthy(&w))).collect();
        for n in &busy { live.entry(n.clone()).or_insert("working"); }
        const PALETTE: [&str; 5] = ["#27324A", "#23382E", "#6B2E22", "#333842", "#4F3833"];
        Ok(list.iter().enumerate().map(|(i, a)| { let name = str_or(&a["name"], "agent"); let t = &a["template"]; let st = live.get(&name).copied();
            let mut o = json!({ "id": name, "name": name, "initial": name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "A".into()), "color": PALETTE[i % 5], "provider": str_or(&t["provider"], "claude"), "model": if js::truthy(&a["model"]) { s(&a["model"]) } else if js::truthy(&t["model"]) { s(&t["model"]) } else { "default".into() } });
            if js::truthy(&t["effort"]) { o["effort"] = t["effort"].clone(); } if js::truthy(&t["permission"]) { o["permission"] = t["permission"].clone(); }
            o["status"] = json!(if js::truthy(&a["stopped"]) { "idle" } else if st == Some("attention") { "waiting" } else if st == Some("working") { "working" } else { "idle" }); o["elapsed"] = json!(if js::truthy(&a["stopped"]) { "stopped" } else { "live" }); o["task"] = json!(str_or(&t["description"], "")); o["terminalTail"] = json!([]); o["busy"] = json!(busy.contains(&name)); o }).collect::<Vec<_>>().into())
    }
    /// Every open project's, each with the project to answer in.
    fn all_approvals(&self) -> Value {
        let tabs = (self.call)("tabs:list", json!([])).map(|t| Self::map_tabs(&t)["open"].clone()).unwrap_or_default(); let mut out = vec![];
        for t in tabs.as_array().into_iter().flatten() { for mut x in self.approvals(&t["path"]).as_array().cloned().unwrap_or_default() { x["projectId"] = t["path"].clone(); x["project"] = t["name"].clone(); out.push(x); } }
        if tabs.as_array().is_none_or(Vec::is_empty) { return self.approvals(&Value::Null) } out.into()
    }
    fn approvals(&self, p: &Value) -> Value {
        let q = self.on(p, "questions:list", json!([])).unwrap_or(json!({})); let att = self.on(p, "attention:list", json!([])).unwrap_or(json!({})); let mut out = vec![];
        for (name, question) in q.as_object().into_iter().flatten() { let (title, text) = question_words(question); let mut o = json!({ "id": format!("q:{name}"), "agentName": name, "command": title, "reason": text, "dangerous": false, "createdAt": if question["at"].is_null() { "now".to_string() } else { Self::ago(&question["at"]) } }); let ask = question_choices(question); if !ask.is_empty() { o["ask"] = json!(ask); }
            if js::truthy(&question["id"]) { o["key"] = question["id"].clone(); } if question["account"] == true { o["kind"] = "account".into(); } else if question["resume"] == true { o["kind"] = "resume".into(); } if question["copies"] == true { o["copies"] = true.into(); } out.push(o); }
        // Answered agents are left out for ten seconds, as in the window: their screen is still redrawing.
        let trusted = { let mut t = self.trusted.lock().unwrap(); t.retain(|_, (at, _)| js::now() - *at < TRUST_WAIT); t.get(&s(p)).cloned() };
        for (name, reason) in att.as_object().into_iter().flatten() { if q[name].is_null() { let r = js::lit(Some(reason)); out.push(json!({ "id": format!("att:{name}"), "agentName": name, "command": r, "reason": "Look at its terminal on the computer.", "answerable": false, "dangerous": false, "createdAt": "" }));
            if reason == "Trust folder" { let hand = trusted.as_ref().map(|(_, l)| l.contains(name)); if hand == Some(false) { out.pop(); } else if let Some(o) = out.last_mut() { o["kind"] = "trust".into(); if hand.is_some() { o["manual"] = true.into(); } } } } }
        // A command on a server that is set to "Ask me". Newer phones say it with `server`; older ones show the words and the same three buttons.
        let tr = crate::lang::turkish();
        for x in self.on(p, "servers:pending", json!([])).unwrap_or(json!([])).as_array().into_iter().flatten() { let (id, name, copy) = (s(&x["id"]), s(&x["server"]), x["tool"] != "server_run");
            let say = match (tr, copy) { (false, false) => format!("Wants to run this on {name}."), (false, true) => format!("Wants to copy this file, {name}."), (true, false) => format!("Bunu {name} sunucusunda çalıştırmak istiyor."), (true, true) => format!("Bu dosyayı kopyalamak istiyor, sunucu: {name}.") };
            out.push(json!({ "id": format!("s:{id}"), "key": id, "agentName": s(&x["agent"]), "command": s(&x["action"]), "reason": say, "dangerous": true, "createdAt": Self::ago(&x["time"]), "server": { "name": name, "copy": copy } })); }
        out.into()
    }
    /// The port of a tool's page, when the user lets phones open it.
    fn door(t: &Value) -> Option<u16> { if t["phone"] == true { super::tool_line::port_of(&s(&t["pageUrl"])) } else { None } }
    fn phone_tool(&self, id: &str) -> Result<(u16, String)> {
        let l = (self.call)("custom-tools:list", json!([]))?; let t = l.as_array().and_then(|l| l.iter().find(|t| t["id"] == id).cloned()).ok_or_else(|| anyhow!("This tool is not there any more"))?;
        if t["phone"] != true { self.lines.end(|_, x| x == id); bail!("Turn on \"Open on my phone\" for this tool in Dispatch on the computer") } let port = Self::door(&t).ok_or_else(|| anyhow!("This tool has no page"))?; Ok((port, url::Url::parse(&s(&t["pageUrl"])).map(|u| u[url::Position::BeforePath..].to_string()).unwrap_or_else(|_| "/".into())))
    }
    fn api(&self, ch: &str, args: &Value, device: &str) -> Result<Value> {
        if ch == "chat:update" { let p = arg(args, 0); return Ok(json!({ "projectId": s(&p), "messages": self.api("chat:list", &json!([null, p]), device)? })) }
        if ch == "tabs:changed" { return self.api("tabs:list", &json!([]), device) }
        if !PROTOCOL["channels"].as_object().is_some_and(|o| o.contains_key(ch)) { bail!("Not available on this desktop: {ch}") }
        let a = |i: usize| arg(args, i); let call = |c: &str, x: Value| (self.call)(c, x);
        Ok(match ch {
            // What follows the answer is in on_frame.
            "phone:leave" => json!({ "ok": true }),
            "tabs:list" => self.tabs()?,
            "tabs:switch" => { let id = self.tab_id(&a(0)).ok_or_else(|| anyhow!("Project is not open"))?; call("tabs:activate", json!([id]))?; self.tabs()? }
            "tabs:open" => { call("tabs:open", json!([s(&a(0))]))?; let _ = self.on(&a(0), "boss:ensure", json!([])); /* what went wrong is said with the first message */ self.tabs()? }
            "tabs:close" => { if let Some(id) = self.tab_id(&a(0)) { call("tabs:close", json!([id]))?; } self.tabs()? }
            "chat:list" => self.on(&a(1), "chat:recent", json!([80]))?.as_array().into_iter().flatten().map(Self::map_chat).collect::<Vec<_>>().into(),
            // What was said before the oldest message the phone has: it asks again while somebody scrolls up. Fewer than it asked for: that was the beginning.
            "chat:older" => self.on(&a(0), "chat:recent", json!([OLDER, s(&a(1))]))?.as_array().into_iter().flatten().filter(|_| js::truthy(&a(1))).map(Self::map_chat).collect::<Vec<_>>().into(),
            "chat:send" => { let t = js::trim(&s(&a(0))).to_string(); if t.is_empty() { bail!("Empty message") } self.on(&a(1), "boss:ensure", json!([]))?; self.on(&a(1), "send", json!(["boss", format!("[via Mobile] {t}")]))?; self.on(&a(1), "chat:recent", json!([80]))?.as_array().into_iter().flatten().map(Self::map_chat).collect::<Vec<_>>().into() }
            // Pictures and files from the phone: copied to the chat's attachments and named in the message, as the window does it.
            "chat:sendFiles" => {
                let files = a(2).as_array().filter(|l| !l.is_empty() && l.iter().all(|f| f["data"].as_str().is_some_and(|d| !d.is_empty()))).cloned().ok_or_else(|| anyhow!("The file did not arrive."))?;
                let saved = self.on(&a(1), "attachments:save", json!([files]))?; let list = saved.as_array().into_iter().flatten().map(|p| format!("- {}", s(p))).collect::<Vec<_>>().join("\n");
                let words = js::trim(&s(&a(0))).to_string(); let text = format!("{words}{}Attachments (open these files):\n{list}", if words.is_empty() { "" } else { "\n\n" });
                return self.api("chat:send", &json!([text, a(1)]), device)
            }
            "overview:agents" => self.agents(&a(1))?,
            "overview:agentSetting" => { let c = match s(&a(1)).as_str() { "model" => "agent:set-model", "effort" => "agent:set-effort", "permission" => "agent:set-permission", _ => bail!("Unknown setting") }; self.on(&a(3), c, json!([js::lit(Some(&a(0))), js::lit(Some(&a(2))), "phone"]))?; self.agents(&a(3))? }
            // (provider, project): the boss goes on with another provider, in a new conversation. The one it has already is left alone: no restart for a second tap.
            "boss:switch" => {
                let next = js::trim(&s(&a(0))).to_string(); if next.is_empty() { bail!("Choose a provider") }
                if !call("providers:list", json!([]))?.as_array().is_some_and(|l| l.iter().any(|p| p["id"] == next.as_str())) { bail!("Unknown provider: {next}") }
                let now = self.agents(&a(1))?; if now.as_array().is_some_and(|l| l.iter().any(|x| x["name"] == "boss" && x["provider"] == next.as_str())) { return Ok(now) }
                self.on(&a(1), "boss:switch", json!([{ "provider": next }]))?; self.agents(&a(1))?
            }
            "overview:agentAction" => { let act = s(&a(1)); if act != "stop" && act != "restart" { bail!("Unknown action") } self.on(&a(2), "agent:action", json!([js::lit(Some(&a(0))), act]))?; self.agents(&a(2))? }
            "overview:tasks" => self.on(&a(1), "tasks:list", json!([]))?.as_array().into_iter().flatten().enumerate().map(|(i, t)| { let owner = [&t["owner"], &t["agent"]].iter().map(|x| s(x)).find(|x| !x.is_empty()).unwrap_or_else(|| "boss".into()); let st = s(&t["status"]); json!({ "id": str_or(&t["id"], &format!("t-{i}")), "title": ([&t["subject"], &t["title"]].iter().map(|x| s(x)).find(|x| !x.is_empty()).unwrap_or_else(|| "Task".into())), "agentId": owner, "agentName": owner, "status": if st == "done" || st == "completed" { "done" } else if st == "waiting" || st == "blocked" { "waiting" } else { "working" }, "age": if js::truthy(&t["updatedAt"]) { Self::ago(&t["updatedAt"]) } else { "now".into() } }) }).collect::<Vec<_>>().into(),
            "overview:messages" | "overview:olderMessages" => { let (at, before) = if ch == "overview:messages" { (a(1), Value::Null) } else { if !js::truthy(&a(1)) { return Ok(json!([])) } (a(0), a(1)) }; let l = self.on(&at, "chat:between", json!([if before.is_null() { 50 } else { OLDER }, before]))?.as_array().cloned().unwrap_or_default(); l.iter().rev().map(|m| json!({ "id": s(&m["id"]), "from": s(&m["from"]), "to": s(&m["to"]), "time": Self::hhmm(&m["time"]), "text": s(&m["text"]) })).collect::<Vec<_>>().into() }
            "overview:agentActivity" => self.activity(&s(&a(0)), &a(1), &a(2), &a(3))?,
            // Phones from before ask without a word and answer in the project in front, so they see only that one.
            "approvals:list" => if a(0) == "all" { self.all_approvals() } else { self.approvals(&Value::Null) },
            // (approval, word, project, answers, key): the key is the question itself, so an answer that comes late or twice never lands on the next one.
            "approvals:resolve" => { let id = js::lit(Some(&a(0)));
                // Its id is the command itself: an answer that comes twice or late finds nothing and does nothing.
                if let Some(one) = id.strip_prefix("s:") { let w = s(&a(1)); if !["yes", "always", "no"].contains(&w.as_str()) { bail!("Not an answer: {w}") } self.on(&a(2), "servers:approve", json!([one, w != "no", w == "always"]))?; return Ok(self.all_approvals()) }
                let Some(name) = id.strip_prefix("q:") else { bail!("Only questions can be answered from the phone") };
                let mut done = self.answers.lock().unwrap(); done.retain(|_, at| js::now() - *at < 600_000); let key = a(4); let mark = format!("{}|{name}|{}", s(&a(2)), s(&key)); if key.is_string() && done.contains_key(&mark) { return Ok(self.all_approvals()) } let open = self.on(&a(2), "questions:list", json!([]))?; if key.is_string() && open[name].is_object() && open[name]["id"] != key { bail!("{name} asks something else now.") }
                let answer = phone_answer(&open[name], &s(&a(1)), &a(3))?; self.on(&a(2), "question:answer", if key.is_string() { json!([name, answer, key]) } else { json!([name, answer]) })?; if key.is_string() { done.insert(mark, js::now()); } drop(done); if args[3].is_null() && args.as_array().is_some_and(|l| l.len() < 4) { self.approvals(&a(2)) } else { self.all_approvals() } }
            // (project): every agent of it that asks whether to trust the folder gets its yes. Nobody asks: nothing is trusted.
            "approvals:trust" => {
                let mut t = self.trusted.lock().unwrap(); let again = t.get(&s(&a(0))).is_some_and(|(at, _)| js::now() - *at < TRUST_WAIT);
                if !again && self.on(&a(0), "attention:list", json!([]))?.as_object().is_some_and(|o| o.values().any(|r| r == "Trust folder")) {
                    let manual = self.on(&a(0), "attention:trust", json!([]))?.as_array().into_iter().flatten().map(s).collect(); t.insert(s(&a(0)), (js::now(), manual));
                    let (me, p) = (self.me.clone(), a(0)); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(TRUST_WAIT as u64 + 200)); if let Some(m) = me.upgrade() { m.event_lazy("approvals:changed", &format!("approvals:{}", s(&p)), Lazy::Value(json!({ "projectId": p }))); } });
                }
                drop(t); self.all_approvals()
            }
            // The accounts of Claude and Codex. Where they lie on this computer is not told.
            "accounts:list" => Self::map_accounts(&call("accounts:list", json!([]))?),
            // (provider, account): as Providers > Switch account does it. The one in use already is left alone.
            "accounts:switch" => {
                let (p, id) = (s(&a(0)), s(&a(1))); let list = call("accounts:list", json!([p]))?; let x = list.as_array().and_then(|l| l.iter().find(|x| x["provider"] == p.as_str() && x["id"] == id.as_str())).ok_or_else(|| anyhow!("This account is not there any more."))?;
                if x["active"] != true { call("accounts:activate", json!([p, id]))?; self.event("accounts:changed", json!({ "provider": p })); } Self::map_accounts(&call("accounts:list", json!([]))?)
            }
            // (provider, account): signs out exactly this one. Asked again it finds it signed out already and does nothing.
            "accounts:signOut" => {
                let (p, id) = (s(&a(0)), s(&a(1))); let look = || -> Result<Value> { call("accounts:list", json!([p]))?.as_array().and_then(|l| l.iter().find(|x| x["provider"] == p.as_str() && x["id"] == id.as_str()).cloned()).ok_or_else(|| anyhow!("This account is not there any more.")) };
                let x = look()?; if x["signedOut"] != true {
                    if x["canSignOut"] != true { bail!("Sign out of this account on the computer.") } call("accounts:signOut", json!([p, id]))?;
                    let end = Instant::now() + Duration::from_secs(15); while look()?["signedOut"] != true { if Instant::now() > end { bail!("The account is still signed in. Try it on the computer.") } std::thread::sleep(Duration::from_millis(150)); }
                    self.event("accounts:changed", json!({ "provider": p }));
                } Self::map_accounts(&call("accounts:list", json!([]))?)
            }
            // (project, key): the same agents, an empty conversation. The same wish again, or another one right behind it, does not clear the new chat too.
            "chat:new" => {
                let (p, key) = (s(&a(0)), s(&a(1))); if p.is_empty() || key.is_empty() { bail!("Which project?") }
                let mut f = self.fresh.lock().unwrap(); let t = js::now(); f.retain(|_, at| t - *at < 600_000); let mark = format!("{p}|{key}");
                if !f.contains_key(&mark) && f.get(&p).is_none_or(|at| t - *at > 3000) {
                    let made = if self.on(&a(0), "boss:ensure", json!([true]))? == true { json!([]) } else { self.on(&a(0), "operation:reset", json!([]))? }; f.insert(mark.clone(), js::now()); f.insert(p, js::now());
                    let bad: Vec<String> = made.as_array().into_iter().flatten().filter_map(|x| x["error"].as_str().map(String::from)).collect(); if !bad.is_empty() { bail!("{}", bad.join(" ")) }
                }
                // One that was left out counts as done too: asked again later it must not clear what was said since.
                f.entry(mark).or_insert(t); drop(f); return self.api("chat:list", &json!([null, a(0)]), device)
            }
            "providers:list" => { let list = call("providers:list", json!([]))?; let usage = call("usage:get", json!([])).unwrap_or(json!({})); let mut by: HashMap<String, Vec<Value>> = HashMap::new(); for u in usage.as_object().into_iter().flatten().map(|(_, u)| u) { if js::truthy(&u["provider"]) { by.entry(s(&u["provider"])).or_default().push(json!({ "plan": u["plan"], "updatedAt": s(&u["updatedAt"]), "windows": if u["windows"].is_array() { u["windows"].clone() } else { json!([]) } })); } }
                list.as_array().into_iter().flatten().map(|p| { let id = s(&p["id"]); let svg = super::engine_browser::provider_svg(&id); json!({ "id": id, "icon": if svg.is_empty() { Value::Null } else { json!(svg) }, "iconUri": Self::svg_uri(&svg), "models": call("providers:models", json!([id])).ok().filter(|m| m.is_array()).unwrap_or(json!([])), "usage": by.get(&id).cloned().unwrap_or_default() }) }).collect::<Vec<_>>().into() }
            "servers:list" => { let list = call("servers:list", json!([]))?; let vpns = call("vpns:list", json!([])).unwrap_or(json!([])); let by: HashMap<String, Value> = vpns.as_array().into_iter().flatten().map(|v| (s(&v["id"]), v.clone())).collect();
                list.as_array().into_iter().flatten().map(|x| { let vpn = by.get(&s(&x["vpnId"])).filter(|_| js::truthy(&x["vpnId"])); let auth = if js::truthy(&x["key"]) { if js::truthy(&x["hasPassphrase"]) { "SSH key + passphrase" } else { "SSH key" } } else if js::truthy(&x["hasPassword"]) { "Password" } else { "SSH agent" };
                    let mut o = json!({ "id": s(&x["id"]), "name": s(&x["name"]), "host": s(&x["host"]), "port": x["port"].as_f64().filter(|n| *n != 0.).unwrap_or(22.), "user": s(&x["user"]), "note": s(&x["note"]), "icon": Self::small_icon(&x["icon"]), "access": if x["access"] == "on" || x["access"] == "ask" { x["access"].clone() } else { json!("off") }, "authType": auth });
                    if let Some(v) = vpn { o["vpnName"] = json!(s(&v["name"])); o["vpnType"] = json!(s(&v["type"])); } o }).collect::<Vec<_>>().into() }
            // (server, ask again): processor, memory, disk and what was put there last. Only looks.
            "servers:stats" => call("servers:stats", json!([s(&a(0)), js::truthy(&a(1))]))?,
            "outputs:list" => Self::map_outputs(&call("outputs:list", json!([]))?, 100).into(),
            "outputs:media" => { let id = js::lit(Some(&a(0))); let Some(item) = Self::map_outputs(&call("outputs:list", json!([]))?, usize::MAX).into_iter().find(|o| s(&o["id"]) == id || s(&o["assetKey"]) == id) else { return Ok(Value::Null) }; if item["kind"] == "audio" { return Ok(Value::Null) }
                let f = s(&item["assetKey"]); match std::fs::metadata(&f) { Ok(m) if m.is_file() && m.len() <= 40 * 1024 * 1024 || item["kind"] == "video" => {} _ => return Ok(Value::Null) }
                // Of a film its first picture.
                let Some(img) = (if item["kind"] == "video" { crate::ui::parts::still_pixels(std::path::Path::new(&f), 480., 480.).ok().map(image::DynamicImage::ImageRgba8) } else { image::open(&f).ok() }) else { return Ok(Value::Null) }; let most = a(1).as_u64().map_or(1600, |w| w.clamp(64, 1600) as u32); let img = if img.width() > most { img.resize(most, u32::MAX, image::imageops::FilterType::Triangle) } else { img }; let mut out = std::io::Cursor::new(vec![]); let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&img.to_rgb8()); use base64::Engine as _; json!(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(out.get_ref()))) }
            // (output): a film or a sound, read piece by piece while it plays. The pass is as for the page of a tool.
            "outputs:play" => {
                let id = js::lit(Some(&a(0))); let item = Self::map_outputs(&call("outputs:list", json!([]))?, usize::MAX).into_iter().find(|o| s(&o["id"]) == id || s(&o["assetKey"]) == id).filter(|o| o["kind"] != "image").ok_or_else(|| anyhow!("This file is not there any more"))?;
                let (port, path) = super::media_door::offer(&super::media_door::light(std::path::Path::new(&s(&item["assetKey"]))))?; let mut o = self.lines.open(device, OUTPUT, port); o["path"] = path.into(); o
            }
            // (output, project): who made it and from what words; of a sound also how it looks, so the phone draws it as the computer does.
            "outputs:about" => {
                let id = js::lit(Some(&a(0))); let item = Self::map_outputs(&call("outputs:list", json!([]))?, usize::MAX).into_iter().find(|o| s(&o["id"]) == id || s(&o["assetKey"]) == id).ok_or_else(|| anyhow!("This file is not there any more"))?;
                let file = std::path::PathBuf::from(s(&item["assetKey"])); let mut o = json!({ "made": self.maker_of(&a(1), &s(&item["agentName"]), &file, item["kind"] == "audio") });
                if item["kind"] == "audio" { let shape = crate::play::Shape::of(&crate::play::read(&file)?); let (loud, said) = looks(&shape); o["loud"] = json!(loud); o["said"] = json!(said); o["secs"] = json!(shape.secs); } o
            }
            "brain:skills" => { let r = call("skills:list", json!([]))?; if r.is_array() { r } else if r["skills"].is_array() { r["skills"].clone() } else { json!([]) } }
            "brain:templates" => { let r = call("templates:list", json!([]))?; let l = if r.is_array() { r } else { r["items"].clone() }; l.as_array().into_iter().flatten().map(|t| { let mut o = json!({ "name": s(&t["name"]), "provider": s(&t["provider"]), "scope": str_or(&t["scope"], "project") }); if js::truthy(&t["model"]) { o["model"] = t["model"].clone(); } if js::truthy(&t["description"]) { o["description"] = t["description"].clone(); } o }).collect::<Vec<_>>().into() }
            "brain:memory" => { let r = call("memory:get", json!([]))?; r["scopes"].as_object().into_iter().flatten().flat_map(|(scope, sc)| sc["entities"].as_array().cloned().unwrap_or_default().into_iter().map(move |e| (scope.clone(), e))).map(|(scope, e)| json!({ "name": s(&e["name"]), "scope": scope, "summary": s(&e["summary"]), "entityType": s(&e["entityType"]), "observations": e["observations"].as_array().into_iter().flatten().map(|o| if o.is_string() { o.clone() } else { json!(s(&o["text"])) }).collect::<Vec<_>>() })).collect::<Vec<_>>().into() }
            // The vault, only to read. Private and archived notes stay on the computer: they are not listed, not found and not opened.
            "vault:list" => { let r = self.vault_page()?; let mut l = Self::vault_notes(&r); let total = l.len(); l.truncate(VAULT_NOTES); let links = Self::vault_links(&r, &l); json!({ "state": if r["enabled"] != true { "off" } else if r["missing"] == true { "missing" } else { "on" }, "notes": l, "total": total, "links": links }) }
            "vault:search" => {
                let q = js::cut(js::trim(&s(&a(0))), 200); if q.is_empty() { return Ok(json!([])) } let notes = Self::vault_notes(&self.vault_page()?); if notes.is_empty() { return Ok(json!([])) }
                let hits = call("vault-ui:search", json!([q]))?; let mut seen = std::collections::HashSet::new();
                hits.as_array().into_iter().flatten().filter_map(|h| { let mut n = notes.iter().find(|n| n["path"] == h["path"])?.clone(); if !seen.insert(s(&h["path"])) { return None } let line = s(&h["lines"][0]); let line = line.split_once(": ").filter(|(at, _)| at.starts_with('L')).map_or(line.as_str(), |x| x.1); n["line"] = js::cut(line, 200).into(); Some(n) }).collect::<Vec<_>>().into()
            }
            "vault:read" => {
                // Only a path exactly as the list gives it: that shuts out "..", absolute paths and every other spelling.
                let gone = || anyhow!("This note is not in the vault."); let path = a(0); let mut note = Self::vault_notes(&self.vault_page()?).into_iter().find(|n| path.is_string() && n["path"] == path).ok_or_else(gone)?;
                let r = call("vault-ui:read", json!([path]))?; if r["path"] != path || r["hidden"] != false || r["archived"] != false { return Err(gone()) } // it may have been hidden since
                let body = s(&r["body"]); let mut end = body.len().min(VAULT_TEXT); while !body.is_char_boundary(end) { end -= 1; }
                note["text"] = body[..end].into(); note["cut"] = (end < body.len()).into(); note
            }
            "more:schedules" => Self::map_schedules(&call("schedules:list", json!([]))?),
            "more:toggleSchedule" => { let id = s(&a(0)); let list = Self::map_schedules(&call("schedules:list", json!([]))?); let x = list.as_array().and_then(|l| l.iter().find(|x| s(&x["id"]) == id).cloned()).ok_or_else(|| anyhow!("Schedule not found"))?; Self::map_schedules(&call("schedules:status", json!([id, if x["paused"] == json!(true) { "active" } else { "paused" }]))?) }
            "more:runSchedule" => { call("schedules:run-now", json!([js::lit(Some(&a(0)))]))?; Self::map_schedules(&call("schedules:list", json!([]))?) }
            "extensions:tools" => { let l = call("custom-tools:list", json!([]))?; let l = l.as_array().cloned().unwrap_or_default();
                std::thread::scope(|sc| { let looks: Vec<_> = l.iter().map(|t| sc.spawn(move || { let (icon, live) = Self::tool_face(t); json!({ "id": s(&t["id"]), "name": s(&t["name"]), "note": s(&t["note"]), "page": s(&t["page"]), "autostart": js::truthy(&t["autostart"]), "running": js::truthy(&t["running"]), "icon": icon, "live": live, "phone": Self::door(t).is_some() }) })).collect(); looks.into_iter().filter_map(|h| h.join().ok()).collect::<Vec<_>>() }).into() }
            // A tool's own page (tool_line.rs): a pass first, then its bytes.
            // The drawing itself, in the colours of the message it stands in; only files the chat may show.
            "chat:diagram" => { let paper = s(&a(1)); let paper = if paper.len() == 7 && paper.starts_with('#') && paper[1..].bytes().all(|c| c.is_ascii_hexdigit()) { paper } else { "#1c1c1e".into() }; let d = call("chat:diagram", json!([s(&a(0))]))?; match d["text"].as_str().and_then(|t| crate::ui::parts::drawing(t, &paper)) { Some(svg) if svg.len() <= 1 << 20 => json!({ "svg": svg }), _ => Value::Null } }
            "tools:open" => { let id = js::lit(Some(&a(0))); let (port, path) = self.phone_tool(&id)?; let mut o = self.lines.open(device, &id, port); o["path"] = path.into(); o }
            "tools:renew" => { let pass = s(&a(0)); let t = self.lines.tool(device, &pass)?; if t != OUTPUT { self.phone_tool(&t)?; } self.lines.renew(device, &pass)? }
            "tools:close" => { self.lines.close(device, &s(&a(0))); Value::Null }
            "tools:took" => { self.lines.took(device, &s(&a(0)), &s(&a(1)), a(2).as_u64().unwrap_or(0)); Value::Null }
            "tools:data" => { let (me, d) = (self.me.clone(), device.to_string()); self.lines.data(device, &s(&a(0)), &s(&a(1)), a(2).as_u64().unwrap_or(0), a(3).as_str().unwrap_or(""), a(4) == true, Arc::new(move |v| me.upgrade().is_some_and(|m| m.send_to(&d, &json!({ "t": "evt", "ch": "tools:data", "data": v })).is_ok())))?; Value::Null }
            "tools:log" => { let id = self.lines.tool(device, &s(&a(0)))?; let l = call("custom-tools:list", json!([]))?; let log = l.as_array().and_then(|l| l.iter().find(|t| t["id"] == id.as_str())).map(|t| s(&t["log"])).unwrap_or_default(); let text = std::fs::read(&log).map(|b| super::custom_tools::strip(&String::from_utf8_lossy(&b[b.len().saturating_sub(24_000)..]))).unwrap_or_default(); let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect(); json!(lines[lines.len().saturating_sub(120)..].join("\n")) }
            "extensions:restartTool" => { call("custom-tools:start", json!([js::lit(Some(&a(0)))]))?; return self.api("extensions:tools", &json!([]), device) }
            "extensions:plugins" => call("connectors:list", json!([]))?["connections"].as_array().into_iter().flatten().map(|c| { let id = s(&c["id"]); let icon = [Self::plugin_icon(&s(&c["icon"])), Self::plugin_icon(&s(&c["catalog"])), Self::plugin_icon(id.split("__").next().unwrap_or(""))].into_iter().find(|x| !x.is_null()).unwrap_or(Value::Null); json!({ "id": id, "name": s(&c["name"]), "url": s(&c["url"]), "auth": s(&c["auth"]), "status": str_or(&c["status"], "connected"), "addedAt": c["addedAt"].as_f64().unwrap_or(0.), "icon": if js::truthy(&c["icon"]) { c["icon"].clone() } else { Value::Null }, "iconUri": icon }) }).collect::<Vec<_>>().into(),
            "extensions:catalog" => { let r = call("connectors:catalog", json!([]))?; json!({ "groups": if r["groups"].is_array() { r["groups"].clone() } else { json!([]) }, "items": r["items"].as_array().into_iter().flatten().map(|i| { let mut o = i.clone(); o["icon"] = Self::small_icon(&i["icon"]); o["iconUri"] = [Self::plugin_icon(&s(&i["icon"])), Self::plugin_icon(&s(&i["id"]))].into_iter().find(|x| !x.is_null()).unwrap_or(Value::Null); o }).collect::<Vec<_>>() }) }
            // Phones from before take the answer for the whole list.
            "extensions:connectPlugin" => { call("connectors:connect", json!([a(0)]))?; return self.api("extensions:plugins", &json!([]), device) }
            "extensions:connect" => call("connectors:connect-away", json!([s(&a(0))]))?,
            "extensions:signedIn" => { call("connectors:signed-in", json!([s(&a(0)), s(&a(1))]))?; return self.api("extensions:plugins", &json!([]), device) }
            "extensions:cancelConnect" => call("connectors:cancel", json!([s(&a(0))]))?,
            // Only while it works: the same key opens other things on a terminal that waits.
            "chat:stop" => { let on = js::truthy(&self.on(&a(0), "agent:working", json!(["boss"]))?); if on { self.on(&a(0), "agent:interrupt", json!(["boss"]))?; } json!({ "stopped": on }) }
            "changes:list" => self.on(&a(0), "git:changes", json!([]))?,
            "changes:diff" => self.on(&a(0), "git:diff", json!([s(&a(1))]))?,
            "push:register" => self.push.register(device, &a(0))?,
            _ => bail!("Not available on this desktop: {ch}"),
        })
    }
    fn map_accounts(l: &Value) -> Value { l.as_array().into_iter().flatten().map(|x| json!({ "provider": s(&x["provider"]), "id": s(&x["id"]), "label": s(&x["label"]), "email": s(&x["email"]), "plan": s(&x["plan"]), "active": x["active"] == true, "signedIn": x["signedIn"] != false && x["signedOut"] != true, "canSignOut": x["canSignOut"] == true })).collect::<Vec<_>>().into() }
    fn vault_page(&self) -> Result<Value> { let r = (self.call)("vault-ui:list", json!([]))?; if js::truthy(&r["error"]) { bail!("{}", s(&r["error"])) } Ok(r) }
    /// Which of the listed notes point to each other, as their places in the list, each pair once. A link to a note the phone may not see is left out.
    fn vault_links(r: &Value, notes: &[Value]) -> Vec<[usize; 2]> {
        let at: std::collections::HashMap<&str, usize> = notes.iter().enumerate().filter_map(|(i, n)| Some((n["path"].as_str()?, i))).collect(); let mut seen = std::collections::HashSet::new();
        r["edges"].as_array().into_iter().flatten().filter_map(|e| { let (a, b) = (*at.get(e["from"].as_str()?)?, *at.get(e["to"].as_str()?)?); let pair = [a.min(b), a.max(b)]; (a != b && seen.insert(pair)).then_some(pair) }).take(VAULT_NOTES * 2).collect()
    }
    /// What a phone may see of the vault, pinned first and then the newest. A note that does not say it is open to see counts as private.
    fn vault_notes(r: &Value) -> Vec<Value> {
        let mut l: Vec<&Value> = r["notes"].as_array().into_iter().flatten().filter(|n| n["hidden"] == false && n["archived"] == false).collect();
        l.sort_by(|a, b| (b["pinned"] == true).cmp(&(a["pinned"] == true)).then_with(|| s(&b["updated"]).cmp(&s(&a["updated"]))).then_with(|| b["mtime"].as_f64().unwrap_or(0.).total_cmp(&a["mtime"].as_f64().unwrap_or(0.))));
        let short = |v: &Value| js::cut(&s(v).split_whitespace().collect::<Vec<_>>().join(" "), 200);
        l.into_iter().map(|n| json!({ "path": s(&n["path"]), "title": short(&n["title"]), "kind": short(&n["kind"]), "summary": short(&n["summary"]), "project": short(&n["project"]), "pinned": n["pinned"] == true, "updated": s(&n["updated"]) })).collect()
    }
    /// The app that made a file: the last call of its kind the agent did before the file was there.
    fn maker_of(&self, p: &Value, agent: &str, file: &std::path::Path, sound: bool) -> Value {
        use crate::ui::makers::{self, Makes}; const BEFORE: i64 = 20 * 60_000; let kind = if sound { Makes::Sound } else { Makes::Picture };
        let Some(at) = std::fs::metadata(file).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64) else { return Value::Null };
        let info = self.on(p, "info", json!([])).unwrap_or(Value::Null); let who = info["operations"].as_array().into_iter().flatten().flat_map(|o| o["agents"].as_array().into_iter().flatten()).find(|x| s(&x["name"]) == agent && js::truthy(&x["sessionId"])).cloned().unwrap_or(Value::Null);
        let provider = s(&who["template"]["provider"]); if provider.is_empty() { return Value::Null }
        let steps: Vec<Value> = super::activity::read_steps(&provider, &s(&info["workspace"]), &s(&who["sessionId"]), who["accountDir"].as_str(), 600).into_iter().filter(|x| s(&x["time"]).parse::<jiff::Timestamp>().is_ok_and(|t| { let t = t.as_millisecond(); t <= at + 1000 && t > at - BEFORE })).collect();
        let Some(step) = crate::model::steps_of(&Value::from(steps)).into_iter().rev().find(|x| makers::app(x).is_some_and(|(id, does)| makers::makes(&id, &does) == Some(kind))) else { return Value::Null };
        if sound { return makers::made(&[step], 0, 1).map_or(Value::Null, |m| json!({ "id": m.id, "name": makers::title(&m.id), "words": m.words.map(|w| js::cut(&w, 4000)), "spoken": m.spoken, "voice": m.voice })) }
        makers::app(&step).map_or(Value::Null, |(id, _)| json!({ "id": id, "name": makers::title(&id) }))
    }
    fn activity(&self, id: &str, cursor: &Value, limit: &Value, p: &Value) -> Result<Value> {
        let max = limit.as_f64().filter(|n| *n != 0.).unwrap_or(60.).clamp(1., 100.) as usize;
        let info = self.on(p, "info", json!([])).unwrap_or(Value::Null); let msgs = self.on(p, "chat:recent", json!([200])).unwrap_or(json!([])); let working = self.on(p, "agent:working", json!([id])).is_ok_and(|w| js::truthy(&w));
        let ops = info["operations"].as_array().cloned().unwrap_or_default(); let op = ops.iter().find(|o| !js::truthy(&o["ended"])).or(ops.first()).cloned().unwrap_or(Value::Null);
        let agent = op["agents"].as_array().and_then(|l| l.iter().find(|x| s(&x["name"]) == id).cloned()).unwrap_or(Value::Null);
        let task = [s(&agent["template"]["description"]), s(&op["name"])].into_iter().find(|x| !x.is_empty()).unwrap_or_else(|| "Session".into()); let provider = s(&agent["template"]["provider"]);
        let steps = if !provider.is_empty() && js::truthy(&agent["sessionId"]) { super::activity::read_steps(&provider, &s(&info["workspace"]), &s(&agent["sessionId"]), agent["accountDir"].as_str(), 180) } else { vec![] };
        let mut events: Vec<Value> = steps.iter().enumerate().map(|(i, x)| { let text = s(&x["text"]); let time = if js::truthy(&x["time"]) { Self::ago(&x["time"]) } else { String::new() }; let eid = format!("{id}-step-{i}");
            match s(&x["kind"]).as_str() {
                "tool" => { let (title, command) = match text.find(" · ") { Some(k) if k > 0 => (text[..k].to_string(), Some(text[k + 3..].to_string())), _ => (if text.is_empty() { "Tool".into() } else { text.clone() }, None) }; let mut o = json!({ "id": eid, "kind": "tool", "task": task, "title": title, "time": time }); if let Some(c) = command { o["command"] = json!(c); } o }
                "thinking" => { let mut o = json!({ "id": eid, "kind": "thinking", "task": task, "title": "Thinking", "time": time }); if !text.is_empty() { o["text"] = json!(text); } o }
                _ => { let first = js::cut(js::trim(text.split('\n').next().unwrap_or("")), 80); let mut o = json!({ "id": eid, "kind": "message", "task": task, "title": if first.is_empty() { "Message".into() } else { first }, "time": time }); if !text.is_empty() { o["text"] = json!(text); } o }
            } }).collect();
        if events.is_empty() && let Some(l) = msgs.as_array() {
            let mine: Vec<&Value> = l.iter().filter(|m| s(&m["from"]) == id || s(&m["to"]) == id).collect();
            for (i, m) in mine[mine.len().saturating_sub(180)..].iter().enumerate() { let incoming = s(&m["to"]) == id; events.push(json!({ "id": format!("{id}-msg-{}", str_or(&m["id"], &i.to_string())), "kind": "message", "task": task, "title": if incoming { format!("{} → {id}", str_or(&m["from"], "user")) } else { format!("{id} → {}", str_or(&m["to"], "boss")) }, "time": if js::truthy(&m["time"]) { Self::ago(&m["time"]) } else { String::new() }, "direction": if incoming { "in" } else { "out" }, "peer": if incoming { s(&m["from"]) } else { s(&m["to"]) }, "text": s(&m["text"]) })); }
        }
        if working && let Some(last) = events.last_mut() { last["live"] = json!(true); if s(&last["time"]).is_empty() { last["time"] = json!("now"); } }
        let end = cursor.as_f64().map_or(events.len(), |c| (c.max(0.) as usize).min(events.len())); let start = end.saturating_sub(max);
        Ok(json!({ "events": events[start..end], "nextCursor": if start > 0 { json!(start) } else { Value::Null } }))
    }
}
/// A sound for a small screen: so many slices, whole numbers from 0 to 100.
fn looks(shape: &crate::play::Shape) -> (Vec<u8>, Vec<u8>) {
    const N: usize = 200; let whole = |v: f32| (v.clamp(0., 1.) * 100.).round() as u8;
    (0..N).map(|i| { let (a, b) = (i as f32 / N as f32, (i as f32 + 0.9) / N as f32); (whole(shape.between(a, b)), whole(shape.said(b))) }).unzip()
}
#[test]
fn a_sound_is_told_to_the_phone_in_few_numbers() {
    let tape = crate::play::Tape { rate: 1000, data: (0..4000).map(|i| if i < 2000 { [0; 2] } else { [if i % 2 == 0 { 9000 } else { -9000 }; 2] }).collect() }; let shape = crate::play::Shape::of(&tape); let (loud, said) = looks(&shape);
    assert_eq!((loud.len(), said.len()), (200, 200)); assert!(loud[..95].iter().all(|v| *v == 0) && loud[105..].iter().all(|v| *v > 90)); assert!(said[90] == 0 && said[199] == 100 && said.windows(2).all(|w| w[0] <= w[1]));
}
fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn hex_to(h: &str) -> Vec<u8> { (0..h.len() / 2).filter_map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()).collect() }
/// The pairing link as a QR code picture (a data: URL), black on white, 320 px.
fn qr_png(text: &str) -> Option<String> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?; let w = code.width(); let colors = code.to_colors(); let modules = w + 2; let scale = (320 / modules as u32).max(1); let size = modules as u32 * scale;
    let img = image::GrayImage::from_fn(size, size, |x, y| { let (mx, my) = ((x / scale) as i64 - 1, (y / scale) as i64 - 1); let dark = mx >= 0 && my >= 0 && (mx as usize) < w && (my as usize) < w && colors[my as usize * w + mx as usize] == qrcode::Color::Dark; image::Luma([if dark { 0 } else { 255 }]) });
    let mut out = std::io::Cursor::new(vec![]); image::DynamicImage::ImageLuma8(img).write_to(&mut out, image::ImageFormat::Png).ok()?; use base64::Engine as _; Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(out.get_ref())))
}

/// At most so many notes go to the phone's list (its search finds the others), and so many bytes of one note.
const VAULT_NOTES: usize = 1000;
const VAULT_TEXT: usize = 200 * 1024;

#[test]
fn a_notification_is_one_short_line() {
    let long = "**Mac 1.2.3 yayında, şimdi güncelleyebilirsin.** Arkada çalışan derleme yok, güncelleme hiçbir şeyi bölmez.\n\nTelefonda da **Build 17**'ye geç.\n\n- bir\n- iki";
    assert_eq!(gist(long, NOTICE), ("Mac 1.2.3 yayında, şimdi güncelleyebilirsin.".into(), false));
    assert_eq!(gist("## Bitti\n\n```sh\nrm -rf x\n```\n| a | b |\n|---|---|\n1. Sepet sayfası hazır.", NOTICE).0, "Bitti: Sepet sayfası hazır.");
    assert_eq!(gist("Build 17 hazır.\n\n- Ayrıntı burada.\n\nHepsi denendi. Yeni sürümü yayına alayım mı?", NOTICE), ("Yeni sürümü yayına alayım mı?".into(), true));
    assert_eq!(gist("Üç dosya hazır. Göndereyim mi?", NOTICE), ("Üç dosya hazır. Göndereyim mi?".into(), true));
    let g = gist("Gitti. Ayşe'ye önce istediğin mesaj, ardından dosya gönderildi, ikisi de iletildi görünüyor ve bir sorun çıkmadı.", NOTICE).0; assert!(g.starts_with("Gitti. Ayşe") && js::len(&g) <= NOTICE, "{g}");
    assert_eq!(gist("[long] See [the page](https://example.com/a?b=c) now, it has everything you need.", NOTICE).0, "See the page now, it has everything you need.");
    for x in ["", "![shot](/Users/x/a.png)", "```\ncode\n```"] { assert_eq!(gist(x, NOTICE), (String::new(), false), "{x}"); }
    let g = gist(&"uzun kelimeler ".repeat(60), NOTICE).0; assert!(js::len(&g) <= NOTICE && g.ends_with("kelimeler…") || g.ends_with("uzun…"), "{g}");
    assert_eq!(asks_for(&json!({ "questions": [{ "question": "Which colour?" }, { "question": "Which size?" }] }), false), "Which colour? (+1)");
    assert_eq!(asks_for(&json!({ "kind": "menu", "code": "curl -H 'key: secret'", "question": "Run?" }), true), "Komut çalıştırmak için onayını bekliyor");
}
#[test]
fn the_phone_hears_which_folders_were_open_before() {
    let dir = std::env::temp_dir().join(format!("dispatch-before-{}", js::hex(6))); let at = |n: &str| { let p = dir.join(n); std::fs::create_dir_all(&p).unwrap(); p.to_string_lossy().into_owned() };
    let (open, shop, blog) = (at("open"), at("shop"), at("blog")); let gone = dir.join("gone").to_string_lossy().into_owned();
    std::fs::write(dir.join("workspaces.json"), json!([open, shop, gone, blog]).to_string()).unwrap(); let here = open.clone();
    let m = Mobile::new(&dir, Box::new(move |_, _| Ok(json!({ "tabs": [{ "id": 1, "path": here, "name": "open", "active": true, "working": 0 }] }))));
    let v = m.api("tabs:list", &json!([]), "").unwrap(); assert_eq!(v["active"], json!(open));
    assert_eq!(v["recent"], json!([{ "path": shop, "name": "shop" }, { "path": blog, "name": "blog" }]), "neither the open one nor one that is gone"); let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn a_tool_has_its_icon_on_the_phone() {
    use base64::Engine as _; let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let mut big = std::io::Cursor::new(vec![]); image::DynamicImage::new_rgba8(400, 400).write_to(&mut big, image::ImageFormat::Png).unwrap();
    let (icon, live) = Mobile::tool_face(&json!({ "running": false, "pageUrl": "http://127.0.0.1:1", "iconData": format!("data:image/png;base64,{}", b64(big.get_ref())) })); assert!(live.is_null());
    let small = base64::engine::general_purpose::STANDARD.decode(icon.as_str().unwrap().split_once(',').unwrap().1).unwrap(); assert_eq!(image::load_from_memory(&small).unwrap().width(), 96);
    let svg = format!("data:image/svg+xml;base64,{}", b64(b"<svg/>")); assert_eq!(Mobile::phone_icon(&svg), json!(svg));
    for bad in ["", "data:text/html;base64,PGh0bWw+", "data:image/png;base64,AAAA"] { assert!(Mobile::phone_icon(bad).is_null(), "{bad}"); }
}
#[test]
fn a_phone_switches_the_provider_of_the_boss() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (now, count) = (Arc::new(Mutex::new("claude".to_string())), Arc::new(AtomicUsize::new(0))); let (n, c) = (now.clone(), count.clone());
    let m = Mobile::new(&std::env::temp_dir().join("dispatch-no-mobile"), Box::new(move |ch, args| Ok(match ch.rsplit('|').next().unwrap() {
        "providers:list" => json!([{ "id": "claude" }, { "id": "codex" }]),
        "info" => json!({ "operations": [{ "agents": [{ "name": "boss", "template": { "provider": *n.lock().unwrap() }, "provider": *n.lock().unwrap() }] }] }),
        "boss:switch" => { c.fetch_add(1, Ordering::SeqCst); *n.lock().unwrap() = s(&args[0]["provider"]); json!({}) }
        _ => Value::Null })));
    let go = |p: &str| m.api("boss:switch", &json!([p, ""]), "phone");
    assert!(go("").is_err()); assert!(go("nobody").is_err()); assert_eq!(go("claude").unwrap()[0]["provider"], "claude"); assert_eq!(count.load(Ordering::SeqCst), 0);
    assert_eq!(go("codex").unwrap()[0]["provider"], "codex"); assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(PROTOCOL["api"], 14); assert_eq!(PROTOCOL["channels"]["phone:leave"]["since"], 14); assert_eq!(PROTOCOL["channels"]["accounts:signOut"]["since"], 13); assert_eq!(PROTOCOL["channels"]["chat:older"]["since"], 12); assert_eq!(PROTOCOL["channels"]["outputs:about"]["since"], 11); assert_eq!(PROTOCOL["channels"]["changes:diff"]["since"], 10); assert_eq!(PROTOCOL["channels"]["chat:new"]["since"], 8); assert_eq!(PROTOCOL["channels"]["servers:stats"]["since"], 7); assert_eq!(PROTOCOL["channels"]["chat:sendFiles"]["since"], 4); assert_eq!(PROTOCOL["channels"]["boss:switch"]["since"], 3);
}

#[test]
fn a_phone_gets_the_drawing_itself() {
    let m = Mobile::new(&std::env::temp_dir().join("dispatch-no-mobile-drawing"), Box::new(|_, a| Ok(if a[0] == "/out/flow.html" { json!({ "text": "<style>:root{--color-paper:#fff;--color-ink:#eee}</style><p>x</p><svg viewBox=\"0 0 640 200\"><rect fill=\"var(--color-paper)\"/><text fill=\"var(--color-ink)\">a</text></svg><script>1</script>" }) } else { Value::Null })));
    let svg = s(&m.api("chat:diagram", &json!(["/out/flow.html", "#101112"]), "phone").unwrap()["svg"]); assert!(svg.starts_with("<svg") && svg.contains("#101112") && svg.contains("#eee") && !svg.contains("var(") && !svg.contains("<script"), "{svg}");
    assert!(m.api("chat:diagram", &json!(["/etc/other.html"]), "phone").unwrap().is_null());
}
#[test]
fn a_phone_opens_only_tools_meant_for_it() {
    let on = Arc::new(Mutex::new(true)); let o = on.clone();
    let m = Mobile::new(&std::env::temp_dir().join("dispatch-no-mobile-tools"), Box::new(move |_, _| Ok(json!([{ "id": "warden", "pageUrl": "http://127.0.0.1:4100/", "phone": *o.lock().unwrap() }, { "id": "bank", "pageUrl": "http://127.0.0.1:4200/" }, { "id": "bare", "phone": true, "pageUrl": "" }]))));
    let ask = |ch: &str, a: Value| m.api(ch, &a, "phone"); let pass = ask("tools:open", json!(["warden"])).unwrap(); assert_eq!((pass["port"].as_u64(), pass["ms"].as_u64()), (Some(4100), Some(900_000)));
    for id in ["bank", "bare", "gone"] { assert!(ask("tools:open", json!([id])).is_err(), "{id}"); } assert!(ask("tools:renew", json!([pass["pass"]])).is_ok()); assert!(m.api("tools:renew", &json!([pass["pass"]]), "another").is_err());
    // Switched off on the computer: the next renewal ends it.
    *on.lock().unwrap() = false; assert!(ask("tools:renew", json!([pass["pass"]])).is_err()); *on.lock().unwrap() = true; assert!(ask("tools:renew", json!([pass["pass"]])).is_err());
}
#[test]
fn a_dead_line_to_the_phones_is_noticed() {
    assert!(!quiet(100_000, 99_800, 75_000)); assert!(!quiet(100_000, 99_800, 40_000)); // one heartbeat may be late
    assert!(quiet(100_000, 99_800, 30_000)); assert!(quiet(100_000, 60_000, 60_000)); // two without an answer; the computer slept
    assert_eq!([0, 1, 2, 3, 4, 50].map(|n| pause(n).as_secs()), [2, 4, 8, 16, 30, 30]);
}

#[test]
fn a_phone_answers_what_was_asked() {
    let claude = json!({ "questions": [{ "question": "Which one?", "multiSelect": false, "options": [{ "label": "Red" }, { "label": "Blue" }] }] });
    let given = json!([{ "picks": [1] }]); assert_eq!(phone_answer(&claude, "yes", &given).unwrap(), given); assert!(phone_answer(&claude, "yes", &Value::Null).is_err()); assert_eq!(question_choices(&claude)[0]["options"][1]["label"], "Blue");
    let menu = json!({ "kind": "menu", "question": "Do you want to proceed?", "code": "npm test", "options": ["Yes", "Yes, and don't ask again for npm", "No, and tell Claude what to do"] });
    assert_eq!(question_words(&menu), ("Do you want to proceed?".into(), "npm test".into()));
    for (word, at) in [("yes", 0), ("always", 1), ("no", 2)] { assert_eq!(phone_answer(&menu, word, &Value::Null).unwrap()["label"], menu["options"][at]); }
    assert_eq!(phone_answer(&menu, "yes", &json!([{ "picks": [2] }])).unwrap()["label"], menu["options"][2]); assert!(phone_answer(&menu, "yes", &json!([{ "picks": [9] }])).is_err());
    assert_eq!(phone_answer(&json!({ "kind": "plugin" }), "no", &Value::Null).unwrap()["action"], "decline"); assert!(phone_answer(&Value::Null, "yes", &Value::Null).is_err());
}
#[test]
fn a_photo_from_the_phone_reaches_the_boss_as_a_file() {
    let seen = Arc::new(Mutex::new(vec![])); let log = seen.clone();
    let m = Mobile::new(&std::env::temp_dir().join("dispatch-no-mobile-files"), Box::new(move |ch, args| { log.lock().unwrap().push((ch.to_string(), args.clone())); Ok(match ch { "attachments:save" => json!(["/x/attachments/1-photo.jpg"]), "chat:recent" => json!([]), _ => json!({}) }) }));
    m.api("chat:sendFiles", &json!(["Bak", "", [{ "name": "photo.jpg", "data": "AAAA" }]]), "").unwrap();
    let l = seen.lock().unwrap(); assert_eq!(l[0].0, "attachments:save"); assert_eq!(l[0].1[0][0]["name"], "photo.jpg");
    assert_eq!(l.iter().find(|x| x.0 == "send").unwrap().1[1], "[via Mobile] Bak\n\nAttachments (open these files):\n- /x/attachments/1-photo.jpg"); drop(l);
    assert!(m.api("chat:sendFiles", &json!(["Bak", "", []]), "").is_err());
}

#[test]
fn a_shut_channel_is_asked_for_again_and_old_answers_do_not_count() {
    let dir = std::env::temp_dir().join(format!("dispatch-shut-{}", js::hex(6))); std::fs::create_dir_all(&dir).unwrap(); let m = Mobile::new(&dir, Box::new(|_, _| Ok(json!({}))));
    let key = vec![7u8; 32]; let topic = "dispatch:d1".to_string();
    m.st.lock().unwrap().chans.insert("d1".into(), Chan { decoder: wire::Decoder::new(&key, &topic), key, topic, seen: HashMap::new(), joined: false, last_seen: 0, asked: "5".into(), again: false });
    let say = |event: &str, r: &str| { m.on_socket(json!({ "topic": "realtime:dispatch:d1", "event": event, "ref": r, "payload": { "status": "ok" } })); let st = m.st.lock().unwrap(); (st.chans["d1"].joined, st.chans["d1"].again) };
    assert_eq!(say("phx_reply", "4"), (false, false)); assert_eq!(say("phx_reply", "5"), (true, false));
    assert_eq!(say("phx_close", "4"), (true, false)); assert_eq!(say("phx_close", "5"), (false, true));
    let _ = std::fs::remove_dir_all(dir);
}

/// A real vault on disk behind the phone's channels, as a tab has it.
#[cfg(test)]
fn phone_with_vault(dir: &std::path::Path, on: bool) -> Arc<Mobile> {
    let (g, root) = (dir.join("global"), dir.join("vault")); std::fs::create_dir_all(&g).unwrap();
    std::fs::write(g.join("memory-global.json"), json!({ "vaultEnabled": on, "vaultPath": root.to_string_lossy() }).to_string()).unwrap(); let project = dir.join("work").join(".dispatch");
    Mobile::new(&dir.join("mobile"), Box::new(move |ch, a| {
        let memory = super::memory::Store::new(super::memory::Options { global_dir: g.clone(), project_dir: project.clone(), log: None, watch_vault: false, session: String::new() }).ok();
        let ui = super::vault_ui::Ui { memory, workspace: String::new(), home: String::new(), trash: &|_| false };
        match ch { "vault-ui:list" => Ok(ui.list()), "vault-ui:search" => ui.search(&s(&a[0])), "vault-ui:read" => ui.read(&s(&a[0])), _ => bail!("The phone only reads the vault: {ch}") }
    }))
}
#[cfg(test)]
fn vault_dir() -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("dispatch-phone-vault-{}", js::hex(6))); std::fs::create_dir_all(&d).unwrap(); d.canonicalize().unwrap() }
#[test]
fn a_phone_reads_the_vault_but_not_what_is_private() {
    let dir = vault_dir(); let put = |p: &str, t: &str| { let f = dir.join("vault").join(p); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, t).unwrap(); };
    put("projeler/shop/Notlar.md", &format!("---\nupdated: 2026-03-01\nkind: note\nsummary: {}\n---\n# Shop\nThe basket keeps walnuts.\n", "ş".repeat(500)));
    put("knowledge/new.md", "---\nupdated: 2026-05-01\n---\n# Newer\nWalnuts again, see [[pin]], [[pin|it]] and [[secret]].\n"); put("knowledge/pin.md", "---\nupdated: 2025-01-01\npinned: true\n---\n# Pinned\nRules.\n");
    put("knowledge/secret.md", "---\nvisibility: private\n---\n# Secret\nWalnuts nobody sees.\n"); put("Arsiv/old.md", "# Old\nWalnuts of last year.\n"); std::fs::write(dir.join("outside.md"), "# Outside\n").unwrap();
    let m = phone_with_vault(&dir, true); let ask = |ch: &str, a: Value| m.api(ch, &a, "phone");
    let r = ask("vault:list", json!([])).unwrap(); assert_eq!((r["state"].as_str(), r["total"].as_u64()), (Some("on"), Some(3)));
    let paths = |v: &Value| v.as_array().unwrap().iter().map(|n| s(&n["path"])).collect::<Vec<_>>(); assert_eq!(paths(&r["notes"]), ["knowledge/pin.md", "knowledge/new.md", "projeler/shop/Notlar.md"]);
    assert_eq!(r["links"], json!([[0, 1]]), "a private note is not even hinted at"); let shop = &r["notes"][2]; assert_eq!((s(&shop["project"]), s(&shop["title"]), js::len(&s(&shop["summary"])), s(&shop["updated"])), ("shop".into(), "Shop".into(), 200, "2026-03-01".into()));
    let mut keys: Vec<&String> = shop.as_object().unwrap().keys().collect(); keys.sort(); assert_eq!(keys, ["kind", "path", "pinned", "project", "summary", "title", "updated"]);
    let found = ask("vault:search", json!(["walnuts"])).unwrap(); let mut p = paths(&found); p.sort(); assert_eq!(p, ["knowledge/new.md", "projeler/shop/Notlar.md"]); assert!(found.as_array().unwrap().iter().all(|n| s(&n["line"]).contains("alnuts") && !s(&n["line"]).starts_with('L')), "{found}");
    assert_eq!(ask("vault:search", json!(["  "])).unwrap(), json!([]));
    let n = ask("vault:read", json!(["projeler/shop/Notlar.md"])).unwrap(); assert_eq!((s(&n["text"]).trim(), n["cut"].as_bool()), ("# Shop\nThe basket keeps walnuts.", Some(false)));
    let whole = dir.join("vault/knowledge/new.md").to_string_lossy().into_owned();
    for bad in [json!("knowledge/secret.md"), json!("Arsiv/old.md"), json!("../outside.md"), json!("knowledge/../../outside.md"), json!("knowledge/../knowledge/new.md"), json!("./knowledge/new.md"), json!(whole), json!("knowledge/none.md"), json!(""), Value::Null, json!(["knowledge/new.md"])] { assert!(ask("vault:read", json!([bad])).is_err(), "{bad}"); }
    // Made private after the list was read.
    put("knowledge/new.md", "---\nvisibility: private\n---\n# Newer\nWalnuts again.\n"); assert!(ask("vault:read", json!(["knowledge/new.md"])).is_err());
    for ch in ["vault:save", "vault:trash", "vault:sync", "vault-ui:save", "vault-ui:read"] { assert!(ask(ch, json!([{}])).is_err(), "{ch}"); }
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn a_very_long_note_is_cut_for_the_phone_and_says_so() {
    let dir = vault_dir(); std::fs::create_dir_all(dir.join("vault")).unwrap(); std::fs::write(dir.join("vault/long.md"), format!("a{}", "ş".repeat(150_000))).unwrap();
    let n = phone_with_vault(&dir, true).api("vault:read", &json!(["long.md"]), "phone").unwrap(); let text = s(&n["text"]); assert_eq!(n["cut"], true); assert!(text.len() <= VAULT_TEXT && text.len() > VAULT_TEXT - 4 && text.ends_with('ş'), "{}", text.len());
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
fn a_phone_hears_when_the_vault_is_off_or_its_folder_is_gone() {
    let dir = vault_dir(); let off = phone_with_vault(&dir, false); let r = off.api("vault:list", &json!([]), "phone").unwrap(); assert_eq!(r, json!({ "state": "off", "notes": [], "total": 0, "links": [] }));
    assert_eq!(off.api("vault:search", &json!(["x"]), "phone").unwrap(), json!([])); assert!(off.api("vault:read", &json!(["a.md"]), "phone").is_err()); drop(off);
    let r = phone_with_vault(&dir, true).api("vault:list", &json!([]), "phone").unwrap(); assert_eq!(r["state"], "missing"); assert_eq!(PROTOCOL["channels"]["vault:read"]["since"], 6);
    let _ = std::fs::remove_dir_all(dir);
}

/// A desktop with one project behind the phone, that writes down what is asked of it.
#[cfg(test)]
fn phone_with(answer: impl Fn(&str, &Value) -> Result<Value> + Send + Sync + 'static) -> (Arc<Mobile>, Arc<Mutex<Vec<(String, Value)>>>) {
    let log = Arc::new(Mutex::new(vec![])); let l = log.clone();
    (Mobile::new(&std::env::temp_dir().join("dispatch-no-mobile-asks"), Box::new(move |ch, a| {
        let ch = ch.rsplit('|').next().unwrap(); if ch == "tabs:list" { return Ok(json!({ "tabs": [{ "id": 1, "path": "/p", "name": "p", "active": true }] })) }
        l.lock().unwrap().push((ch.to_string(), a.clone())); answer(ch, &a)
    })), log)
}
#[cfg(test)]
fn times(log: &Arc<Mutex<Vec<(String, Value)>>>, ch: &str) -> usize { log.lock().unwrap().iter().filter(|(c, _)| c == ch).count() }
#[test]
fn a_command_on_a_server_asks_the_phone_too() {
    let (m, log) = phone_with(|ch, _| Ok(match ch { "servers:pending" => json!([{ "id": "c1", "time": js::now(), "agent": "boss", "server": "albedo", "serverId": "x", "tool": "server_run", "action": "uptime", "status": "waiting" }]), "servers:approve" => json!(true), _ => json!({}) }));
    let l = m.api("approvals:list", &json!(["all"]), "phone").unwrap(); assert_eq!((l[0]["id"].as_str(), l[0]["command"].as_str(), l[0]["server"]["name"].as_str(), l[0]["projectId"].as_str()), (Some("s:c1"), Some("uptime"), Some("albedo"), Some("/p"))); assert!(l[0]["kind"].is_null(), "older phones know only their own kinds");
    for w in ["yes", "always", "no"] { m.api("approvals:resolve", &json!(["s:c1", w, "/p", null, "c1"]), "phone").unwrap(); } assert!(m.api("approvals:resolve", &json!(["s:c1", "maybe", "/p"]), "phone").is_err());
    let said: Vec<Value> = log.lock().unwrap().iter().filter(|(c, _)| c == "servers:approve").map(|(_, a)| a.clone()).collect(); assert_eq!(said, [json!(["c1", true, false]), json!(["c1", true, true]), json!(["c1", false, false])]);
}
#[test]
fn an_answer_that_comes_twice_or_late_never_lands_on_the_next_question() {
    let ask = |id: &str| json!({ "id": id, "kind": "menu", "account": true, "copies": true, "question": "Continue?", "options": ["Copy to b@x.y and continue", "Exit Claude Code"] });
    let open = Arc::new(Mutex::new(json!({ "boss": ask("menu-1") }))); let o = open.clone();
    let (m, log) = phone_with(move |ch, _| Ok(match ch { "questions:list" => o.lock().unwrap().clone(), "question:answer" => { std::thread::sleep(Duration::from_millis(60)); *o.lock().unwrap() = json!({ "boss": ask("menu-2") }); json!(true) } _ => json!({}) }));
    let l = m.api("approvals:list", &json!(["all"]), "phone").unwrap(); assert_eq!((l[0]["key"].as_str(), l[0]["kind"].as_str(), l[0]["copies"].as_bool()), (Some("menu-1"), Some("account"), Some(true)));
    let say = |key: Value| m.api("approvals:resolve", &json!(["q:boss", "yes", "/p", [{ "picks": [0] }], key]), "phone");
    // Five touches at once, and the same again after the answer was lost on its way back: one answer.
    std::thread::scope(|sc| { let all: Vec<_> = (0..5).map(|_| sc.spawn(|| say(json!("menu-1")))).collect(); for h in all { let r = h.join().unwrap().unwrap(); assert_eq!(r[0]["key"], "menu-2"); } });
    assert!(say(json!("menu-1")).is_ok()); assert_eq!(times(&log, "question:answer"), 1); assert_eq!(log.lock().unwrap().iter().find(|(c, _)| c == "question:answer").unwrap().1[2], "menu-1");
    // One that never was, or is gone.
    assert!(say(json!("menu-0")).unwrap_err().to_string().contains("something else")); *open.lock().unwrap() = json!({}); assert!(say(json!("menu-2")).unwrap_err().to_string().contains("already")); assert_eq!(times(&log, "question:answer"), 1);
}
#[test]
fn a_phone_stops_the_boss_only_while_it_works() {
    let works = Arc::new(Mutex::new(true)); let w = works.clone();
    // With a notice on its screen it waits, and it is still busy.
    let (m, _) = phone_with(|ch, _| Ok(match ch { "info" => json!({ "operations": [{ "agents": [{ "name": "boss" }] }] }), "attention:list" => json!({ "boss": "Question" }), "agent:working" => json!(true), _ => json!([]) }));
    let a = m.api("overview:agents", &json!(["m", "/p"]), "phone").unwrap(); assert_eq!((&a[0]["status"], &a[0]["busy"]), (&json!("waiting"), &json!(true)));
    let (m, log) = phone_with(move |ch, _| Ok(match ch { "agent:working" => json!(*w.lock().unwrap()), _ => json!([]) }));
    let stop = || m.api("chat:stop", &json!(["/p"]), "phone").unwrap(); assert_eq!(stop()["stopped"], true); *works.lock().unwrap() = false; assert_eq!(stop()["stopped"], false); assert_eq!(times(&log, "agent:interrupt"), 1);
    m.api("changes:list", &json!(["/p"]), "phone").unwrap(); m.api("changes:diff", &json!(["/p", "a.txt"]), "phone").unwrap(); assert_eq!(log.lock().unwrap().last().unwrap(), &("git:diff".to_string(), json!(["a.txt"])));
    assert!(m.api("changes:diff", &json!(["/gone", "a.txt"]), "phone").is_err());
}
#[test]
fn an_answer_that_failed_can_be_given_again() {
    let n = Arc::new(std::sync::atomic::AtomicUsize::new(0)); let c = n.clone();
    let (m, _) = phone_with(move |ch, _| match ch { "questions:list" => Ok(json!({ "boss": { "id": "a", "kind": "menu", "options": ["Yes", "No"] } })), "question:answer" if c.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 => bail!("busy"), _ => Ok(json!({})) });
    let say = || m.api("approvals:resolve", &json!(["q:boss", "yes", "/p", null, "a"]), "phone"); assert!(say().is_err()); assert!(say().is_ok()); assert!(say().is_ok()); assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 2);
}
#[test]
fn a_phone_trusts_a_folder_only_when_it_is_asked() {
    let att = Arc::new(Mutex::new(json!({}))); let t = att.clone();
    let (m, log) = phone_with(move |ch, _| Ok(match ch { "attention:list" => t.lock().unwrap().clone(), "attention:trust" => json!(["codex"]), _ => json!({}) }));
    let trust = || m.api("approvals:trust", &json!(["/p"]), "phone").unwrap();
    assert_eq!(trust(), json!([])); assert_eq!(times(&log, "attention:trust"), 0);
    *att.lock().unwrap() = json!({ "boss": "Trust folder", "codex": "Trust folder", "two": "Sign in" });
    let l = m.api("approvals:list", &json!(["all"]), "phone").unwrap(); let kinds: Vec<_> = l.as_array().unwrap().iter().map(|x| s(&x["kind"])).collect(); assert_eq!(kinds, ["trust", "trust", ""]); assert_eq!(l[0]["answerable"], false, "older phones show it without buttons");
    // Touched four times: told once. The one that took it is gone at once, the other has to be answered in its terminal.
    for _ in 0..4 { let l = trust(); let names: Vec<_> = l.as_array().unwrap().iter().map(|x| (s(&x["agentName"]), x["manual"] == true)).collect(); assert_eq!(names, [("codex".to_string(), true), ("two".to_string(), false)]); }
    assert_eq!(times(&log, "attention:trust"), 1); assert!(m.api("approvals:trust", &json!(["/gone"]), "phone").is_err());
}
#[test]
fn a_new_chat_from_the_phone_is_made_once() {
    let fail = Arc::new(Mutex::new(true)); let f = fail.clone();
    let (m, log) = phone_with(move |ch, _| match ch { "operation:reset" => { if *f.lock().unwrap() { bail!("No operation is open.") } std::thread::sleep(Duration::from_millis(80)); Ok(json!([{ "name": "boss" }])) } _ => Ok(json!([])) });
    let new = |key: &str| m.api("chat:new", &json!(["/p", key]), "phone"); assert!(new("").is_err()); assert!(new("a").is_err()); *fail.lock().unwrap() = false;
    // What failed may be asked again; then a retry, a second touch and a second phone at the same moment change nothing.
    std::thread::scope(|sc| { for k in ["a", "a", "b", "c"] { let new = &new; sc.spawn(move || assert_eq!(new(k).unwrap(), json!([]))); } });
    assert_eq!(times(&log, "operation:reset"), 2); m.fresh.lock().unwrap().insert("/p".into(), js::now() - 5000);
    assert!(new("a").is_ok()); assert_eq!(times(&log, "operation:reset"), 2); assert!(new("d").is_ok()); assert_eq!(times(&log, "operation:reset"), 3);
}
#[test]
fn a_message_from_the_phone_finds_a_boss() {
    let up = Arc::new(Mutex::new(false)); let u = up.clone();
    let (m, log) = phone_with(move |ch, _| Ok(match ch { "boss:ensure" => json!(!std::mem::replace(&mut *u.lock().unwrap(), true)), _ => json!([]) }));
    for t in ["hi", "again"] { m.api("chat:send", &json!([t, "/p"]), "phone").unwrap(); }
    let order: Vec<String> = log.lock().unwrap().iter().map(|(c, _)| c.clone()).filter(|c| c != "chat:recent").collect(); assert_eq!(order, ["boss:ensure", "send", "boss:ensure", "send"]);
    // A new chat where none ever was: the boss that starts is the new chat, nothing is left to clear.
    *up.lock().unwrap() = false; m.api("chat:new", &json!(["/p", "k"]), "phone").unwrap(); assert_eq!(times(&log, "operation:reset"), 0);
    let (m, log) = phone_with(|ch, _| if ch == "boss:ensure" { bail!("Configure Local AI in Providers first.") } else { Ok(json!([])) });
    assert!(m.api("chat:send", &json!(["hi", "/p"]), "phone").unwrap_err().to_string().contains("Local AI")); assert_eq!(times(&log, "send"), 0);
}
#[test]
fn a_phone_switches_the_account() {
    let now = Arc::new(Mutex::new("default".to_string())); let n = now.clone();
    let (m, log) = phone_with(move |ch, a| { let on = n.lock().unwrap().clone(); Ok(match ch {
        "accounts:list" => ["default", "acc-1"].map(|id| json!({ "provider": "claude", "id": id, "label": id, "dir": "/secret/place", "email": "", "plan": "Max", "active": on == id, "signedIn": true })).to_vec().into(),
        "accounts:activate" => { *n.lock().unwrap() = s(&a[1]); json!([]) } _ => json!({}) }) });
    let go = |id: &str| m.api("accounts:switch", &json!(["claude", id]), "phone"); let l = m.api("accounts:list", &json!([]), "phone").unwrap(); assert!(!l.to_string().contains("secret"), "{l}");
    assert!(go("nobody").is_err()); assert!(go("default").is_ok()); assert_eq!(times(&log, "accounts:activate"), 0);
    for _ in 0..3 { assert_eq!(go("acc-1").unwrap()[1]["active"], true); } assert_eq!(times(&log, "accounts:activate"), 1);
}
#[test]
fn a_phone_signs_out_the_account_it_names() {
    let out = Arc::new(Mutex::new(Vec::<String>::new())); let o = out.clone();
    let (m, log) = phone_with(move |ch, a| { let gone = o.lock().unwrap().clone(); Ok(match ch {
        "accounts:list" => ["default", "acc-1", "acc-2"].map(|id| { let off = gone.iter().any(|g| g == id); json!({ "provider": "claude", "id": id, "label": id, "dir": "/secret/place", "active": id == "default", "signedIn": true, "signedOut": off, "canSignOut": !off && id != "acc-2" }) }).to_vec().into(),
        "accounts:signOut" => { o.lock().unwrap().push(s(&a[1])); true.into() } _ => json!({}) }) });
    let go = |id: &str| m.api("accounts:signOut", &json!(["claude", id]), "phone"); assert!(go("nobody").is_err()); assert!(go("acc-2").is_err()); assert_eq!(times(&log, "accounts:signOut"), 0);
    for _ in 0..3 { let l = go("acc-1").unwrap(); assert_eq!((&l[0]["signedIn"], &l[1]["signedIn"]), (&json!(true), &json!(false))); assert_eq!(l[1]["canSignOut"], false); assert!(!l.to_string().contains("secret")); } assert_eq!(times(&log, "accounts:signOut"), 1); assert_eq!(*out.lock().unwrap(), ["acc-1"]);
}
#[test]
fn a_phone_that_signs_out_goes_from_the_list() {
    let dir = std::env::temp_dir().join(format!("dispatch-leave-{}", js::hex(6))); let m = Mobile::new(&dir, Box::new(|_, _| Ok(Value::Null))); let left = Arc::new(Mutex::new(Vec::<String>::new())); let l = left.clone(); m.on_left(move |n| l.lock().unwrap().push(n));
    let key = vec![7u8; 32]; { let mut st = m.st.lock().unwrap(); st.config = json!({ "devices": { "a": { "key": "k", "name": "Old phone" }, "b": { "key": "k", "name": "Tablet" } } }); st.chans.insert("a".into(), Chan { decoder: wire::Decoder::new(&key, "dispatch:a"), key: key.clone(), topic: "dispatch:a".into(), seen: HashMap::new(), joined: true, last_seen: 0, asked: String::new(), again: false }); }
    let say = |ch: &str| for p in wire::encode(&key, "dispatch:a", &json!({ "t": "req", "id": js::uuid(), "ch": ch, "args": [] })).unwrap() { m.on_frame("a", &p); };
    say("phone:leave"); say("phone:leave"); let until = Instant::now(); while left.lock().unwrap().is_empty() && until.elapsed() < Duration::from_secs(5) { std::thread::sleep(Duration::from_millis(10)); }
    assert_eq!(*left.lock().unwrap(), ["Old phone"]); let d = m.status()["devices"].clone(); assert_eq!((d.as_array().unwrap().len(), &d[0]["name"]), (1, &json!("Tablet"))); assert!(m.st.lock().unwrap().chans.is_empty()); assert!(js::read_json(&dir.join("mobile.json")).unwrap()["devices"]["a"].is_null());
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn a_notification_that_did_not_go_out_is_tried_again() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst}; let dir = std::env::temp_dir().join(format!("dispatch-push-{}", js::hex(6))); std::fs::create_dir_all(&dir).unwrap();
    let asked = Arc::new(AtomicUsize::new(0)); let a = asked.clone(); use super::httpd;
    let port = httpd::serve("127.0.0.1:0", 1 << 20, Arc::new(move |_, stream| if a.fetch_add(1, SeqCst) == 0 { httpd::write(stream, 503, "text/plain", b""); httpd::Reply::Kept } else { httpd::json(200, &json!({ "results": [{ "ok": true }] })) })).unwrap();
    let p = Push::new(&dir); p.register("d", &json!({ "token": "ab".repeat(32), "prefs": {}, "foreground": false })).unwrap(); let there = Some((format!("http://127.0.0.1:{port}"), "t".to_string(), String::new()));
    // Without a sign-in (no network), then a busy server, then it goes out: once.
    let tries = AtomicUsize::new(0); let auth = || if tries.fetch_add(1, SeqCst) == 0 { None } else { there.clone() }; let msg = json!({ "title": "Boss", "body": "Done" });
    assert_eq!(p.notify_in("done", &msg, &auth, &|_| false, &[1, 1, 1]), 1); assert_eq!((tries.load(SeqCst), asked.load(SeqCst)), (3, 2));
    // The app was opened meanwhile: it is seen there.
    let none = || { p.register("d", &json!({ "foreground": true })).unwrap(); None }; assert_eq!(p.notify_in("boss", &msg, &none, &|_| true, &[1]), 0); assert_eq!(asked.load(SeqCst), 2); let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn a_phone_waits_until_the_computer_allows_it() {
    let dir = std::env::temp_dir().join(format!("dispatch-allow-{}", js::hex(6))); let m = Mobile::new(&dir, Box::new(|_, _| Ok(Value::Null)));
    let open = |d: &str| m.st.lock().unwrap().pairing = Some(Pairing { device: d.into(), key: "ab".repeat(32), expires_at: String::new(), link: "l".into(), qr: "q".into(), started: Instant::now(), asks: None });
    let known = || m.st.lock().unwrap().config["devices"].as_object().map_or(0, |o| o.len()); let row = |d: &str| json!({ "id": d, "name": "Somebody's phone", "paired_at": "2026-12-26T09:00:00Z", "user_id": "u" });
    open("a"); m.allow("a", true); assert_eq!(known(), 0, "no phone has asked yet");
    m.phone_asks(row("a")); let v = m.status(); assert_eq!(v["pairing"]["phone"], "Somebody's phone"); assert_eq!(v["pairing"]["qr"], "", "the code is used and gone"); assert_eq!(known(), 0);
    assert!(m.st.lock().unwrap().chans.is_empty(), "no line before the word"); m.allow("b", true); assert_eq!(known(), 0, "another phone than the one shown");
    m.allow("a", false); assert_eq!(known(), 0); assert!(m.status()["pairing"].is_null()); m.allow("a", true); assert_eq!(known(), 0, "refused stays refused");
    open("c"); m.phone_asks(row("c")); m.allow("c", true); assert_eq!(known(), 1); assert!(m.status()["pairing"].is_null()); assert!(js::read_json(&dir.join("mobile.json")).unwrap()["devices"]["c"]["key"].is_string());
    let _ = std::fs::remove_dir_all(&dir);
}
