//! Extensions: local tools (a list to open, the market, the user's own tools) and plugins (apps connected once for every agent).
use crate::pic::img;
use super::{kit::*, overlay::{Ask, Confirm, drawer_in, modal}};
use crate::{model::{Feed, Store}, motion::{self, Soft as _}, term::TerminalView, theme::t};
use base64::Engine as _;
use gpui_kit::{component::input::{Input, InputEvent, InputState, TextareaState}, prelude::FluentBuilder as _, *};
use serde_json::{Value, json};
use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}, rc::Rc, sync::Arc, time::{Duration, Instant}};

struct Job { name: String, label: String, view: Entity<TerminalView>, kind: Kind, done: Option<i64> }
#[derive(Clone, Copy, PartialEq)] enum Kind { Install, Remove, Terminal }
/// A tool as the list shows it: the line about it, how it is (only when there is something to say), the one thing to do, and what lies under it.
struct Tool { id: String, art: AnyElement, name: String, line: String, state: String, main: Option<AnyElement>, more: Vec<AnyElement>, acts: Vec<AnyElement>, phone: bool, /* its line is the start of what lies under it */ told: bool }
/// The small window of the Plugins page.
enum Sheet { Key { item: Value, another: bool, id: String }, Address }
pub struct Extensions {
    store: Entity<Store>, part: usize, market: bool, data: HashMap<String, Value>, error: String, busy: HashSet<String>, over: Option<String>, /// Those that are still shutting, and how tall each one is when it is open.
    closing: HashMap<String, Instant>, tall: RefCell<HashMap<String, Rc<Cell<f32>>>>, scroll: ScrollHandle, /// Where the form grows from and folds back to, whether it is open or on its way out, and how tall its fields are.
    form_from: SharedString, form_open: bool, form_tall: Rc<Cell<f32>>, task_shut: bool, on: bool, shown: u64, task: Option<Job>,
    form: Option<Value>, name: Entity<InputState>, command: Entity<InputState>, cwd: Entity<InputState>, page: Entity<InputState>, note: Entity<TextareaState>, form_error: String,
    token: Entity<InputState>, tg_note: String, tg_wait: bool, tg_clip: bool,
    connected: bool, query: Entity<InputState>, logos: HashMap<String, Option<SharedString>>, images: HashMap<String, Arc<Image>>, labels: HashMap<String, Entity<InputState>>, open: HashSet<String>, plug_error: (String, String), sheet: Option<Sheet>, first: Entity<InputState>, second: Entity<InputState>, secret: Entity<InputState>, sheet_error: String, sheet_busy: bool, _subs: Vec<Subscription>, _label_subs: Vec<Subscription>,
}
impl EventEmitter<Ask> for Extensions {}
const POLL: [&str; 5] = ["tools:status", "tools:voice-status", "voice:status", "tools:unreal-status", "tools:blender-status"];
fn g(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
fn yes(v: &Value, k: &str) -> bool { v[k] == json!(true) }
fn join(parts: &[String]) -> String { parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" · ") }
/// "in 5 min", "in 3 h", then the day.
pub fn until(ms: i64, now: i64) -> String {
    let s = (ms - now) / 1000; if s <= 60 { return "in a minute".into() } if s < 3600 { return format!("in {} min", (s + 30) / 60) } if s < 86400 { return format!("in {} h", (s + 1800) / 3600) }
    jiff::Timestamp::from_millisecond(ms).map(|x| x.to_zoned(jiff::tz::TimeZone::system()).strftime("%a %-d %b %H:%M").to_string()).unwrap_or_default()
}
fn day(ms: &Value) -> String { jiff::Timestamp::from_millisecond(ms.as_i64().unwrap_or(0)).map(|x| x.to_zoned(jiff::tz::TimeZone::system()).strftime("%d.%m.%Y").to_string()).unwrap_or_default() }
/// Extra accounts of an app are kept as `app__2`, `app__3`…
fn app_of(c: &Value) -> String { if g(c, "catalog").is_empty() { g(c, "id") } else { g(c, "catalog") } }
fn needs_key(x: &Value) -> bool { x["auth"] == json!("token") || !g(x, "keyEnv").is_empty() || yes(x, "ownClient") }
/// The command that runs a chosen file.
pub fn runs(file: &std::path::Path) -> Value {
    let f = file.to_string_lossy(); let q = if f.contains(' ') { format!("\"{f}\"") } else { f.to_string() }; let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let command = match ext.as_str() { "js" | "mjs" => format!("node {q}"), "py" => format!("python {q}"), "ps1" => format!("powershell -NoProfile -ExecutionPolicy Bypass -File {q}"), _ => q };
    json!({ "command": command, "cwd": file.parent().map(|p| p.to_string_lossy()).unwrap_or_default(), "name": file.file_stem().map(|s| s.to_string_lossy().replace(['-', '_'], " ")).unwrap_or_default() })
}
/// A picture that came as a data address.
pub fn picture(src: &str) -> Option<Arc<Image>> {
    let (head, body) = src.strip_prefix("data:")?.split_once(',')?; let format = ImageFormat::from_mime_type(head.split(';').next()?)?;
    let bytes = if head.contains("base64") { base64::engine::general_purpose::STANDARD.decode(body).ok()? } else { body.as_bytes().to_vec() }; Some(Arc::new(Image::from_bytes(format, bytes)))
}

impl Extensions {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut line = |hint: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let (name, command, cwd, page) = (line("Image API"), line("start-api.bat · npm start · python server.py"), line("The command's own folder"), line("http://127.0.0.1:3220")); let query = line("Search apps"); let (first, second) = (line("Work, Personal…"), line("https://example.com/mcp"));
        let token = cx.new(|cx| InputState::new(window, cx).placeholder(crate::lang::literal("Bot token, 123456789:AA…")).masked(true)); let secret = cx.new(|cx| InputState::new(window, cx).masked(true));
        let note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 10));
        let mut subs = vec![cx.observe(&store, |_, _, cx| cx.notify()), cx.subscribe_in(&store, window, |s: &mut Self, _, e: &Feed, w, cx| if let Feed::Note(c, v) = e { s.heard(c, v, w, cx) })];
        for e in [&name, &command, &query, &first, &second, &token, &secret] { subs.push(cx.observe(e, |_, _, cx| cx.notify())); }
        subs.push(cx.subscribe_in(&token, window, |s: &mut Self, _, e: &InputEvent, w, cx| match e { InputEvent::PressEnter { .. } => s.telegram_connect(w, cx), InputEvent::Change => { s.tg_clip = false; } _ => {} }));
        subs.push(cx.subscribe_in(&secret, window, |s: &mut Self, _, e: &InputEvent, w, cx| if matches!(e, InputEvent::PressEnter { .. }) { s.sheet_save(w, cx) }));
        Self { store, part: 0, market: false, data: HashMap::new(), error: String::new(), busy: HashSet::new(), over: None, closing: HashMap::new(), tall: Default::default(), scroll: ScrollHandle::new(), form_from: "tool-add".into(), form_open: false, form_tall: Rc::new(Cell::new(560.)), task_shut: false, on: false, shown: 0, task: None, form: None, name, command, cwd, page, note, form_error: String::new(), token, tg_note: String::new(), tg_wait: false, tg_clip: false,
            connected: false, query, logos: HashMap::new(), images: HashMap::new(), labels: HashMap::new(), open: HashSet::new(), plug_error: Default::default(), sheet: None, first, second, secret, sheet_error: String::new(), sheet_busy: false, _subs: subs, _label_subs: vec![] }
    }
    fn v(&self, k: &str) -> Value { self.data.get(k).cloned().unwrap_or_default() }
    fn list(&self, k: &str) -> Vec<Value> { self.v(k).as_array().cloned().unwrap_or_default() }
    /// Watches the tools while the page is on screen, and stops when it is not.
    pub fn show(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.on { return } self.on = on; if !on { return } self.shown += 1; self.load(window, cx); let turn = self.shown;
        cx.spawn_in(window, async move |this, cx| loop { cx.background_executor().timer(Duration::from_secs(3)).await; if !this.update_in(cx, |s, w, cx| { if s.on && s.shown == turn { s.poll(w, cx); } s.on && s.shown == turn }).unwrap_or(false) { break } }).detach();
    }
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.poll(window, cx); for c in ["mcp:status", "tools:can-uninstall", "custom-tools:list", "schedules:list", "telegram:status", "connectors:catalog", "connectors:list", "market:list", "ui:get"] { self.read(c, window, cx); } self.files(window, cx); self.peek(window, cx);
    }
    fn files(&mut self, window: &mut Window, cx: &mut Context<Self>) { for id in ["comfyui", "voicestudio", "rustxng", "ddgs", "blender", "unreal", "whisper", "whisper-fp", "qwen-asr"] { ask(&self.store, "tools:file", json!([id]), window, cx, move |s: &mut Self, r, _, _| { s.data.insert(format!("file:{id}"), r.unwrap_or_default()); }); } }
    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) { if self.part == 0 { for c in POLL { self.read(c, window, cx); } } }
    fn read(&mut self, c: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        ask(&self.store, c, json!([]), window, cx, move |s: &mut Self, r, w, cx| match r {
            Ok(v) => { s.data.insert(c.into(), v); if c == "connectors:list" { s.name_boxes(w, cx); } if c == "connectors:catalog" { s.find_logos(cx); } if c == "custom-tools:list" || c == "market:list" { for x in s.list(c) { let k = if c == "market:list" { g(&x, "icon") } else { g(&x, "iconData") }; if !k.is_empty() && !s.images.contains_key(&g(&x, "id")) && let Some(p) = picture(&k) { s.images.insert(g(&x, "id"), p); } } } }
            Err(e) => if !POLL.contains(&c) { s.error = e.to_string() },
        });
    }
    fn heard(&mut self, c: &str, v: &Value, window: &mut Window, cx: &mut Context<Self>) {
        match c {
            "tool:done" => { if let Some(j) = &mut self.task && j.name == g(v, "name") { j.done = v["exitCode"].as_i64().or(Some(-1)); } for c in ["mcp:status", "tools:can-uninstall", "market:list", "custom-tools:list"] { self.read(c, window, cx); } self.files(window, cx); self.poll(window, cx); }
            "custom-tools-changed" => { self.read("custom-tools:list", window, cx); self.read("market:list", window, cx); }
            "connectors-changed" => self.read("connectors:list", window, cx),
            "schedules" => { self.data.insert("schedules:list".into(), v.clone()); }
            "telegram" => { if yes(v, "linked") { self.tg_wait = false; } self.data.insert("telegram:status".into(), v.clone()); }
            _ => return,
        }
        cx.notify();
    }
    /// Does one thing; what went wrong is written under the cards.
    fn run(&mut self, who: &str, channel: &'static str, args: Value, then: impl FnOnce(&mut Self, Value, &mut Window, &mut Context<Self>) + 'static, window: &mut Window, cx: &mut Context<Self>) {
        self.error.clear(); self.busy.insert(who.into()); let who = who.to_string(); cx.notify();
        ask(&self.store, channel, args, window, cx, move |s: &mut Self, r, w, cx| { s.busy.remove(&who); match r { Ok(v) => then(s, v, w, cx), Err(e) => s.error = e.to_string() } s.poll(w, cx); });
    }
    fn confirm(&self, title: String, text: String, button: &'static str, danger: bool, yes: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, cx: &mut Context<Self>) { let me = cx.entity().downgrade(); cx.emit(Ask::Confirm(Confirm { title, text, button, danger, act: Rc::new(move |_, w, cx| { let _ = me.update(cx, |s, cx| yes(s, w, cx)); }) })); }
    fn follow(&mut self, name: String, label: String, kind: Kind, cx: &mut Context<Self>) { let store = self.store.clone(); let view = cx.new(|cx| TerminalView::new(name.clone(), store, cx)); self.task = Some(Job { name, label, view, kind, done: None }); self.task_shut = false; cx.notify(); }
    fn close_task(&mut self, window: &mut Window, cx: &mut Context<Self>) { self.task_shut = true; cx.notify(); cx.spawn_in(window, async move |this, cx| { cx.background_executor().timer(Duration::from_millis(420)).await; let _ = this.update(cx, |s, cx| if s.task_shut { s.task = None; s.task_shut = false; cx.notify(); }); }).detach(); }
    fn install(&mut self, id: &'static str, label: &'static str, window: &mut Window, cx: &mut Context<Self>) { self.run(id, "tools:install", json!([id]), move |s, v, _, cx| s.follow(v.as_str().unwrap_or("").into(), label.into(), Kind::Install, cx), window, cx); }
    fn uninstall(&mut self, id: &'static str, label: &'static str, cx: &mut Context<Self>) {
        let text = match id { "comfyui" => "Deletes the ComfyUI folder Dispatch installed, including every downloaded model.", "voicestudio" => "Opens VoiceStudio's own uninstaller.", "rustxng" => "Deletes rustxng.exe from Dispatch's tools folder.", "ddgs" => "Deletes DDGS and its Python environment.", "whisper" => "Deletes the speech model, and the whisper.cpp engine when WhisperTurbo-FP does not need it.", "whisper-fp" => "Deletes the WhisperTurbo-FP model, and the whisper.cpp engine when Whisper does not need it.", "qwen-asr" => "Deletes the llama.cpp engine and the Qwen3-ASR model.", _ => "Turns the MCP add-on off and deletes it. Blender itself stays installed. Close Blender first." };
        self.confirm(format!("Uninstall {label}?"), text.into(), "Uninstall", true, move |s, w, cx| s.run(id, "tools:install", json!([id, "uninstall"]), move |s, v, _, cx| s.follow(v.as_str().unwrap_or("").into(), label.into(), Kind::Remove, cx), w, cx), cx);
    }

    // ── The list ───────────────────────────────────────────────────────────────────────────────────────────────
    fn press(&self, id: &'static str, label: &'static str, who: &str, act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> AnyElement { let off = self.busy.contains(who); let b = quiet(id, label, off, cx); if off { b.into_any_element() } else { b.on_click(cx.listener(move |s, _, w, cx| act(s, w, cx))).into_any_element() } }
    fn art(&self, name: &'static str, act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, label: &'static str, cx: &mut Context<Self>) -> AnyElement { round(label, name, label, cx).on_click(cx.listener(move |s, _, w, cx| act(s, w, cx))).into_any_element() }
    fn reveal(&self, id: &'static str, cx: &mut Context<Self>) -> Option<AnyElement> { self.v(&format!("file:{id}")).is_string().then(|| self.press("reveal", "Show in folder", "", move |s, w, cx| s.run(id, "tools:reveal", json!([id]), |_, _, _, _| {}, w, cx), cx)) }
    fn taken_off(&self, id: &'static str, label: &'static str, cx: &mut Context<Self>) -> Option<AnyElement> { yes(&self.v("tools:can-uninstall"), id).then(|| self.press("uninstall", "Uninstall", id, move |s, _, cx| s.uninstall(id, label, cx), cx)) }
    fn unfold(&mut self, id: &str, cx: &mut Context<Self>) { if let Some(old) = self.over.take() { let same = old == id; self.closing.insert(old, Instant::now()); if same { return cx.notify() } } self.closing.remove(id); self.over = Some(id.into()); cx.notify(); }
    /// One tool: a line in the list. A press opens what there is to know and to do under it; the rest of the list makes room.
    fn card(&self, x: Tool, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let id = x.id; let over = self.over.as_deref() == Some(&id); let there = over || self.closing.get(&id).is_some_and(|t| t.elapsed() < Duration::from_millis(900)); let i2 = id.clone();
        let mark = x.phone.then(|| div().id("phone").child(icon("phone", 15., th.text_2)).tooltip(|_, cx| super::picker::hint(tr("Opens on your phone too").to_string(), cx)).into_any_element());
        let head = entry(SharedString::from(format!("tool-{id}")), x.name.clone(), Entry { art: Some(x.art), name: x.name, marks: mark.into_iter().collect(), text: x.line, state: x.state, off: false, acts: x.main.into_iter().collect(), open: Some(over), told: x.told, given: x.told }, cx.listener(move |s, _, _, cx| s.unfold(&i2, cx)), cx).child(place(format!("tool-{id}")));
        let full = self.tall.borrow_mut().entry(id.clone()).or_insert_with(|| Rc::new(Cell::new(0.))).clone();
        let fold = there.then(|| { let acts = row().id("fold-acts").flex_wrap().gap(px(6.)).mt(px(6.)).children(x.acts);
            motion::unfold_over(SharedString::from(format!("tool-fold-{id}")), over, if x.told { 20. } else { 0. }, full, col().pl(px(70.)).pr(px(46.)).pt(px(4.)).pb(px(24.)).gap(px(10.)).text_size(px(13.5)).line_height(relative(1.55)).text_color(th.text_2).children(x.more).child(acts).into_any_element()) });
        // One plate under the line and what is open under it; it grows outwards, so no word leaves its line.
        col().id(SharedString::from(format!("card-{id}"))).mx(px(-14.)).rounded(px(16.)).feel(th.text.opacity(0.045), transparent_black()).child(head).children(fold).into_any_element()
    }
    fn words(&self, lines: &[String]) -> Vec<AnyElement> { lines.iter().filter(|l| !l.is_empty()).map(|l| div().flex_none().max_w(px(640.)).child(l.clone()).into_any_element()).collect() }
    /// Whisper, WhisperTurbo-FP or Qwen3-ASR. Only one listens: switching one on lets the other's knob glide off.
    fn voice_card(&self, id: &'static str, name: &'static str, art: AnyElement, line: &str, lines: [String; 2], cx: &mut Context<Self>) -> AnyElement {
        let all = self.v("voice:status"); let w = &all["engines"][id]; let there = yes(w, "installed"); let other = ["whisper-fp", "whisper", "qwen-asr"].into_iter().find(|o| *o != id && yes(&all["engines"][*o], "installed")); let both = there && other.is_some(); let other = other.unwrap_or(id); let on = there && all["engine"] == json!(id); let mut acts = vec![];
        let main = if all.is_null() { None } else if !there { Some(self.press("go", "Install", id, move |s, w, cx| s.install(id, name, w, cx), cx)) } else if both { Some(row().h(px(32.)).child(switch(SharedString::from(format!("use-{id}")), format!("Use {name}"), on, cx).on_click(cx.listener(move |s, _, w, cx| s.listen_with(if on { other } else { id }, w, cx)))).into_any_element()) } else { None };
        if there { acts.push(self.press("reveal", "Show in folder", "", move |s, w, cx| s.run(id, "tools:reveal", json!([id]), |_, _, _, _| {}, w, cx), cx)); acts.extend(self.taken_off(id, name, cx)); }
        self.card(Tool { id: id.into(), art, name: name.into(), line: tr(line.to_string()).to_string(), state: if on { "In use".into() } else { String::new() }, main, more: self.words(&lines), acts, phone: false, told: false }, cx)
    }
    fn listen_with(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        // Shown at once; the settings follow.
        if let Some(v) = self.data.get_mut("voice:status") { v["engine"] = json!(id); } cx.notify(); self.run("voice-engine", "ui:set", json!([{ "voiceEngine": id }]), |s, _, w, cx| s.read("voice:status", w, cx), window, cx);
    }
    fn mark(&self, f: &str, color: u32, cx: &App) -> AnyElement { let _ = cx; svg().path(SharedString::from(format!("tools/{f}.svg"))).size(px(36.)).text_color(rgb(color)).into_any_element() }
    fn glyph(&self, n: &str, cx: &App) -> AnyElement { icon(n, 32., t(cx).text_2).into_any_element() }
    fn photo(&self, f: &str) -> AnyElement { img(SharedString::from(format!("tools/{f}"))).size(px(40.)).rounded(px(9.)).into_any_element() }
    /// The built-ins that live in the market until they are set up: name of the card, and whether it is.
    fn optional(&self) -> [(&'static str, bool); 4] { let (c, u, b, v) = (self.v("tools:status"), self.v("tools:unreal-status"), self.v("tools:blender-status"), self.v("tools:voice-status")); [("comfy", yes(&c, "installed")), ("unreal", yes(&u, "installed") && !g(&u, "project").is_empty() && yes(&u, "pluginsEnabled")), ("blender", yes(&b, "addon")), ("voice", yes(&v, "installed"))] }
    fn builtin(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let mut acts = vec![]; let mut main = None;
        match id {
            "comfy" => {
                let c = self.v("tools:status"); let (there, up) = (yes(&c, "installed"), yes(&c, "running")); let url = g(&c, "url");
                if !c.is_null() && !there { main = Some(self.press("go", "Install", "comfyui", |s, w, cx| s.install("comfyui", "ComfyUI", w, cx), cx)); } if there && !up { main = Some(self.press("go", "Start", "comfyui", |s, w, cx| s.run("comfyui", "tools:start", json!([]), |_, _, _, _| {}, w, cx), cx)); }
                if up { main = Some(self.press("stop", "Stop", "comfyui", |s, w, cx| s.run("comfyui", "tools:stop", json!([]), |_, _, _, _| {}, w, cx), cx)); acts.push(self.press("open", "Open", "", move |_, _, cx| cx.open_url(&url), cx)); }
                acts.push(self.press("choose", "Choose ComfyUI folder", "", |s, w, cx| s.run("comfyui", "tools:choose-path", json!([]), |_, _, _, _| {}, w, cx), cx)); acts.extend(self.reveal("comfyui", cx)); if there { acts.extend(self.taken_off("comfyui", "ComfyUI", cx)); }
                let mut more = self.words(&["Agents can search templates, download the models a template needs, run workflows and read the results.".into()]); if there { more.push(self.facts(&[("Version", g(&c, "version")), ("Folder", g(&c, "path")), ("Models", c["models"].as_i64().map(|n| n.to_string()).unwrap_or_default()), ("Graphics card", g(&c, "gpu"))], cx)); }
                self.card(Tool { id: id.into(), art: self.photo("comfyui.svg"), name: "ComfyUI".into(), line: tr("Images, video, music and 3D.").to_string(), state: if up { "Running".into() } else { String::new() }, main, more, acts, phone: false, told: false }, cx)
            }
            "unreal" => {
                let u = self.v("tools:unreal-status"); let (there, up, plug) = (yes(&u, "installed"), yes(&u, "running"), yes(&u, "pluginsEnabled")); let project = !g(&u, "project").is_empty(); let pname = g(&u, "projectName");
                if there && project && !plug { main = Some(self.press("go", "Enable MCP plugins", "unreal", |s, w, cx| s.run("unreal", "tools:unreal-enable", json!([]), |_, _, _, _| {}, w, cx), cx)); } if there && project && plug && !up { main = Some(self.press("go", "Open editor", "unreal", |s, w, cx| s.run("unreal", "tools:unreal-open", json!([]), |_, _, _, _| {}, w, cx), cx)); }
                let choose = there.then(|| self.press("choose", "Choose Unreal project", "", |s, w, cx| s.run("unreal", "tools:unreal-choose", json!([]), |s, _, w, cx| s.files(w, cx), w, cx), cx)); if there && !project { main = choose; } else { acts.extend(choose); } acts.extend(self.reveal("unreal", cx));
                if there && project && plug { let p = pname.clone(); acts.push(self.press("uninstall", "Uninstall", "unreal", move |s, _, cx| s.confirm("Turn off Unreal MCP?".into(), format!("Removes the MCP plugins from {p}.uproject and stops the server from starting with the editor. The engine and your project stay; the old file is kept as .uproject.bak. Close the editor first."), "Turn off", true, |s, w, cx| s.run("unreal", "tools:unreal-disable", json!([]), |_, _, _, _| {}, w, cx), cx), cx)); }
                let mut more = self.words(&["Uses Epic's Unreal MCP plugin: agents edit Blueprints, actors and levels, compile C++ with Live Coding and run automation tests while the editor is open.".into()]); if there { more.push(self.facts(&[("Version", g(&u, "version")), ("Project", pname), ("Address", if plug { g(&u, "url") } else { String::new() })], cx)); }
                self.card(Tool { id: id.into(), art: self.mark("unreal", 0xF5F5F7, cx), name: "Unreal Engine".into(), line: tr(if u.is_null() || there { "Works in the open editor." } else { "Needs Unreal Engine 5.8 or newer, installed from the Epic Games Launcher." }).to_string(), state: if up { "Connected".into() } else if !u.is_null() && !there { "Not found".into() } else { String::new() }, main, more, acts, phone: false, told: false }, cx)
            }
            "blender" => {
                let b = self.v("tools:blender-status"); let (there, addon, up) = (yes(&b, "installed"), yes(&b, "addon"), yes(&b, "running"));
                if there && !addon { main = Some(self.press("go", "Install add-on", "blender", |s, w, cx| s.install("blender", "Blender MCP add-on", w, cx), cx)); } if there && addon && !up { main = Some(self.press("go", "Open Blender", "blender", |s, w, cx| s.run("blender", "tools:blender-start", json!([]), |_, _, _, _| {}, w, cx), cx)); }
                acts.push(self.press("choose", if cfg!(windows) { "Choose blender.exe" } else { "Choose Blender.app" }, "", |s, w, cx| s.run("blender", "tools:blender-choose", json!([]), |s, _, w, cx| s.files(w, cx), w, cx), cx)); acts.extend(self.reveal("blender", cx)); if addon { acts.extend(self.taken_off("blender", "Blender MCP add-on", cx)); }
                let mut more = self.words(&["Agents clean up and fix 3D models: remesh, UVs, baking, materials and textures, scale and pivot, export to FBX or glTF, and check the viewport. Blender opens automatically when an agent needs it.".into()]); if there { more.push(self.facts(&[("Version", g(&b, "version")), ("Program", g(&b, "path")), ("Port", if addon { b["port"].to_string() } else { String::new() })], cx)); }
                self.card(Tool { id: id.into(), art: self.mark("blender", 0xEA7600, cx), name: "Blender".into(), line: tr(if b.is_null() || there { "Cleans up, unwraps, bakes and exports 3D models." } else { "Install Blender from blender.org or Steam, or choose blender.exe." }).to_string(), state: if up { "Connected".into() } else if !b.is_null() && !there { "Not found".into() } else { String::new() }, main, more, acts, phone: false, told: false }, cx)
            }
            _ => {
                let v = self.v("tools:voice-status"); let (there, up) = (yes(&v, "installed"), yes(&v, "running"));
                if !v.is_null() && !there { main = Some(self.press("go", "Install", "voicestudio", |s, w, cx| s.install("voicestudio", "VoiceStudio", w, cx), cx)); } if there && !up { main = Some(self.press("go", "Start", "voicestudio", |s, w, cx| s.run("voicestudio", "tools:voice-start", json!([]), |_, _, _, _| {}, w, cx), cx)); }
                acts.push(self.press("choose", if cfg!(windows) { "Choose VoiceStudio.exe" } else { "Choose VoiceStudio.app" }, "", |s, w, cx| s.run("voicestudio", "tools:voice-choose", json!([]), |s, _, w, cx| s.files(w, cx), w, cx), cx)); acts.extend(self.reveal("voicestudio", cx)); if there { acts.extend(self.taken_off("voicestudio", "VoiceStudio", cx)); }
                let mut more = self.words(&["Agents can clone a voice, generate speech and transcribe audio. VoiceStudio starts automatically when an agent needs it.".into()]); if there { more.push(self.facts(&[("Program", g(&v, "path")), ("Address", g(&v, "url"))], cx)); }
                self.card(Tool { id: id.into(), art: self.photo("voicestudio.png"), name: "VoiceStudio".into(), line: tr("Voice cloning, speech and transcription.").to_string(), state: if up { "Running".into() } else { String::new() }, main, more, acts, phone: false, told: false }, cx)
            }
        }
    }
    /// What a tool is made of, by name: only what is known.
    fn facts(&self, list: &[(&'static str, String)], cx: &App) -> AnyElement {
        let th = t(cx); col().flex_none().gap(px(4.)).children(list.iter().filter(|x| !x.1.is_empty()).map(|(k, v)| div().flex().gap(px(16.)).child(div().w(px(96.)).flex_none().text_size(px(13.)).text_color(th.text_3).child(tr(*k))).child(mono(v.clone(), 12.5, cx).flex_1().min_w_0().text_color(th.text_2)))).into_any_element()
    }
    fn own(&self, x: &Value, cx: &mut Context<Self>) -> AnyElement {
        let id = g(x, "id"); let name = g(x, "name"); let command = g(x, "command"); let up = yes(x, "running"); let code = x["exitCode"].as_i64(); let term = g(x, "terminal"); let mut acts = vec![]; let mut main = None; let broke = !up && code.is_some_and(|c| c != 0);
        if !command.is_empty() && !up { let (i, tn, nm) = (id.clone(), term.clone(), name.clone()); main = Some(self.press("go", "Start", &id, move |s, w, cx| { let (tn, nm) = (tn.clone(), nm.clone()); s.run(&i, "custom-tools:start", json!([i]), move |s, _, _, cx| s.follow(tn, nm, Kind::Terminal, cx), w, cx) }, cx)); }
        if !command.is_empty() && up { let i = id.clone(); main = Some(self.press("stop", "Stop", &id, move |s, w, cx| s.run(&i, "custom-tools:stop", json!([i]), |_, _, _, _| {}, w, cx), cx)); }
        let x2 = x.clone(); acts.push(self.press("edit", "Edit", "", move |s, w, cx| s.edit(x2.clone(), w, cx), cx)); if !command.is_empty() && (up || code.is_some()) { let (tn, nm) = (term.clone(), name.clone()); acts.push(self.press("term", "Terminal", "", move |s, _, cx| s.follow(tn.clone(), nm.clone(), Kind::Terminal, cx), cx)); }
        let (i, nm) = (id.clone(), name.clone()); acts.push(self.press("remove", "Remove", "", move |s, _, cx| { let i = i.clone(); s.confirm(format!("Remove {nm}?"), if up { "It is running; Dispatch stops it first. Its files stay where they are." } else { "Agents stop hearing about it. Its files stay where they are." }.into(), "Remove", true, move |s, w, cx| s.run(&i, "custom-tools:remove", json!([i]), |_, _, _, _| {}, w, cx), cx) }, cx));
        let art = match self.images.get(&id) { Some(p) => img(p.clone()).size(px(40.)).rounded(px(9.)).into_any_element(), None => self.glyph("wrench", cx) }; let note = g(x, "note"); let line = if note.is_empty() { tr("No note: agents only see its name.").to_string() } else { note.split_whitespace().collect::<Vec<_>>().join(" ") };
        let mut more = if note.is_empty() { vec![] } else { self.words(&[note]) }; if !yes(x, "agents") { more.extend(self.words(&[tr("Agents are not told about it.").to_string()])); } if yes(x, "autostart") { more.extend(self.words(&[tr(if yes(x, "stopped") { "You stopped it, so it stays off when Dispatch starts. Start it to turn that back on." } else { "Starts with Dispatch." }).to_string()])); }
        more.push(self.facts(&[("Command", command), ("Folder", g(x, "cwd")), ("Address", g(x, "page")), ("Exit code", if broke { code.unwrap_or(0).to_string() } else { String::new() })], cx));
        self.card(Tool { id, art, name, line, state: if up { "Running".into() } else if broke { "Stopped by an error".into() } else { String::new() }, main, more, acts, phone: yes(x, "phone"), told: true }, cx)
    }
    fn schedule_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let live: Vec<Value> = self.list("schedules:list").into_iter().filter(|s| g(s, "status") != "done").collect(); let pending = live.iter().filter(|s| g(s, "status") == "pending").count(); let now = jiff::Timestamp::now().as_millisecond();
        let next = live.iter().filter(|s| g(s, "status") == "active" && s["next"].as_i64().unwrap_or(0) > 0).min_by_key(|s| s["next"].as_i64()); let line = next.map(|s| format!("{} {}", g(s, "title"), until(s["next"].as_i64().unwrap_or(0), now))).unwrap_or_else(|| tr("Work that repeats or waits for its time.").to_string());
        let state = if pending > 0 { localized!("{pending} waiting for you", "{pending} tanesi seni bekliyor") } else if live.is_empty() { String::new() } else { format!("{} active", live.len()) };
        let mut more = self.words(&["Ask the boss, for example \"every morning at 9 make a summary and send it to Telegram\". Team leads' schedules wait for your approval. A run missed while Dispatch was closed runs once when it opens.".into()]); more.extend(self.schedule_list(&live, cx));
        self.card(Tool { id: "schedules".into(), art: self.glyph("clock", cx), name: "Schedules".into(), line, state, main: None, more, acts: vec![], phone: false, told: false }, cx)
    }
    fn schedule_list(&self, live: &[Value], cx: &mut Context<Self>) -> Option<AnyElement> {
        if live.is_empty() { return None } let th = t(cx); let now = jiff::Timestamp::now().as_millisecond();
        let put = |channel: &'static str, args: Value| move |s: &mut Self, w: &mut Window, cx: &mut Context<Self>| s.run("schedules", channel, args.clone(), |s, v, _, _| { s.data.insert("schedules:list".into(), v); }, w, cx);
        let cards = live.iter().enumerate().map(|(i, x)| { let id = g(x, "id"); let st = g(x, "status"); let mut acts = vec![]; let small = |t: String| div().text_size(px(12.5)).text_color(th.text_3).child(t);
            if st == "pending" { acts.push(self.press("ok", "Approve", "", put("schedules:status", json!([id, "active"])), cx)); } else { acts.push(self.press("now", "Run now", "", put("schedules:run-now", json!([id])), cx)); } if st == "active" { acts.push(self.art("pause", put("schedules:status", json!([id, "paused"])), "Pause", cx)); } if st == "paused" { acts.push(self.art("play", put("schedules:status", json!([id, "active"])), "Resume", cx)); }
            let (i2, title) = (id.clone(), g(x, "title")); acts.push(self.art("trash", move |s, _, cx| { let go = put("schedules:remove", json!([i2])); s.confirm(format!("Delete \"{title}\"?"), "It will not run again.".into(), "Delete", true, go, cx) }, "Delete", cx));
            let next = x["next"].as_i64().unwrap_or(0); let when = format!("{}, {} {}{}.", g(x, "when"), tr("for"), g(x, "to"), if st == "pending" { format!(". {}", tr("Waits for approval")) } else if st == "paused" { format!(". {}", tr("Paused")) } else if next > 0 { format!(". {} {}", tr("Next"), until(next, now)) } else { String::new() });
            row().id(("sched", i)).items_start().gap(px(16.)).py(px(10.)).child(col().flex_1().min_w_0().gap(px(2.)).child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(th.text).child(g(x, "title"))).child(small(when)).when(!g(x, "lastNote").is_empty(), |d| d.child(small(g(x, "lastNote")).line_clamp(2)))).child(row().flex_none().gap(px(4.)).children(acts)) }).collect::<Vec<_>>();
        Some(col().children(cards).into_any_element())
    }
    /// Coming back from Telegram with the token copied: it is filled in.
    pub fn peek(&mut self, window: &mut Window, cx: &mut Context<Self>) { if yes(&self.v("telegram:status"), "configured") || !self.token.read(cx).value().is_empty() { return } ask(&self.store, "telegram:clipboard-token", json!([]), window, cx, |s: &mut Self, r, w, cx| if let Ok(Value::String(x)) = r && !x.is_empty() { s.token.update(cx, |i, cx| i.set_value(x, w, cx)); s.tg_clip = true; }); }
    fn telegram_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) { let x = self.token.read(cx).value().trim().to_string(); if !x.is_empty() { self.tg("telegram:set-token", json!([x]), window, cx); } }
    fn tg(&mut self, channel: &'static str, args: Value, window: &mut Window, cx: &mut Context<Self>) { self.tg_note.clear(); self.run("telegram", channel, args, move |s, v, _, _| { if v["configured"].is_boolean() { s.data.insert("telegram:status".into(), v); } if channel == "telegram:link" { s.tg_wait = true; } if channel == "telegram:test" { s.tg_note = "Test sent. Check Telegram.".into(); } }, window, cx); }
    fn telegram_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.v("telegram:status"); let (set, linked) = (yes(&s, "configured"), yes(&s, "linked")); let bad = !g(&s, "error").is_empty(); let bot = g(&s["bot"], "username"); let mut acts = vec![]; let mut more; let mut main = None;
        let step = |a: &str, b: &'static str| div().flex().gap(px(10.)).flex_none().max_w(px(640.)).child(div().flex_none().text_color(t(cx).text_3).child(a.to_string())).child(div().flex_1().min_w_0().child(tr(b))).into_any_element();
        let mut line = tr("Talk to the boss from your phone.").to_string();
        if !set {
            more = vec![step("1", "Open BotFather, send /newbot, pick a name. It replies with a token."), step("2", "Copy the token and come back. Dispatch fills it in.")];
            let off = self.token.read(cx).value().is_empty(); more.push(row().flex_none().max_w(px(640.)).gap(px(8.)).child(input_box(&self.token, cx)).child(button("tg-connect", "Connect", true, off, cx).on_click(cx.listener(|s, _, w, cx| s.telegram_connect(w, cx)))).into_any_element());
            if self.tg_clip && !off { more.push(div().child(crate::lang::literal("Token found on the clipboard.")).into_any_element()); } acts.push(self.press("botfather", "Open BotFather", "telegram", |s, w, cx| s.tg("telegram:botfather", json!([]), w, cx), cx)); if !s.is_null() && self.over.as_deref() != Some("telegram") { main = Some(self.press("tg-setup", "Set up", "", |s, _, cx| s.unfold("telegram", cx), cx)); }
        } else if !linked { line = if self.tg_wait { tr("Waiting for Start in Telegram…").to_string() } else { format!("Bot @{bot} is ready.") }; more = self.words(&["Press Link chat, then Start in Telegram. Only that chat can talk to your boss.".into()]); main = Some(self.press("tg-link", "Link chat", "telegram", |s, w, cx| s.tg("telegram:link", json!([]), w, cx), cx)); }
        else {
            let chat = g(&s, "chatName"); if !chat.is_empty() { line = format!("@{bot} talks with {chat}."); } more = self.words(&["One bot serves every open project tab.".into()]);
            for x in ["@project message sends to that tab, e.g. @shop fix the login. It also becomes the default.", "Reply to an answer and yours goes back to the project it came from. Answers start with [project · agent].", "Without @ or a reply, the default project answers (blue plane on its tab; at first the tab in front).", "In each project the boss answers, or the agent it was handed to (Answer Telegram here in the Team menu, or the boss can do it itself).", "/projects lists the open tabs, /use 2 changes the default. Only projects open in a tab can answer.", "The boss can also send files and schedule results with dispatch telegram send."] { more.push(div().flex_none().max_w(px(640.)).child(tr(x)).into_any_element()); }
            acts.push(self.press("tg-test", "Send test", "telegram", |s, w, cx| s.tg("telegram:test", json!([]), w, cx), cx)); acts.push(self.press("tg-unlink", "Unlink chat", "telegram", |s, w, cx| s.tg("telegram:unlink", json!([]), w, cx), cx));
        }
        if bad { more.insert(0, div().flex_none().max_w(px(640.)).text_color(t(cx).text).child(g(&s, "error")).into_any_element()); } if !self.tg_note.is_empty() { more.insert(0, div().flex_none().text_color(t(cx).text).child(self.tg_note.clone()).into_any_element()); }
        if set { acts.push(self.press("tg-remove", "Remove", "telegram", |s, _, cx| s.confirm("Remove the Telegram bot?".into(), "Dispatch forgets the token. The bot itself stays in Telegram; delete it in BotFather if you want.".into(), "Remove", true, |s, w, cx| s.tg("telegram:disconnect", json!([]), w, cx), cx), cx)); }
        let state = if linked { if yes(&s, "standby") { "Another Dispatch window is answering" } else if bad { "Offline" } else { "Connected" } } else { "" };
        let art = div().relative().size(px(36.)).child(div().absolute().inset(px(8.)).rounded_full().bg(white())).child(svg().absolute().inset_0().path("tools/telegram.svg").size(px(36.)).text_color(rgb(0x26A5E4))).into_any_element(); self.card(Tool { id: "telegram".into(), art, name: "Telegram".into(), line, state: state.into(), main, more, acts, phone: false, told: false }, cx)
    }
    /// The tools in their groups: the user's own first, then what Dispatch brings, what listens, and what makes things.
    fn groups(&self, cx: &mut Context<Self>) -> Vec<(&'static str, Vec<AnyElement>)> {
        let mut own: Vec<AnyElement> = self.list("custom-tools:list").iter().map(|x| self.own(x, cx)).collect(); if own.is_empty() && self.data.contains_key("custom-tools:list") { own.push(div().py(px(18.)).max_w(px(560.)).text_size(px(13.5)).line_height(relative(1.5)).text_color(t(cx).text_2).child(tr("Nothing here yet. Add a program of your own, or take one from the Market.")).into_any_element()); }
        let mut with = vec![self.schedule_card(cx), self.telegram_card(cx)]; let open = self.press("open", "Open", "", |_, _, cx| cx.emit(Ask::Go("memory")), cx);
        with.push(self.card(Tool { id: "memory".into(), art: self.mark("memory", 0xF5F5F7, cx), name: "Memory".into(), line: tr("What the boss remembers.").to_string(), state: String::new(), main: Some(open), more: self.words(&["Long-term memory for the boss only: project and global knowledge graphs it searches instead of rereading everything.".into(), "Based on the official MCP Memory server (open source). Settings are under Settings, Memory.".into()]), acts: vec![], phone: false, told: false }, cx));
        let m = self.v("mcp:status"); let bf = m.is_null() || yes(&m, "bellyflop"); with.push(self.card(Tool { id: "bellyflop".into(), art: self.photo("bellyflop.png"), name: "Bellyflop".into(), line: tr("Lets an agent use this computer.").to_string(), state: if bf { String::new() } else { "Not in this build".into() }, main: None, more: self.words(&["It opens apps, clicks, types and reads any window. It reads the screen as a short list instead of screenshots, so even cheap models can do it.".into(), "Its own pointer glides to each target while yours stays put. Move your mouse or press Esc to take over. Turn it on for an agent in Agent templates, under Tools, or use the pilot template.".into()]), acts: vec![], phone: false, told: false }, cx));
        for (id, name, color, desc, how) in [("rustxng", "RustXNG", 0xE0642F, "Web search and page reading.", "The official Windows release, checksum verified."), ("ddgs", "DDGS", 0xDE5833, "Image, video and news search.", "Installed with Python in its own environment.")] {
            let on = yes(&m, id); let mut acts: Vec<AnyElement> = self.reveal(id, cx).into_iter().collect(); if on { acts.extend(self.taken_off(id, name, cx)); } let main = (!m.is_null() && !on).then(|| self.press("go", "Install", id, move |s, w, cx| s.install(id, name, w, cx), cx));
            with.push(self.card(Tool { id: id.into(), art: self.mark(id, color, cx), name: name.into(), line: tr(desc).to_string(), state: String::new(), main, more: self.words(&[if on { tr("Ready for agents.") } else { tr(how) }.to_string()]), acts, phone: false, told: false }, cx));
        }
        let v = self.v("voice:status"); let key = format!("Shortcut {}. Its language and shortcut are in Settings, Voice.", g(&v, "shortcut").replace('+', " ")); let has = |id: &str| yes(&v["engines"][id], "installed");
        let w = if has("whisper") { let w = &v["engines"]["whisper"]; [format!("Runs {} {}.", g(w, "modelName"), match g(w, "flavor").as_str() { "cuda" => "on your NVIDIA GPU", "vulkan" => "on your GPU (Vulkan)", _ => "on the CPU" }), key.clone()] }
            else { ["Speak instead of typing: the mic in the chat box and a shortcut that works from any app. Runs fully on this computer and writes about 100 languages.".into(), if cfg!(windows) { "Installs the whisper.cpp engine (NVIDIA: CUDA build, about 650 MB; AMD/Intel: Vulkan build included with Dispatch; else CPU, 21 MB) and the model (large-v3-turbo 547 MB on NVIDIA; small 181 MB on other machines), checksums verified." } else { "Uses the whisper.cpp engine that comes with Dispatch (Metal, on Apple graphics) and downloads the model (large-v3-turbo, 547 MB), checksum verified." }.into()] };
        let f = if has("whisper-fp") { ["As fast and as large as the standard model, with fewer mistakes in everyday Turkish speech.".into(), key.clone()] }
            else { ["Whisper tuned for Turkish: as fast and as large as the standard model, with fewer mistakes in everyday Turkish speech. Runs fully on this computer.".into(), if cfg!(windows) { "Uses the whisper.cpp engine, installed with it when missing. Downloads the model (1.6 GB, kept as 574 MB on NVIDIA), checksum verified. Needs a graphics card." } else { "Uses the whisper.cpp engine that comes with Dispatch (Metal). Downloads the model (1.6 GB, kept as 574 MB), checksum verified." }.into()] };
        let q = if has("qwen-asr") { ["Runs on your graphics card, or the processor without one.".into(), key] }
            else { ["A small model by Qwen that knows 30 languages, Turkish included, and notices the language by itself. Runs fully on this computer.".into(), if cfg!(windows) { "Installs the llama.cpp engine (31 MB, any graphics card or the processor) and the model (about 1 GB), checksums verified. In Turkish it makes a few more mistakes than Whisper large-v3-turbo." } else { "Installs the llama.cpp engine (18 MB, Metal on Apple graphics) and the model (about 1 GB), checksums verified. In Turkish it makes a few more mistakes than Whisper large-v3-turbo." }.into()] };
        let voice = vec![self.voice_card("whisper", "Whisper", self.mark("whisper", 0xF5F5F7, cx), "Writes about 100 languages.", w, cx), self.voice_card("whisper-fp", "WhisperTurbo-FP", self.mark("whisper", 0xF5F5F7, cx), "Tuned for Turkish.", f, cx), self.voice_card("qwen-asr", "Qwen3-ASR", self.photo("qwen.svg"), "Small, and knows 30 languages.", q, cx)];
        let make: Vec<AnyElement> = self.optional().into_iter().filter(|x| x.1).map(|x| self.builtin(x.0, cx)).collect(); let mut out = vec![("Yours", own), ("Built in", with), ("Voice typing", voice)]; if !make.is_empty() { out.push(("Creative", make)); } out
    }
    fn market_groups(&self, cx: &mut Context<Self>) -> Vec<(&'static str, Vec<AnyElement>)> {
        let mut out = vec![]; for x in self.list("market:list") {
            let id = g(&x, "id"); let name = g(&x, "name"); let (there, ours) = (yes(&x, "installed"), yes(&x, "managed")); let repo = g(&x, "repo"); let perms: Vec<String> = super::picker::strings(&x["permissions"]); let mut acts = vec![]; let mut main = None;
            let go = { let (i, n) = (id.clone(), name.clone()); move |s: &mut Self, w: &mut Window, cx: &mut Context<Self>| { let n = n.clone(); s.run(&i, "market:install", json!([i]), move |s, v, _, cx| s.follow(v.as_str().unwrap_or("").into(), n, Kind::Install, cx), w, cx) } };
            if !there { let small = perms.iter().map(|p| { let mut c = p.chars(); c.next().map(|f| f.to_lowercase().collect::<String>() + c.as_str()).unwrap_or_default() }).collect::<Vec<_>>().join("; "); let text = format!("Downloads {} from GitHub, runs npm install and starts it with Dispatch.{}", repo.replace("https://github.com/", ""), if small.is_empty() { String::new() } else { format!(" It {small}.") }); let (n, go) = (name.clone(), go.clone()); main = Some(self.press("go", "Install", &id, move |s, _, cx| s.confirm(format!("Install {n}?"), text.clone(), "Install", false, go.clone(), cx), cx)); }
            if there && ours { main = Some(self.press("update", "Update", &id, go, cx)); let (i, n) = (id.clone(), name.clone()); acts.push(self.press("remove", "Remove", &id, move |s, _, cx| { let i = i.clone(); s.confirm(format!("Remove {n}?"), "Stops it and deletes the folder Dispatch downloaded it to, including its data.".into(), "Remove", true, move |s, w, cx| s.run(&i, "market:remove", json!([i]), |s, _, w, cx| s.read("market:list", w, cx), w, cx), cx) }, cx)); }
            let r = repo.clone(); acts.insert(0, self.press("github", "Open on GitHub", "", move |_, _, cx| cx.open_url(&r), cx)); let art = match self.images.get(&id) { Some(p) => img(p.clone()).size(px(40.)).rounded(px(9.)).into_any_element(), None => self.glyph("wrench", cx) };
            let mut more = self.words(&[g(&x, "description")]); more.extend(self.words(&perms.iter().map(|p| format!("{}.", p.trim_end_matches('.'))).collect::<Vec<_>>())); if there && !ours { more.extend(self.words(&[tr("Set up from your own folder.").to_string()])); }
            out.push(self.card(Tool { id: format!("market-{id}"), art, name, line: g(&x, "description"), state: if there { "Installed".into() } else { String::new() }, main, more, acts, phone: false, told: true }, cx));
        }
        let make: Vec<AnyElement> = self.optional().into_iter().filter(|x| !x.1).map(|x| self.builtin(x.0, cx)).collect(); let mut l = vec![]; if !out.is_empty() { l.push(("Made for Dispatch", out)); } if !make.is_empty() { l.push(("Creative", make)); } l
    }

    // ── The user's own tool ────────────────────────────────────────────────────────────────────────────────────
    fn edit(&mut self, x: Value, window: &mut Window, cx: &mut Context<Self>) {
        for (e, k) in [(&self.name, "name"), (&self.command, "command"), (&self.cwd, "cwd"), (&self.page, "page")] { let v = g(&x, k); e.update(cx, |i, cx| i.set_value(v, window, cx)); } let n = g(&x, "note"); self.note.update(cx, |i, cx| i.set_value(n, window, cx));
        self.form = Some(json!({ "id": x["id"], "hidden": yes(&x, "hidden"), "autostart": yes(&x, "autostart"), "agents": x["agents"] != json!(false), "phone": yes(&x, "phone") })); self.form_error.clear(); self.form_open = true;
        self.form_from = if x["id"].is_string() { format!("tool-{}", g(&x, "id")).into() } else { "tool-add".into() }; self.name.update(cx, |i, cx| i.focus(window, cx)); cx.notify();
    }
    fn save_tool(&mut self, start: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.form.clone() else { return }; let val = |e: &Entity<InputState>| e.read(cx).value().to_string(); let command = val(&self.command); let mut v = json!({ "name": val(&self.name), "command": command, "cwd": val(&self.cwd), "page": val(&self.page), "note": self.note.read(cx).value().to_string(), "hidden": f["hidden"], "autostart": f["autostart"], "agents": f["agents"], "phone": f["phone"] }); if f["id"].is_string() { v["id"] = f["id"].clone(); } if g(&v, "name").trim().is_empty() { return }
        self.form_error.clear(); ask(&self.store, "custom-tools:save", json!([v]), window, cx, move |s: &mut Self, r, w, cx| match r { Err(e) => s.form_error = e.to_string(), Ok(x) => { s.close_form(w, cx); s.read("custom-tools:list", w, cx); let (id, name) = (g(&x, "id"), g(&x, "name")); if start && !command.trim().is_empty() { s.run(&id, "custom-tools:start", json!([id]), { let id = id.clone(); move |s, _, _, cx| s.follow(format!("ctool-{id}"), name, Kind::Terminal, cx) }, w, cx); } } });
    }
    fn choose(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let pick = (!crate::core::away()).then(|| cx.prompt_for_paths(PathPromptOptions { files: !folder, directories: folder, multiple: false, prompt: None }));
        cx.spawn_in(window, async move |this, cx| { if let Some(p) = super::kit::choose(async move { pick?.await.ok()?.ok()??.into_iter().next() }, json!({ "folder": folder }), cx).await { let _ = this.update_in(cx, |s, w, cx| { let mut put = |e: &Entity<InputState>, v: String| e.update(cx, |i, cx| i.set_value(v, w, cx)); if folder { put(&s.cwd, p.to_string_lossy().into_owned()); } else { let r = runs(&p); put(&s.command, g(&r, "command")); put(&s.cwd, g(&r, "cwd")); if s.name.read(cx).value().is_empty() { s.name.update(cx, |i, cx| i.set_value(g(&r, "name"), w, cx)); } } }); } }).detach();
    }
    /// Folds the form back into the card it came from, then lets it go.
    fn close_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.form_open { return } self.form_open = false; cx.notify();
        cx.spawn_in(window, async move |this, cx| { cx.background_executor().timer(Duration::from_millis(420)).await; let _ = this.update(cx, |s, cx| if !s.form_open { s.form = None; cx.notify(); }); }).detach();
    }
    /// The form for a tool of the user: the card (or the Add button) grows into it. The page behind stays where it is.
    fn form_view(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.form.as_ref()?; let th = t(cx); let open = self.form_open; let full = window.viewport_size(); let (vw, vh) = (f32::from(full.width), f32::from(full.height));
        let editing = f["id"].is_string(); let has = !self.command.read(cx).value().trim().is_empty(); let off = self.name.read(cx).value().trim().is_empty() || !open; let name = self.list("custom-tools:list").iter().find(|x| x["id"] == f["id"]).map(|x| g(x, "name")).unwrap_or_default();
        let w = (vw - 48.).min(660.); let h = (self.form_tall.get() + 64. + 66.).min(vh - 48.); let to = ((vw - w) / 2., (vh - h) / 2., w, h); let p = placed(&self.form_from); let mut from = (f32::from(p.origin.x), f32::from(p.origin.y), f32::from(p.size.width), f32::from(p.size.height)); if from.2 < 1. { from = (to.0 + 20., to.1 + 20., w - 40., h - 40.); }
        let field = |title: &'static str, hint: &'static str, c: AnyElement| col().gap(px(6.)).child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(tr(title))).child(c).when(!hint.is_empty(), |d| d.child(div().text_size(px(12.)).line_height(relative(1.45)).text_color(th.text_3).child(tr(hint))));
        let check = |k: &'static str, title: &'static str, hint: &'static str, flip: bool, can: bool, cx: &mut Context<Self>| { let on = yes(f, k) != flip; let s = switch(k, title, on && can, cx);
            row().gap(px(16.)).child(col().flex_1().min_w_0().gap(px(2.)).child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(if can { th.text } else { th.text_3 }).child(tr(title))).child(div().text_size(px(12.)).line_height(relative(1.45)).text_color(th.text_3).child(tr(hint))))
                .child(if can { s.on_click(cx.listener(move |s, _, _, cx| { if let Some(f) = &mut s.form { let v = yes(f, k); f[k] = json!(!v); } cx.notify(); })) } else { s.opacity(0.45) }) };
        let head = [tr("How it runs"), tr("What your agents know"), tr("Its own page")].map(|x| display(x, 17., cx)); let [h1, h2, h3] = head;
        let group = |title: Div, rows: Vec<AnyElement>| col().gap(px(14.)).child(title.text_color(th.text_2)).children(rows);
        let hint = "Image and video API at http://127.0.0.1:3210. Read GET /help first. Send Authorization: Bearer <token>; the token is in C:\\tools\\image-api\\data\\settings.json.";
        let note = div().flex().child(area_box(&self.note, cx).relative().when(self.note.read(cx).value().is_empty(), |d| d.child(div().absolute().top(px(10.)).left(px(17.)).right(px(16.)).text_size(px(13.)).line_height(px(20.)).text_color(th.text_3).child(hint)))).into_any_element();
        let command = row().gap(px(8.)).child(input_box(&self.command, cx)).child(button("ct-file", "Choose file", false, false, cx).bg(th.selected).on_click(cx.listener(|s, _, w, cx| s.choose(false, w, cx)))).into_any_element();
        let folder = row().gap(px(8.)).child(input_box(&self.cwd, cx)).child(button("ct-folder", "Choose folder", false, false, cx).bg(th.selected).on_click(cx.listener(|s, _, w, cx| s.choose(true, w, cx)))).into_any_element();
        let seen = self.form_tall.clone(); let meter = canvas(move |b, w, _| { let h = f32::from(b.size.height); if (h - seen.get()).abs() > 0.5 { seen.set(h); let v = w.current_view(); w.on_next_frame(move |_, cx| cx.notify(v)); } }, |_, _, _, _| {}).absolute().inset_0();
        let fields = col().relative().child(meter).gap(px(26.)).px(px(24.)).pt(px(6.)).pb(px(22.))
            .child(field("Name", "", div().flex().child(input_box(&self.name, cx)).into_any_element()))
            .child(group(h1, vec![field("Command", "Dispatch runs it in a terminal of its own. Leave it empty when the tool runs without Dispatch.", command).into_any_element(), field("Folder", "Where the command runs.", folder).into_any_element(),
                check("autostart", "Start with Dispatch", if has { "Runs the command each time Dispatch opens." } else { "Needs a command." }, false, has, cx).into_any_element()]))
            .child(group(h2, vec![field("Note", "What it does and how to use it, in your own words. Agents read exactly this.", note).into_any_element(), check("agents", "Tell agents about it", "Off: the tool is only for you.", false, true, cx).into_any_element()]))
            .child(group(h3, vec![field("Address", "A web page of the tool on this computer. Left empty, Dispatch looks for one itself.", div().flex().child(input_box(&self.page, cx)).into_any_element()), check("hidden", "Show in the rail", "Opens the page from the menu on the left.", true, true, cx), check("phone", "Open on my phone", "Dispatch on your paired phone can show this page and use it, 15 minutes at a time.", false, true, cx)].into_iter().map(IntoElement::into_any_element).collect()));
        let art = f["id"].as_str().and_then(|id| self.images.get(id)).map(|p| img(p.clone()).size(px(30.)).rounded(px(7.)));
        let shut = cx.listener(|s: &mut Self, _: &MouseDownEvent, w, cx| s.close_form(w, cx));
        let inside = col().absolute().top_0().left_0().w(px(w)).h(px(h))
            .child(row().flex_none().h(px(64.)).pl(px(24.)).pr(px(16.)).gap(px(12.)).children(art).child(display(if editing { format!("Edit {name}") } else { tr("Add a tool").to_string() }, 24., cx).flex_1().min_w_0().truncate()).child(round("ct-x", "x", "Close", cx).on_click(cx.listener(|s, _, w, cx| s.close_form(w, cx)))))
            .child(div().id("ct-fields").flex_1().min_h_0().overflow_y_scroll().child(fields))
            .child(row().flex_none().h(px(66.)).px(px(24.)).gap(px(8.)).border_t_1().border_color(th.line).child(div().flex_1().min_w_0().text_size(px(12.5)).line_height(relative(1.35)).text_color(th.danger).line_clamp(2).child(self.form_error.clone()))
                .child(button("ct-no", "Cancel", false, false, cx).on_click(cx.listener(|s, _, w, cx| s.close_form(w, cx)))).when(has, |d| d.child(button("ct-only", "Save", false, off, cx).bg(th.selected).when(!off, |b| b.on_click(cx.listener(|s, _, w, cx| s.save_tool(false, w, cx))))))
                .child(button("ct-save", if has { "Save and start" } else { "Save tool" }, true, off, cx).when(!off, |b| b.on_click(cx.listener(move |s, _, w, cx| s.save_tool(has, w, cx))))));
        let go = || SpringAnimation::new(SpringConfig::new(330., 36., 1.)).to(if open { 1f32 } else { 0f32 }).from(0f32); let (low, high) = (th.hover, th.surface);
        // The fields keep their final size all the way, so no text moves inside; they come in once there is room and go first.
        let inside = inside.with_spring("ct-in", go(), |e, v| e.opacity(((v - 0.35) / 0.5).clamp(0., 1.)));
        let panel = div().id("ct-panel").absolute().overflow_hidden().rounded(px(24.)).shadow_lg().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(inside)
            .with_spring("ct-grow", go(), move |e, v| { let v = v.clamp(0., 1.); let m = |a: f32, b: f32| px(a + (b - a) * v); e.left(m(from.0, to.0)).top(m(from.1, to.1)).w(m(from.2, to.2)).h(m(from.3, to.3)).bg(motion::mix(low, high, v)).opacity((v / 0.12).min(1.)) });
        Some(deferred(anchored().position(point(px(0.), px(0.))).child(div().id("tool-form").w(full.width).h(full.height).when(open, |d| d.occlude()).on_mouse_down(MouseButton::Left, shut)
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| if e.keystroke.key == "escape" { s.close_form(w, cx); cx.stop_propagation(); })).child(panel)
            .with_spring("ct-dark", go(), |e, v| e.bg(black().opacity(0.62 * v.clamp(0., 1.)))))).with_priority(1).into_any_element())
    }

    // ── Plugins ────────────────────────────────────────────────────────────────────────────────────────────────
    fn conns(&self) -> Vec<Value> { self.v("connectors:list")["connections"].as_array().cloned().unwrap_or_default() }
    fn pending(&self, app: &str) -> Vec<String> { super::picker::strings(&self.v("connectors:list")["pending"]).into_iter().filter(|x| x == app || x.starts_with(&format!("{app}__"))).collect() }
    fn find_logos(&mut self, cx: &App) { let mut want: Vec<String> = self.v("connectors:catalog")["items"].as_array().into_iter().flatten().map(|x| if g(x, "icon").is_empty() { g(x, "id") } else { g(x, "icon") }).collect(); want.sort(); for k in want { let f = ["svg", "png"].iter().map(|e| format!("connectors/{k}.{e}")).find(|p| matches!(cx.asset_source().load(p), Ok(Some(_)))); self.logos.insert(k, f.map(SharedString::from)); } }
    fn name_boxes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let conns = self.conns(); self.labels.retain(|k, _| conns.iter().any(|c| g(c, "id") == *k)); let mut n: HashMap<String, usize> = HashMap::new();
        for c in conns { let i = n.entry(app_of(&c)).or_default(); *i += 1; let id = g(&c, "id"); if self.labels.contains_key(&id) { continue } let (hint, label) = (format!("Account {i}"), g(&c, "label")); let e = cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder(hint); s.set_value(label.clone(), window, cx); s }); let id2 = id.clone();
            self._label_subs.push(cx.subscribe_in(&e, window, move |s: &mut Self, i, e: &InputEvent, w, cx| if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) { let v = i.read(cx).value().trim().to_string(); let old = s.conns().iter().find(|c| g(c, "id") == id2).map(|c| g(c, "label")).unwrap_or_default(); if v != old { ask(&s.store, "connectors:rename", json!([id2, v]), w, cx, |s: &mut Self, _, w, cx| s.read("connectors:list", w, cx)); } })); self.labels.insert(id, e); }
    }
    fn connect(&mut self, id: String, args: Value, window: &mut Window, cx: &mut Context<Self>) { self.plug_error = Default::default(); cx.notify(); ask(&self.store, "connectors:connect", args, window, cx, move |s: &mut Self, r, w, cx| { if let Err(e) = r { let e = e.to_string(); if !e.ends_with("cancelled") { s.plug_error = (id, e); } } s.read("connectors:list", w, cx); }); }
    fn add(&mut self, x: Value, another: bool, window: &mut Window, cx: &mut Context<Self>) {
        let id = g(&x, "id"); if another { self.open.insert(id.clone()); } if needs_key(&x) { return self.sheet(Sheet::Key { item: x, another, id: String::new() }, window, cx) } let args = if another { json!([{ "catalog": id, "another": true }]) } else { json!([id]) }; self.connect(id, args, window, cx);
    }
    fn reconnect(&mut self, c: Value, window: &mut Window, cx: &mut Context<Self>) {
        let app = app_of(&c); let item = self.v("connectors:catalog")["items"].as_array().and_then(|l| l.iter().find(|x| g(x, "id") == app).cloned()); let id = g(&c, "id");
        match item { Some(x) if needs_key(&x) && !yes(&x, "ownClient") => self.sheet(Sheet::Key { item: x, another: false, id }, window, cx), Some(_) => self.connect(id.clone(), json!([{ "catalog": app, "id": id }]), window, cx), None => self.connect(id, json!([{ "name": c["name"], "url": c["url"] }]), window, cx) }
    }
    fn sheet(&mut self, s: Sheet, window: &mut Window, cx: &mut Context<Self>) {
        for e in [&self.first, &self.second, &self.secret] { e.update(cx, |i, cx| i.set_value("", window, cx)); } let hint = if matches!(s, Sheet::Address) { "My company tools" } else { "Work, Personal…" }; self.first.update(cx, |i, cx| i.set_placeholder(hint, window, cx));
        let hint = if matches!(s, Sheet::Address) { "https://example.com/mcp" } else { "" }; self.second.update(cx, |i, cx| i.set_placeholder(hint, window, cx));
        let to = match &s { Sheet::Key { another: false, item, .. } if yes(item, "ownClient") => self.second.clone(), Sheet::Key { another: false, .. } => self.secret.clone(), _ => self.first.clone() }; to.update(cx, |i, cx| i.focus(window, cx)); self.sheet = Some(s); self.sheet_error.clear(); self.sheet_busy = false; cx.notify();
    }
    fn sheet_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let val = |e: &Entity<InputState>| e.read(cx).value().trim().to_string(); let args = match &self.sheet { None => return, Some(Sheet::Key { item, another, .. }) if yes(item, "ownClient") => { if val(&self.second).is_empty() || yes(item, "needsSecret") && val(&self.secret).is_empty() { return } let mut v = json!({ "catalog": item["id"], "clientId": val(&self.second), "clientSecret": val(&self.secret), "label": val(&self.first) }); if *another { v["another"] = json!(true); } v } Some(Sheet::Key { item, another, id }) => { if val(&self.secret).is_empty() { return } let mut v = json!({ "name": item["name"], "url": item["url"], "token": val(&self.secret), "catalog": item["id"], "label": val(&self.first) }); if *another { v["another"] = json!(true); } if !id.is_empty() { v["id"] = json!(id); } v } Some(Sheet::Address) => { if val(&self.first).is_empty() || val(&self.second).is_empty() { return } json!({ "name": val(&self.first), "url": val(&self.second) }) } };
        self.sheet_busy = true; self.sheet_error.clear(); cx.notify(); ask(&self.store, "connectors:connect", json!([args]), window, cx, |s: &mut Self, r, w, cx| { s.sheet_busy = false; match r { Ok(_) => s.sheet = None, Err(e) => s.sheet_error = e.to_string() } s.read("connectors:list", w, cx); });
    }
    fn sheet_view(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sheet = self.sheet.as_ref()?; let th = t(cx); let val = |e: &Entity<InputState>| !e.read(cx).value().trim().is_empty(); let field = |l: String, e: &Entity<InputState>| col().gap(px(8.)).child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(l)).child(div().flex().child(input_box(e, cx))); let soft = |x: String| div().text_size(px(12.5)).line_height(relative(1.5)).text_color(th.text_3).child(x);
        let (title, body, ready, wait) = match sheet {
            Sheet::Key { item, another, .. } if yes(item, "ownClient") => { let n = g(item, "name"); let url = g(item, "clientUrl"); let secret = yes(item, "needsSecret");
                (if *another { format!("Add another {n} account") } else { format!("Connect {n}") }, col().gap(px(12.)).child(soft(tr(&g(item, "clientHelp")).to_string()))
                    .child(row().id("own-link").control("Open the page").gap(px(6.)).cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).child(tr(&g(item, "clientLink")).to_string()).child(icon("link", 13., th.text_2)).on_click(move |_, _, cx| cx.open_url(&url)))
                    .when(*another, |d| d.child(field("Account name".into(), &self.first))).child(field("Client ID".into(), &self.second)).when(secret, |d| d.child(field("Client secret".into(), &self.secret)))
                    .child(soft(tr("Then your browser opens for the sign-in. It is stored encrypted on this computer and never shown to agents.").to_string())), val(&self.second) && (!secret || val(&self.secret)), "Waiting for the browser…") }
            Sheet::Key { item, another, .. } => { let n = g(item, "name"); let env = !g(item, "keyEnv").is_empty(); let what = if !env { "Token".into() } else if g(item, "keyLabel").is_empty() { "API key".into() } else { g(item, "keyLabel") }; let url = g(item, "tokenUrl");
                (if *another { format!("Add another {n} account") } else { format!("Connect {n}") }, col().gap(px(12.)).when(*another, |d| d.child(field("Account name".into(), &self.first))).child(field(what, &self.secret)).child(soft(format!("{}. {}", g(item, "tokenHelp"), if env { format!("Dispatch checks it with {n}, stores it encrypted on this computer and gives it only to the {n} server it starts for an agent.") } else { "It is stored encrypted on this computer and never shown to agents.".into() })))
                    .when(!url.is_empty(), |d| d.child(row().id("mcp-link").control("Create a token").gap(px(6.)).cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).child(if env { format!("Open your {n} keys") } else { "Create a token".into() }).child(icon("link", 13., th.text_2)).on_click(move |_, _, cx| cx.open_url(&url)))), val(&self.secret), "Checking…") }
            Sheet::Address => ("Add an MCP server".into(), col().gap(px(12.)).child(field("Name".into(), &self.first)).child(field("Address".into(), &self.second)).child(soft("A remote MCP server (Streamable HTTP). If it needs a sign-in, your browser opens.".into())), val(&self.first) && val(&self.second), "Waiting for the browser…"),
        };
        let body = body.when(!self.sheet_error.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(th.danger).child(self.sheet_error.clone()))); let me = cx.entity().downgrade(); let shut = Rc::new(move |w: &mut Window, cx: &mut App| { let _ = me.update(cx, |s, cx| { let wait = match &s.sheet { Some(Sheet::Address) => Some("custom".to_string()), Some(Sheet::Key { item, .. }) if yes(item, "ownClient") => Some(g(item, "id")), _ => None }; if let Some(id) = wait.filter(|_| s.sheet_busy) { ask(&s.store, "connectors:cancel", json!([id]), w, cx, |_: &mut Self, _, _, _| {}); } s.sheet = None; cx.notify(); }); }); let s2 = shut.clone();
        let foot = row().justify_end().gap(px(8.)).child(button("sheet-no", "Cancel", false, false, cx).on_click(move |_, w, cx| s2(w, cx))).child(button("sheet-yes", if self.sheet_busy { wait } else { "Connect" }, true, self.sheet_busy || !ready, cx).on_click(cx.listener(|s, _, w, cx| s.sheet_save(w, cx))));
        Some(modal("sheet", title, 460., body.into_any_element(), foot.into_any_element(), shut, window, cx))
    }
    fn logo(&self, key: &str, name: &str, cx: &App) -> AnyElement { row().size(px(38.)).flex_none().justify_center().child(match self.logos.get(key) { Some(Some(p)) => img(p.clone()).size(px(20.)).into_any_element(), _ => div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(t(cx).text).child(name.chars().next().unwrap_or('?').to_uppercase().to_string()).into_any_element() }).into_any_element() }
    fn stop_wait(&self, app: &str, cx: &mut Context<Self>) -> AnyElement { let th = t(cx); let ids = self.pending(app); row().flex_none().gap(px(6.)).text_size(px(12.5)).text_color(th.text_2).child(crate::lang::literal("Finish in your browser")).child(button("mcp-cancel", "Cancel", false, false, cx).h(px(28.)).px(px(10.)).on_click(cx.listener(move |s, _, w, cx| for id in &ids { ask(&s.store, "connectors:cancel", json!([id]), w, cx, |s: &mut Self, _, w, cx| s.read("connectors:list", w, cx)); }))).into_any_element() }
    fn item(&self, n: usize, x: &Value, half: bool, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let hover = th.hover; let id = g(x, "id"); let name = g(x, "name"); let conns = self.conns(); let c = conns.iter().find(|c| g(c, "id") == id).cloned(); let count = conns.iter().filter(|c| app_of(c) == id).count(); let bad = (self.plug_error.0 == id).then(|| self.plug_error.1.clone());
        let state = |label: &'static str| row().h(px(28.)).px(px(8.)).gap(px(4.)).rounded(px(8.)).cursor_pointer().text_size(px(12.5)).text_color(th.text_2).soft(hover).child(tr(label));
        let act = if !self.pending(&id).is_empty() { self.stop_wait(&id, cx) } else { match c { Some(c) if c["status"] == json!("connected") => { let (i, x2) = (id.clone(), x.clone()); row().flex_none().child(state("Connected").id("mcp-on").control(format!("{name} is connected")).when(count > 1, |d| d.child(mono(count.to_string(), 11., cx))).on_click(cx.listener(move |s, _, _, cx| { s.open.insert(i.clone()); s.connected = true; s.shown += 1; cx.notify(); }))).when(!g(x, "url").starts_with("http://127.0.0.1"), |d| d.child(round("mcp-more", "plus", "Add another account", cx).on_click(cx.listener(move |s, _, w, cx| s.add(x2.clone(), true, w, cx))))).into_any_element() } Some(c) => state("Reconnect").id("mcp-again").control(format!("Reconnect {name}")).on_click(cx.listener(move |s, _, w, cx| s.reconnect(c.clone(), w, cx))).into_any_element(), None => { let x2 = x.clone(); round("mcp-add", "plus", "Connect", cx).on_click(cx.listener(move |s, _, w, cx| s.add(x2.clone(), false, w, cx))).into_any_element() } } };
        let key = if g(x, "icon").is_empty() { id.clone() } else { g(x, "icon") };
        row().id(("mcp", n)).when(half, |d| d.w(relative(0.5))).when(!half, |d| d.w_full()).min_w_0().child(row().w_full().min_w_0().gap(px(14.)).px(px(8.)).py(px(9.)).rounded(px(12.)).soft(hover).child(self.logo(&key, &name, cx)).child(col().flex_1().min_w_0().child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(name)).child(div().truncate().text_size(px(12.5)).text_color(if bad.is_some() { th.danger } else { th.text_3 }).child(bad.unwrap_or_else(|| g(x, "desc"))))).child(act)).into_any_element()
    }
    fn browse(&self, half: bool, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let cat = self.v("connectors:catalog"); let q = self.query.read(cx).value().trim().to_lowercase(); let items = cat["items"].as_array().cloned().unwrap_or_default(); let shown: Vec<&Value> = items.iter().filter(|x| q.is_empty() || format!("{} {}", g(x, "name"), g(x, "desc")).to_lowercase().contains(&q)).collect(); let mut n = 0;
        let groups = cat["groups"].as_array().into_iter().flatten().enumerate().filter_map(|(i, gr)| { let list: Vec<&&Value> = shown.iter().filter(|x| x["group"] == gr["id"]).collect(); if list.is_empty() { return None } let rows = list.iter().map(|x| { n += 1; self.item(n, x, half, cx) }).collect::<Vec<_>>(); Some(motion::rise(col().pt(px(26.)).child(display(g(gr, "name"), 20., cx)).child(div().mt(px(2.)).mb(px(8.)).text_size(px(12.5)).text_color(th.text_3).child(g(gr, "desc"))).child(div().flex().flex_wrap().mx(px(-8.)).children(rows)), ("mcp-group", self.shown * 100 + i as u64), 12., 50 * i.min(5) as u64, cx)) }).collect::<Vec<_>>();
        col().child(div().max_w(px(620.)).text_size(px(13.5)).line_height(relative(1.5)).text_color(th.text_2).child(tr("Connect an app once and every agent can use it. You sign in in your browser; agents get the tools when they start.")))
            .when(shown.is_empty() && !items.is_empty(), |d| d.child(div().py(px(24.)).text_size(px(13.)).text_color(th.text_3).child(format!("Nothing matches \"{q}\". Add it by address if it has a remote MCP server.")))).children(groups).child(div().pt(px(22.)).text_size(px(12.5)).text_color(th.text_3).child(crate::lang::literal("Google Calendar and Google Drive are not listed yet."))).into_any_element()
    }
    fn accounts(&self, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let hover = th.hover; let mut conns = self.conns(); conns.sort_by_key(|c| c["addedAt"].as_i64()); let items = self.v("connectors:catalog")["items"].as_array().cloned().unwrap_or_default();
        if conns.is_empty() { return col().items_center().gap(px(10.)).py(px(80.)).child(display("Nothing connected yet", 26., cx)).child(div().text_size(px(13.)).text_color(th.text_2).child(crate::lang::literal("Pick an app under Browse. After you sign in it shows up here, where you can reconnect or log out."))).child(button("mcp-browse", "Browse apps", true, false, cx).on_click(cx.listener(|s, _, _, cx| { s.connected = false; s.shown += 1; cx.notify(); }))).into_any_element() }
        let mut apps: Vec<(String, Vec<Value>)> = vec![]; for c in conns { let a = app_of(&c); match apps.iter_mut().find(|x| x.0 == a) { Some(x) => x.1.push(c), None => apps.push((a, vec![c])) } }
        let trouble = |c: &Value, long: bool| if c["status"] == json!("expired") { if long { "Sign-in expired. Agents do not get it until you reconnect." } else { "Sign-in expired" }.to_string() } else if g(c, "error").is_empty() { "Could not reach it".into() } else { g(c, "error") };
        let rows = apps.into_iter().enumerate().map(|(n, (app, accts))| { let first = accts[0].clone(); let item = items.iter().find(|x| g(x, "id") == app).cloned(); let open = self.open.contains(&app); let bad = accts.iter().filter(|c| c["status"] != json!("connected")).count(); let wait = !self.pending(&app).is_empty(); let tools = first["tools"].as_i64().map(|n| format!("{n} tools")).unwrap_or_default(); let name = g(&first, "name");
            let (line, red) = if wait { ("Waiting for the browser…".to_string(), false) } else if self.plug_error.0 == app { (self.plug_error.1.clone(), true) } else if accts.len() > 1 { (join(&[format!("{} accounts", accts.len()), tools, if bad > 0 { format!("{bad} need{} a reconnect", if bad == 1 { "s" } else { "" }) } else { String::new() }]), false) } else if bad == 0 { (join(&[if tools.is_empty() { "Connected".into() } else { tools }, if yes(&first, "custom") { g(&first, "url") } else { String::new() }, format!("added {}", day(&first["addedAt"]))]), false) } else { (trouble(&first, true), true) };
            let a2 = app.clone(); let key = item.as_ref().map(|x| if g(x, "icon").is_empty() { app.clone() } else { g(x, "icon") }).unwrap_or_else(|| g(&first, "icon"));
            let chev = icon("chevron-down", 14., th.text_3).with_spring(("mcp-chev", n), SpringAnimation::new(motion::spring(cx)).to(if open { 180f32 } else { 0f32 }), |e, v| e.with_transformation(Transformation::rotate(radians(v.to_radians()))));
            let head = row().id(("mcp-app", n)).control(name.clone()).w_full().gap(px(14.)).px(px(8.)).py(px(11.)).rounded(px(12.)).cursor_pointer().soft(hover).child(self.logo(&key, &name, cx)).child(col().flex_1().min_w_0().child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(name.clone())).child(div().truncate().text_size(px(12.5)).text_color(if red { th.danger } else { th.text_3 }).child(line))).when(bad > 0 && !open, |d| d.child(div().text_size(px(12.)).text_color(th.waiting).child(crate::lang::literal("Reconnect")))).child(chev).on_click(cx.listener(move |s, _, _, cx| { if !s.open.remove(&a2) { s.open.insert(a2.clone()); } cx.notify(); }));
            let fold = open.then(|| { let lines = accts.iter().enumerate().map(|(i, c)| { let id = g(c, "id"); let on = c["status"] == json!("connected"); let wait = self.pending(&id).contains(&id); let (c2, c3, i2) = (c.clone(), c.clone(), id.clone()); let text = if wait { "Waiting for the browser…".into() } else if on { join(&[c["tools"].as_i64().map(|n| format!("{n} tools")).unwrap_or_else(|| "Connected".into()), format!("added {}", day(&c["addedAt"]))]) } else { trouble(c, false) };
                    row().id(("mcp-acc", i)).min_h(px(40.)).gap(px(10.)).child(div().w(px(170.)).flex_none().rounded(px(8.)).soft(hover).text_size(px(13.)).children(self.labels.get(&id).map(|e| Input::new(e).appearance(false).bordered(false)))).child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).text_color(if on || wait { th.text_3 } else { th.danger }).child(text))
                        .child(if on { round("mcp-check", "refresh-cw", "Check the connection", cx).on_click(cx.listener(move |s, _, w, cx| ask(&s.store, "connectors:check", json!([i2]), w, cx, |s: &mut Self, _, w, cx| s.read("connectors:list", w, cx)))).into_any_element() } else { button("mcp-re", "Reconnect", false, wait, cx).h(px(30.)).bg(th.raised).on_click(cx.listener(move |s, _, w, cx| s.reconnect(c2.clone(), w, cx))).into_any_element() })
                        .child(button("mcp-out", "Log out", false, false, cx).h(px(30.)).on_click(cx.listener(move |s, _, _, cx| { let c = c3.clone(); let who = if g(&c, "label").is_empty() { g(&c, "name") } else { format!("{} ({})", g(&c, "name"), g(&c, "label")) }; s.confirm(format!("Log out of {who}?"), "Dispatch forgets the sign-in. Agents lose these tools the next time they start.".into(), "Log out", true, move |s, w, cx| s.run("mcp", "connectors:remove", json!([g(&c, "id")]), |s, _, w, cx| s.read("connectors:list", w, cx), w, cx), cx) }))) }).collect::<Vec<_>>();
                let more = item.filter(|_| !yes(&first, "custom")).map(|x| { let oauth = x["auth"] == json!("oauth"); let nm = g(&x, "name"); col().gap(px(4.)).pb(px(10.)).child(if wait { self.stop_wait(&app, cx) } else { row().child(row().id("mcp-another").control("Add another account").h(px(30.)).px(px(10.)).ml(px(-10.)).gap(px(6.)).rounded_full().cursor_pointer().soft(hover).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).child(icon("plus", 13., th.text_2)).child(tr("Add another account")).on_click(cx.listener(move |s, _, w, cx| s.add(x.clone(), true, w, cx)))).into_any_element() }).when(oauth && !wait, |d| d.child(div().text_size(px(12.)).line_height(relative(1.5)).text_color(th.text_3).child(format!("Your browser opens. Sign in there with the other account; if it picks the current one, sign out of {nm} in the browser first.")))) });
                motion::rise(col().pl(px(60.)).pr(px(8.)).children(lines).children(more), ("mcp-fold", n), -8., 0, cx) });
            div().w_full().child(head).children(fold) }).collect::<Vec<_>>();
        col().children(rows).child(div().pt(px(22.)).text_size(px(12.5)).text_color(th.text_3).child(crate::lang::literal("Agents that are already running get changes the next time they start. Antigravity, Gemini and Qoder agents do not get Plugins yet."))).into_any_element()
    }
}
impl Render for Extensions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let w = (f32::from(window.viewport_size().width) - 180.).min(1040.); let me = cx.entity().downgrade(); let at = if self.part == 1 { 1 } else if self.market { 2 } else { 0 };
        let title = headline("ext-tabs", &["Tools", "Plugins", "Market"], at, move |i, w, cx| { let _ = me.update(cx, |s, cx| { if i == at { return } s.part = (i == 1) as usize; s.market = i == 2; s.over = None; s.closing.clear(); s.shown += 0; s.scroll.set_offset(point(px(0.), px(0.))); if i == 2 { s.read("market:list", w, cx); } cx.notify(); }); }, cx);
        let error = (!self.error.is_empty()).then(|| div().py(px(14.)).text_size(px(13.5)).text_color(th.text).child(self.error.clone())); let lead = |x: &'static str| div().flex_1().min_w_0().max_w(px(560.)).text_size(px(13.5)).line_height(relative(1.5)).text_color(th.text_2).child(tr(x));
        // The same switch on both pages: whoever looks at their tools finds it there too.
        let on = self.v("ui:get")["toolUpdates"] != json!(false); let auto = row().flex_none().gap(px(12.)).text_size(px(13.)).text_color(th.text_2).child(tr("Update tools when Dispatch opens")).child(switch("tool-updates", "Update tools when Dispatch opens", on, cx).on_click(cx.listener(move |s, _, w, cx| {
                s.data.entry("ui:get".into()).or_insert_with(|| json!({}))["toolUpdates"] = json!(!on); s.run("tool-updates", "ui:set", json!([{ "toolUpdates": !on }]), |s, _, w, cx| s.read("ui:get", w, cx), w, cx); })));
        let act = match at { 0 => Some(button("tool-add", "Add tool", true, false, cx).relative().child(place("tool-add")).on_click(cx.listener(|s, _, w, cx| s.edit(json!({}), w, cx))).into_any_element()), 1 => Some(quiet("mcp-address", "Add by address", false, cx).h(px(34.)).on_click(cx.listener(|s, _, w, cx| s.sheet(Sheet::Address, w, cx))).into_any_element()), _ => None };
        let body = if at == 1 {
            let n = { let mut a: Vec<String> = self.conns().iter().map(app_of).collect(); a.sort(); a.dedup(); a.len() }; let on = self.connected; let me = cx.entity().downgrade();
            let pick = segment("mcp-seg", &[("Browse", None), ("Connected", Some(n).filter(|n| *n > 0))], on as usize, false, move |i, _, cx| { let _ = me.update(cx, |s, cx| if s.connected != (i == 1) { s.connected = i == 1; s.shown += 1; cx.notify(); }); }, cx);
            let find = (!on).then(|| row().w(px(280.)).flex_none().child(super::memory::find(&self.query, cx)));
            col().child(row().mb(px(14.)).gap(px(16.)).child(pick).child(div().flex_1()).children(find)).child(if on { self.accounts(cx) } else { self.browse(w > 760., cx) }).children(error).into_any_element()
        } else {
            let wait = at == 2 && !self.data.contains_key("market:list"); let groups = if at == 2 { self.market_groups(cx) } else { self.groups(cx) };
            let groups = groups.into_iter().enumerate().map(|(i, (name, rows))| motion::rise(section(SharedString::from(format!("ext-{at}-{name}")), name, rows, &self.scroll, cx), ("ext-in", (at * 10 + i) as u64 + self.shown * 100), 12., 50 * i.min(4) as u64, cx)).collect::<Vec<_>>();
            col().child(row().items_start().gap(px(32.)).mb(px(14.)).child(lead(if wait { "Loading the market…" } else if at == 2 { "Tools picked for Dispatch. Each one runs on this computer and has its own tab in the rail." } else { "Programs on this computer that your agents can use. You turn them on for each agent under Agents." })).child(div().flex_1()).child(auto)).children(error).children(groups).into_any_element()
        };
        let task = self.task.as_ref().map(|j| { let words = match (j.kind, j.done) { (Kind::Terminal, _) => format!("{}, terminal", j.label), (_, Some(0)) => "Finished".into(), (_, Some(c)) => format!("Exited with code {c}"), (Kind::Remove, _) => format!("Uninstalling {}…", j.label), _ => format!("Installing {}…", j.label) }; let hint = if j.label == "ComfyUI" && j.kind == Kind::Install { "Downloads the official Windows portable build (several GB)." } else { "" };
            drawer_in(true, words, hint, button("tool-task", if j.done.is_some() || j.kind == Kind::Terminal { "Close" } else { "Hide" }, false, false, cx).on_click(cx.listener(|s, _, w, cx| s.close_task(w, cx))).into_any_element(), j.view.clone(), cx) })
            .map(|d| { let h = (f32::from(window.viewport_size().height) * 0.38).max(220.); let low = self.task_shut; div().w_full().flex_none().overflow_hidden().child(div().w_full().h(px(h)).child(d)).with_spring("task-fold", SpringAnimation::new(SpringConfig::new(300., 35., 1.)).to(if low { 0f32 } else { 1f32 }).from(0f32), move |e, v| e.h(px(h * v.clamp(0., 1.)))) });
        col().size_full().child(page_head(title, act.into_iter().collect()).max_w(px(measure(window)))).child(div().id(("ext", at)).flex_1().min_h_0().track_scroll(&self.scroll).overflow_y_scroll().child(div().w_full().max_w(px(measure(window))).mx_auto().px(px(32.)).pb(px(32.)).child(body))).children(task).children(self.sheet_view(window, cx)).children(self.form_view(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn times_ahead_read_well() { assert_eq!(until(30_000, 0), "in a minute"); assert_eq!(until(300_000, 0), "in 5 min"); assert_eq!(until(3 * 3_600_000, 0), "in 3 h"); }
    #[::core::prelude::v1::test]
    fn a_chosen_file_becomes_a_command() { let r = runs(std::path::Path::new("C:/my tools/image-api.py")); assert_eq!(r["command"], "python \"C:/my tools/image-api.py\""); assert_eq!(r["name"], "image api"); assert_eq!(r["cwd"], "C:/my tools"); }
    #[::core::prelude::v1::test]
    fn pictures_come_from_data_addresses() { assert!(picture("data:image/png;base64,iVBORw0KGgo=").is_some()); assert!(picture("https://x/y.png").is_none()); }
    #[::core::prelude::v1::test]
    fn accounts_belong_to_their_app() { assert_eq!(app_of(&json!({ "id": "github__2", "catalog": "github" })), "github"); assert_eq!(app_of(&json!({ "id": "custom-1" })), "custom-1"); }
}
