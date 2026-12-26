//! The boss's memory: two knowledge graphs (project and global), settings, tiered reads and an activity log. L0 is names and one-line
//! summaries in the boss prompt within a token budget, L1 memory_search (only the facts that match), L2 memory_open (everything).
//! Idea from OpenViking's L0/L1/L2 context, no code taken. Vault mode (off by default): one Markdown folder holds the memory of every
//! project (vault.rs, vault_context.rs); with it off everything behaves as before it existed.
use super::{js::{self, len, lit, text, trim, truthy}, memory_graph::{Graph, Lock, Memory}, vault::{self, Vault}, vault_context, vault_tools::{self as vt, Ctx, base36_of}};
use anyhow::{Result, anyhow, bail};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, fs, io::Write as _, path::{Path, PathBuf}, sync::{Arc, LazyLock}};

pub const SCOPES: [&str; 2] = ["project", "global"];
fn global_defaults() -> Map<String, Value> { json!({ "globalEnabled": true, "autoInject": true, "bossCanWrite": true, "askBeforeSave": true, "quietLog": false, "quietNotes": false, "budgetTokens": 1200, "disableProviderMemory": true, "vaultEnabled": false, "vaultPath": "", "vaultCompanionDir": "Ana", "vaultBudgetTokens": 3000, "sharedBudgetTokens": 400, "secretFilter": true, "vaultLastManifest": "" }).as_object().unwrap().clone() }
fn project_defaults() -> Map<String, Value> { json!({ "projectEnabled": true, "includeGlobal": true, "vaultProject": "", "instructionBlock": false }).as_object().unwrap().clone() }
pub fn tokens(t: &str) -> usize { len(t).div_ceil(4) }
fn words(s: &str) -> Vec<String> { static W: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+").unwrap()); W.find_iter(&s.to_lowercase()).map(|m| m.as_str().into()).collect() }
fn read_obj(f: &Path) -> Map<String, Value> { match js::read_json(f) { Some(Value::Object(o)) => o, _ => Map::new() } }
fn clamp_tokens(v: &Value) -> Value { let n = vt::number(v); let n = if n.is_nan() { 0. } else { n }; vt::jnum(n.round().clamp(0., 20000.)) }

pub struct Store { pub global_dir: PathBuf, pub project_dir: PathBuf, log: Option<PathBuf>, pub vault: Option<Arc<Vault>>, pub session: String, here: PathBuf, files: [PathBuf; 2], settings_files: [PathBuf; 2], pub candidates_file: PathBuf }
pub struct Options { pub global_dir: PathBuf, pub project_dir: PathBuf, pub log: Option<PathBuf>, pub watch_vault: bool, pub session: String }
impl Store {
    pub fn new(o: Options) -> Result<Self> {
        let files = [o.project_dir.join("memory").join("project.jsonl"), o.global_dir.join("memory").join("global.jsonl")]; let settings_files = [o.project_dir.join("memory-project.json"), o.global_dir.join("memory-global.json")];
        let mut s = Self { here: o.project_dir.parent().map(Path::to_path_buf).unwrap_or_default(), candidates_file: o.project_dir.join("memory-candidates.json"), global_dir: o.global_dir, project_dir: o.project_dir, log: o.log.filter(|l| !l.as_os_str().is_empty()), vault: None, session: String::new(), files, settings_files };
        let first = s.settings(); s.session = if o.session.is_empty() { std::env::var("DISPATCH_MEMORY_SESSION").ok().filter(|x| !x.is_empty()).unwrap_or_else(|| js::hex(4)) } else { o.session };
        // Read once per store: the boss's memory server lives for one session.
        if truthy(&first["vaultEnabled"]) && truthy(&first["vaultPath"]) { s.vault = Some(vault::open(&vault::Options { root: text(&first["vaultPath"]), state_dir: s.global_dir.clone(), companion: { let c = text(&first["vaultCompanionDir"]); if c.is_empty() { "Ana".into() } else { c } }, no_secret_filter: first["secretFilter"] == json!(false), watch: o.watch_vault })?); }
        Ok(s)
    }
    pub fn settings(&self) -> Value { let mut m = global_defaults(); m.extend(read_obj(&self.settings_files[1])); m.extend(project_defaults()); m.extend(read_obj(&self.settings_files[0])); m.into() }
    pub fn save_settings(&self, patch: &Value) -> Result<Value> {
        let mut next = self.settings(); for (k, v) in patch.as_object().into_iter().flatten() { next[k] = v.clone(); } for k in ["budgetTokens", "vaultBudgetTokens", "sharedBudgetTokens"] { next[k] = clamp_tokens(&next[k]); }
        next["vaultPath"] = trim(&text(&next["vaultPath"])).into(); next["vaultCompanionDir"] = { let c = trim(&text(&next["vaultCompanionDir"])).to_string(); if c.is_empty() { "Ana".into() } else { c.into() } }; next["vaultProject"] = trim(&text(&next["vaultProject"])).into();
        for (f, keys) in [(&self.settings_files[1], global_defaults()), (&self.settings_files[0], project_defaults())] { let pick: Map<String, Value> = keys.keys().map(|k| (k.clone(), next.get(k).cloned().unwrap_or(Value::Null))).collect(); if let Some(d) = f.parent() { fs::create_dir_all(d)?; } fs::write(f, serde_json::to_string_pretty(&pick)?)?; }
        Ok(next)
    }
    /// A workspace has project memory in a vault only when it is mapped to a vault project.
    pub fn vault_project(&self) -> String { trim(&text(&self.settings()["vaultProject"])).into() }
    fn unmapped() -> anyhow::Error { anyhow!("This workspace is not mapped to a vault project yet. Map it in Dispatch: Settings > Vault > This workspace in the vault.") }
    pub fn graph_of(&self, scope: &str) -> Result<Box<dyn Memory>> {
        let g = scope == "global"; Ok(match &self.vault { Some(v) => Box::new(v.graph(&if g { v.companion.clone() } else { let p = self.vault_project(); if p.is_empty() { return Err(Self::unmapped()) } Vault::project_dir(&p) })), None => Box::new(Graph::new(&self.files[usize::from(g)])) })
    }
    pub fn enabled(&self, scope: &str) -> bool { let s = self.settings(); if scope == "project" { truthy(&s["projectEnabled"]) && (self.vault.is_none() || !self.vault_project().is_empty()) } else { truthy(&s["globalEnabled"]) && truthy(&s["includeGlobal"]) } }
    pub fn active(&self) -> Vec<&'static str> { SCOPES.into_iter().filter(|s| self.enabled(s)).collect() }
    pub fn scopes_for(&self, scope: &Value) -> Result<Vec<&'static str>> {
        let s = match scope { Value::Null => "", Value::String(s) => s.as_str(), v => return Err(anyhow!("Unknown memory scope \"{}\". Use project or global.", lit(Some(v)))) };
        if s.is_empty() || s == "all" { return Ok(self.active()) } let Some(s) = SCOPES.into_iter().find(|x| *x == s) else { bail!("Unknown memory scope \"{s}\". Use project or global.") };
        if s == "project" && self.vault.is_some() && self.vault_project().is_empty() { return Err(Self::unmapped()) } if !self.enabled(s) { bail!("{s} memory is turned off in Dispatch settings.") } Ok(vec![s])
    }
    fn can_write(&self) -> Result<()> { if !truthy(&self.settings()["bossCanWrite"]) { bail!("Memory is read-only: the user turned off \"Boss can write\" in Dispatch settings.") } Ok(()) }
    pub fn writable(&self, scope: &Value) -> Result<Box<dyn Memory>> { let s = self.scopes_for(&if scope.is_null() { "project".into() } else { scope.clone() })?[0]; self.can_write()?; self.graph_of(s) }
    /// In vault mode nothing that looks like a secret reaches the log, not even a refused write.
    pub fn record(&self, mut entry: Map<String, Value>) {
        let Some(log) = &self.log else { return }; if let Some(v) = &self.vault { for k in ["detail", "error"] { if let Some(x) = entry.get(k).filter(|x| !x.is_null()) { let m = v.mask(&lit(Some(x))); entry.insert(k.into(), m.into()); } } }
        let mut line = Map::new(); line.insert("t".into(), js::iso(js::now()).into()); for (k, x) in entry { line.insert(k, x); } if let Some(d) = log.parent() { let _ = fs::create_dir_all(d); } if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(log) { let _ = writeln!(f, "{}", Value::Object(line)); }
    }
    pub fn activity(&self, limit: usize) -> Vec<Value> { let Some(t) = self.log.as_ref().and_then(|l| js::read_text(l)) else { return vec![] }; let l: Vec<&str> = t.split('\n').filter(|x| !x.is_empty()).collect(); l[l.len().saturating_sub(limit)..].iter().filter_map(|x| serde_json::from_str(x).ok()).rev().collect() }

    // ── Suggestions: with askBeforeSave on, a boss write waits here until the user approves it ──
    fn read_candidates(&self) -> Vec<Value> { js::read_json(&self.candidates_file).and_then(|v| v["items"].as_array().cloned()).unwrap_or_default() }
    fn with_candidates<T>(&self, f: impl FnOnce(&mut Vec<Value>) -> Result<T>) -> Result<T> {
        let mut lock = self.candidates_file.as_os_str().to_owned(); lock.push(".lock"); let _held = Lock::normal(Path::new(&lock))?; let mut items = self.read_candidates(); let out = f(&mut items)?;
        let tmp = PathBuf::from(format!("{}.{}.tmp", self.candidates_file.display(), std::process::id())); if let Some(d) = tmp.parent() { fs::create_dir_all(d)?; } fs::write(&tmp, serde_json::to_string_pretty(&json!({ "items": items }))?)?; js::put_in_place(&tmp, &self.candidates_file)?; Ok(out)
    }
    pub fn candidates(&self) -> Vec<Value> { self.read_candidates().into_iter().filter(|c| c["status"] == "pending").map(|mut c| {
        c["place"] = self.place(&c); if self.movable(&text(&c["tool"])) { let at = |s: &str| { let mut x = c.clone(); x["scope"] = s.into(); self.place(&x) }; let both = json!({ "project": at("project"), "global": at("global") }); c["places"] = both; } c
    }).collect() }
    /// New entries and facts can be saved for this project or for every project, as the user picks on the card.
    fn movable(&self, tool: &str) -> bool { ["create_entities", "add_observations"].contains(&tool) && SCOPES.iter().all(|s| self.enabled(s)) }
    /// What a suggestion is and where it would be saved, for the head of its card. kind picks the colour; path is the note in the vault, or the
    /// entry when there is no vault; reach says who sees it: all, project, or other with its name.
    fn place(&self, c: &Value) -> Value {
        let (tool, a) = (text(&c["tool"]), &c["args"]); let own = c["pin"]["project"].as_str().map_or_else(|| self.vault_project(), String::from); let global = c["scope"] == json!("global") || a["where"] == json!("global");
        let out = |kind: &str, what: &str, path: String, reach: &str, other: &str| json!({ "kind": kind, "what": what, "path": path, "reach": reach, "other": other, "vault": self.vault.is_some() });
        let reach = if global { "all" } else { "project" }; let named = |k: &str| { let p = text(&a[k]); if trim(&p).is_empty() || trim(&p).eq_ignore_ascii_case(&own) { ("project", String::new()) } else { ("other", trim(&p).to_string()) } };
        if Self::entity_write(&tool) {
            let mut names: Vec<String> = vec![]; let mut user = false; let mut see = |x: &Value, k: &str| { let n = if x.is_string() { text(x) } else { text(&x[k]) }; user |= trim(&n).eq_ignore_ascii_case("user") || text(&x["entityType"]).eq_ignore_ascii_case("user"); if !n.is_empty() && !names.contains(&n) { names.push(n); } };
            for (k, n) in [("entities", "name"), ("observations", "entityName"), ("deletions", "entityName"), ("entityNames", ""), ("relations", "from")] { for x in a[k].as_array().into_iter().flatten() { see(x, n); } } if tool == "update_entity" { see(&a["name"], ""); }
            let path = match &self.vault { Some(v) => { let d = if global { v.companion.clone() } else { Vault::project_dir(&own) }; names.iter().map(|n| format!("{d}/hafiza/{n}.md")).collect::<Vec<_>>().join(", ") } None => names.join(", ") };
            let (kind, what) = if tool.starts_with("delete") { ("gone", "Removal") } else if user { ("user", "Something about you") } else { match tool.as_str() { "create_entities" => ("fact", "New entry"), "create_relations" => ("fact", "Link"), _ => ("fact", "Fact") } }; return out(kind, what, path, reach, "")
        }
        let main = self.vault.as_ref().map_or_else(|| "Ana".into(), |v| v.companion.clone()); let folder = if global { main.clone() } else { Vault::project_dir(&own) };
        match tool.as_str() {
            "memory_session_card" => out("log", "Session card", format!("{folder}/Last-Session.md"), reach, ""), "memory_compact" => out("log", "Move to the archive", format!("{folder}/Arsiv/"), reach, ""),
            "memory_receipt" => { let (r, o) = named("project"); out("log", "Outcome", format!("daily/{}.md", vt::today()), r, &o) } "memory_task" => { let (r, o) = named("project"); out("log", "Task", if text(&a["id"]).is_empty() { "gorevler/".into() } else { format!("gorevler/{}.md", text(&a["id"])) }, r, &o) }
            "memory_learn" => { let p = a["kind"] == json!("pattern"); out("lesson", if p { "Pattern" } else { "Lesson" }, format!("knowledge/{}/{}.md", if p { "kaliplar" } else { "dersler" }, vt::slug(&text(&a["title"]))), "all", "") } "memory_observation" => out("user", "Something about you", "gozlemler/".into(), "all", ""),
            _ => {
                let given = text(&a["path"]).replace('\\', "/"); let parts: Vec<&str> = given.split('/').map(str::trim).filter(|p| !p.is_empty() && *p != ".").collect(); let path = parts.join("/"); let low = |i: usize| parts.get(i).map(|p| p.to_lowercase()).unwrap_or_default();
                let rules = parts.last().is_some_and(|p| p.eq_ignore_ascii_case("kurallar.md")); let (reach, other) = if low(0) == "projeler" && parts.len() > 2 { if low(1) == own.to_lowercase() { ("project", "") } else { ("other", parts[1]) } } else { ("all", "") };
                let of_user = low(0) == "gozlemler" || ["inference", "user"].contains(&vault::parse_note(&text(&a["content"])).meta.get("kind").map(text).unwrap_or_default().to_lowercase().as_str()); let edits = a["edits"].as_array().map_or(&[][..], |l| l); let gone = !edits.is_empty() && edits.iter().all(|e| trim(&text(&e["new"])).is_empty());
                let (kind, what) = if gone { ("gone", "Removal") } else if of_user { ("user", "Something about you") } else if rules { ("rule", if reach == "all" { "Main rule" } else { "Project rule" }) } else if low(0) == "knowledge" { ("lesson", "Lesson") } else if low(0) == main.to_lowercase() { ("note", "Main note") } else { ("note", "Note") }; out(kind, what, path, reach, other)
            }
        }
    }
    fn ctx(&self, c: Option<&Value>) -> Ctx { Ctx { project: self.vault_project(), session: c.map(|c| text(&c["session"])).filter(|s| !s.is_empty()).unwrap_or_else(|| self.session.clone()), expect: c.and_then(|c| c["pre"].as_object().cloned()) } }
    fn vault_write(tool: &str) -> bool { ["memory_note_create", "memory_note_edit", "memory_session_card", "memory_receipt", "memory_task", "memory_learn", "memory_observation", "memory_compact"].contains(&tool) }
    fn entity_write(tool: &str) -> bool { ["create_entities", "add_observations", "update_entity", "create_relations", "delete_observations", "delete_entities", "delete_relations"].contains(&tool) }
    /// Which vault and project a suggestion was made in; approving it anywhere else is refused.
    fn pin(&self) -> Option<Value> { self.vault.as_ref().map(|v| json!({ "vault": v.real_root().to_lowercase(), "project": self.vault_project() })) }
    /// The entries a write adds to must exist in its scope. One that only the other scope has (mostly "user") is returned, to be opened here
    /// with the same type; one that exists nowhere is refused. soon: entries a waiting suggestion would create.
    fn missing_entries(&self, tool: &str, a: &Value, soon: &[String]) -> Result<Vec<Value>> {
        let names: Vec<String> = match tool {
            "add_observations" => a["observations"].as_array().into_iter().flatten().map(|o| text(&o["entityName"])).collect(), "update_entity" => vec![text(&a["name"])],
            "create_relations" => a["relations"].as_array().into_iter().flatten().flat_map(|r| [text(&r["from"]), text(&r["to"])]).collect(), _ => return Ok(vec![]),
        };
        let scope = self.scopes_for(&if a["scope"].is_null() { "project".into() } else { a["scope"].clone() })?[0]; let other = if scope == "global" { "project" } else { "global" };
        let here = self.graph_of(scope)?.load()?.entities; let mut there = None; let mut open: Vec<Value> = vec![];
        for n in names {
            if here.iter().any(|e| e.name == n) || soon.contains(&n) || open.iter().any(|e| e["name"] == json!(n)) { continue }
            let there = there.get_or_insert_with(|| if self.enabled(other) { self.graph_of(other).and_then(|g| g.load()).map(|d| d.entities).unwrap_or_default() } else { vec![] });
            match there.iter().find(|e| e.name == n) {
                Some(e) if tool == "add_observations" => open.push(json!({ "name": n, "entityType": e.kind, "observations": [] })),
                Some(_) => bail!("\"{n}\" is in {other} memory, not in {scope} memory. Use scope \"{other}\", or create it in {scope} memory first."),
                None => bail!("There is no \"{n}\" in {scope} memory. Create it with create_entities, or check the name with memory_search."),
            }
        }
        Ok(open)
    }
    /// c: the suggestion being approved, None for a direct write.
    pub fn apply(&self, tool: &str, a: &Value, c: Option<&Value>) -> Result<Value> {
        if let Some(c) = c.filter(|c| self.vault.is_some() || truthy(&c["pin"])) { let now = self.pin(); if !truthy(&c["pin"]) || now.as_ref().is_none_or(|n| n["vault"] != c["pin"]["vault"] || n["project"] != c["pin"]["project"]) { bail!("The vault folder or this workspace's vault project changed after this suggestion; nothing was written. Skip it.") } if tool == "memory_compact" && !truthy(&c["pre"]) { bail!("This compaction suggestion does not say which file it was made for; nothing was moved. Skip it.") } }
        if let Some(v) = self.vault.as_ref().filter(|_| Self::vault_write(tool)) {
            self.can_write()?; let x = self.ctx(c);
            return match tool { "memory_note_create" => vt::note_create(v, a), "memory_note_edit" => vt::note_edit(v, a), "memory_session_card" => vt::session_card(v, a, &x), "memory_receipt" => vt::receipt(v, a, &x), "memory_task" => vt::task(v, a, &x), "memory_learn" => vt::learn(v, a, &x), "memory_observation" => vt::observation(v, a), _ => { let mut a = a.clone(); a["dry_run"] = false.into(); vt::compact(v, &a, &x) } };
        }
        if !Self::entity_write(tool) { bail!("Unknown memory write {tool}") } let g = self.writable(&a["scope"])?; let open = self.missing_entries(tool, a, &[])?; if !open.is_empty() { g.create_entities(&open)?; } let list = |k: &str| a[k].as_array().cloned().unwrap_or_default();
        match tool { "create_entities" => g.create_entities(&list("entities")), "add_observations" => g.add_observations(&list("observations")), "update_entity" => g.update_entity(&text(&a["name"]), a), "create_relations" => g.create_relations(&list("relations")), "delete_observations" => g.delete_observations(&list("deletions")), "delete_entities" => g.delete_entities(&list("entityNames").iter().map(|x| lit(Some(x))).collect::<Vec<_>>()), _ => g.delete_relations(&list("relations")) }
    }
    pub fn propose(&self, tool: &str, args: &Value, note: &str, by: &str) -> Result<Value> {
        let vw = self.vault.is_some() && Self::vault_write(tool); if !vw && !Self::entity_write(tool) { bail!("Unknown memory write {tool}") } if vw { self.can_write()?; } else {
            self.writable(&args["scope"])?; let of = |v: &Value| if v.is_null() { "project".to_string() } else { text(v) };
            let soon: Vec<String> = self.read_candidates().iter().filter(|c| c["status"] == "pending" && c["tool"] == "create_entities" && of(&c["scope"]) == of(&args["scope"])).flat_map(|c| c["args"]["entities"].as_array().cloned().unwrap_or_default()).map(|e| text(&e["name"])).collect();
            self.missing_entries(tool, args, &soon)?;
        }
        if let Some(v) = &self.vault { v.check_secrets(&args.to_string())?; v.check_secrets(note)?; } let mut clean = args.clone(); if let Some(o) = clean.as_object_mut() { o.shift_remove("note"); } let key = json!([tool, clean]);
        // computed outside the lock: compaction must archive exactly the text the user was shown
        let pre = if tool == "memory_compact" && let Some(v) = &self.vault { let r = v.read(&vt::compact_target(v, &clean, &self.ctx(None))?)?; Some(json!({ r.path: r.sha256 })) } else { None };
        self.with_candidates(|items| {
            if let Some(same) = items.iter().find(|c| c["status"] == "pending" && json!([c["tool"], c["args"]]) == key) { let mut s = same.clone(); s["duplicate"] = true.into(); return Ok(s) }
            if trim(note).is_empty() { bail!("Give a note: one or two plain sentences telling the user what will be remembered and why it helps later.") }
            if items.iter().any(|c| c["status"] == "rejected" && json!([c["tool"], c["args"]]) == key) { bail!("The user already skipped this exact suggestion. Do not propose it again.") }
            let waiting = items.iter().filter(|c| c["status"] == "pending").count(); if waiting >= 3 { bail!("{waiting} memory suggestions already wait for the user. Do not add more until they decide; fold anything important into one later write.") }
            let id = format!("{}{}", base36_of(js::now()), js::random(4).iter().map(|b| b"0123456789abcdefghijklmnopqrstuvwxyz"[*b as usize % 36] as char).collect::<String>());
            let mut c = json!({ "id": id, "t": js::iso(js::now()), "by": by, "tool": tool, "scope": js::or(&clean["scope"], &"project".into()), "note": js::cut(trim(note), 300), "args": clean, "status": "pending" });
            if self.vault.is_some() { c["session"] = self.session.clone().into(); c["pin"] = self.pin().unwrap_or_default(); if let Some(p) = &pre { c["pre"] = p.clone(); } }
            items.push(c.clone()); let decided: Vec<String> = items.iter().filter(|x| x["status"] != "pending").map(|x| text(&x["id"])).collect(); if decided.len() > 50 { let gone: HashSet<&String> = decided[..decided.len() - 50].iter().collect(); items.retain(|x| x["status"] == "pending" || !gone.contains(&text(&x["id"]))); } Ok(c)
        })
    }
    /// approve: the write is made, then marked; a failed write stays pending and the error goes to the caller.
    /// scope: where the user wants it, when that is not where the agent suggested.
    pub fn resolve(&self, id: &str, approve: bool, scope: Option<&str>) -> Result<Value> {
        self.with_candidates(|items| {
            let c = items.iter_mut().find(|x| x["id"] == json!(id) && x["status"] == "pending").ok_or_else(|| anyhow!("This suggestion was already handled."))?; let note = js::cut(&text(&c["note"]), 400);
            
            if let Some(to) = scope.filter(|to| approve && c["scope"] != json!(to)) {
                let tool = text(&c["tool"]); if !SCOPES.contains(&to) || !self.movable(&tool) { bail!("This suggestion cannot be saved somewhere else.") }
                c["suggested"] = c["scope"].clone(); c["scope"] = to.into(); c["args"]["scope"] = to.into();
                // An entry of that name may already be there: its facts are added to it instead of being skipped.
                if tool == "create_entities" {
                    let there = self.graph_of(to)?.load()?.entities; let more: Vec<Value> = c["args"]["entities"].as_array().into_iter().flatten().filter(|e| there.iter().any(|x| json!(x.name) == e["name"])).map(|e| json!({ "entityName": e["name"], "contents": js::or(&e["observations"], &json!([])) })).collect();
                    if !more.is_empty() { self.writable(&to.into())?.add_observations(&more)?; }
                }
            }
            let mut e = Map::new(); if approve { self.apply(&text(&c["tool"]), &c["args"].clone(), Some(&c.clone()))?; e.insert("by".into(), format!("{} (you approved)", text(&c["by"])).into()); e.insert("tool".into(), c["tool"].clone()); } else { e.insert("by".into(), "you".into()); e.insert("tool".into(), "rejected".into()); }
            e.insert("scope".into(), c["scope"].clone()); e.insert("detail".into(), note.into()); e.insert("ok".into(), true.into()); self.record(e);
            c["status"] = if approve { "saved" } else { "rejected" }.into(); c["decidedAt"] = js::iso(js::now()).into(); Ok(c.clone())
        })
    }

    // ── Reads ──
    // ── Without asking (vault mode, both off by default): what the user lets through is written at once and can be undone ──
    /// Which writes need no question: the work log, and notes of this project.
    pub fn quiet(&self) -> (bool, bool) { let s = self.settings(); let on = |k: &str| self.vault.is_some() && truthy(&s["askBeforeSave"]) && truthy(&s[k]); (on("quietLog"), on("quietNotes")) }
    /// Asked whatever it would write: what the settings do not let through, removals, readings of the user, global facts, other projects. Where
    /// it is really written is judged again at each file (Vault::may), not by what the call says about itself.
    pub fn important(&self, tool: &str, a: &Value) -> bool {
        let own = self.vault_project(); let elsewhere = |x: &Value| { let p = text(x); !trim(&p).is_empty() && !trim(&p).eq_ignore_ascii_case(&own) }; let (log, notes) = self.quiet(); if elsewhere(&a["project"]) || elsewhere(&a["changes"]["project"]) { return true }
        match tool {
            t if Self::log_write(t) => !log,
            "memory_note_create" | "memory_note_edit" | "memory_learn" => !notes,
            "create_entities" | "add_observations" | "update_entity" | "create_relations" => {
                let user = |x: &Value| ["name", "entityName", "entityType"].iter().any(|k| trim(&text(&x[*k])).eq_ignore_ascii_case("user"));
                !notes || a["scope"] == json!("global") || user(a) || ["entities", "observations"].iter().any(|k| a[*k].as_array().into_iter().flatten().any(&user))
            }
            _ => true,
        }
    }
    fn log_write(tool: &str) -> bool { ["memory_session_card", "memory_receipt", "memory_task"].contains(&tool) }
    fn undo_file(&self) -> PathBuf { self.project_dir.join("memory-undo.json") }
    fn with_undo<T>(&self, f: impl FnOnce(&mut Vec<Value>) -> Result<T>) -> Result<T> {
        let file = self.undo_file(); let _held = Lock::normal(&file.with_extension("json.lock"))?; let mut items = js::read_json(&file).and_then(|v| v["items"].as_array().cloned()).unwrap_or_default(); let out = f(&mut items)?; let over = items.len().saturating_sub(100); items.drain(..over);
        vault::atomic_write(&file, &serde_json::to_string_pretty(&json!({ "items": items }))?)?; Ok(out)
    }
    /// What was written without asking, newest first, without the kept texts.
    pub fn quiet_writes(&self) -> Vec<Value> { js::read_json(&self.undo_file()).and_then(|v| v["items"].as_array().cloned()).unwrap_or_default().into_iter().rev().map(|x| json!({ "id": x["id"], "t": x["t"], "by": x["by"], "tool": x["tool"], "scope": x["scope"], "note": x["note"], "undone": x["undone"], "paths": x["steps"].as_array().into_iter().flatten().map(|s| s["path"].clone()).collect::<Vec<_>>() })).collect() }
    /// A write the user lets through: made now, with what is needed to undo it. None: it touches something the user decides, and nothing of it stays.
    pub fn write_quiet(&self, tool: &str, a: &Value, note: &str, by: &str) -> Result<Option<Value>> {
        let v = self.vault.as_ref().ok_or_else(|| anyhow!("No vault"))?; v.check_secrets(note)?; let mut a = a.clone(); if let Some(o) = a.as_object_mut() { o.shift_remove("note"); }
        let (r, steps) = v.traced(vault::Trial { project: self.vault_project(), notes: !Self::log_write(tool) }, || self.apply(tool, &a, None));
        let ask = r.as_ref().is_err_and(|e| e.is::<vault::Ask>());
        // Another program changed one of them meanwhile: what was written is listed below, so the user sees it.
        if ask && v.put_back(&steps, true).is_ok() { return Ok(None) } if steps.is_empty() { return r.map(Some) }
        // Kept even when the write failed half way: those notes did change.
        let kept = self.with_undo(|l| { l.push(json!({ "vault": v.real_root(), "id": format!("{}{}", base36_of(js::now()), js::hex(2)), "t": js::iso(js::now()), "by": by, "tool": tool, "scope": js::or(&a["scope"], &"project".into()), "note": js::cut(trim(note), 300), "steps": steps.iter().map(|s| json!({ "path": s.path, "before": s.before, "after": s.after })).collect::<Vec<_>>() })); Ok(()) });
        // Without its line in the list it could not be undone, so it does not stay either.
        if let Err(e) = kept { v.put_back(&steps, true)?; return Err(e) } if ask { return Ok(None) } r.map(Some)
    }
    pub fn undo(&self, id: &str) -> Result<Value> {
        let v = self.vault.as_ref().ok_or_else(|| anyhow!("No vault"))?;
        self.with_undo(|l| {
            let x = l.iter_mut().find(|x| x["id"] == json!(id) && !truthy(&x["undone"])).ok_or_else(|| anyhow!("This was already undone."))?; if x["vault"].is_string() && x["vault"] != json!(v.real_root()) { bail!("This was written to another vault folder, so it cannot be undone here.") }
            let steps: Vec<vault::Step> = x["steps"].as_array().into_iter().flatten().map(|s| vault::Step { path: text(&s["path"]), before: s["before"].as_str().map(String::from), after: text(&s["after"]) }).collect(); v.put_back(&steps, false)?; x["undone"] = true.into();
            self.record(json!({ "by": "you", "tool": "undone", "scope": x["scope"], "detail": x["note"], "ok": true }).as_object().cloned().unwrap()); Ok(true.into())
        })
    }
    /// An unmapped workspace in vault mode simply has no project entries.
    pub fn graph(&self, scope: &str) -> Result<Value> { if scope == "project" && self.vault.is_some() && self.vault_project().is_empty() { return Ok(json!({ "entities": [], "relations": [] })) } self.graph_of(scope)?.read() }
    /// Read straight from the file for the boss prompt.
    pub fn entities_sync(&self, scope: &str) -> Vec<Value> {
        let Some(t) = js::read_text(&self.files[usize::from(scope == "global")]) else { return vec![] };
        t.split('\n').filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|r| r["type"] == "entity" && r["name"].is_string() && r["observations"].is_array())
            .map(|r| json!({ "name": r["name"], "entityType": if r["entityType"].is_null() { String::new() } else { lit(Some(&r["entityType"])) }, "observations": r["observations"].as_array().unwrap().iter().map(|o| lit(Some(o))).collect::<Vec<_>>(), "summary": js::or(&r["summary"], &"".into()), "pinned": truthy(&r["pinned"]), "updatedAt": js::or(&r["updatedAt"], &"".into()), "scope": scope })).collect()
    }
    pub fn all(&self) -> Vec<Value> { self.active().into_iter().flat_map(|s| self.entities_sync(s)).collect() }
    /// L0: pinned entities with all their facts, then one line each, newest first. In vault mode the vault's opening text.
    pub fn overview(&self, budget: Option<f64>, loaded: &HashSet<String>) -> Result<Value> {
        let s = self.settings();
        if let Some(v) = &self.vault { let o = vault_context::build(v, &self.vault_project(), vt::number(&s["vaultBudgetTokens"]), vt::number(&s["sharedBudgetTokens"]), loaded)?; return Ok(json!({ "text": o.text, "shown": o.files.len(), "total": o.files.len() + o.loaded.len(), "tokens": o.tokens, "shared": { "shown": o.shown, "total": o.total }, "loaded": o.loaded })) }
        let budget = budget.unwrap_or_else(|| vt::number(&s["budgetTokens"])); let items = self.all(); if items.is_empty() { return Ok(json!({ "text": "", "shown": 0, "total": 0, "tokens": 0 })) }
        let tag = |e: &Value| format!("{}{}", text(&e["entityType"]), if e["scope"] == "global" { ", global" } else { "" }); let facts = |e: &Value| e["observations"].as_array().unwrap().iter().map(|o| lit(Some(o))).collect::<Vec<_>>();
        let line = |e: &Value| { let f = facts(e); format!("- {} [{}]: {}{}\n", text(&e["name"]), tag(e), [text(&e["summary"]), f.first().cloned().unwrap_or_default()].into_iter().find(|x| !x.is_empty()).unwrap_or_default(), if f.len() > 1 { format!(" ({} facts)", f.len()) } else { String::new() }) };
        let full = |e: &Value| format!("- {} [{}] (pinned){}\n{}\n", text(&e["name"]), tag(e), if text(&e["summary"]).is_empty() { String::new() } else { format!(": {}", text(&e["summary"])) }, facts(e).iter().map(|o| format!("  - {o}")).collect::<Vec<_>>().join("\n"));
        let mut rest: Vec<&Value> = items.iter().filter(|e| e["pinned"] != true).collect(); rest.sort_by(|a, b| js::compare(&text(&b["updatedAt"]), &text(&a["updatedAt"]))); let (mut body, mut shown) = (String::new(), 0);
        for e in items.iter().filter(|e| e["pinned"] == true).chain(rest) { let entry = if e["pinned"] == true { full(e) } else { line(e) }; if tokens(&(body.clone() + &entry)) as f64 > budget { continue } body += &entry; shown += 1; }
        let left = items.len() - shown; let t = format!("\n## Dispatch memory\n{body}{}", if left > 0 { format!("{left} more entries not listed; memory_search finds them.\n") } else { String::new() }); Ok(json!({ "text": t, "shown": shown, "total": items.len(), "tokens": tokens(&t) }))
    }
    /// L1: BM25 over name, type, summary and facts; only the facts that match come back.
    pub fn search(&self, query: &str, scope: &Value, limit: &Value, project: &str, kind: &str) -> Result<Value> {
        if self.vault.is_some() { return self.vault_search(query, scope, limit, project, kind) } let mut terms: Vec<String> = vec![]; for w in words(query) { if !terms.contains(&w) { terms.push(w); } }
        let mut docs = vec![]; for s in self.scopes_for(scope)? { for e in self.graph(s)?["entities"].as_array().cloned().unwrap_or_default() { let mut all = vec![text(&e["name"]), text(&e["entityType"]), text(&e["summary"])]; all.extend(e["observations"].as_array().into_iter().flatten().map(|o| lit(Some(o)))); let w = words(&all.join(" ")); docs.push((e, s, w)); } }
        if terms.is_empty() { return Ok(json!([])) } let avg = docs.iter().map(|d| d.2.len()).sum::<usize>() as f64 / docs.len().max(1) as f64; let df: Vec<usize> = terms.iter().map(|t| docs.iter().filter(|d| d.2.contains(t)).count()).collect(); let n = docs.len() as f64;
        let mut scored: Vec<(f64, usize)> = docs.iter().enumerate().map(|(i, d)| { let mut score = 0.; for (t, df) in terms.iter().zip(&df) { let tf = d.2.iter().filter(|w| *w == t).count() as f64; if tf == 0. { continue } let idf = (1. + (n - *df as f64 + 0.5) / (*df as f64 + 0.5)).ln(); score += idf * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * d.2.len() as f64 / if avg == 0. { 1. } else { avg })); } if words(&text(&d.0["name"])).iter().any(|w| terms.contains(w)) { score *= 1.5; } (score, i) }).filter(|x| x.0 > 0.).collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0)); scored.truncate(vt::clamp(limit, 6., 1., 25.) as usize);
        Ok(scored.into_iter().map(|(_, i)| { let (e, s, _) = &docs[i]; let mut hits: Vec<(String, usize)> = e["observations"].as_array().into_iter().flatten().map(|o| lit(Some(o))).map(|o| { let k = words(&o).iter().filter(|w| terms.contains(w)).count(); (o, k) }).filter(|x| x.1 > 0).collect(); hits.sort_by(|a, b| b.1.cmp(&a.1)); json!({ "name": e["name"], "scope": s, "entityType": e["entityType"], "summary": e["summary"], "observations": hits.into_iter().take(3).map(|x| x.0).collect::<Vec<_>>(), "totalObservations": e["observations"].as_array().map_or(0, |a| a.len()) }) }).collect())
    }
    /// Every note of the vault; project narrows to the bound project, global to notes outside projects.
    fn vault_search(&self, query: &str, scope: &Value, limit: &Value, project: &str, kind: &str) -> Result<Value> {
        let v = self.vault.as_ref().unwrap(); let sc: Vec<&str> = if scope == "projects" { vec!["projects"] } else { self.scopes_for(scope)? }; let mine = self.vault_project().to_lowercase();
        let label = |p: &str| if p.is_empty() { "global" } else if p.to_lowercase() == mine { "project" } else { "projects" }; let allowed: Vec<&str> = if scope == "projects" { vec!["projects"] } else if sc.len() == 1 { sc.clone() } else { [&sc[..], &["projects"]].concat() };
        let n = vt::clamp(limit, 6., 1., 25.) as usize; let only = |x: &vault::Note| allowed.contains(&label(&x.project)); let bound = if project.is_empty() && sc.len() == 1 && sc[0] == "project" { self.vault_project() } else { project.to_string() };
        let hits = v.search(query, &vault::Search { project: &bound, kind, limit: n, filter: if project.is_empty() { Some(&only) } else { None } })?;
        Ok(hits.into_iter().map(|mut h| { let l = label(h["project"].as_str().unwrap_or("")); h["scope"] = l.into(); h }).collect())
    }
    /// L2: whole entities and every relation touching them. In vault mode a note path gives the note and its sha256.
    pub fn open(&self, names: &[String], scope: &Value) -> Result<Value> {
        let is_path = |n: &str| n.contains(['/', '\\']) || n.to_lowercase().ends_with(".md"); let mut out = json!({ "entities": [], "relations": [] }); let mut names = names.to_vec();
        if let Some(v) = &self.vault { let paths: Vec<&String> = names.iter().filter(|n| is_path(n)).collect(); if !paths.is_empty() { out["notes"] = paths.iter().map(|p| v.read(p).map(|r| r.value())).collect::<Result<Vec<_>>>()?.into(); } names.retain(|n| !is_path(n)); if names.is_empty() { return Ok(out) } }
        for s in self.scopes_for(scope)? {
            let g = self.graph(s)?; let found: Vec<&Value> = g["entities"].as_array().into_iter().flatten().filter(|e| names.contains(&text(&e["name"]))).collect(); let set: HashSet<String> = found.iter().map(|e| text(&e["name"])).collect();
            for e in found { let mut e = e.clone(); e["scope"] = s.into(); out["entities"].as_array_mut().unwrap().push(e); }
            for r in g["relations"].as_array().into_iter().flatten().filter(|r| set.contains(&text(&r["from"])) || set.contains(&text(&r["to"]))) { let mut r = r.clone(); r["scope"] = s.into(); out["relations"].as_array_mut().unwrap().push(r); }
        } Ok(out)
    }
    /// The memory part of the boss prompt. provider claude: the vault files CLAUDE.md already @imports are not repeated.
    pub fn prompt_text(&self, provider: &str, home: &str) -> Result<String> {
        let s = self.settings(); let quiet = match self.quiet() { (true, true) => "The work log (session card, outcome, tasks) and the notes, lessons and facts of this project are", (true, false) => "Only the work log of this project (session card, outcome, tasks) is", (false, true) => "Only notes, lessons and facts of this project are", _ => "" };
        let ask = if !quiet.is_empty() { &*format!(" Before a memory write ask three things: will this still help in a month, can it not be found in the code, the files or git, and would later work go wrong without it? If any answer is no, do not write it. {quiet} saved at once, and the user can undo it. Every other write, and always rules, removals, readings of the user and other projects, is a suggestion: the user sees what it is and where it goes in a popup and approves or skips it. Give every write a short note in the language the user writes in.") } else if truthy(&s["askBeforeSave"]) { " Memory writes are suggestions: the user sees each one in a popup and approves or skips it, so give every write a short note in the language the user writes in and save only what is worth asking about." } else { "" }; let ro = if truthy(&s["bossCanWrite"]) { "" } else { ", read-only" };
        let Some(v) = &self.vault else { return Ok(format!("{}\nDispatch memory is on ({}{ro}). Use the memory_* tools from the dispatch_memory server for all long-term memory, never your own built-in memory or memory files.{ask}", if truthy(&s["autoInject"]) { text(&self.overview(None, &HashSet::new())?["text"]) } else { String::new() }, self.active().join(" + "))) };
        let loaded = if provider == "claude" { vault_context::claude_imports(&[js::join(home, ".claude\\CLAUDE.md"), js::join(&self.here.to_string_lossy(), "CLAUDE.md"), js::join(&self.here.to_string_lossy(), "CLAUDE.local.md")], home) } else { HashSet::new() }; let p = self.vault_project();
        Ok(format!("{}\nDispatch memory is on: one Markdown vault for every project ({}; {}{ro}). Use the memory_* tools from the dispatch_memory server for all long-term memory, never your own built-in memory or memory files. memory_search searches the whole vault (scope project for this project only), memory_open reads notes by path with their sha256, memory_note_edit changes a note against that sha256. Rules for one project go in that project's Kurallar.md, tagged [kapsam: <project>] if they sit in {}/Kurallar.md. Record a lesson learned or a setup worth reusing with memory_learn: every other project sees it. At the end of meaningful work, update your Last-Session card with memory_session_card, then record the outcome with memory_receipt. Never write passwords, tokens or keys into memory.{ask}",
            if truthy(&s["autoInject"]) { text(&self.overview(None, &loaded)?["text"]) } else { String::new() }, v.root, if p.is_empty() { "this workspace is not mapped to a vault project, so only the main notes and other projects apply".to_string() } else { format!("this workspace is project \"{p}\"") }, v.companion))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::back::mcp_memory::Server;
    /// A vault with one project note and the main rules, and a server for its boss.
    fn world(log: bool) -> (PathBuf, Server) { world_of(log, false) }
    fn world_of(log: bool, notes: bool) -> (PathBuf, Server) {
        let d = std::env::temp_dir().join(format!("dispatch-quiet-{}", js::hex(6))); let put = |p: &str, t: &str| { let f = d.join(p); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, t).unwrap() };
        put("kasa/Ana/Kurallar.md", "# Kurallar\n\n- Ana kural bir\n"); put("kasa/projeler/P/Kararlar.md", "# Kararlar\n\n- Birinci karar burada\n");
        put("home/memory-global.json", &json!({ "vaultEnabled": true, "vaultPath": d.join("kasa"), "askBeforeSave": true, "quietLog": log, "quietNotes": notes }).to_string()); put("ws/.dispatch/memory-project.json", "{\"vaultProject\":\"P\"}");
        let s = Store::new(Options { global_dir: d.join("home"), project_dir: d.join("ws/.dispatch"), log: None, watch_vault: false, session: "s1".into() }).unwrap(); (d, Server::new(s, "boss"))
    }
    fn edit(s: &Server, path: &str, old: &str, new: &str) -> Value { let sha = s.store.vault.as_ref().unwrap().read(path).unwrap().sha256; s.call("memory_note_edit", &json!({ "path": path, "expected_sha256": sha, "edits": [{ "old": old, "new": new }], "note": "not" })) }
    fn waiting(s: &Server) -> usize { s.store.candidates().len() }

    fn card(s: &Server, body: &str) -> Value { s.call("memory_session_card", &json!({ "label": "iş", "body": body, "note": "not" })) }
    const CARD: &str = "kasa/projeler/P/Last-Session.md";

    #[test]
    fn the_work_log_is_kept_at_once_and_can_be_undone() {
        let (d, s) = world(true); let f = d.join(CARD); card(&s, "ilk"); let first = fs::read_to_string(&f).unwrap(); assert!(first.contains("ilk")); card(&s, "ikinci"); let second = fs::read_to_string(&f).unwrap(); assert!(second.contains("ikinci"));
        assert_eq!(waiting(&s), 0); let q = s.store.quiet_writes(); assert_eq!(q.len(), 2); assert_eq!(q[0]["paths"], json!(["projeler/P/Last-Session.md"]));
        // the older one cannot go first: a later change stands on it
        assert!(s.store.undo(q[1]["id"].as_str().unwrap()).unwrap_err().to_string().contains("changed after this")); assert_eq!(fs::read_to_string(&f).unwrap(), second);
        s.store.undo(q[0]["id"].as_str().unwrap()).unwrap(); assert_eq!(fs::read_to_string(&f).unwrap(), first); s.store.undo(q[1]["id"].as_str().unwrap()).unwrap(); assert!(!f.exists()); assert!(s.store.undo(q[1]["id"].as_str().unwrap()).is_err());
        s.call("memory_receipt", &json!({ "summary": "bitti", "note": "not" })); s.call("memory_session_card", &json!({ "where": "global", "label": "iş", "body": "genel", "note": "not" })); assert_eq!((waiting(&s), s.store.quiet_writes().len()), (0, 4)); let _ = fs::remove_dir_all(d);
    }
    #[test]
    fn notes_of_this_project_can_be_let_through() {
        let (d, s) = world_of(false, true); let f = d.join("kasa/projeler/P/Kararlar.md"); let first = fs::read_to_string(&f).unwrap(); edit(&s, "projeler/P/Kararlar.md", "- Birinci karar burada", "- Birinci karar burada\n- İkinci karar"); assert!(fs::read_to_string(&f).unwrap().contains("İkinci"));
        s.call("memory_learn", &json!({ "title": "Ders", "summary": "x", "note": "not" })); s.call("create_entities", &json!({ "entities": [{ "name": "yapi", "entityType": "gotcha", "summary": "x", "observations": ["bir"] }], "note": "not" })); s.call("add_observations", &json!({ "observations": [{ "entityName": "yapi", "contents": ["iki"] }], "note": "not" }));
        let q = s.store.quiet_writes(); assert_eq!((waiting(&s), q.len()), (0, 4)); s.store.undo(q[3]["id"].as_str().unwrap()).unwrap(); assert_eq!(fs::read_to_string(&f).unwrap(), first);
        // the work log has a switch of its own
        card(&s, "ilk"); assert_eq!(waiting(&s), 1); assert!(!d.join(CARD).exists()); let _ = fs::remove_dir_all(d);
    }
    #[test]
    fn undoing_a_new_task_archives_it() {
        let (d, s) = world(true); let r = s.call("memory_task", &json!({ "action": "create", "title": "Yapılacak", "note": "not" })); assert_eq!(waiting(&s), 0, "{r}"); let q = s.store.quiet_writes(); let f = d.join("kasa").join(q[0]["paths"][0].as_str().unwrap()); assert!(f.exists());
        s.store.undo(q[0]["id"].as_str().unwrap()).unwrap(); assert!(!f.exists()); assert_eq!(fs::read_dir(d.join("kasa/Arsiv/silinen")).unwrap().count(), 1); let _ = fs::remove_dir_all(d);
    }
    /// Every file of the vault with its text.
    fn all(d: &Path) -> Vec<(PathBuf, String)> { let mut out = vec![]; let mut dirs = vec![d.join("kasa")]; while let Some(x) = dirs.pop() { for e in fs::read_dir(x).unwrap().flatten() { let p = e.path(); if p.is_dir() { if e.file_name() != ".dispatch" { dirs.push(p) } } else { let t = fs::read_to_string(&p).unwrap(); out.push((p, t)) } } } out.sort(); out }
    #[test]
    fn what_matters_still_waits() {
        // Each call in a vault of its own: it waits for the user, and no file changed. `asks`: whatever is let through; `log_asks`: only the log is.
        let run = |notes: bool, tool: &str, make: &dyn Fn(&Server, &Path) -> Value| {
            let (d, s) = world_of(true, notes); let mut a = make(&s, &d); a["note"] = "not".into(); let was = all(&d); let r = s.call(tool, &a);
            assert_eq!(waiting(&s), 1, "{tool} {a} {r}"); assert_eq!(all(&d), was, "{tool} {a}"); assert!(s.store.quiet_writes().is_empty()); let _ = fs::remove_dir_all(d);
        }; let log_asks = |tool: &str, make: &dyn Fn(&Server, &Path) -> Value| run(false, tool, make); let asks = |tool: &str, make: &dyn Fn(&Server, &Path) -> Value| { run(false, tool, make); run(true, tool, make) };
        let sha = |s: &Server, p: &str| s.store.vault.as_ref().unwrap().read(p).unwrap().sha256;
        for p in ["Ana/Kurallar.md", " Ana/Kurallar.md", "ana/KURALLAR.md", "./Ana/Kurallar.md", "Ana//Kurallar.md", "Ana\\Kurallar.md", "Ana/./Kurallar.md"] { asks("memory_note_edit", &|s, _| json!({ "path": p, "expected_sha256": sha(s, "Ana/Kurallar.md"), "edits": [{ "old": "- Ana kural bir", "new": "- Ana kural bir, uzun hâli" }] })); }
        asks("memory_note_create", &|_, _| json!({ "path": "Ana/Yeni.md", "content": "# Yeni\n" })); asks("memory_note_create", &|_, _| json!({ "path": "Ana/yeni/Derin.md", "content": "# Yeni\n" }));
        asks("memory_note_create", &|_, _| json!({ "path": "projeler/P/tercih.md", "content": "---\nkind: inference\n---\n# Sabırsız\n" })); asks("memory_note_create", &|_, _| json!({ "path": "gozlemler/tercih.md", "content": "# Sabırsız\n" }));
        let k = "projeler/P/Kararlar.md"; asks("memory_note_edit", &|s, _| json!({ "path": k, "expected_sha256": sha(s, k), "edits": [{ "old": "- Birinci karar burada", "new": "" }] })); asks("memory_note_edit", &|s, _| json!({ "path": k, "expected_sha256": sha(s, k), "content": "# K\n" }));
        let made = |s: &Server| { s.store.apply("create_entities", &json!({ "entities": [{ "name": "yapi", "entityType": "gotcha", "summary": "x", "observations": ["birinci bilgi burada durur", "ikinci bilgi burada durur"] }] }), None).unwrap(); };
        asks("update_entity", &|s, _| { made(s); json!({ "name": "yapi", "observations": [] }) }); asks("delete_entities", &|s, _| { made(s); json!({ "entityNames": ["yapi"] }) });
        asks("create_entities", &|_, _| json!({ "entities": [{ "name": "user", "entityType": "user", "summary": "x", "observations": ["sabırsız"] }] })); asks("create_entities", &|_, _| json!({ "scope": "global", "entities": [{ "name": "x", "entityType": "y", "summary": "x", "observations": ["bir"] }] }));
        // the scope the call names is not where it lands: with project memory off, "all" is the main folder
        asks("create_entities", &|s, _| { s.store.save_settings(&json!({ "projectEnabled": false })).unwrap(); json!({ "scope": "all", "entities": [{ "name": "x", "entityType": "y", "summary": "x", "observations": ["bir"] }] }) });
        // notes, lessons and facts of this project ask until they are let through; rules, other projects and the root of the vault always do
        log_asks("memory_note_edit", &|s, _| json!({ "path": k, "expected_sha256": sha(s, k), "edits": [{ "old": "- Birinci karar burada", "new": "- Birinci karar burada\n- İkinci" }] })); log_asks("memory_note_create", &|_, _| json!({ "path": "projeler/P/Not.md", "content": "# Yeni\n" })); log_asks("memory_learn", &|_, _| json!({ "title": "Ders", "summary": "x" }));
        log_asks("create_entities", &|_, _| json!({ "entities": [{ "name": "x", "entityType": "y", "summary": "x", "observations": ["bir"] }] })); log_asks("add_observations", &|s, _| { made(s); json!({ "observations": [{ "entityName": "yapi", "contents": ["yeni"] }] }) });
        for p in ["projeler/P/Kurallar.md", "projeler/P/./KURALLAR.md", "projeler/P/alt/Kurallar.md", "projeler/BASKA/Kurallar.md", "projeler/BASKA/Not.md", "Kok.md", "daily/2026-01-01.md", "gorevler/x.md", "knowledge/dersler/sahipsiz.md"] { asks("memory_note_create", &|_, _| json!({ "path": p, "content": "# Yeni\n" })); }
        asks("memory_learn", &|_, _| json!({ "title": "Ders", "summary": "x", "project": "" })); asks("memory_learn", &|_, _| json!({ "title": "Ders", "summary": "x", "project": "BASKA" })); asks("memory_compact", &|_, d| { fs::write(d.join(CARD), format!("# Last-Session\n\n## a\n{}\n\n## b\n{}\n", "x".repeat(2000), "y".repeat(2000))).unwrap(); json!({ "file": "Last-Session.md", "dry_run": false }) });
        asks("memory_note_edit", &|s, d| { fs::create_dir_all(d.join("kasa/knowledge/dersler")).unwrap(); fs::write(d.join("kasa/knowledge/dersler/a.md"), "---\nkind: lesson\nproject: BASKA\n---\n# A\n\nx\n").unwrap(); let p = "knowledge/dersler/a.md"; json!({ "path": p, "expected_sha256": sha(s, p), "content": "---\nkind: lesson\nproject: P\n---\n# A\n\nx\n" }) });
        // the log of another project
        asks("memory_receipt", &|_, _| json!({ "summary": "bitti", "project": "BASKA" })); asks("memory_task", &|_, _| json!({ "action": "create", "title": "iş", "project": "BASKA" }));
        asks("memory_task", &|_, d| { let f = d.join("kasa/gorevler/is-1.md"); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, "---\nid: is-1\ntitle: iş\nkind: task\nrevision: 1\nstatus: inbox\nproject: BASKA\n---\n# iş\n").unwrap(); json!({ "action": "update", "id": "is-1", "expected_revision": 1, "changes": { "status": "done" } }) });
        // undo would keep a second copy of a secret that is already there
        asks("memory_session_card", &|_, d| { fs::write(d.join(CARD), "# Last-Session\n\npassword: uydurma-Deger-12345\n").unwrap(); json!({ "label": "iş", "body": "yapıldı" }) });
    }
    #[test]
    fn a_link_into_the_main_folder_is_the_main_folder() {
        let (d, s) = world(true); let link = d.join("kasa/daily"); #[cfg(windows)] { let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link.to_string_lossy().replace('/', "\\")).arg(d.join("kasa/Ana").to_string_lossy().replace('/', "\\")).output().unwrap(); assert!(ok.status.success(), "{ok:?}"); } #[cfg(unix)] std::os::unix::fs::symlink(d.join("kasa/Ana"), &link).unwrap();
        s.call("memory_receipt", &json!({ "summary": "bitti", "note": "not" })); assert_eq!(waiting(&s), 1); assert!(s.store.quiet_writes().is_empty()); assert_eq!(fs::read_dir(d.join("kasa/Ana")).unwrap().count(), 1);
        #[cfg(windows)] fs::remove_dir(&link).unwrap(); #[cfg(unix)] fs::remove_file(&link).unwrap(); let _ = fs::remove_dir_all(d);
    }
    #[test]
    fn half_a_write_that_must_ask_leaves_nothing() {
        // the first note is a task, the second one is the main folder: neither stays, and the first is not in the archive either
        let (d, s) = world(true); let v = s.store.vault.as_ref().unwrap(); let (r, steps) = v.traced(vault::Trial { project: "P".into(), notes: false }, || { v.create_now("gorevler/ilk.md", "# İlk\n")?; v.create_now("Ana/ikinci.md", "# İkinci\n") });
        assert!(r.unwrap_err().is::<vault::Ask>()); assert_eq!(steps.len(), 1); v.put_back(&steps, true).unwrap(); assert!(!d.join("kasa/gorevler/ilk.md").exists() && !d.join("kasa/Arsiv").exists() && !d.join("kasa/Ana/ikinci.md").exists()); let _ = fs::remove_dir_all(d);
    }
    #[test]
    fn a_note_that_is_not_utf8_waits() {
        let (d, s) = world(true); let f = d.join(CARD); let was = b"# Last-Session\n\n- \xfe\xe7\n".to_vec(); fs::write(&f, &was).unwrap(); card(&s, "yeni"); assert!(s.store.quiet_writes().is_empty()); assert_eq!(fs::read(&f).unwrap(), was); let _ = fs::remove_dir_all(d);
    }
    /// "user" lives in global memory; a fact about the user for this project must still be saved, in this project.
    #[test]
    fn a_fact_for_an_entry_of_the_other_scope_opens_it_here() {
        let d = std::env::temp_dir().join(format!("dispatch-scope-{}", js::hex(6))); fs::create_dir_all(d.join("home")).unwrap(); fs::write(d.join("home/memory-global.json"), "{\"askBeforeSave\":true}").unwrap();
        let store = Store::new(Options { global_dir: d.join("home"), project_dir: d.join("ws/.dispatch"), log: None, watch_vault: false, session: "s1".into() }).unwrap(); let s = Server::new(store, "boss"); let m = &s.store; assert!(m.vault.is_none());
        m.apply("create_entities", &json!({ "scope": "global", "entities": [{ "name": "user", "entityType": "user", "observations": ["genel"] }] }), None).unwrap();
        let add = |n: &str, t: &str| s.call("add_observations", &json!({ "scope": "project", "observations": [{ "entityName": n, "contents": [t] }], "note": "not" })); let bad = |v: &Value| v["isError"] == json!(true);
        assert!(!bad(&add("user", "bu proje"))); let id = text(&m.candidates()[0]["id"]); assert!(m.graph_of("project").unwrap().load().unwrap().entities.is_empty()); m.resolve(&id, true, None).unwrap(); assert_eq!(waiting(&s), 0);
        let facts = |scope: &str| m.graph_of(scope).unwrap().load().unwrap().entities.iter().map(|e| (e.name.clone(), e.kind.clone(), e.facts.clone())).collect::<Vec<_>>();
        assert_eq!(facts("project"), [("user".to_string(), "user".to_string(), vec!["bu proje".to_string()])]); assert_eq!(facts("global")[0].2, ["genel"]);
        // a name nobody knows goes back to the agent, not to the user; one that waits to be created is fine
        assert!(bad(&add("yok", "x"))); assert_eq!(waiting(&s), 0); assert!(bad(&s.call("update_entity", &json!({ "scope": "project", "name": "yok", "summary": "x", "note": "not" }))));
        assert!(!bad(&s.call("create_entities", &json!({ "scope": "project", "entities": [{ "name": "yeni", "entityType": "x", "observations": ["a"] }], "note": "not" })))); assert!(!bad(&add("yeni", "b"))); assert_eq!(waiting(&s), 2);
        // the user may pick the other place: it goes there and nowhere else, also when the entry is already there
        let l = m.candidates(); assert_eq!((&l[0]["places"]["project"]["reach"], &l[0]["places"]["global"]["reach"]), (&json!("project"), &json!("all"))); let ids: Vec<String> = l.iter().map(|c| text(&c["id"])).collect();
        m.apply("create_entities", &json!({ "scope": "global", "entities": [{ "name": "yeni", "entityType": "x", "observations": ["eski"] }] }), None).unwrap(); assert!(m.resolve(&ids[0], true, Some("başka")).is_err());
        for id in &ids { assert_eq!(m.resolve(id, true, Some("global")).unwrap()["suggested"], json!("project")); } assert_eq!(facts("global")[1].2, ["eski", "a", "b"]); assert_eq!(facts("project").len(), 1); let _ = fs::remove_dir_all(d);
    }
    #[test]
    fn a_suggestion_says_what_it_is_and_where_it_goes() {
        let (d, s) = world(true); let is = |tool: &str, a: Value| { let p = s.store.place(&json!({ "tool": tool, "scope": a["scope"], "args": a })); ["what", "path", "reach", "other"].map(|k| text(&p[k])).join("|") };
        let note = |p: &str| is("memory_note_edit", json!({ "path": p, "edits": [{ "old": "a", "new": "b" }] })); assert_eq!(note(".\\ana//KURALLAR.md"), "Main rule|ana/KURALLAR.md|all|"); assert_eq!(note("projeler/P/Kurallar.md"), "Project rule|projeler/P/Kurallar.md|project|");
        assert_eq!(note("projeler/BASKA/Kurallar.md"), "Project rule|projeler/BASKA/Kurallar.md|other|BASKA"); assert_eq!(note("projeler/P/Kararlar.md"), "Note|projeler/P/Kararlar.md|project|"); assert_eq!(note("Ana/Hedef.md"), "Main note|Ana/Hedef.md|all|");
        assert_eq!(is("memory_note_edit", json!({ "path": "projeler/P/K.md", "edits": [{ "old": "a", "new": "" }] })), "Removal|projeler/P/K.md|project|"); assert_eq!(is("memory_learn", json!({ "title": "Yeni Ders" })), "Lesson|knowledge/dersler/yeni-ders.md|all|");
        assert_eq!(is("add_observations", json!({ "scope": "global", "observations": [{ "entityName": "user", "contents": ["x"] }] })), "Something about you|Ana/hafiza/user.md|all|"); assert_eq!(is("delete_entities", json!({ "entityNames": ["yapi"] })), "Removal|projeler/P/hafiza/yapi.md|project|");
        edit(&s, "projeler/P/Kararlar.md", "- Birinci karar burada", "- Birinci karar artık orada"); assert_eq!(s.store.candidates()[0]["place"]["what"], "Note"); let _ = fs::remove_dir_all(d);
    }
    #[test]
    fn a_write_that_cannot_be_listed_does_not_stay() {
        let (d, s) = world(true); fs::create_dir_all(d.join("ws/.dispatch/memory-undo.json/dolu")).unwrap(); let r = card(&s, "yeni"); assert_eq!(r["isError"], json!(true)); assert!(!d.join(CARD).exists()); let _ = fs::remove_dir_all(d);
    }
    // Only Windows keeps a file that is open from being put away.
    #[cfg(windows)]
    #[test]
    fn an_undo_that_fails_half_way_changes_nothing() {
        let (d, s) = world(true); let v = s.store.vault.as_ref().unwrap(); let (r, steps) = v.traced(vault::Trial { project: "P".into(), notes: false }, || { v.create_now("gorevler/bir.md", "# Bir\n")?; v.create_now("gorevler/iki.md", "# İki\n") }); r.unwrap(); let files = [d.join("kasa/gorevler/bir.md"), d.join("kasa/gorevler/iki.md")];
        // the note that is put away last is held open by another program
        use std::os::windows::fs::OpenOptionsExt; let lock = fs::OpenOptions::new().read(true).share_mode(1).open(&files[0]).unwrap();
        assert!(v.put_back(&steps, false).is_err()); assert!(files.iter().all(|f| f.exists())); drop(lock); v.put_back(&steps, false).unwrap(); assert!(files.iter().all(|f| !f.exists())); let _ = fs::remove_dir_all(d);
    }
    #[test]
    fn off_changes_nothing() {
        let (d, s) = world(false); edit(&s, "projeler/P/Kararlar.md", "- Birinci karar burada", "- Birinci karar burada\n- İkinci"); assert_eq!(waiting(&s), 1); assert!(s.store.quiet_writes().is_empty()); assert!(!d.join("ws/.dispatch/memory-undo.json").exists());
        let p = s.store.prompt_text("codex", "").unwrap(); assert!(p.ends_with("Memory writes are suggestions: the user sees each one in a popup and approves or skips it, so give every write a short note in the language the user writes in and save only what is worth asking about.")); let _ = fs::remove_dir_all(d);
    }
}
