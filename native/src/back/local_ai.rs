//! Custom AI providers: any OpenAI-compatible server, run through OpenCode or Codex. One on this computer (llama.cpp, LM Studio,
//! Ollama) needs only an address; a hosted one (EVREN, OpenRouter, Groq ...) an HTTPS address and a key. Saved in ~/.dispatch/local-ai.json,
//! the keys sealed by Windows (the vault) and never given to the window.
use super::{js::{self, compare, lit, read_json, text, trim, truthy}, net, small::number};
use anyhow::{Result, anyhow, bail};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, path::PathBuf, sync::{Arc, LazyLock, Mutex, Weak}, time::Duration};

const LOCAL_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];
pub const PROVIDER_ENV: &str = "DISPATCH_PROVIDER_KEY";
const HOSTED_CONTEXT: u64 = 1_000_000;
macro_rules! re { ($p:expr) => {{ static R: LazyLock<Regex> = LazyLock::new(|| Regex::new($p).unwrap()); &*R }}; }
static ICONS: LazyLock<HashSet<String>> = LazyLock::new(|| read_json(&js::shipped("local-icons.json")).and_then(|v| v.as_array().map(|a| a.iter().map(|i| text(&i["id"])).collect())).unwrap_or_default());

/// Seals and opens the API keys with Windows.
pub struct Vault { pub seal: Box<dyn Fn(&str) -> Result<String> + Send + Sync>, pub open: Box<dyn Fn(&str) -> Result<String> + Send + Sync> }
impl Vault {
    /// The keys sealed with the key of this computer (DPAPI on Windows, the login Keychain on the mac). dir: ~/.dispatch
    pub fn sealed(dir: &std::path::Path) -> Self { let a = std::sync::Arc::new(super::seal::Seal::new(dir)); let b = a.clone(); Self { seal: Box::new(move |t| a.seal(t)), open: Box::new(move |t| b.open(t)) } }
}
#[cfg(test)]
impl Default for Vault { fn default() -> Self { Self { seal: Box::new(|_| bail!("This computer cannot store API keys securely.")), open: Box::new(|_| Ok(String::new())) } } }

fn file() -> PathBuf { js::dispatch_home().join("local-ai.json") }
/// Whether the address is this computer.
pub fn is_local(url: &str) -> bool { url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| LOCAL_HOSTS.contains(&h))).unwrap_or(false) }
/// Math.round(Number(v)) when it lies in the range.
fn limit(v: &Value, min: f64, max: f64) -> Option<u64> { let n = (number(v) + 0.5).floor(); (n.is_finite() && n >= min && n <= max).then_some(n as u64) }
fn validate(c: &Value) -> Result<Map<String, Value>> {
    let u = url::Url::parse(trim(&text(&c["baseURL"]))).map_err(|_| anyhow!("Invalid URL"))?;
    if !u.username().is_empty() || u.password().is_some_and(|p| !p.is_empty()) || u.query().is_some_and(|q| !q.is_empty()) || u.fragment().is_some_and(|f| !f.is_empty()) { bail!("Enter the server address without credentials or query parameters.") }
    if if u.scheme() == "http" { !u.host_str().is_some_and(|h| LOCAL_HOSTS.contains(&h)) } else { u.scheme() != "https" } { bail!("Use HTTPS for a remote server (plain HTTP only on this computer).") }
    let model = trim(&text(&c["model"])).to_string(); if model.is_empty() || js::len(&model) > 200 || model.contains(['\r', '\n']) { bail!("Enter a valid model ID.") }
    let icon = if truthy(&c["icon"]) { c["icon"].clone() } else { "default".into() };
    let Some(i) = icon.as_str().filter(|i| (ICONS.contains(*i) || re!(r"^data:image/png;base64,[A-Za-z0-9+/=]+$").is_match(i)) && js::len(i) <= 1_500_000) else { bail!("Invalid provider icon.") };
    let name = trim(&if truthy(&c["name"]) { lit(Some(&c["name"])) } else { model.clone() }).to_string(); if name.is_empty() || js::len(&name) > 100 || name.contains(['\r', '\n']) { bail!("Enter a valid provider name.") }
    let mut o = Map::new(); o.insert("baseURL".into(), u.as_str().trim_end_matches('/').into()); o.insert("model".into(), model.into()); o.insert("icon".into(), i.into()); o.insert("name".into(), name.into()); o.insert("api".into(), if c["api"] == "responses" { "responses" } else { "chat" }.into());
    for k in ["probed", "sized"] { if truthy(&c[k]) { o.insert(k.into(), true.into()); } }
    for (k, lo, hi) in [("context", 1024., 10_000_000.), ("output", 256., 1_000_000.)] { if let Some(n) = limit(&c[k], lo, hi) { o.insert(k.into(), n.into()); } } Ok(o)
}
fn clean_key(k: &Value) -> Result<String> { let key = trim(&text(k)).to_string(); if js::len(&key) > 1000 || key.contains(js::space) { bail!("Enter a valid API key.") } Ok(key) }
/// What the window sees: never the key, only whether one is saved.
fn strip(item: &Value) -> Value { let mut m = item.as_object().cloned().unwrap_or_default(); let k = m.shift_remove("key"); m.insert("hasKey".into(), k.is_some_and(|k| truthy(&k)).into()); m.into() }
fn headers(key: &str) -> Vec<(&'static str, String)> { if key.is_empty() { vec![] } else { vec![("authorization", format!("Bearer {key}"))] } }
fn get(url: &str, key: &str, limit: Duration) -> std::result::Result<net::Answer, String> {
    let h = headers(key); let h: Vec<(&str, &str)> = h.iter().map(|(k, v)| (*k, v.as_str())).collect(); net::get(url, &h, limit).map_err(|e| if e.to_string().to_lowercase().contains("timeout") { "The operation was aborted due to timeout".into() } else { "fetch failed".into() })
}
/// The context windows a server's /models says it has.
fn contexts_of(j: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for x in j["data"].as_array().into_iter().flatten() {
        let pick = ["context_length", "context_window", "max_context_length"].iter().map(|k| &x[*k]).chain([&x["top_provider"]["context_length"], &x["max_model_len"], &x["loaded_context_length"]]).find(|v| truthy(v)).cloned().unwrap_or(Value::Null);
        let n = (number(&pick) + 0.5).floor(); if truthy(&x["id"]) && (1024. ..=10_000_000.).contains(&n) { out.insert(lit(Some(&x["id"])), (n as u64).into()); }
    } out
}
/// llama.cpp lists no window in /models; its /props has the one it was started with.
fn props_window(base: &str) -> u64 {
    let Ok(u) = url::Url::parse(base).and_then(|b| b.join("/props")) else { return 0 }; let Some(j) = get(u.as_str(), "", Duration::from_secs(3)).ok().filter(|r| r.ok()).and_then(|r| r.json().ok()) else { return 0 };
    let n = (number(js::or(&j["default_generation_settings"]["n_ctx"], &j["n_ctx"])) + 0.5).floor(); if n >= 1024. { n as u64 } else { 0 }
}
fn router(model: &str) -> bool { re!(r"(?i)^(auto|router|default|best)$").is_match(model) }

pub struct LocalAi { vault: Vault, measured: Mutex<Arc<dyn Fn() + Send + Sync>>, me: Weak<LocalAi> }
impl LocalAi {
    pub fn new(vault: Vault) -> Arc<Self> { Arc::new_cyclic(|me| Self { vault, measured: Mutex::new(Arc::new(|| {})), me: me.clone() }) }
    fn raw(&self) -> Vec<Value> {
        let items = match read_json(&file()) { Some(Value::Array(a)) => a, Some(x) => vec![x], None => return vec![] }; let mut out = vec![];
        for item in &items { let Ok(mut m) = validate(item) else { continue }; if truthy(&item["key"]) { m.insert("key".into(), lit(Some(&item["key"])).into()); } out.push(m.into()); } out
    }
    fn write(&self, items: &[Value]) -> Result<()> { js::write_json(&file(), &json!(items)) }
    pub fn list(&self) -> Vec<Value> { self.raw().iter().map(strip).collect() }
    fn find(&self, model: &str) -> Option<Value> { let items = self.raw(); if !model.is_empty() && model != "default" { items.into_iter().find(|i| i["model"] == model) } else { items.into_iter().next() } }
    pub fn read(&self, model: &str) -> Option<Value> { self.find(model).map(|i| strip(&i)) }
    pub fn api_key(&self, model: &str) -> String { let Some(k) = self.find(model).map(|i| text(&i["key"])).filter(|k| !k.is_empty()) else { return String::new() }; (self.vault.open)(&k).unwrap_or_default() }
    /// config.apiKey: a new key (empty keeps the saved one); config.clearKey removes it. config.models: several models of one key (OpenRouter,
    /// EVREN ...) saved at once, each its own provider sharing the address, key and icon; one that is saved already is updated, never doubled.
    /// config.from {name, baseURL}: the saved server being edited. Then models is all it shall have: the others of it go.
    pub fn save(&self, c: &Value) -> Result<Value> {
        let mut models: Vec<String> = vec![]; for m in c["models"].as_array().into_iter().flatten() { let m = trim(&lit(Some(m))).to_string(); if !m.is_empty() && !models.contains(&m) { models.push(m); } }
        let models: Vec<Value> = if models.is_empty() { vec![c["model"].clone()] } else { models.into_iter().map(Value::from).collect() }; if models.len() > 100 { bail!("Choose at most 100 models at once.") }
        let mut items = self.raw(); let same = |a: &Value, b: &Value| text(a).to_lowercase() == text(b).to_lowercase();
        // The size: typed, else the one it had (unless it shall be read anew), else what the server lists.
        let values = models.iter().map(|m| { let mut x = c.as_object().cloned().unwrap_or_default(); let had = if truthy(&c["resize"]) { Value::Null } else { items.iter().find(|i| same(&i["model"], m) && Self::of(c, i)).map(|i| i["context"].clone()).unwrap_or(Value::Null) };
            x.insert("model".into(), m.clone()); x.insert("context".into(), js::or(js::or(&c["context"], &had), &c["contexts"][lit(Some(m))]).clone()); validate(&x.into()) }).collect::<Result<Vec<_>>>()?;
        // A model is found by its name alone, so one name cannot stand for two servers: say so instead of taking it from the other.
        for v in &values { if let Some(i) = items.iter().find(|i| same(&i["model"], &v["model"]) && !Self::of(c, i) && (c["from"].is_object() || i["baseURL"] != v["baseURL"])) { bail!("{} is already saved under {}. Remove it there first, or leave it out here.", text(&v["model"]), text(&i["name"])) } }
        let key = clean_key(&c["apiKey"])?; let sealed = if key.is_empty() { String::new() } else { (self.vault.seal)(&key)? };
        let kept = items.iter().find(|i| Self::of(c, i) && truthy(&i["key"])).or_else(|| items.iter().find(|i| i["baseURL"] == values[0]["baseURL"] && truthy(&i["key"]))).map(|i| text(&i["key"])).unwrap_or_default();
        let keep = if truthy(&c["clearKey"]) { String::new() } else if !sealed.is_empty() { sealed } else { kept };
        let mut at = items.iter().rposition(|i| Self::of(c, i)).map_or(items.len(), |i| i + 1); let mut saved = vec![];
        for mut e in values {
            if !keep.is_empty() { e.insert("key".into(), keep.clone().into()); } let e = Value::from(e);
            match items.iter().position(|i| same(&i["model"], &e["model"])) { Some(i) => items[i] = e.clone(), None => { items.insert(at, e.clone()); at += 1; } } saved.push(e);
        }
        items.retain(|i| !Self::of(c, i) || saved.iter().any(|e| same(&e["model"], &i["model"])));
        // The other models of this address use the new key as well.
        if !key.is_empty() { for i in items.iter_mut().filter(|i| i["baseURL"] == saved[0]["baseURL"] && i["name"] == saved[0]["name"]) { i["key"] = keep.clone().into(); } }
        self.write(&items)?; let mut r = strip(&saved[0]); r["count"] = saved.len().into(); Ok(r)
    }
    /// Is this saved model one of the server being edited?
    fn of(c: &Value, item: &Value) -> bool { c["from"].is_object() && item["name"] == c["from"]["name"] && item["baseURL"] == c["from"]["baseURL"] }
    /// The key to ask a server with: the typed one, else the one saved for that server. Never the key of another one.
    fn key_for(&self, c: &Value, base: &str) -> Result<String> {
        let typed = clean_key(&c["apiKey"])?; if !typed.is_empty() { return Ok(typed) } let items = self.raw();
        let Some(k) = items.iter().find(|i| Self::of(c, i) && truthy(&i["key"])).or_else(|| items.iter().find(|i| i["baseURL"] == base && truthy(&i["key"]))).map(|i| text(&i["key"])) else { return Ok(String::new()) };
        (self.vault.open)(&k).map_err(|_| anyhow!("The saved API key cannot be read on this computer any more. Enter it again."))
    }
    /// The name shown for a saved model: the provider's, with the model when one key serves several.
    pub fn label(&self, model: &str) -> String { let items = self.raw(); let Some(i) = items.iter().find(|x| x["model"] == model) else { return String::new() }; if items.iter().filter(|x| x["name"] == i["name"]).count() > 1 { format!("{} · {}", text(&i["name"]), text(&i["model"])) } else { text(&i["name"]) } }
    pub fn remove(&self, model: &str) -> Result<Vec<Value>> { let items = self.raw(); let next: Vec<Value> = items.iter().filter(|i| i["model"] != model).cloned().collect(); if next.len() == items.len() { bail!("Provider not found.") } self.write(&next)?; Ok(next.iter().map(strip).collect()) }
    fn with_model(c: &Value) -> Value { let mut x = c.as_object().cloned().unwrap_or_default(); let m = if truthy(&c["model"]) { c["model"].clone() } else if truthy(&c["models"][0]) { c["models"][0].clone() } else { "any".into() }; x.insert("model".into(), m); x.into() }
    /// Does this server speak the OpenAI Responses API (what the Codex CLI needs)? One small POST to /responses: only a 2xx counts, a
    /// server without it answers 404/405/400 there and stays on the OpenCode way.
    pub fn probe_responses(&self, c: &Value) -> bool {
        let Ok(v) = validate(&Self::with_model(c)) else { return false }; let Ok(key) = self.key_for(c, &text(&v["baseURL"])) else { return false };
        let body = json!({ "model": v["model"], "input": "ping", "max_output_tokens": 16 }).to_string(); let limit = Duration::from_secs(if is_local(&text(&v["baseURL"])) { 8 } else { 20 });
        let mut r = net::agent(limit).post(&format!("{}/responses", text(&v["baseURL"]))).header("content-type", "application/json"); if !key.is_empty() { r = r.header("authorization", format!("Bearer {key}")); }
        match r.send(body.as_bytes()) { Ok(mut a) => { let s = a.status().as_u16(); let _ = a.body_mut().read_to_vec(); (200..300).contains(&s) } Err(_) => false }
    }


    /// The Codex way: a provider of its own for each run. The key stays in the child's environment (DISPATCH_PROVIDER_KEY).
    pub fn via_codex(item: &Value) -> bool { item["api"] == "responses" }
    /// A router model ("auto") answers with whichever model the server picks and /models gives it the smallest window (EVREN: 32K), so
    /// Codex compacted after every call and a turn never ended. Its window is the largest of that server's other models.
    fn router_window(&self, v: &Value) -> u64 {
        let base = text(&v["baseURL"]); if !router(&text(&v["model"])) || is_local(&base) { return 0 } let own = Some(number(&v["context"])).filter(|n| !n.is_nan()).unwrap_or(0.);
        let others: Vec<f64> = self.raw().iter().filter(|i| i["baseURL"] == base.as_str() && !router(&text(&i["model"])) && truthy(&i["context"])).map(|i| number(&i["context"])).collect();
        (if others.is_empty() { own.max(HOSTED_CONTEXT as f64) } else { others.into_iter().fold(own, f64::max) }) as u64
    }
    pub fn codex_args(&self, v: &Value) -> Vec<String> {
        let id = format!("dispatch_{}", { let n = text(&v["name"]).to_lowercase(); let n = if n.is_empty() { "custom".into() } else { n }; let n = re!("[^a-z0-9]+").replace_all(&n, "_").trim_matches('_').chars().take(30).collect::<String>(); if n.is_empty() { "custom".into() } else { n } });
        let (q, p) = (|s: &str| Value::from(s).to_string(), format!("model_providers.{id}")); let name = if truthy(&v["name"]) { text(&v["name"]) } else { "Custom AI".into() };
        let mut a: Vec<String> = ["-c", "features.apps=false", "-c"].map(String::from).into(); a.extend([format!("{p}.name={}", q(&name)), "-c".into(), format!("{p}.base_url={}", q(&text(&v["baseURL"]))), "-c".into(), format!("{p}.env_key={}", q(PROVIDER_ENV)), "-c".into(), format!("{p}.wire_api=\"responses\""), "-c".into(), format!("{p}.request_max_retries=10"), "-c".into(), format!("{p}.stream_max_retries=10"), "-c".into(), format!("model_provider={}", q(&id)), "-m".into(), text(&v["model"])]);
        let window = Some(self.router_window(v)).filter(|w| *w > 0).or_else(|| Some(number(&v["context"])).filter(|c| *c > 0.).map(|c| c as u64)).unwrap_or(if is_local(&text(&v["baseURL"])) { 0 } else { HOSTED_CONTEXT });
        if window > 0 { a.extend(["-c".into(), format!("model_context_window={window}"), "-c".into(), format!("model_auto_compact_token_limit={}", (((window as f64) * 0.85).floor() as i64 - 16384).max(8192))]); } a
    }
    pub fn check(&self, c: &Value) -> Result<Value> {
        let v = match validate(&Self::with_model(c)) { Ok(v) => v, Err(e) => return Ok(json!({ "ok": false, "error": e.to_string() })) }; let base = text(&v["baseURL"]); let key = match self.key_for(c, &base) { Ok(k) => k, Err(e) => return Ok(json!({ "ok": false, "error": e.to_string() })) };
        let r: std::result::Result<Value, String> = (|| {
            let a = get(&format!("{base}/models"), &key, Duration::from_secs(if is_local(&base) { 4 } else { 10 }))?;
            if !a.ok() { let code = text(&a.json().unwrap_or_default()["error"]["code"]); if a.status == 401 { return Err((if key.is_empty() { "This server needs an API key." } else { "The API key was rejected (HTTP 401)." }).into()) } if code == "terms_not_accepted" { return Err("Accept the provider's terms of use first (on its website), then test again.".into()) } return Err(format!("Server returned HTTP {}{}", a.status, if code.is_empty() { String::new() } else { format!(" ({code})") })) }
            let j = a.json().map_err(|e| e.to_string())?; let all: Vec<String> = j["data"].as_array().into_iter().flatten().filter(|x| !truthy(&x["task"]) || !re!(r"(?i)ocr|embed|rerank|guard|moderat|transcri|asr|tts|speech|decision|classif").is_match(&text(&x["task"]))).map(|x| &x["id"]).filter(|i| truthy(i)).map(|i| lit(Some(i))).collect();
            let bad = re!(r"(?i)(embed|rerank|ocr|asr|whisper|tts|speech|voxcpm|guard|moderation|dall-?e|image-gen|stable-diffusion|flux)"); let mut ids: Vec<String> = all.iter().filter(|i| !bad.is_match(i)).cloned().collect(); ids.sort_by(|a, b| compare(a, b)); ids.extend(all.iter().filter(|i| bad.is_match(i)).cloned());
            let mut contexts = contexts_of(&j); if is_local(&base) && contexts.is_empty() { let n = props_window(&base); if n > 0 { for i in &ids { contexts.insert(i.clone(), n.into()); } } }
            Ok(json!({ "ok": true, "models": ids, "other": ids.iter().filter(|i| bad.is_match(i)).collect::<Vec<_>>(), "matches": ids.contains(&text(&v["model"])), "contexts": contexts }))
        })(); Ok(r.unwrap_or_else(|e| json!({ "ok": false, "error": e })))
    }
    /// A model server on this computer before a message goes to it: up, loading (llama.cpp answers 503 meanwhile) or down.
    pub fn ready(&self, model: &str) -> Value {
        let Some(item) = self.read(model).filter(|i| is_local(&text(&i["baseURL"]))) else { return json!({ "state": "up" }) }; let at = |s: &str| json!({ "state": s, "url": item["baseURL"], "name": item["name"] });
        let Ok(health) = url::Url::parse(&text(&item["baseURL"])).and_then(|b| b.join("/health")) else { return at("down") };
        match get(health.as_str(), "", Duration::from_secs(3)) { Ok(r) if r.status == 503 => return at("loading"), Ok(_) => {} Err(_) => return at("down") }
        // Up, and its window never read (it was off at start): read it now, for the warning about the context.
        if !truthy(&item["context"]) && let Some(me) = self.me.upgrade() { let m = model.to_string(); std::thread::spawn(move || { let _ = me.measure(&m); }); } at("up")
    }
    fn measure(&self, model: &str) -> Result<bool> {
        let mut items = self.raw(); let Some(i) = items.iter().position(|x| x["model"] == model).filter(|i| !truthy(&items[*i]["context"])) else { return Ok(false) };
        let mut c = items[i].clone(); c["apiKey"] = self.api_key(&text(&c["model"])).into(); let r = self.check(&c).ok(); let Some(n) = r.filter(|r| r["ok"] == true).map(|r| r["contexts"][model].clone()).filter(truthy) else { return Ok(false) };
        items[i]["context"] = n; self.write(&items)?; (self.measured.lock().unwrap().clone())(); Ok(true)
    }
    pub fn context_of(&self, model: &str) -> Option<u64> { let v = self.read(model)?; let w = self.router_window(&v); Some(if w > 0 { w } else if number(&v["context"]) > 0. { number(&v["context"]) as u64 } else if is_local(&text(&v["baseURL"])) { 16384 } else { HOSTED_CONTEXT }) }
    /// The OpenCode config for one provider. The key goes in the agent's own environment only (OPENCODE_CONFIG_CONTENT).
    pub fn env_config(&self, v: &Value, key: Option<&str>) -> String {
        let key = key.map_or_else(|| self.api_key(&text(&v["model"])), String::from); let local = is_local(&text(&v["baseURL"])); let pick = |k: &str, a: u64, b: u64| if truthy(&v[k]) { v[k].clone() } else { (if local { a } else { b }).into() };
        let mut opts = Map::new(); opts.insert("baseURL".into(), v["baseURL"].clone()); if !key.is_empty() { opts.insert("apiKey".into(), key.into()); }
        let mut models = Map::new(); models.insert(text(&v["model"]), json!({ "name": v["model"], "limit": { "context": pick("context", 16384, HOSTED_CONTEXT), "output": pick("output", 4096, 16384) } }));
        json!({ "provider": { "dispatch-local": { "npm": if v["api"] == "responses" { "@ai-sdk/openai" } else { "@ai-sdk/openai-compatible" }, "name": if truthy(&v["name"]) { v["name"].clone() } else { "Dispatch Custom AI".into() }, "options": opts, "models": models } } }).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn models(l: &LocalAi) -> Vec<String> { l.raw().iter().map(|i| text(&i["model"])).collect() }
    #[test]
    fn a_saved_server_can_be_edited_as_a_whole() {
        let before = std::fs::read(file()).ok(); let _ = std::fs::create_dir_all(file().parent().unwrap()); let _ = std::fs::remove_file(file());
        let l = LocalAi::new(Vault { seal: Box::new(|k| Ok(format!("sealed {k}"))), open: Box::new(|k| k.strip_prefix("sealed ").map(String::from).ok_or_else(|| anyhow!("no"))) });
        let (a, b) = ("https://a.example/v1", "https://b.example/v1");
        l.save(&json!({ "name": "A", "baseURL": a, "apiKey": "old", "models": ["one", "two"], "contexts": { "one": 5000 } })).unwrap(); l.save(&json!({ "name": "B", "baseURL": b, "apiKey": "other", "models": ["three"] })).unwrap();
        // A new key alone reaches every model of the server, and no other server.
        let from = json!({ "name": "A", "baseURL": a }); l.save(&json!({ "from": from, "name": "A", "baseURL": a, "apiKey": "new", "models": ["one", "two"] })).unwrap();
        assert_eq!(["one", "two", "three"].map(|m| l.api_key(m)), ["new", "new", "other"]); assert_eq!(l.read("one").unwrap()["context"], 5000);
        // A model more, one less, another name: the key and the place in the list stay.
        l.save(&json!({ "from": from, "name": "A2", "baseURL": a, "models": ["one", "four"] })).unwrap(); assert_eq!(models(&l), ["one", "four", "three"]); assert_eq!((l.api_key("four"), text(&l.read("one").unwrap()["name"])), ("new".into(), "A2".into()));
        // The same name on another server is refused, and nothing changes.
        assert!(l.save(&json!({ "name": "B", "baseURL": b, "models": ["one"] })).unwrap_err().to_string().contains("A2")); assert_eq!(l.api_key("one"), "new");
        // A key goes only to its own server.
        assert_eq!(l.key_for(&json!({ "model": "one" }), "https://c.example/v1").unwrap(), ""); assert_eq!(l.key_for(&json!({ "model": "x" }), b).unwrap(), "other");
        let _ = std::fs::remove_file(file()); if let Some(b) = before { let _ = std::fs::write(file(), b); }
    }
}
