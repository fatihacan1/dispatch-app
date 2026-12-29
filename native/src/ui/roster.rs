//! Agents: templates, teams and workflows. The list on the left, the chosen one in panels side by side on the right: as many columns as the window has room for.
//! All three share one editor: `draft` is the thing itself, and every text box writes to its own place in it.
use super::{enlist::{TOOLS, connected}, kit::*, overlay::{Ask, Confirm, select}, pages::provider_name, picker::{Changed, Choice, Picker, strings}};
use crate::{model::{Feed, Store}, motion::{self, Soft as _}, theme::t};
use gpui_kit::{component::input::{Input, InputEvent, InputState, Textarea, TextareaState}, prelude::FluentBuilder as _, *};
use serde_json::{Value, json};
use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}, rc::Rc};

#[derive(Clone)] enum Field { Line(Entity<InputState>), Block(Entity<TextareaState>) }
pub struct Roster {
    store: Entity<Store>, kind: usize, lists: [Vec<Value>; 3], draft: Value, saved: Value, fields: HashMap<String, Field>, at: String, search: Entity<InputState>, team_model: Entity<Picker>, picker: Entity<Picker>,
    shut: HashSet<String>, /* how tall each group of the list is when it is open */ tall: RefCell<HashMap<String, Rc<Cell<f32>>>>, /* the lines the instructions show */ rows: usize, health: HashMap<String, Value>, visible: Value, plans: Value, builtins: bool, installed: Value, status: String, error: String, shown: u64, _subs: Vec<Subscription>, _field_subs: Vec<Subscription>,
}
impl EventEmitter<Ask> for Roster {}
const CLIS: [&str; 8] = ["claude", "codex", "antigravity", "opencode", "qoder", "gemini", "copilot", "local"];
const LIST: [&str; 3] = ["templates:list", "teams:list", "workflows:list"];
const SAVE: [&str; 3] = ["templates:save", "teams:save", "workflows:save"];
const REMOVE: [&str; 3] = ["templates:delete", "teams:remove", "workflows:remove"];
fn g(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
fn scope_name(s: &str) -> &str { match s { "project" => "Project", "global" => "Global", "claude" => "Claude Code", "built-in" => "Built-in", s => s } }
fn plural(n: usize, one: &str) -> String { format!("{n} {one}{}", if n == 1 { "" } else { "s" }) }
fn is_boss(v: &Value) -> bool { v["extra"]["role"] == json!("boss") }
/// How teams address a member: small letters, digits and dashes.
pub fn handle(s: &str) -> String { let mut out = String::new(); let mut odd = false; for c in s.to_lowercase().chars() { if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' { out.push(c); odd = false; } else if !odd { out.push('-'); odd = true; } } out }
fn blank(kind: usize, boss: &str) -> Value {
    match kind {
        0 => json!({ "scope": "project", "name": "", "description": "", "provider": "claude", "model": "claude-opus-5-5", "effort": "", "permission": "", "body": "You are a focused specialist. Report back with dispatch send when you finish.", "extra": {} }),
        1 => json!({ "scope": "global", "name": "", "description": "", "boss": { "template": boss, "provider": "", "model": "", "notes": "" }, "members": [] }),
        _ => json!({ "scope": "project", "name": "", "description": "", "notes": "", "steps": [{ "template": "", "instruction": "" }] }),
    }
}
/// Fills in what a file leaves out, so every field has a place to write to.
pub fn whole(kind: usize, v: &Value) -> Value {
    fn over(base: &mut Value, v: &Value) { match (base, v) { (Value::Object(b), Value::Object(v)) => for (k, x) in v { if x.is_null() { continue } over(b.entry(k.clone()).or_insert(Value::Null), x) }, (b, v) => *b = v.clone() } }
    let mut d = blank(kind, ""); if kind == 0 { d["body"] = json!(""); d["model"] = json!(""); } if kind == 2 { d["steps"] = json!([]); } over(&mut d, v); d
}
/// A comma list inside `extra`: adds or removes one name, and drops the key when nothing is left.
pub fn flip(extra: &mut Value, key: &str, name: &str, sep: &str) {
    if !extra.is_object() { *extra = json!({}); }
    let mut l: Vec<String> = g(extra, key).split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if l.iter().any(|x| x == name) { l.retain(|x| x != name); } else { l.push(name.into()); }
    put(extra, key, &l.join(sep));
}
fn put(extra: &mut Value, key: &str, v: &str) { if !extra.is_object() { *extra = json!({}); } if let Some(o) = extra.as_object_mut() { if v.is_empty() { o.remove(key); } else { o.insert(key.into(), json!(v)); } } }
fn has(extra: &Value, key: &str, name: &str) -> bool { g(extra, key).split(',').any(|x| x.trim() == name) }

/// How many columns the panels stand in, and how many lines of instructions fill the window then.
fn shape(window: &Window) -> (usize, usize) {
    let s = window.viewport_size(); let (w, h) = (f32::from(s.width) - 420., f32::from(s.height)); let n = if w < 780. { 1 } else if w < 1360. { 2 } else { 3 };
    (n, ((h - if n == 3 { 306. } else { 562. }) / 18.).clamp(10., 44.) as usize)
}

impl Roster {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(crate::lang::literal("Search templates"))); let s2 = store.clone(); let picker = cx.new(|cx| Picker::new(s2, Choice::default(), window, cx).every()); let s3 = store.clone(); let team_model = cx.new(|cx| Picker::new(s3, Choice::default(), window, cx).slim());
        let subs = vec![cx.observe(&store, |_, _, cx| cx.notify()), cx.observe(&search, |_, _, cx| cx.notify()),
            cx.subscribe_in(&store, window, |s: &mut Self, _, e: &Feed, w, cx| if let Feed::Files(c) = e { let i = LIST.iter().position(|l| l.starts_with(c.trim_end_matches("-changed"))).unwrap_or(0); s.fetch(i, None, w, cx) }),
            cx.subscribe(&team_model, |s: &mut Self, p, _: &Changed, cx| { let c = p.read(cx).value.clone(); s.draft["boss"]["provider"] = json!(c.provider); s.draft["boss"]["model"] = json!(c.model); s.touched(cx); }),
            cx.subscribe(&picker, |s: &mut Self, p, _: &Changed, cx| { let c = p.read(cx).value.clone(); for (k, v) in [("provider", &c.provider), ("model", &c.model), ("effort", &c.effort), ("permission", &c.permission)] { s.draft[k] = json!(v); } put(&mut s.draft["extra"], "codex_fast", &c.speed); s.touched(cx); })];
        Self { store, kind: 0, lists: Default::default(), draft: blank(0, ""), saved: Value::Null, fields: HashMap::new(), at: String::new(), search, picker, team_model, shut: ["0built-in".to_string()].into(), tall: Default::default(), rows: 14, health: HashMap::new(), visible: json!(false), plans: Value::Null, builtins: true, installed: Value::Null, status: String::new(), error: String::new(), shown: 0, _subs: subs, _field_subs: vec![] }
    }
    fn ask(&self, channel: &'static str, args: Value, window: &mut Window, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, anyhow::Result<Value>, &mut Window, &mut Context<Self>) + 'static) {
        ask(&self.store, channel, args, window, cx, then)
    }
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for i in 0..3 { self.fetch(i, None, window, cx); } self.store.update(cx, |s, cx| s.load_page("connectors:list", cx));
        self.ask("mcp:status", json!([]), window, cx, |s, r, _, _| if let Ok(v) = r { s.installed = v; });
        self.ask("templates:visibility:get", json!([]), window, cx, |s, r, _, _| if let Ok(v) = r { s.visible = v; });
        self.ask("boss-providers:get", json!([]), window, cx, |s, r, w, cx| if let Ok(v) = r { s.plans = v; s.build(w, cx); });
    }
    /// Reads one list again, and opens `pick` (the file just saved) or, the first time, the active boss.
    fn fetch(&mut self, kind: usize, pick: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(LIST[kind], json!([]), window, cx, move |s, r, w, cx| match r {
            Err(e) => s.error = e.to_string(),
            Ok(v) => {
                s.lists[kind] = if kind == 0 { v["items"].as_array() } else { v.as_array() }.cloned().unwrap_or_default();
                if kind == 0 { s.store.update(cx, |s, cx| { s.learn(v); cx.notify(); }); }
                if kind != s.kind { return }
                let first = pick.is_none() && s.saved.is_null() && kind == 0;
                let found = match &pick { Some(f) => s.lists[kind].iter().find(|x| g(x, "file") == *f), None if first => { let l = &s.lists[0]; l.iter().find(|x| is_boss(x) && x["scope"] != json!("built-in")).or(l.iter().find(|x| is_boss(x))).or(l.first()) } None => None }.cloned();
                if let Some(x) = found { s.open(x, w, cx); }
            }
        });
    }
    fn dirty(&self) -> bool { !self.saved.is_null() && self.draft != self.saved }
    fn touched(&mut self, cx: &mut Context<Self>) { self.status.clear(); self.error.clear(); cx.notify(); }
    fn open(&mut self, v: Value, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = whole(self.kind, &v); self.saved = self.draft.clone(); self.status.clear(); self.error.clear(); self.shown += 1;
        if self.kind == 0 { let d = &self.draft; let c = Choice { provider: g(d, "provider"), model: g(d, "model"), effort: g(d, "effort"), permission: g(d, "permission"), speed: g(&d["extra"], "codex_fast") }; self.picker.update(cx, |p, cx| p.show(c, window, cx)); if is_boss(&self.draft) { self.check_health(window, cx); } }
        self.build(window, cx); cx.notify();
    }
    /// Unsaved changes are only thrown away after a yes.
    fn leave(&mut self, then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, window: &mut Window, cx: &mut Context<Self>) {
        if !self.dirty() { return then(self, window, cx) }
        let me = cx.entity().downgrade(); cx.emit(Ask::Confirm(Confirm { title: "Discard unsaved changes?".into(), text: String::new(), button: "Discard", danger: true, act: Rc::new(move |_, w, cx| { let _ = me.update(cx, |s, cx| then(s, w, cx)); }) }));
    }
    fn start_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(|s, w, cx| { let boss = s.lists[0].iter().find(|x| is_boss(x)).map(|x| g(x, "name")).unwrap_or_default(); let b = blank(s.kind, &boss); s.open(b, w, cx); if let Some(Field::Line(i)) = s.fields.get("/name") { i.update(cx, |i, cx| i.focus(w, cx)); } }, window, cx);
    }
    fn turn(&mut self, kind: usize, window: &mut Window, cx: &mut Context<Self>) {
        if kind == self.kind { return }
        self.leave(move |s, w, cx| { s.kind = kind; s.search.update(cx, |i, cx| i.set_value("", w, cx)); let first = s.lists[kind].first().cloned(); let boss = s.lists[0].iter().find(|x| is_boss(x)).map(|x| g(x, "name")).unwrap_or_default(); s.open(first.unwrap_or_else(|| blank(kind, &boss)), w, cx); }, window, cx);
    }
    fn check_health(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for p in CLIS { if self.health.contains_key(p) { continue } self.health.insert(p.into(), Value::Null); self.ask("providers:check", json!([p]), window, cx, move |s, r, _, cx| { let v = r.unwrap_or(json!({ "failed": true })); let word = if v["failed"] == json!(true) { "Status unknown" } else if v["installed"] != json!(true) { "Not installed" } else { match v["auth"].as_str().unwrap_or("") { "signed-in" => "Ready", "signed-out" => "Signed out", "error" => "Unavailable", _ => "Installed" } }; s.picker.update(cx, |k, cx| { k.health.insert(p.into(), word.into()); cx.notify(); }); s.health.insert(p.into(), v); }); }
    }
    /// One text box per place that holds text. Rebuilt when another item opens or a row comes or goes.
    fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rows = shape(window).1; let mut want: Vec<(String, &'static str, usize)> = vec![("/name".into(), ["reviewer", "Game studio", "Release"][self.kind], 0), ("/description".into(), ["When should the boss use this agent?", "What this team builds", "When should this workflow run?"][self.kind], 2)];
        match self.kind {
            0 => { want.push(("/body".into(), "", self.rows)); if is_boss(&self.draft) { for p in CLIS { want.push((format!("note:{p}"), "Usage note", 0)); } } }
            1 => { want.push(("/boss/notes".into(), "How this team works: who owns what, conventions, the definition of done.", 8)); for i in 0..self.draft["members"].as_array().map_or(0, Vec::len) { want.push((format!("/members/{i}/name"), "", 0)); } }
            _ => { want.push(("/notes".into(), "", 8)); for i in 0..self.draft["steps"].as_array().map_or(0, Vec::len) { want.push((format!("/steps/{i}/instruction"), "What happens in this step", 2)); } }
        }
        self.fields.clear(); self._field_subs.clear();
        for (at, hint, rows) in want {
            let text = match at.strip_prefix("note:") { Some(p) => g(&self.plans[p], "note"), None => self.draft.pointer(&at).and_then(|v| v.as_str()).unwrap_or("").to_string() }; let key = at.clone();
            if rows == 0 {
                let e = cx.new(|cx| { let mut i = InputState::new(window, cx).placeholder(tr(hint)); i.set_value(text, window, cx); i });
                self._field_subs.push(cx.subscribe_in(&e, window, move |s: &mut Self, i, e: &InputEvent, w, cx| s.typed(&key, e, i.read(cx).value().to_string(), w, cx))); self.fields.insert(at, Field::Line(e));
            } else {
                let e = cx.new(|cx| { let mut i = TextareaState::new(window, cx).auto_grow(rows, if at == "/body" { rows } else { rows.max(4) + 8 }).placeholder(tr(hint)); i.set_value(text, window, cx); i });
                self._field_subs.push(cx.subscribe_in(&e, window, move |s: &mut Self, i, e: &InputEvent, w, cx| s.typed(&key, e, i.read(cx).value().to_string(), w, cx))); self.fields.insert(at, Field::Block(e));
            }
        }
    }
    fn typed(&mut self, at: &str, e: &InputEvent, text: String, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            InputEvent::Focus => { self.at = at.into(); cx.notify(); }
            InputEvent::Blur => {
                if self.at == at { self.at.clear(); }
                if let Some(p) = at.strip_prefix("note:") { if g(&self.plans[p], "note") != text { self.plan(p, "note", json!(text), window, cx); } }
                else if at.starts_with("/members/") && let Some(Field::Line(i)) = self.fields.get(at) { let clean = handle(&text); if clean != text { i.update(cx, |i, cx| i.set_value(clean, window, cx)); } }
                cx.notify();
            }
            InputEvent::Change => { if at.starts_with("note:") { return } let text = if at.starts_with("/members/") { handle(&text) } else if at == "/description" { text.replace('\n', " ") } else { text }; if let Some(x) = self.draft.pointer_mut(at) && *x != json!(text) { *x = json!(text); self.touched(cx); } }
            _ => {}
        }
    }
    fn plan(&mut self, p: &str, key: &str, v: Value, window: &mut Window, cx: &mut Context<Self>) {
        if !self.plans.is_object() { return } if !self.plans[p].is_object() { self.plans[p] = json!({ "enabled": true, "plan": "unknown", "note": "" }); } self.plans[p][key] = v; let all = self.plans.clone();
        self.ask("boss-providers:set", json!([all]), window, cx, |s, r, _, _| match r { Ok(_) => s.status = "Provider settings saved. Restart the boss to update its instructions.".into(), Err(e) => s.error = e.to_string() });
    }
    fn see(&mut self, file: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut l = if self.visible.is_array() { strings(&self.visible) } else { self.lists[0].iter().filter(|x| !is_boss(x)).map(|x| g(x, "file")).filter(|f| !f.is_empty()).collect() };
        if l.contains(&file) { l.retain(|x| *x != file); } else { l.push(file); } let old = std::mem::replace(&mut self.visible, json!(l)); let now = self.visible.clone();
        self.ask("templates:visibility:set", json!([now]), window, cx, move |s, r, _, _| match r { Ok(_) => s.status = "Boss visibility saved. Restart the boss to update its catalogue.".into(), Err(e) => { s.visible = old; s.error = e.to_string(); } });
    }
    fn ready(&self) -> bool { !g(&self.draft, "name").trim().is_empty() && (self.kind != 1 || !g(&self.draft["boss"], "template").is_empty()) }
    pub fn save(&mut self, reload: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() { return } let kind = self.kind; let mut v = self.draft.clone();
        if v["readonly"] == json!(true) { v["scope"] = json!("project"); v["readonly"] = json!(false); if let Some(o) = v.as_object_mut() { o.remove("file"); } }
        self.ask(SAVE[kind], json!([v]), window, cx, move |s, r, w, cx| match r {
            Err(e) => s.error = e.to_string(),
            Ok(f) => {
                let file = f.as_str().unwrap_or("").to_string(); let says = match kind { 0 => "Saved.".to_string(), 1 => "Team saved.".into(), _ => "Workflow saved.".into() };
                s.ask(LIST[kind], json!([]), w, cx, move |s, r, w, cx| {
                    let Ok(v) = r else { return }; let list = if kind == 0 { v["items"].as_array() } else { v.as_array() }.cloned().unwrap_or_default(); let x = list.iter().find(|x| g(x, "file") == file).cloned(); s.lists[kind] = list;
                    if kind == 0 { s.store.update(cx, |s, cx| { s.learn(v); cx.notify(); }); }
                    if kind == s.kind && let Some(x) = x.clone() { s.open(x, w, cx); } s.status = says;
                    if reload && let Some(x) = x { s.ask("boss:change", json!([x]), w, cx, |s, r, _, cx| match r { Ok(_) => { s.status = "Saved and boss reloaded with a new chat.".into(); s.store.update(cx, |s, cx| { s.selected = "boss".into(); s.reopen(cx); }); cx.emit(Ask::Go("chat")); } Err(e) => s.error = format!("Template was saved, but the boss could not be reloaded: {e}") }); }
                });
            }
        });
    }
    fn remove(&mut self, cx: &mut Context<Self>) {
        let kind = self.kind; let file = g(&self.draft, "file"); let name = g(&self.draft, "name"); let me = cx.entity().downgrade();
        let (title, text, button) = match kind { 0 => ("Delete template?".to_string(), format!("{name}.md will be deleted."), "Delete template"), 1 => (format!("Delete {name}?"), "The team is removed. Its agent templates stay.".into(), "Delete team"), _ => (format!("Delete {name}?"), "The workflow file is removed. Templates that list it simply skip it.".into(), "Delete workflow") };
        cx.emit(Ask::Confirm(Confirm { title, text, button, danger: true, act: Rc::new(move |_, w, cx| { let file = file.clone(); let _ = me.update(cx, |s, cx| s.ask(REMOVE[kind], json!([file]), w, cx, move |s, r, w, cx| match r { Ok(_) => { let b = blank(kind, ""); s.open(b, w, cx); s.fetch(kind, None, w, cx); s.status = "Deleted.".into(); } Err(e) => s.error = e.to_string() })); }) }));
    }
    fn run(&mut self, cx: &mut Context<Self>) { let name = g(&self.saved, "name"); self.store.update(cx, |s, cx| s.say("boss".into(), format!("Run workflow {name}"), cx)); self.status = "Sent to the boss.".into(); cx.notify(); }

    fn text(&self, at: &str, cx: &App) -> AnyElement {
        let th = t(cx); let on = self.at == at; let d = div().w_full().px(px(4.)).rounded(px(12.)).bg(if on { th.text.opacity(0.115) } else { well_bg(cx) }).text_size(px(13.)).font_weight(FontWeight::MEDIUM);
        match self.fields.get(at) { Some(Field::Line(e)) => d.h(px(34.)).flex().items_center().child(Input::new(e).appearance(false).bordered(false)), Some(Field::Block(e)) if at == "/description" => d.py(px(2.)).font_weight(FontWeight::NORMAL).line_height(relative(1.5)).child(Textarea::new(e).appearance(false).bordered(false)), Some(Field::Block(e)) => d.py(px(2.)).font_weight(FontWeight::NORMAL).font_family(th.fonts.mono.clone()).text_size(px(12.5)).child(Textarea::new(e).appearance(false).bordered(false)), None => d.h(px(34.)) }.into_any_element()
    }
    fn field(&self, label: &'static str, control: AnyElement, cx: &App) -> Div { col().flex_1().min_w_0().gap(px(6.)).child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t(cx).text_2).child(tr(label))).child(control) }
    /// A panel of the form. While one writes in it, the names of the others step back.
    fn section(&self, n: usize, title: &str, help: &str, owns: &[&str], body: impl IntoElement, cx: &App) -> AnyElement { self.panel(n, title, help, owns, None, body, cx) }
    fn panel(&self, n: usize, title: &str, help: &str, owns: &[&str], aside: Option<AnyElement>, body: impl IntoElement, cx: &App) -> AnyElement {
        let th = t(cx); let on = !self.at.is_empty() && owns.iter().any(|o| self.at.starts_with(o)); let dim = !self.at.is_empty() && !on;
        let head = row().items_start().gap(px(12.)).child(col().flex_1().min_w_0().child(display(title.to_string(), 19., cx).text_color(if dim { th.text_3 } else { th.text })).child(div().mt(px(3.)).text_size(px(12.5)).line_height(relative(1.45)).text_color(th.text_3).child(tr(help.to_string())))).children(aside);
        motion::rise(col().w_full().px(px(18.)).pt(px(16.)).pb(px(18.)).gap(px(14.)).rounded(px(18.)).bg(th.raised).child(head).child(body), ("sec", self.shown * 10 + n as u64), 12., 45 * (n as u64 - 1).min(4), cx).into_any_element()
    }
    /// Something to tick. Two of them stand side by side where there is room.
    fn option(&self, id: &str, art: Option<AnyElement>, name: String, note: String, on: bool, act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let hover = th.hover; let bare = note.is_empty();
        row().id(SharedString::from(format!("{id}-{name}"))).control(name.clone()).min_w_0().gap(px(10.)).px(px(10.)).py(px(7.)).rounded(px(12.)).cursor_pointer().soft(hover).when(!bare, |d| d.items_start()).child(div().when(!bare, |d| d.mt(px(1.5))).child(checkbox(on, cx))).children(art)
            .child(col().flex_1().min_w_0().child(div().truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(name)).when(!bare, |d| d.child(div().line_clamp(2).text_ellipsis().text_size(px(12.)).line_height(relative(1.4)).text_color(th.text_3).child(note))))
            .on_click(cx.listener(move |s, _, w, cx| { act(s, w, cx); s.touched(cx); })).into_any_element()
    }
    fn pairs(rows: Vec<AnyElement>) -> Div { div().mx(px(-10.)).grid().grid_cols(2).gap_x(px(4.)).gap_y(px(2.)).children(rows) }
    fn scopes(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut o = vec![("project".to_string(), "This workspace".to_string()), ("global".into(), "All workspaces".into())]; if self.kind == 1 { o.reverse(); } if self.draft["scope"] == json!("claude") { o.push(("claude".into(), "Claude Code agents".into())); }
        let now = if self.draft["readonly"] == json!(true) { "project".into() } else { g(&self.draft, "scope") }; select("ro-scope", "Saved in", now, o, None, |s: &mut Self, v, _, cx| { s.draft["scope"] = json!(v); s.touched(cx); }, cx)
    }
    fn agent_form(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = t(cx); let boss = is_boss(&self.draft); let extra = self.draft["extra"].clone(); let mut out = vec![];
        let fixed = self.draft["readonly"] == json!(true) || (!g(&self.saved, "file").is_empty() && is_boss(&self.saved));
        let role = if fixed { None } else { Some(select("ro-role", "Template type", if boss { "boss".into() } else { "agent".into() }, vec![("agent".into(), "Agent".into()), ("boss".into(), "Boss".into())], None, |s: &mut Self, v, w, cx| { s.draft["extra"]["role"] = json!(v); if v == "boss" { s.check_health(w, cx); } s.build(w, cx); s.touched(cx); }, cx)) };
        let scope = self.scopes(cx);
        // What it is stands under its name already; it is only asked while it can still be chosen.
        let id = col().gap(px(14.)).child(div().flex().gap(px(12.)).child(self.field("Name", self.text("/name", cx), cx)).children(role.map(|r| self.field("Template type", r, cx))).child(self.field("Saved in", scope, cx))).child(self.field("Description", self.text("/description", cx), cx));
        out.push(self.section(1, "Identity", "How this template is named and when the boss should pick it.", &["/name", "/description"], id, cx));
        out.push(self.section(2, "Model", "Which CLI runs this agent and with which model.", &[], self.picker.clone(), cx));
        out.push(self.section(3, "Instructions", "The role prompt the agent starts with.", &["/body"], self.text("/body", cx), cx));
        // Only what is out of order is said: that a tool is installed is what one expects.
        let tools: Vec<AnyElement> = TOOLS.iter().map(|(id, name, note)| { let note = match self.installed[*id].as_bool() { Some(false) => "Not installed", _ => note }; self.option("tool", None, (*name).into(), tr(note).to_string(), has(&extra, "dispatch_mcp", id), move |s, _, _| flip(&mut s.draft["extra"], "dispatch_mcp", id, ","), cx) }).collect();
        let auto = extra["dispatch_approve"] == json!("auto");
        let approve = row().gap(px(14.)).pt(px(14.)).border_t_1().border_color(th.line).child(col().flex_1().min_w_0().child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(tr("Auto-approve commands"))).child(div().text_size(px(12.)).line_height(relative(1.4)).text_color(th.text_3).child(tr("The agent runs commands and edits files without stopping for a yes/no in its terminal."))))
            .child(switch("ro-approve", "Auto-approve commands", auto, cx).on_click(cx.listener(move |s, _, _, cx| { put(&mut s.draft["extra"], "dispatch_approve", if auto { "" } else { "auto" }); s.touched(cx); })));
        out.push(self.section(4, "Tools", "MCP servers available after the agent starts. Supported with Claude, Codex and OpenCode.", &[], col().gap(px(12.)).child(Self::pairs(tools)).child(approve), cx));
        if !boss { let apps = self.apps(&extra, cx); out.push(self.section(5, "Connected apps", "Apps from Extensions, Connectors that this agent can use. All by default; limit it when an agent should not touch some of them.", &[], apps, cx)); let w = self.follows(&extra, cx); out.push(self.section(6, "Workflows", "Saved workflows this agent follows. Their steps are added to its role prompt when it starts.", &[], w, cx)); return out }
        let show = self.builtins; let toggle = pill("ro-builtins", "Built-in", show, cx).on_click(cx.listener(|s, _, _, cx| { s.builtins = !s.builtins; cx.notify(); })).into_any_element();
        let seen: Vec<Value> = self.lists[0].iter().filter(|x| !is_boss(x) && (show || x["scope"] != json!("built-in"))).cloned().collect();
        let seen: Vec<AnyElement> = seen.into_iter().map(|x| { let f = g(&x, "file"); let on = !self.visible.is_array() || strings(&self.visible).contains(&f); self.option(&format!("see-{f}"), Some(provider(&g(&x, "provider"), 16.).into_any_element()), g(&x, "name"), String::new(), on, move |s, w, cx| s.see(f.clone(), w, cx), cx) }).collect();
        out.push(self.panel(5, "Agents visible to boss", "Agents this boss can enlist. Project setting, applies after the boss restarts.", &[], Some(toggle), Self::pairs(seen), cx));
        let rows: Vec<AnyElement> = CLIS.iter().enumerate().map(|(i, p)| {
            let on = self.plans[*p]["enabled"] != json!(false); let plan = if g(&self.plans[*p], "plan").is_empty() { "unknown".into() } else { g(&self.plans[*p], "plan") }; let h = self.health.get(*p).cloned().unwrap_or_default();
            let state = if h.is_null() { "Checking…" } else if h["failed"] == json!(true) { "Status unknown" } else if h["installed"] != json!(true) { "Not installed" } else { match h["auth"].as_str().unwrap_or("") { "signed-in" => "Ready", "signed-out" => "Signed out", "error" => "Unavailable", _ => "Installed" } };
            let pick = select(("ro-plan", i), format!("{} plan", provider_name(p)), plan, vec![("unknown".into(), "Not set".into()), ("free".into(), "Free tier".into()), ("paid".into(), "Paid".into())], Some(136.), move |s: &mut Self, v, w, cx| s.plan(p, "plan", json!(v), w, cx), cx);
            row().gap(px(8.)).child(row().id(("ro-use", i)).control(provider_name(p)).w(px(150.)).flex_none().gap(px(10.)).cursor_pointer().child(checkbox(on, cx)).child(provider(p, 18.)).child(col().min_w_0().child(div().truncate().text_size(px(13.)).line_height(relative(1.3)).font_weight(FontWeight::SEMIBOLD).child(provider_name(p))).when(state != "Ready", |d| d.child(div().truncate().text_size(px(11.5)).line_height(relative(1.3)).text_color(th.text_3).child(tr(state))))).on_click(cx.listener(move |s, _, w, cx| s.plan(p, "enabled", json!(!on), w, cx)))).child(pick).child(div().flex_1().min_w_0().child(self.text(&format!("note:{p}"), cx))).into_any_element() }).collect();
        out.push(self.section(6, "Providers available to boss", "CLIs the boss may use for new agents, with plan and notes. Applies after restart.", &["note:"], col().gap(px(8.)).children(rows), cx)); out
    }
    fn apps(&self, extra: &Value, cx: &mut Context<Self>) -> Div {
        let th = t(cx); let now = g(extra, "dispatch_apps"); let at = match now.as_str() { "" | "all" => 0usize, "none" => 2, _ => 1 }; let conns = connected(self.store.read(cx)); let all = conns.iter().map(|c| c.0.clone()).collect::<Vec<_>>().join(",");
        let seg = row().relative().w(px(318.)).h(px(34.)).p(px(3.)).rounded_full().bg(th.bg).child(motion::glide_x(div().top(px(4.)).h(px(26.)).rounded_full().bg(th.text), "ro-apps", 3. + 104. * at as f32, 104., cx))
            .children(["All apps", "Only these", "None"].into_iter().enumerate().map(|(i, n)| { let all = all.clone(); row().id(("ro-app", i)).control(n).relative().w(px(104.)).h(px(26.)).justify_center().rounded_full().cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(if at == i { th.bg } else { th.text_3 }).child(n).on_click(cx.listener(move |s, _, _, cx| { if at == i { return } put(&mut s.draft["extra"], "dispatch_apps", match i { 0 => "", 2 => "none", _ => if all.is_empty() { "none" } else { &all } }); s.touched(cx); })) }));
        let rows: Vec<AnyElement> = if at == 1 { conns.into_iter().map(|(id, n)| { let on = has(extra, "dispatch_apps", &id); self.option("app", None, n, String::new(), on, move |s, _, _| { flip(&mut s.draft["extra"], "dispatch_apps", &id, ","); if g(&s.draft["extra"], "dispatch_apps").is_empty() { put(&mut s.draft["extra"], "dispatch_apps", "none"); } }, cx) }).collect() } else { vec![] };
        col().gap(px(6.)).child(seg).when(all.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(th.text_3).child(crate::lang::literal("No apps are connected yet. Connect them under Extensions, Connectors.")))).when(!rows.is_empty(), |d| d.child(Self::pairs(rows)))
    }
    fn follows(&self, extra: &Value, cx: &mut Context<Self>) -> Div {
        let mut names: Vec<(String, String)> = self.lists[2].iter().map(|w| (g(w, "name"), if g(w, "description").is_empty() { scope_name(&g(w, "scope")).to_string() } else { g(w, "description") })).collect();
        for x in g(extra, "workflows").split(',').map(str::trim).filter(|x| !x.is_empty()) { if !names.iter().any(|n| n.0 == x) { names.push((x.into(), "Not found".into())); } }
        if names.is_empty() { return div().text_size(px(12.5)).text_color(t(cx).text_3).child(crate::lang::literal("No workflows yet. Create one in the Workflows tab.")) }
        Self::pairs(names.into_iter().map(|(n, note)| { let on = has(extra, "workflows", &n); let n2 = n.clone(); self.option("flow", None, n, note, on, move |s, _, _| flip(&mut s.draft["extra"], "workflows", &n2, ", "), cx) }).collect())
    }
    fn agents(&self) -> Vec<Value> { self.lists[0].iter().filter(|x| !is_boss(x)).cloned().collect() }
    fn small(&self, id: ElementId, name: &str, label: String, off: bool, act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let h = th.hover; let d = row().id(id).control(label).size(px(30.)).flex_none().justify_center().rounded_full().child(icon(name, 15., if off { th.line_strong } else { th.text_2 }));
        if off { d.into_any_element() } else { d.cursor_pointer().soft(h).on_click(cx.listener(move |s, _, w, cx| act(s, w, cx))).into_any_element() }
    }
    fn adder(&self, label: &'static str, off: bool, act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let (h, hi) = (th.hover, th.text); let d = row().id("ro-add").control(label).h(px(34.)).px(px(12.)).gap(px(6.)).rounded_full().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(if off { th.text_3 } else { th.text_2 }).child(icon("plus", 14., th.text_2)).child(tr(label));
        row().child(if off { d } else { d.cursor_pointer().soft(h).hover(move |s| s.text_color(hi)).on_click(cx.listener(move |s, _, w, cx| { act(s, w, cx); s.build(w, cx); s.touched(cx); })) }).into_any_element()
    }
    fn team_form(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let scope = self.scopes(cx); let d = self.draft.clone(); let boss = &d["boss"]; let bosses: Vec<Value> = self.lists[0].iter().filter(|x| is_boss(x)).cloned().collect(); let tpl = bosses.iter().find(|x| x["name"] == boss["template"]).cloned().unwrap_or_default();
        let own = g(&tpl, "provider"); let p = [g(boss, "provider"), own.clone(), "claude".into()].into_iter().find(|x| !x.is_empty()).unwrap_or_default(); let models = strings(&self.store.read(cx).templates["models"][&p]); let mut list: Vec<String> = vec![]; for m in std::iter::once(g(boss, "model")).chain((p == own).then(|| g(&tpl, "model"))).chain(models) { if !m.is_empty() && !list.contains(&m) { list.push(m); } } if list.is_empty() { list.push("default".into()); } let model = [g(boss, "model"), g(&tpl, "model")].into_iter().find(|x| !x.is_empty()).unwrap_or_else(|| super::picker::usual(&p, &list).unwrap_or_default());
        let id = col().gap(px(14.)).child(div().flex().gap(px(14.)).child(self.field("Name", self.text("/name", cx), cx)).child(self.field("Saved in", scope, cx))).child(self.field("Description", self.text("/description", cx), cx));
        let pick = select("ro-boss", "Boss template", g(boss, "template"), bosses.iter().map(|b| (g(b, "name"), g(b, "name"))).collect(), None, |s: &mut Self, v, _, cx| { s.draft["boss"]["template"] = json!(v); s.draft["boss"]["provider"] = json!(""); s.draft["boss"]["model"] = json!(""); s.touched(cx); }, cx);
        let t2 = tpl.clone(); let edit = self.small("ro-edit".into(), "pencil", "Edit boss template".into(), tpl.is_null(), move |_, w, cx| { let t = t2.clone(); cx.spawn_in(w, async move |this, cx| { let _ = this.update_in(cx, |s, w, cx| s.leave(move |s, w, cx| { s.kind = 0; s.open(t.clone(), w, cx); }, w, cx)); }).detach(); }, cx);
        self.team_model.update(cx, |x, cx| x.follow(&p, &model, "", cx));
        let lead = col().gap(px(14.)).child(div().flex().gap(px(14.)).child(self.field("Boss template", row().gap(px(6.)).child(div().flex_1().min_w_0().child(pick)).child(edit).into_any_element(), cx))).child(self.field("Model", self.team_model.clone().into_any_element(), cx)).child(self.field("Notes for the boss", self.text("/boss/notes", cx), cx));
        let agents = self.agents(); let options: Vec<(String, String)> = agents.iter().map(|a| { let n = g(a, "name"); (n.clone(), n) }).collect();
        let rows: Vec<AnyElement> = d["members"].as_array().into_iter().flatten().enumerate().map(|(i, m)| { let now = g(m, "template"); let who = agents.iter().find(|a| g(a, "name") == now).map(|a| g(a, "provider")); let mut o = options.clone(); if who.is_none() { o.insert(0, (now.clone(), format!("{now} (saved copy)"))); }
            let pick = select(("ro-mem", i), format!("Member {} template", i + 1), now, o, None, move |s: &mut Self, v, _, cx| { s.draft["members"][i]["template"] = json!(v); s.touched(cx); }, cx);
            row().gap(px(8.)).child(provider(who.as_deref().unwrap_or("claude"), 18.)).child(div().flex_1().min_w_0().child(self.text(&format!("/members/{i}/name"), cx))).child(div().flex_1().min_w_0().child(pick)).child(self.small(("ro-mem-x", i).into(), "x", format!("Remove {}", g(m, "name")), false, move |s, w, cx| { if let Some(l) = s.draft["members"].as_array_mut() { l.remove(i); } s.build(w, cx); s.touched(cx); }, cx)).into_any_element() }).collect();
        let add = self.adder("Add member", agents.is_empty(), |s, _, _| { let Some(a) = s.agents().first().cloned() else { return }; let base = handle(&g(&a, "name")); let taken: Vec<String> = s.draft["members"].as_array().into_iter().flatten().map(|m| g(m, "name")).collect(); let name = std::iter::once(base.clone()).chain((2..).map(|i| format!("{base}-{i}"))).find(|n| !taken.contains(n)).unwrap_or(base); if let Some(l) = s.draft["members"].as_array_mut() { l.push(json!({ "name": name, "template": a["name"] })); } }, cx);
        vec![self.section(1, "Identity", "Pick this team when you start a new operation.", &["/name", "/description"], id, cx), self.section(2, "Boss", "Leads this team. Model and notes apply only when the boss runs with this team.", &["/boss"], lead, cx), self.section(3, "Members", "Started with the boss. Each name is how the boss addresses the agent.", &["/members"], col().gap(px(6.)).children(rows).child(add), cx)]
    }
    fn flow_form(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let th = t(cx); let scope = self.scopes(cx); let d = self.draft.clone(); let agents: Vec<String> = self.agents().iter().map(|a| g(a, "name")).collect(); let n = d["steps"].as_array().map_or(0, Vec::len);
        let id = col().gap(px(14.)).child(div().flex().gap(px(14.)).child(self.field("Name", self.text("/name", cx), cx)).child(self.field("Saved in", scope, cx))).child(self.field("Description", self.text("/description", cx), cx));
        let rows: Vec<AnyElement> = d["steps"].as_array().into_iter().flatten().enumerate().map(|(i, x)| { let now = g(x, "template"); let mut o = vec![(String::new(), "Any agent".to_string())]; if !now.is_empty() && !agents.contains(&now) { o.push((now.clone(), format!("{now} (not found)"))); } o.extend(agents.iter().map(|a| (a.clone(), a.clone())));
            let pick = select(("ro-step", i), format!("Step {} agent template", i + 1), now, o, Some(180.), move |s: &mut Self, v, _, cx| { s.draft["steps"][i]["template"] = json!(v); s.touched(cx); }, cx);
            let shift = move |by: isize| move |s: &mut Self, w: &mut Window, cx: &mut Context<Self>| { if let Some(l) = s.draft["steps"].as_array_mut() { l.swap(i, (i as isize + by) as usize); } s.build(w, cx); s.touched(cx); };
            div().flex().items_start().gap(px(8.)).child(mono(format!("{}.", i + 1), 12.5, cx).w(px(22.)).flex_none().pt(px(8.)).text_align(TextAlign::Right).text_color(th.text_3)).child(pick).child(div().flex_1().min_w_0().child(self.text(&format!("/steps/{i}/instruction"), cx)))
                .child(row().flex_none().child(self.small(("ro-up", i).into(), "arrow-up", format!("Move step {} up", i + 1), i == 0, shift(-1), cx)).child(self.small(("ro-down", i).into(), "arrow-down", format!("Move step {} down", i + 1), i + 1 == n, shift(1), cx)).child(self.small(("ro-cut", i).into(), "x", format!("Remove step {}", i + 1), false, move |s, w, cx| { if let Some(l) = s.draft["steps"].as_array_mut() { l.remove(i); } s.build(w, cx); s.touched(cx); }, cx))).into_any_element() }).collect();
        let add = self.adder("Add step", false, |s, _, _| if let Some(l) = s.draft["steps"].as_array_mut() { l.push(json!({ "template": "", "instruction": "" })); }, cx);
        vec![self.section(1, "Identity", "The boss sees the name and description in its catalogue.", &["/name", "/description"], id, cx), self.section(2, "Steps", "Followed in order. Pick an agent template for a step, or leave it open for the lead to decide.", &["/steps"], col().gap(px(6.)).children(rows).child(add), cx), self.section(3, "Notes", "Optional text shown before the steps.", &["/notes"], self.text("/notes", cx), cx)]
    }
    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let hover = th.hover; let hi = th.text; let kind = self.kind; let q = self.search.read(cx).value().trim().to_lowercase(); let items = &self.lists[kind];
        let fits = |x: &&Value| q.is_empty() || ["name", "description", "model", "provider"].iter().any(|k| g(x, k).to_lowercase().contains(&q));
        let of = |s: &str| items.iter().filter(|x| g(x, "scope") == s && (kind != 0 || !is_boss(x))).filter(fits).cloned().collect::<Vec<_>>();
        let groups: Vec<(&str, &str, Vec<Value>)> = match kind { 0 => vec![("boss", "Boss", items.iter().filter(|x| is_boss(x)).filter(fits).cloned().collect()), ("project", "Project", of("project")), ("global", "Global", of("global")), ("claude", "Claude Code", of("claude")), ("built-in", "Built-in", of("built-in"))], 1 => vec![("global", "All workspaces", of("global")), ("project", "This workspace", of("project"))], _ => vec![("project", "This workspace", of("project")), ("global", "All workspaces", of("global"))] }.into_iter().filter(|x| !x.2.is_empty()).collect();
        let tab = 75.33; let tabs = div().relative().p(px(3.)).rounded_full().bg(th.surface).child(motion::glide_x(div().top(px(3.)).h(px(26.)).rounded_full().bg(th.selected), "ro-tabs", 3. + tab * kind as f32, tab, cx)).child(row().relative().children(["Agents", "Teams", "Workflows"].into_iter().enumerate().map(|(i, n)| row().id(("ro-tab", i)).control(n).w(px(tab)).h(px(26.)).justify_center().cursor_pointer().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(if i == kind { th.text } else { th.text_3 }).hover(move |s| s.text_color(hi)).child(tr(n)).on_click(cx.listener(move |s, _, w, cx| s.turn(i, w, cx))))));
        let new = match kind { 0 => row().gap(px(8.)).child(row().h(px(32.)).flex_1().min_w_0().pl(px(10.)).rounded(px(12.)).bg(well_bg(cx)).text_size(px(13.)).child(icon("search", 14., th.text_3)).child(div().flex_1().min_w_0().child(Input::new(&self.search).appearance(false).bordered(false)))).child(row().id("ro-new").control("New template").size(px(30.)).flex_none().justify_center().rounded_full().bg(well_bg(cx)).cursor_pointer().soft(hover).child(icon("plus", 14., th.text)).on_click(cx.listener(|s, _, w, cx| s.start_new(w, cx)))).into_any_element(),
            k => { let n = if k == 1 { "New team" } else { "New workflow" }; row().id("ro-new").control(n).h(px(32.)).px(px(10.)).gap(px(6.)).rounded(px(12.)).cursor_pointer().soft(hover).text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(icon("plus", 14., th.text)).child(n).on_click(cx.listener(|s, _, w, cx| s.start_new(w, cx))).into_any_element() } };
        let none = match kind { 0 => "No matching templates.", 1 => "No teams yet. A team is a boss plus the agents it starts with, ready in any folder with one click.", _ => "No workflows yet. A workflow is a saved playbook of steps the boss follows, like review, test, release." }; let file = g(&self.draft, "file");
        let active = self.store.read(cx).agents.iter().find(|a| a.name == "boss").map(|a| (a.provider.clone(), a.model.clone()));
        let blocks = groups.iter().enumerate().map(|(n, (scope, name, list))| {
            let key = format!("{kind}{scope}"); let open = !q.is_empty() || !self.shut.contains(&key); let k2 = key.clone(); let more = th.text_2;
            let head = row().id(("ro-group", n)).control(name.to_string()).h(px(28.)).px(px(8.)).mt(px(6.)).gap(px(4.)).rounded(px(10.)).cursor_pointer().text_color(th.text_3).hover(move |s| s.text_color(more)).child(div().flex_1().text_size(px(11.)).font_weight(FontWeight::MEDIUM).child(crate::lang::heading(*name))).child(mono(list.len().to_string(), 11., cx)).child(icon("chevron-down", 14., th.text_3).with_spring((SharedString::from(format!("ro-turn-{key}")), 9usize), SpringAnimation::new(motion::spring(cx)).to(if open { 0f32 } else { -90f32 }), |e, v| e.with_transformation(Transformation::rotate(radians(v.to_radians()))))).on_click(cx.listener(move |s, _, _, cx| { if !s.shut.remove(&k2) { s.shut.insert(k2.clone()); } cx.notify(); }));
            let rows = list.iter().enumerate().map(|(i, x)| { let on = !file.is_empty() && g(x, "file") == file; let x2 = x.clone();
                let mut tail = None; let note = match kind { 0 => { let m = if g(x, "model").is_empty() { "default".into() } else { g(x, "model") }; if *scope == "boss" { let now = active == Some((g(x, "provider"), m.clone())); tail = Some(if now { "Active".to_string() } else { scope_name(&g(x, "scope")).to_string() }); } m } 1 => format!("Boss + {}", plural(x["members"].as_array().map_or(0, Vec::len), "agent")), _ => plural(x["steps"].as_array().map_or(0, Vec::len), "step") };
                let art = match kind { 0 => provider(&g(x, "provider"), 18.).into_any_element(), 1 => row().flex_none().gap(px(4.)).children(std::iter::once(&x["boss"]).chain(x["members"].as_array().into_iter().flatten()).take(3).enumerate().map(|(j, m)| { let p = if g(m, "provider").is_empty() { self.lists[0].iter().find(|t| t["name"] == m["template"]).map(|t| g(t, "provider")).unwrap_or_else(|| "claude".into()) } else { g(m, "provider") }; let _ = j; provider(&p, 16.) }).collect::<Vec<_>>()).into_any_element(), _ => div().into_any_element() };
                let r = row().id(("ro-item", n * 1000 + i)).control(g(x, "name")).w_full().min_h(px(38.)).px(px(10.)).py(px(3.)).gap(px(10.)).rounded(px(12.)).cursor_pointer().when(on, |d| d.bg(th.selected)).when(!on, |d| d.soft(hover)).child(art).child(col().flex_1().min_w_0().child(div().truncate().text_size(px(13.)).line_height(relative(1.3)).font_weight(FontWeight::SEMIBOLD).child(g(x, "name"))).child(div().truncate().text_size(px(12.)).line_height(relative(1.35)).text_color(th.text_3).child(note))).when_some(tail, |d, x| d.child(div().flex_none().text_size(px(11.5)).text_color(if x == "Active" { th.text } else { th.text_3 }).child(tr(x)))).on_click(cx.listener(move |s, _, w, cx| { let x = x2.clone(); s.leave(move |s, w, cx| s.open(x.clone(), w, cx), w, cx) }));
                motion::rise(r, SharedString::from(format!("ro-in-{key}-{i}")), 6., 18 * i.min(12) as u64, cx) }).collect::<Vec<_>>();
            let full = self.tall.borrow_mut().entry(key.clone()).or_default().clone(); col().child(head).child(motion::unfold(SharedString::from(format!("ro-fold-{key}")), open, 0., full, col().children(rows).into_any_element())) }).collect::<Vec<_>>();
        col().relative().overflow_hidden().w(px(248.)).flex_none().my(px(12.)).ml(px(12.)).px(px(8.)).py(px(12.)).gap(px(10.)).rounded(px(18.)).bg(th.raised).child(div().absolute().right(px(-8.)).bottom(px(-10.)).child(img("rail/agents.png").size(px(128.)).opacity(0.3))).child(tabs).child(new).child(div().id("ro-list").flex_1().min_h_0().overflow_y_scroll().when(blocks.is_empty(), |d| d.child(div().p(px(8.)).text_size(px(12.5)).line_height(relative(1.5)).text_color(th.text_3).child(none))).child(col().children(blocks))).into_any_element()
    }
}
impl Render for Roster {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let kind = self.kind; let d = self.draft.clone(); let file = g(&d, "file"); let name = g(&d, "name"); let readonly = d["readonly"] == json!(true); let boss = is_boss(&d); let has_boss = self.store.read(cx).agents.iter().any(|a| a.name == "boss");
        // The instructions fill the window; another size of it gives them other lines, but not while one writes.
        let (cols, lines) = shape(window); if kind == 0 && lines != self.rows && self.at.is_empty() { self.rows = lines; cx.defer_in(window, |s, w, cx| { s.build(w, cx); cx.notify(); }); }
        let bad = !self.error.is_empty(); let said = if bad { self.error.clone() } else { self.status.clone() };
        let place = match d["scope"].as_str().unwrap_or("") { "global" => "Available in every workspace", "claude" => "An agent of Claude Code", _ => "Only in this workspace" };
        let under = if !said.is_empty() { tr(said) } else if readonly { tr("Built-in. Saving creates an editable copy in this workspace.") } else if file.is_empty() { tr("Not saved yet") } else { tr(place) };
        let title = display(if name.is_empty() { ["New template", "New team", "New workflow"][kind].to_string() } else { name }, 42., cx).truncate(); let f2 = file.clone(); let ready = self.ready();
        let head = row().flex_none().px(px(18.)).pt(px(18.)).pb(px(14.)).gap(px(8.)).child(col().flex_1().min_w_0().gap(px(2.)).child(row().gap(px(10.)).child(title).when(self.dirty(), |d| d.child(div().size(px(8.)).flex_none().rounded_full().bg(th.waiting)))).child(div().truncate().text_size(px(12.5)).text_color(if bad { th.danger } else { th.text_3 }).child(under)))
            .when(kind == 0 && !file.is_empty(), |d| d.child(round("ro-reveal", "folder-down", "Show file", cx).on_click(cx.listener(move |s, _, w, cx| { let f = f2.clone(); s.ask("templates:reveal", json!([f]), w, cx, |_, _, _, _| {}) })))).when(!file.is_empty() && !readonly, |d| d.child(round("ro-delete", "trash", "Delete", cx).on_click(cx.listener(|s, _, _, cx| s.remove(cx)))))
            .when(kind == 0 && boss && has_boss, |d| d.child(button("ro-reload", "Save and reload boss", false, !ready, cx).bg(th.raised).on_click(cx.listener(|s, _, _, cx| { if !s.ready() { return } let me = cx.entity().downgrade(); cx.emit(Ask::Confirm(Confirm { title: "Save and reload boss?".into(), text: "The current boss will stop and restart with this template in a new chat. Its current work will be interrupted. The previous chat and workspace files remain available.".into(), button: "Save and reload", danger: false, act: Rc::new(move |_, w, cx| { let _ = me.update(cx, |s, cx| s.save(true, w, cx)); }) })); }))))
            .when(kind == 2, |d| { let off = !has_boss || file.is_empty(); d.child(button("ro-run", "Run", false, off, cx).bg(th.raised).on_click(cx.listener(move |s, _, _, cx| { if off { return } if !s.dirty() { return s.run(cx) } let me = cx.entity().downgrade(); cx.emit(Ask::Confirm(Confirm { title: "Run the saved version?".into(), text: "Unsaved changes are not included.".into(), button: "Run", danger: false, act: Rc::new(move |_, _, cx| { let _ = me.update(cx, |s, cx| s.run(cx)); }) })) }))) })
            .child(button("ro-save", ["Save", "Save team", "Save workflow"][kind], true, !ready, cx).tooltip(|_, cx| super::picker::hint(super::kit::keys("Ctrl S").to_string(), cx)).on_click(cx.listener(|s, _, w, cx| s.save(false, w, cx))));
        let form = match kind { 0 => self.agent_form(cx), 1 => self.team_form(cx), _ => self.flow_form(cx) };
        // Which panel stands in which column, and how wide the columns are to each other.
        let (at, wide): (&[usize], &[f32]) = match (cols, kind, boss) { (1, ..) => (&[0; 6], &[1.]), (3, 0, true) => (&[0, 0, 1, 2, 0, 2], &[1., 1.15, 1.]), (3, 0, _) => (&[0, 0, 1, 2, 2, 2], &[1., 1.15, 1.]), (_, 0, true) => (&[0, 1, 0, 1, 1, 0], &[1.1, 1.]), (_, 0, _) => (&[0, 1, 0, 1, 1, 1], &[1.1, 1.]), (_, 1, _) => (&[0, 0, 1], &[1., 1.]), _ => (&[0, 1, 0], &[1., 1.4]) };
        let mut stacks: Vec<Vec<AnyElement>> = wide.iter().map(|_| vec![]).collect(); for (i, x) in form.into_iter().enumerate() { stacks[at[i]].push(x); }
        let form = div().flex().items_start().gap(px(12.)).when(kind != 0, |d| d.max_w(px(1320.))).children(stacks.into_iter().zip(wide).map(|(l, w)| col().flex_grow(*w).flex_basis(px(0.)).min_w_0().gap(px(12.)).children(l)));
        div().flex().size_full().child(self.list(cx)).child(col().flex_1().min_w_0().h_full().child(motion::rise(head, ("ro-head", self.shown), 8., 0, cx)).child(div().id(("ro-form", self.shown)).flex_1().min_h_0().overflow_y_scroll().child(div().px(px(12.)).pb(px(12.)).child(form))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn names_become_handles() { assert_eq!(handle("Kod Yazarı 2"), "kod-yazar-2"); assert_eq!(handle("tester-1"), "tester-1"); }
    #[::core::prelude::v1::test]
    fn a_file_keeps_everything_it_had() { let v = json!({ "file": "a.md", "name": "a", "model": null, "extra": { "role": "boss", "odd": "kept" }, "unknown": 3 }); let w = whole(0, &v); assert_eq!(w["extra"]["odd"], "kept"); assert_eq!(w["unknown"], 3); assert_eq!(w["effort"], ""); assert_eq!(w["model"], ""); assert_eq!(w["body"], ""); }
    #[::core::prelude::v1::test]
    fn lists_in_extra_flip() { let mut e = json!({ "dispatch_mcp": "ddgs" }); flip(&mut e, "dispatch_mcp", "blender", ","); assert_eq!(e["dispatch_mcp"], "ddgs,blender"); flip(&mut e, "dispatch_mcp", "ddgs", ","); flip(&mut e, "dispatch_mcp", "blender", ","); assert_eq!(e, json!({})); }
}
