//! The window: top bar, rail, the page in the middle and the team on the right.
pub mod actions; pub mod automations; pub mod bars; pub mod boot; pub mod cards; pub mod chat; pub mod context; pub mod dials; pub mod effort; pub mod enlist; pub mod extensions; pub mod files; pub mod glow; pub mod home; pub mod film; pub mod live; pub mod makers; pub mod take; pub mod kit; pub mod map; pub mod memory; pub mod mention; pub mod moving; pub mod note; pub mod overlay; pub mod overview; pub mod pages; pub mod panels; pub mod parts; pub mod picker; pub mod providers; pub mod question; pub mod roster; pub mod search; pub mod servers; pub mod settings; pub mod setup; pub mod share; pub mod shelf; pub mod side; pub mod skills; pub mod steps; pub mod strip; pub mod tools; pub mod custom_ai; pub mod bellyflop; pub mod vault; pub mod update; pub mod remote; pub mod music; mod web; pub mod windows;
use crate::{model::{Link, Store}, motion, term::TerminalView, theme::t};
use gpui_kit::{prelude::FluentBuilder as _, *};
use kit::*;
use std::collections::{HashMap, HashSet};

/// How wide "Ask" is beside the page.
const ASIDE: f32 = 400.;
/// What lies above and below the side of the chat: the top bar and the line at the bottom.
const LIVE_ABOVE: f32 = 96.;
#[derive(Clone, Copy, PartialEq)] pub enum Mode { Chat, Terminal }
#[derive(Clone, Copy, PartialEq)] pub enum Tab { Changes, Outputs, Terminals }
pub struct Shell { account_ask: Option<(String, Entity<question::Question>, [Subscription; 2])>, account_off: std::collections::HashSet<String>, panels: panels::Panels, store: Entity<Store>, chat: Entity<chat::Chat>, terms: HashMap<String, Entity<TerminalView>>, page: &'static str, visit: u64, mode: Mode, tab: Tab, side: bool, search: Option<Entity<search::Search>>,
    phone_asked: String, office: Entity<web::Office>, live: Entity<live::Live>, column: Option<Entity<side::Column>>, column_seen: std::time::Instant, aside_seen: std::time::Instant, player: Option<Entity<web::Player>>, film: Option<Entity<film::Film>>, boot: boot::Boot, picker: Entity<remote::Picker>, notes: Option<Entity<gpui_kit::component::text::TextViewState>>, badge: String, seen: bool, mine: bool, menu: Option<overlay::Menu>, setup: bool, setup_low: bool, setup_find: Option<Entity<gpui_kit::component::input::InputState>>, confirm: Option<overlay::Confirm>, aside: Option<Entity<overlay::Aside>>, aside_open: bool, auto: Option<Entity<automations::Automations>>, enlist: Option<Entity<enlist::Enlist>>, home: Entity<home::Home>, overview: Entity<overview::Overview>, settings: Entity<settings::Settings>, providers: Entity<providers::Providers>, roster: Entity<roster::Roster>, extensions: Entity<extensions::Extensions>, servers: Entity<servers::Servers>, shelf: Entity<shelf::Shelf>, skills: Entity<skills::Skills>, memory: Entity<memory::Memory>, vault: Entity<vault::Vault>, share: Entity<share::Share>, bubble: Entity<memory::Bubble>, brain: usize, folded: HashSet<&'static str>, card: Option<cards::Card>, card_turn: u64, card_over: bool, card_hot: Option<cards::About>, reading: Option<cards::About>, hot: Option<usize>, menus: u64, ctx: bool, ctx_kept: bool, ctx_turn: u64, ctx_windows: (String, Vec<u64>, Option<u64>), look: Option<Entity<strip::Look>>, sheet: Option<Entity<windows::Sheet>>, tools: Entity<tools::Tools>, files: Entity<files::Files>, tab_menu: bool, trust: Entity<windows::Trust>, focus: FocusHandle }
actions!(dispatch, [ToggleSide, ToggleTerminal, ToggleSearch, Quit]);

static FRAMES: std::sync::LazyLock<Option<std::sync::Mutex<(std::fs::File, std::time::Instant)>>> = std::sync::LazyLock::new(|| Some(std::sync::Mutex::new((std::fs::File::create(std::env::var_os("DISPATCH_NATIVE_FRAMES")?).ok()?, std::time::Instant::now()))));

/// The whole window: the app itself and, over it, the thin layer of what moves while an agent works (motion::layer). While only that layer
/// moves, or the scroll of a waiting memory suggestion, the app under it is used as it was drawn. As soon as the app itself changes in several frames in a row (somebody scrolls or types)
/// it draws the usual way for a moment, because then its own parts, kept one by one, are the better thing to reuse.
pub struct Frame { shell: Entity<Shell>, kept: u32, misses: u32, drawn: u64, busy: std::time::Instant }
thread_local! { static DRAWN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
impl Frame { pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self { crate::motion::layer_of(cx.entity_id()); Self { shell: cx.new(|cx| Shell::new(window, cx)), kept: 0, misses: 0, drawn: 0, busy: std::time::Instant::now() } } }
impl Render for Frame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bubble = self.shell.read(cx).bubble.clone(); let waits = bubble.read(cx).waits(); let th = t(cx);
        let began = std::time::Instant::now(); let drawn = DRAWN.get(); let moved = std::mem::replace(&mut self.drawn, drawn) != drawn; let layer = crate::motion::layer_busy();
        // The first frame that keeps the app has nothing kept yet and draws it once.
        self.misses = if self.kept >= 2 && moved { self.misses + 1 } else { 0 }; if self.misses >= 2 { self.busy = began; }
        let keep = (layer || waits) && self.busy.elapsed() > std::time::Duration::from_millis(200); self.kept = if keep { self.kept + 1 } else { 0 };
        // For the tests: how far apart the frames are, how long each one takes, and whether the app itself was drawn.
        let clock = FRAMES.as_ref().map(|f| gpui_kit::canvas(|_, _, _| (), move |_, _, _, _| { use std::io::Write as _; if let Ok(mut f) = f.lock() { let gap = began.duration_since(f.1).as_secs_f64() * 1000.; f.1 = began; let _ = writeln!(f.0, "{gap:.2} {:.2} {}", began.elapsed().as_secs_f64() * 1000., (DRAWN.get() != drawn) as u8); } }).absolute().size_0());
        div().relative().size_full().text_color(th.text).font_family(th.fonts.ui.clone()).text_size(px(14.)).child(if keep { self.shell.clone().cached(side::full()).into_any_element() } else { self.shell.clone().into_any_element() }).when(layer, |d| d.child(crate::motion::layer())).child(bubble).children(clock.map(|c| deferred(c).with_priority(9)))
    }
}

/// The grip between the files and the chat, while it is held.
struct Grip;
/// The one between the chat and a tool's live view.
struct LiveGrip;
thread_local! { /// The edge of the live side is held.
    static STRETCHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
impl Render for LiveGrip { fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement { div() } }
impl Render for Grip { fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement { div() } }

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = cx.new(Store::new); let chat = { let s = store.clone(); cx.new(|cx| chat::Chat::new(s, window, cx)) };
        cx.observe(&store, |_, _, cx| cx.notify()).detach(); cx.subscribe(&chat, |s: &mut Self, _, e: &chat::Recipients, cx| s.recipients(e.0, cx)).detach(); let tools = { let s = store.clone(); cx.new(|cx| tools::Tools::new(s, window, cx)) }; cx.subscribe_in(&tools, window, |s: &mut Self, _, e: &overlay::Ask, w, cx| s.from_page(e, w, cx)).detach(); cx.subscribe_in(&tools, window, |s: &mut Self, t, e: &tools::ToolEvent, w, cx| { let tools::ToolEvent::Open(id) = e; let t = t.clone(); s.visit += (s.page == "tool") as u64; s.open_tool(id, w, cx); if t.read(cx).calls(id) { t.read(cx).command(id, "open-call", cx); } }).detach(); let trust = cx.new(|cx| windows::Trust::new(store.clone(), cx)); cx.subscribe_in(&trust, window, |s: &mut Self, _, e: &windows::Open, w, cx| { s.mode = Mode::Terminal; s.select(e.0.clone(), w, cx); }).detach(); cx.subscribe_in(&chat, window, |s: &mut Self, _, e: &chat::Want, w, cx| s.from_chat(e, w, cx)).detach(); let focus = cx.focus_handle(); let c = chat.clone();
        let home = { let s = store.clone(); cx.new(|cx| home::Home::new(s, window, cx)) }; cx.subscribe_in(&home, window, |s: &mut Self, _, e, w, cx| s.from_home(e, w, cx)).detach();
        let settings = { let s = store.clone(); cx.new(|cx| settings::Settings::new(s, window, cx)) }; cx.subscribe_in(&settings, window, |s: &mut Self, _, e, w, cx| s.from_page(e, w, cx)).detach();
        let providers = { let s = store.clone(); cx.new(|cx| providers::Providers::new(s, window, cx)) }; cx.subscribe_in(&providers, window, |s: &mut Self, _, e, w, cx| s.from_page(e, w, cx)).detach();
        let roster = { let s = store.clone(); cx.new(|cx| roster::Roster::new(s, window, cx)) }; cx.subscribe_in(&roster, window, |s: &mut Self, _, e, w, cx| s.from_page(e, w, cx)).detach();
        let extensions = { let s = store.clone(); cx.new(|cx| extensions::Extensions::new(s, window, cx)) }; cx.subscribe_in(&extensions, window, |s: &mut Self, _, e, w, cx| s.from_page(e, w, cx)).detach();
        let servers = { let s = store.clone(); cx.new(|cx| servers::Servers::new(s, window, cx)) }; cx.subscribe_in(&servers, window, |s: &mut Self, _, e, w, cx| s.from_page(e, w, cx)).detach(); cx.observe(&servers, |_, _, cx| cx.notify()).detach();
        let skills = { let s = store.clone(); cx.new(|cx| skills::Skills::new(s, window, cx)) }; cx.subscribe_in(&skills, window, |s: &mut Self, _, e, w, cx| s.from_page(e, w, cx)).detach();
        let memory = { let s = store.clone(); cx.new(|cx| memory::Memory::new(s, window, cx)) }; cx.subscribe_in(&memory, window, |s: &mut Self, _, e, w, cx| s.from_page(e, w, cx)).detach();
        let vault = { let s = store.clone(); cx.new(|cx| vault::Vault::new(s, window, cx)) }; cx.subscribe_in(&vault, window, |s: &mut Self, _, e, w, cx| s.from_page(e, w, cx)).detach();
        let share = { let s = store.clone(); cx.new(|cx| share::Share::new(s, window, cx)) }; cx.subscribe_in(&share, window, |s: &mut Self, _, e, w, cx| s.from_page(e, w, cx)).detach();
        let bubble = { let s = store.clone(); cx.new(|cx| memory::Bubble::new(s, window, cx)) };
        let overview = { let s = store.clone(); cx.new(|cx| overview::Overview::new(s, cx)) }; cx.subscribe_in(&overview, window, |s: &mut Self, _, e, w, cx| match e { overview::OverviewEvent::Message(n) => { s.mode = Mode::Chat; s.select(n.clone(), w, cx) } overview::OverviewEvent::Open(n) => { s.mode = Mode::Terminal; s.select(n.clone(), w, cx) } overview::OverviewEvent::Home => s.go("home", w, cx), overview::OverviewEvent::About(n, here, at) => s.hover_card(cards::About::Agent(n.clone()), *here, *at, cx) }).detach();
        let files = { let s = store.clone(); cx.new(|cx| files::Files::new(s, window, cx)) }; cx.subscribe_in(&files, window, |s: &mut Self, _, e: &overlay::Ask, w, cx| s.from_page(e, w, cx)).detach(); cx.observe(&files, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&files, window, |s: &mut Self, _, e: &files::FilesEvent, w, cx| match e { files::FilesEvent::Close => s.show_files(false, w, cx), files::FilesEvent::Play(t, p, v) => s.play(t.clone(), p.clone(), *v, w, cx), files::FilesEvent::Focus => s.focus_body(w, cx) }).detach();
        window.defer(cx, move |w, cx| c.update(cx, |c, cx| c.focus(w, cx)));
        cx.subscribe_in(&store, window, |s: &mut Self, _, e: &crate::model::Feed, w, cx| if let crate::model::Feed::Note(c, v) = e { match c.as_str() {
            "opened" => { s.terms.clear(); if *v == serde_json::json!(false) { s.go("home", w, cx); } else if s.page == "home" || s.page == "chat" { s.go("chat", w, cx); } }
            "desk" => s.panel(v, cx),
            "tray-nav" => if let Some(p) = v["view"].as_str().and_then(|p| pages::PAGES.iter().find(|x| x.id == p)) { s.go(p.id, w, cx); },
            "mobile:status" => { let p = &v["pairing"]; let dev = p["device"].as_str().unwrap_or("").to_string();
                match p["phone"].as_str() {
                    Some(phone) if s.phone_asked != dev => { s.phone_asked = dev.clone(); let title = if crate::lang::turkish() { format!("{phone} bağlanmak istiyor") } else { format!("{phone} wants to connect") };
                        s.ask_first(&title, "Allow it only if it is yours: it can run commands on this computer.".into(), "Allow", false, move |s, _, cx| { let d = dev.clone(); s.store.update(cx, |st, cx| st.act("mobile:allow", serde_json::json!([d, true]), cx)); }, cx); }
                    Some(_) => {}
                    None => if !std::mem::take(&mut s.phone_asked).is_empty() && s.confirm.as_ref().is_some_and(|c| c.button == "Allow") { s.confirm = None; cx.notify(); }
                } }
            "voice-toggle" => { if s.page != "chat" || s.mode != Mode::Chat { s.mode = Mode::Chat; s.go("chat", w, cx); } s.chat.update(cx, |c, cx| c.voice_key(w, cx)); }
            "voice-result" => { let x = v.as_str().unwrap_or("").to_string(); if s.page != "chat" || s.mode != Mode::Chat { s.mode = Mode::Chat; s.go("chat", w, cx); } s.chat.update(cx, |c, cx| c.add_words(&x, w, cx)); }
            _ => {} } }).detach();
        if crate::core::live() {
            // The close button keeps the agents running: the window goes to the tray. Quit in the tray menu (or Ctrl Q) ends it.
            let st = store.clone(); window.on_window_should_close(cx, move |_, cx| { crate::shell::hide(); st.update(cx, |s, cx| s.act("window:state", serde_json::json!([{ "visible": false, "focus": false }]), cx)); false });
            cx.on_app_quit(|s: &mut Self, cx| { let c = s.store.read(cx).core.clone(); cx.background_spawn(async move { if let Some(c) = c { c.quit(); } }) }).detach();
        }
        cx.observe_window_activation(window, |s: &mut Self, w, cx| { let on = w.is_window_active(); s.store.update(cx, |s, cx| if s.core.is_some() { s.act("window:state", serde_json::json!([if on { serde_json::json!({ "focus": true, "visible": true }) } else { serde_json::json!({ "focus": false }) }]), cx) }); }).detach();
        let picker = { let s = store.clone(); cx.new(|cx| remote::Picker::new(s, window, cx)) };
        let office = { let s = store.clone(); cx.new(|cx| web::Office::new(s, window, cx)) }; cx.observe(&office, |_, _, cx| cx.notify()).detach();
        let live = { let (s, l) = (store.clone(), tools.clone()); cx.new(|cx| live::Live::new(s, l, window, cx)) }; cx.observe(&live, |_, _, cx| cx.notify()).detach(); cx.subscribe_in(&live, window, |s: &mut Self, _, e: &live::LiveEvent, w, cx| s.open_tool(&e.0, w, cx)).detach(); chat.update(cx, |c, cx| c.watch(live.clone(), cx));
        let shelf = { let (s, tl, sv) = (store.clone(), tools.clone(), servers.clone()); cx.new(|cx| shelf::Shelf::new(s, tl, sv, window, cx)) };
        cx.subscribe_in(&shelf, window, |s: &mut Self, _, e: &shelf::ShelfEvent, w, cx| match e { shelf::ShelfEvent::Server(id) => { s.go("servers", w, cx); let id = id.clone(); s.servers.update(cx, |s, cx| s.open(id, w, cx)); } shelf::ShelfEvent::Opened(on) => { if !on && s.page == "chat" { s.focus_body(w, cx); } cx.notify(); } }).detach();
        Self { shelf, phone_asked: String::new(), account_ask: None, account_off: Default::default(), panels: Default::default(), office, live, column: None, column_seen: std::time::Instant::now(), aside_seen: std::time::Instant::now(), player: None, film: None, boot: Default::default(), notes: None, picker, badge: String::new(), seen: crate::native::pref("notes-seen").as_deref() == Some(env!("CARGO_PKG_VERSION")), mine: false, store, chat, terms: HashMap::new(), page: "chat", visit: 0, mode: Mode::Chat, tab: Tab::Changes, side: true, search: None, menu: None, setup: false, setup_low: false, setup_find: None, confirm: None, aside: None, aside_open: false, auto: None, enlist: None, home, overview, settings, providers, roster, extensions, servers, skills, memory, vault, share, bubble, brain: 0, folded: side::folded(), card: None, card_turn: 0, card_over: false, card_hot: None, reading: None, hot: None, menus: 0, ctx: false, ctx_kept: false, ctx_turn: 0, ctx_windows: Default::default(), look: None, sheet: None, tools, files, tab_menu: false, trust, focus }
    }
    /// A video over the whole window, until it is small again.
    fn enlarge(&mut self, f: Entity<film::Film>, window: &mut Window, cx: &mut Context<Self>) { cx.subscribe_in(&f, window, |s: &mut Self, f, e: &film::FilmEvent, w, cx| if matches!(e, film::FilmEvent::Small) && s.film.as_ref() == Some(f) { s.film = None; s.focus_body(w, cx); cx.notify(); }).detach(); f.read(cx).focus.clone().focus(window, cx); self.film = Some(f); cx.notify(); }
    /// A sound or a video plays inside the window.
    fn play(&mut self, title: String, path: std::path::PathBuf, video: bool, window: &mut Window, cx: &mut Context<Self>) {
        if video { let f = cx.new(|cx| film::Film::new(title, path, false, window, cx)); self.enlarge(f, window, cx); return }
        let v = cx.new(|cx| web::Player::new(title, path, window, cx)); cx.subscribe_in(&v, window, |s: &mut Self, _, _: &web::Shut, w, cx| { s.player = None; s.focus_body(w, cx); cx.notify(); }).detach(); self.player = Some(v); cx.notify();
    }
    pub fn open_tool(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) { self.go("tool", window, cx); self.tools.update(cx, |t, cx| t.show(Some(id), window, cx)); }
    pub fn go(&mut self, page: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if page == "memory" { self.brain = 1; return self.go("brain", window, cx) } if page != "settings" { self.settings.update(cx, |s, cx| { s.quiet(); s.remote.update(cx, |r, cx| r.show(false, window, cx)); }); }
        if page != "tool" { self.tools.update(cx, |t, cx| t.show(None, window, cx)); }
        if self.page != page { self.page = page; self.visit += 1; } self.card = None; self.card_over = false; self.card_hot = None; self.card_turn += 1;
        self.overview.update(cx, |o, cx| o.show(page == "overview", cx)); self.extensions.update(cx, |e, cx| e.show(page == "extensions", window, cx));
        if page == "chat" { self.focus_body(window, cx); } else if page == "home" { self.home.update(cx, |h, cx| h.load(cx)); } else if page == "overview" || page == "extensions" {} else if page == "servers" { self.servers.update(cx, |s, cx| s.load(window, cx)); } else if page == "settings" { self.settings.update(cx, |s, cx| s.load(window, cx)); } else if page == "providers" { self.providers.update(cx, |p, cx| p.load(window, cx)); } else if page == "agents" { self.roster.update(cx, |r, cx| r.load(window, cx)); } else if page == "brain" { self.open_brain(self.brain, window, cx); } else if page == "share" { self.share.update(cx, |s, cx| s.load(window, cx)); } else { self.store.update(cx, |s, cx| for x in pages::spec(page).sections { s.load_page(x.channel, cx) }); }
        cx.notify();
    }
    /// Brain has three parts: skills, memory and the second brain.
    fn open_brain(&mut self, part: usize, window: &mut Window, cx: &mut Context<Self>) { self.brain = part; match part { 0 => self.skills.update(cx, |s, cx| s.load(window, cx)), 1 => self.memory.update(cx, |m, cx| m.load(window, cx)), _ => self.vault.update(cx, |v, cx| v.load(window, cx)) } cx.notify(); }
    fn brain_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity().downgrade(); let body: AnyElement = match self.brain { 0 => self.skills.clone().into_any_element(), 1 => self.memory.clone().into_any_element(), _ => self.vault.clone().into_any_element() };
        col().size_full().child(section_tabs("brain-tab", &["Skills", "Memory", "Second brain"], self.brain, move |i, w, cx| { let _ = me.update(cx, |s, cx| s.open_brain(i, w, cx)); }, cx)).child(motion::rise(div().flex_1().min_h_0().child(body), ("brain-in", self.brain), 8., 0, cx)).into_any_element()
    }
    pub fn select(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) { self.store.update(cx, |s, cx| { s.selected = name; cx.notify(); }); self.go("chat", window, cx); }
    fn terminal(&mut self, name: &str, cx: &mut Context<Self>) -> Entity<TerminalView> { let store = self.store.clone(); self.terms.entry(name.into()).or_insert_with(|| cx.new(|cx| TerminalView::new(name.into(), store, cx))).clone() }
    /// The keyboard goes to what is on screen: the terminal, or the message box.
    fn focus_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = (self.mode == Mode::Terminal).then(|| self.store.read(cx).selected.clone());
        match name { Some(n) => { let v = self.terminal(&n, cx); v.update(cx, |v, cx| { v.claim(cx); v.focus(window, cx); }); } None => self.chat.update(cx, |c, cx| c.focus(window, cx)) }
    }
    /// Terminals of the user's own lie under the editor, inside Files.
    pub fn show_shell(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) { self.to_files(window, cx); self.files.update(cx, |f, cx| f.show_shell(name, window, cx)); cx.notify(); }
    fn to_files(&mut self, window: &mut Window, cx: &mut Context<Self>) { if self.page != "chat" { self.go("chat", window, cx); } if !self.files.read(cx).open { self.show_files(true, window, cx); } }
    pub fn show_files(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) { self.files.update(cx, |f, cx| f.show(on, window, cx)); if !on { self.focus_body(window, cx); } cx.notify(); }
    /// How wide the files may be: the chat next to them keeps its room.
    /// Only the tree, and with the editor.
    fn files_width(&self, window: &Window, cx: &App) -> (f32, f32) { let room = f32::from(window.viewport_size().width) - 76. - 3. * t(cx).shape.gutter - self.side_room(window, cx) - self.live_width(window, cx) - 407.; let f = self.files.read(cx); let room = room.max(320.); (f.tree_width.min(room), f.width.max(f.tree_width).min(room)) }
    pub fn open_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) { self.to_files(window, cx); self.files.update(cx, |f, cx| f.new_shell(None, window, cx)); }
    /// Ctrl `: the terminals come up under the editor, or go away again.
    pub fn toggle_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) { let shown = self.page == "chat" && self.files.read(cx).open && self.files.read(cx).term_open; if !shown { self.to_files(window, cx); } self.files.update(cx, |f, cx| if shown { f.hide_terms(cx) } else if !f.term_open { f.toggle_terms(window, cx) } else { f.focus_term(window, cx) }); }

    fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.take().is_some() { self.chat.update(cx, |c, cx| c.focus(window, cx)); cx.notify(); return }
        let items = self.store.read(cx).agents.iter().map(|a| (search::Pick::Agent(a.name.clone()), a.name.clone(), "Agent")).chain(pages::PAGES.iter().map(|p| (search::Pick::Page(p.id), p.title.to_string(), "View"))).collect();
        let s = cx.new(|cx| search::Search::new(items, window, cx));
        cx.subscribe_in(&s, window, |s: &mut Self, _, e: &search::Done, w, cx| { s.search = None; match &e.0 { Some(search::Pick::Agent(n)) => s.select(n.clone(), w, cx), Some(search::Pick::Page(p)) => s.go(p, w, cx), None => s.chat.update(cx, |c, cx| c.focus(w, cx)) } cx.notify(); }).detach();
        self.search = Some(s); cx.notify();
    }
    fn from_chat(&mut self, e: &chat::Want, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            chat::Want::File(p) => { let p = p.clone(); self.show_files(true, window, cx); self.files.update(cx, |f, cx| f.open_file(p, Some(true), None, window, cx)); }
            chat::Want::Setup(low) => { let same = self.setup && self.setup_low == *low; self.setup = !same; self.setup_low = *low; self.find_model(window, cx); self.card = None; self.card_over = false; cx.notify(); }
            chat::Want::Context(over) => self.look_context(*over, cx),
            chat::Want::Play(title, path, video) => self.play(title.clone(), path.clone(), *video, window, cx),
            chat::Want::Enlarge(f) => self.enlarge(f.clone(), window, cx),
            chat::Want::Terminal => { self.mode = Mode::Terminal; self.visit += 1; self.focus_body(window, cx); }
            chat::Want::Look(l, i) => { let (l, i) = (l.clone(), *i); let v = cx.new(|cx| strip::Look::new(l, i, window, cx)); cx.subscribe_in(&v, window, |s: &mut Self, _, _: &strip::Shut, w, cx| { s.look = None; s.focus_body(w, cx); cx.notify(); }).detach(); self.look = Some(v); }
        }
        cx.notify();
    }
    /// The files beside the chat, with the grip between them: 0 is closed, 1 only the tree, 2 with the editor, so
    /// closing the last file glides the same way as opening the first.
    fn files_slot(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let g = t(cx).shape.gutter; let open = self.files.read(cx).open; let (narrow, wide) = self.files_width(window, cx); let compact = self.files.update(cx, |f, _| { f.room = (narrow, wide); f.compact() }); let left = 76. + 2. * g;
        let files = self.files.clone();
        div().h_full().flex_none().overflow_hidden().flex().with_spring("files-w", SpringAnimation::new(SpringConfig::new(300., 34., 1.)).to(if !open { 0f32 } else if compact { 1. } else { 2. }), move |e, v| e.w(px((narrow + g) * v.clamp(0., 1.) + (wide - narrow) * (v - 1.).max(0.))).opacity(v.clamp(0., 1.))).map_element(move |e| e.child(div().flex_1().min_w(px(narrow)).h_full().child(files.cached(side::full())))
            .child(div().id("files-grip").w(px(g)).h_full().flex_none().cursor(CursorStyle::ResizeLeftRight).on_drag(Grip, |_, _, _, cx| cx.new(|_| Grip)))).into_any_element()
            .map(|e| div().id("files-slot").h_full().flex_none().child(e).on_drag_move(cx.listener(move |s, e: &DragMoveEvent<Grip>, _, cx| { let x = f32::from(e.event.position.x) - left; s.files.update(cx, |f, cx| f.resize(x, cx)); })).on_mouse_up(MouseButton::Left, cx.listener(|s, _, w, cx| if cx.has_active_drag() { s.files.update(cx, |f, cx| f.keep_width(w, cx)); })).on_mouse_up_out(MouseButton::Left, cx.listener(|s, _, w, cx| if cx.has_active_drag() && s.files.read(cx).open { s.files.update(cx, |f, cx| f.keep_width(w, cx)); })))
    }
    /// How wide a tool's live view is with the gap before it, 0 while it is closed: the chat keeps its room, and the right column leaves when both do not fit.
    pub fn live_width(&self, window: &Window, cx: &App) -> f32 { if !self.live.read(cx).open { return 0. } self.live_room(window, cx) }
    fn live_room(&self, window: &Window, cx: &App) -> f32 { let l = self.live.read(cx); let g = t(cx).shape.gutter; let room = f32::from(window.viewport_size().width) - 76. - 3. * g - 420.; l.wide(f32::from(window.viewport_size().height) - LIVE_ABOVE, room) + g }
    pub fn side_fits(&self, window: &Window, cx: &App) -> bool { let w = self.live_width(window, cx); let g = t(cx).shape.gutter; self.side && (w == 0. || self.page != "chat" || f32::from(window.viewport_size().width) - 76. - 4. * g - w - 340. >= 420.) }
    /// Whether "Ask" stands beside the page, in the place of the right column. In a small window it lies over the page instead.
    pub fn aside_docks(&self, window: &Window, cx: &App) -> bool { let w = if self.page == "chat" { self.live_width(window, cx) } else { 0. }; self.aside_open && f32::from(window.viewport_size().width) - 76. - 4. * t(cx).shape.gutter - w - ASIDE >= 420. }
    /// What the right side of the chat takes, with the gap before it.
    pub fn side_room(&self, window: &Window, cx: &App) -> f32 { let g = t(cx).shape.gutter; if self.aside_docks(window, cx) { ASIDE + g } else if self.side_fits(window, cx) { 340. + g } else { 0. } }
    /// The button of the right column: while "Ask" stands there, the column comes back in its place.
    pub fn toggle_side(&mut self, window: &mut Window, cx: &mut Context<Self>) { if self.aside_docks(window, cx) { self.side = true; self.toggle_aside(window, cx); return } if self.side && !self.side_fits(window, cx) { self.live.update(cx, |l, cx| l.show(false, window, cx)); } else { self.side = !self.side; } cx.notify(); }
    fn live_slot(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let g = t(cx).shape.gutter; let (open, shown) = { let l = self.live.read(cx); (l.open, l.shown()) }; let to = self.live_room(window, cx) - g; let (w, moving) = self.live.update(cx, |l, _| l.glide(to)); let w = w + g; if moving { window.request_animation_frame(); } let right = f32::from(window.viewport_size().width) - g - self.side_room(window, cx); let live = self.live.clone();
        let grip = div().id("live-grip").w(px(g)).h_full().flex_none().cursor(CursorStyle::ResizeLeftRight).on_drag(LiveGrip, |_, _, _, cx| { STRETCHED.set(true); cx.new(|_| LiveGrip) });
        let inner = div().h_full().overflow_hidden().flex().with_spring("live-w", SpringAnimation::new(SpringConfig::new(300., 34., 1.)).to(if open { 1f32 } else { 0f32 }), move |e, v| e.w(px(w * v.max(0.))).opacity(v.clamp(0., 1.))).map_element(move |e| e.child(grip).child(div().w(px(w - g)).flex_none().h_full().when(shown, |d| d.child(live))));
        div().id("live-slot").h_full().flex_none().child(inner).on_drag_move(cx.listener(move |s, e: &DragMoveEvent<LiveGrip>, _, cx| { let x = right - f32::from(e.event.position.x); s.live.update(cx, |l, cx| l.resize(x, cx)); })).on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, cx| if cx.has_active_drag() { s.live.read(cx).keep_width(); })).on_mouse_up_out(MouseButton::Left, cx.listener(|s, _, _, cx| if cx.has_active_drag() && s.live.read(cx).open { s.live.read(cx).keep_width(); }))
    }
    fn chat_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let name = (self.mode == Mode::Terminal).then(|| self.store.read(cx).selected.clone());
        let body: AnyElement = match name { Some(n) => self.terminal(&n, cx).cached(side::full()).into_any_element(), None => self.chat.clone().cached(side::full()).into_any_element() };
        let (terminal, ground) = (self.mode == Mode::Terminal, t(cx).surface);
        let drag = cx.listener(|s: &mut Self, e: &DragMoveEvent<web::StageGrip>, _, cx| { let (y, h) = (f32::from(e.event.position.y - e.bounds.origin.y), f32::from(e.bounds.size.height)); s.office.update(cx, |o, cx| o.resize(y, h, cx)); });
        col().size_full().rounded(px(t(cx).shape.lg)).overflow_hidden().when(terminal, |d| d.bg(t(cx).term_bg)).on_drag_move(drag).child(self.office.clone())
            // The words of the chat go on under the header and fade away there. A terminal keeps all its lines, so it begins below it.
            .child(div().relative().flex_1().min_h_0().child(div().size_full().when(terminal, |d| d.pt(px(bars::HEAD))).child(motion::rise(div().size_full().child(body), ("mode-in", self.visit), 8., 0, cx)))
                .when(!terminal, |d| d.child(div().absolute().top_0().left_0().right_0().h(px(bars::HEAD + 36.)).rounded_t(px(t(cx).shape.lg)).bg(linear_gradient(180., linear_color_stop(ground, 0.36), linear_color_stop(ground.opacity(0.), 1.)))))
                .child(div().absolute().top_0().left_0().right_0().child(self.head(window, cx)))).into_any_element()
    }
}

impl Shell {
    /// Before it goes on with a long chat Claude asks too, saying how much of the limit that takes: the same window.
    /// Claude's question after its account was switched ("copy this conversation to the new account?", then "Continue / Go back")
    /// in the middle of the window, on every page and in the terminal too, so it is not missed. Closing it leaves the card in the chat.
    fn account_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let found = self.store.read(cx).questions.iter().find(|(_, q)| (q["account"] == serde_json::json!(true) || q["resume"] == serde_json::json!(true)) && !self.account_off.contains(q["id"].as_str().unwrap_or(""))).map(|(a, q)| (a.clone(), q.clone()));
        let Some((agent, q)) = found else { self.account_ask = None; return None };
        let id = q["id"].as_str().unwrap_or("").to_string();
        if self.account_ask.as_ref().is_none_or(|(i, _, _)| *i != id) {
            let store = self.store.clone(); let a = agent.clone(); let e = cx.new(|cx| question::Question::new(store, a, q.clone(), window, cx).plain());
            let (i2, a2) = (id.clone(), agent.clone());
            let sub = cx.subscribe_in(&e, window, move |s, _, _: &question::InTerminal, w, cx| { s.account_off.insert(i2.clone()); s.mode = Mode::Terminal; s.select(a2.clone(), w, cx); cx.notify(); });
            let fresh = cx.subscribe_in(&e, window, |s, _, _: &question::NewChat, _, cx| s.new_chat(cx));
            self.account_ask = Some((id.clone(), e, [sub, fresh]));
        }
        let e = self.account_ask.as_ref().map(|(_, e, _)| e.clone())?; let me = cx.entity().downgrade();
        let close: std::rc::Rc<dyn Fn(&mut Window, &mut App)> = std::rc::Rc::new(move |_, cx| { let _ = me.update(cx, |s, cx| { s.account_off.insert(id.clone()); cx.notify(); }); });
        let long = self.store.read(cx).questions.get(&agent).is_some_and(|q| q["resume"] == serde_json::json!(true));
        Some(overlay::modal(if long { "resume-question" } else { "account-question" }, if long { format!("{agent}: this chat is long") } else { format!("{agent}: the Claude account changed") }, 600., e.into_any_element(), div().into_any_element(), close, window, cx))
    }
}
impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let g = px(th.shape.gutter); let page = self.page; let docked = self.aside_docks(window, cx);
        DRAWN.set(DRAWN.get() + 1); motion::layer_clear("head");
        let over = self.shelf.read(cx).open || self.picker.read(cx).open() || !matches!(self.store.read(cx).remote["state"].as_str(), None | Some("local" | "connected")) || self.notes.is_some() || self.menu.is_some() || self.setup || self.ctx || self.confirm.is_some() || self.card.is_some() || (self.aside_open && !docked) || self.auto.is_some() || self.enlist.is_some() || self.search.is_some() || self.sheet.is_some() || self.look.is_some() || self.player.is_some() || self.trust.read(cx).open() || self.servers.read(cx).asking() || self.store.read(cx).toast.is_some() || self.store.read(cx).error.is_some(); let (under, over) = (over || cx.has_active_drag(), over || self.film.is_some()); let talks = page == "chat" && self.mode == Mode::Chat; self.chat.update(cx, |c, cx| c.place_film(talks, under, window, cx)); self.tools.update(cx, |t, cx| t.cover(over, window, cx)); let (here, held) = (page == "chat" && !self.store.read(cx).needs_folder, over || cx.has_active_drag());
        // What moves on this page moves in the layer, unless something lies over the page.
        let bare = !held && self.store.read(cx).opening.is_none();
        let moves = if page == "chat" && self.mode != Mode::Chat { "" } else { page }; if motion::layer_for(moves, bare) { let (chat, overview) = (self.chat.entity_id(), self.overview.entity_id()); window.on_next_frame(move |_, cx| { cx.notify(chat); cx.notify(overview); }); } self.office.update(cx, |o, cx| o.place(here, held, window, cx));
        // While something is dragged the browser gives way to its picture, so that it does not catch the mouse. Not while its own edge is held: the
        // picture stood there in the old size until it was let go. On a Mac the mouse stays with whom it was pressed on.
        if !cx.has_active_drag() { STRETCHED.set(false); } let still = if cfg!(target_os = "macos") && STRETCHED.get() { over } else { held };
        self.live.update(cx, |l, cx| l.place(here, still, window, cx));
        let inner = if page == "tool" { self.tools.update(cx, |t, cx| t.page(window, cx)) } else if page == "chat" { self.chat_page(window, cx) } else if page == "home" { self.home.clone().into_any_element() } else if page == "overview" { self.overview.clone().into_any_element() } else if page == "settings" { self.settings.clone().into_any_element() } else if page == "share" { self.share.clone().into_any_element() } else if page == "providers" { self.providers.clone().into_any_element() } else if page == "agents" { self.roster.clone().into_any_element() } else if page == "extensions" { self.extensions.clone().into_any_element() } else if page == "servers" { self.servers.clone().into_any_element() } else if page == "brain" { self.brain_page(cx) } else { pages::render(page, self.store.read(cx), cx) };
        let main = motion::rise(panel(cx).flex_1().min_w_0().h_full().child(inner), ("page", self.visit * (page != "chat") as u64 + pages::PAGES.iter().position(|p| p.id == page).unwrap_or(0) as u64 * 100_000), 10., 0, cx);
        let side_on = self.side_fits(window, cx) && (page == "chat" || (page == "overview" && self.overview.read(cx).team_tab())); if side_on { self.column_seen = std::time::Instant::now(); } let side = if self.column_seen.elapsed() > std::time::Duration::from_millis(900) { None } else { if self.column.is_none() { let me = cx.entity(); self.column = Some(cx.new(|cx| side::Column::new(&me, cx))); } self.column.clone().map(|c| c.cached(side::full())) }; let wait = { let s = self.store.read(cx); if s.link == Link::Starting { Some("Assembling your squad") } else if s.error.is_none() { s.opening } else { None } }; let gate = (self.store.read(cx).needs_folder && wait.is_none()).then(|| boot::gate(cx)); let boot = self.boot.render(wait, cx);
        let error = self.store.read(cx).error.clone().or(match &self.store.read(cx).link { Link::Failed(e) => Some(e.clone()), _ => None });
        let open = self.aside_open && !docked; if docked { self.aside_seen = std::time::Instant::now(); } let gap = th.shape.gutter;
        // It glides out with the words still in it, unless the team takes its place.
        let ask = self.aside_open; if self.bubble.read(cx).high != ask { self.bubble.update(cx, |b, cx| { b.high = ask; cx.notify(); }); }
        let stays = docked || (!side_on && !self.aside_open && self.aside_seen.elapsed() < std::time::Duration::from_millis(900)); if let Some(a) = &self.aside { let f = open; a.update(cx, |a, _| a.floats = f); }
        let side: Option<AnyElement> = if stays { self.aside.clone().map(|a| div().w(px(ASIDE + gap)).h_full().pl(px(gap)).child(motion::rise(div().size_full().child(a), "aside-in", 0., 0, cx)).into_any_element()) } else { side.map(|s| s.into_any_element()) };
        let side_to = if docked { ASIDE + gap } else if side_on { 340. + gap } else { 0. };
        let aside = self.aside.clone().filter(|_| !stays).map(|a| div().absolute().top(px(64.)).bottom(px(10.)).w(px(420.)).with_spring("aside-x", SpringAnimation::new(SpringConfig::new(300., 34., 1.)).to(if open { 1f32 } else { 0f32 }).from(0f32), |e, v| e.right(px(10. - 450. * (1. - v))).opacity(v.clamp(0., 1.))).map_element(move |e| e.child(a)));
        col().id("app").relative().overflow_hidden().track_focus(&self.focus).size_full().bg(th.bg).text_color(th.text).font_family(th.fonts.ui.clone()).text_size(px(14.))
            .on_action(cx.listener(|s, _: &ToggleSide, w, cx| s.toggle_side(w, cx))).on_action(cx.listener(|s, _: &ToggleSearch, w, cx| s.toggle_search(w, cx))).on_action(cx.listener(|s, _: &ToggleTerminal, w, cx| { s.mode = if s.mode == Mode::Chat { Mode::Terminal } else { Mode::Chat }; s.visit += 1; s.focus_body(w, cx); cx.notify(); }))
            .capture_key_down(cx.listener(Self::keys)).child(motion::smooth_wheel())
            .child(self.top(window, cx))
            .child(row().flex_1().min_h_0().items_stretch().px(g).child(self.rail(window, cx)).child(div().w(g).flex_none()).when(page == "chat", |d| d.child(self.files_slot(window, cx))).child(main).when(page == "chat", |d| d.child(self.live_slot(window, cx)))
                .child(div().h_full().flex_none().overflow_hidden().with_spring("side-w", SpringAnimation::new(SpringConfig::new(300., 34., 1.)).to(side_to), move |e, v| e.w(px(v.max(0.))).opacity((v / 340.).clamp(0., 1.))).map_element(move |e| e.children(side))))
            .child(self.foot(cx)).children(gate).child(boot).children(self.remote_gate(cx)).child(self.picker.clone()).children(self.notes_view(window, cx)).children(self.card_view(window, cx)).when_some(aside, |d, a| d.child(a)).when_some(self.auto.clone(), |d, a| d.child(a)).when_some(self.enlist.clone(), |d, a| d.child(a)).when_some(self.search.clone(), |d, s| d.child(s))
            .children(self.account_modal(window, cx)).children(self.servers.update(cx, |s, cx| s.approval(window, cx))).child(self.trust.clone()).when_some(self.sheet.clone(), |d, s| d.child(s)).children(self.context_panel(window, cx)).when_some(self.player.clone(), |d, p| d.child(p)).when_some(self.film.clone(), |d, f| d.child(f)).when_some(self.look.clone(), |d, l| d.child(deferred(l).with_priority(3))).children(self.setup_panel(window, cx).map(|p| deferred(p).with_priority(3))).when_some(self.confirm.clone(), |d, c| d.child(deferred(overlay::confirm(&c, cx)).with_priority(4))).when_some(self.menu.clone(), |d, m| d.child(deferred(overlay::menu(&m, window, cx)).with_priority(5)))
            .when_some(self.store.read(cx).toast.clone(), |d, (n, text)| d.child(div().absolute().bottom(px(52.)).left_0().right_0().flex().justify_center().child(motion::rise(row().px(px(18.)).py(px(11.)).rounded_full().bg(t(cx).overlay).border_1().border_color(t(cx).line_strong).shadow_lg().text_size(px(13.)).child(text), ("toast", n), 16., 0, cx))))
            .when_some(error, |d, e| d.child(div().absolute().bottom(px(28.)).left_0().right_0().flex().justify_center().child(motion::rise(row().id("error").control("Dismiss").gap(px(12.)).px(px(18.)).py(px(12.)).rounded(px(th.shape.md)).bg(th.overlay).border_1().border_color(th.danger).cursor_pointer().child(icon("circle-x", 15., th.danger)).child(div().max_w(px(620.)).text_size(px(13.)).child(crate::lang::tr(e))).on_click(cx.listener(|s, _, _, cx| s.store.update(cx, |s, cx| { s.error = None; if matches!(s.link, Link::Failed(_)) { s.link = Link::Starting; } cx.notify(); }))), "error-in", 18., 0, cx))))
    }
}
impl Focusable for Shell { fn focus_handle(&self, _: &App) -> FocusHandle { self.focus.clone() } }
