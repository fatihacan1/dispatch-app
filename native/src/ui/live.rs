//! A tool's live view beside the chat: what an agent makes (a 3D model, for now) while it makes it. Any tool may have one. Its
//! `/dispatch.json` names the page with `"panel": "/?panel=1"`, and while there is something to watch it says
//! `"live": {"id", "title", "step"}`; the chat then offers "Show live". It is offered only in the
//! project whose agents use the tool: one of their steps names its address. With `"quiet": true` only while an agent works.
//! A page that shows one thing of a fixed shape, like a phone, may say `"fit": {"width", "height", "x", "y"}`: the size of the thing and
//! the room around it. The side is then just as wide as the thing needs at that height.
//! With more than one such tool, each has a button of its own; pressing another one while the side is open lets the first slide out
//! and the other slide in, in the same place.
use crate::pic::img;
use super::{kit::*, tools::{Tools, address}, web};
use crate::{model::Store, motion::{self, Soft as _}, theme::t};
use futures::{StreamExt as _, channel::mpsc::{UnboundedSender, unbounded}};
use gpui_kit::{prelude::FluentBuilder as _, *};
use gpui_webview::WebView;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc, time::{Duration, Instant}};

/// What a tool says about itself: its page for the side, and what can be watched now (id, title, step, quiet).
#[derive(Clone, Debug, PartialEq)] struct Word { panel: String, now: Option<(String, String, String, bool)>, fit: Option<Fit>, own: Option<String> }
/// The size of what a page shows, and the room it needs beside and above it.
#[derive(Clone, Copy, Debug, PartialEq)] struct Fit { width: f32, height: f32, x: f32, y: f32 }
impl Fit {
    fn read(v: &Value) -> Option<Self> { let n = |k: &str, max: f64| v[k].as_f64().filter(|n| (0. ..=max).contains(n)).map(|n| n as f32); let f = Self { width: n("width", 8000.)?, height: n("height", 8000.)?, x: n("x", 400.)?, y: n("y", 400.)? }; (f.width >= 1. && f.height >= 1.).then_some(f) }
    /// The width of a panel this high, with its own head and edge. The thing is never shown bigger than it is.
    fn width(&self, high: f32) -> f32 { let k = ((high - 46. - self.y) / self.height).clamp(0., 1.); (self.width * k + self.x + 8.).max(300.) }
}
/// Only a page of the tool itself counts, never another address.
fn word(page: &str, v: &Value) -> Option<Word> {
    let base = url::Url::parse(page).ok()?; let panel = base.join(v["panel"].as_str()?).ok()?; if panel.origin() != base.origin() || !panel.scheme().starts_with("http") { return None }
    let l = &v["live"]; let s = |k: &str| l[k].as_str().unwrap_or("").chars().take(80).collect::<String>(); let now = (!s("title").is_empty()).then(|| (s("id"), s("title"), s("step"), l["quiet"] == true)); Some(Word { panel: panel.into(), now, fit: Fit::read(&v["fit"]), own: v["project"].as_str().filter(|p| !p.is_empty()).map(Into::into) })
}
/// The name a tool knows a project by: its folder.
fn called(project: &std::path::Path) -> String { project.file_name().map(|n| n.to_string_lossy().trim().to_lowercase()).unwrap_or_default() }
fn ask_tool(page: &str, project: &str) -> Option<Word> {
    let mut at = url::Url::parse(page).ok()?.join("/dispatch.json").ok()?; if !project.is_empty() { at.query_pairs_mut().append_pair("project", project); } if !matches!(at.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) { return None }
    let net = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_millis(2500))).tls_config(crate::back::net::tls()).build()); let text = net.get(at.as_str()).call().ok()?.body_mut().with_config().limit(1 << 16).read_to_string().ok()?; word(page, &serde_json::from_str(&text).ok()?)
}

impl Word {
    /// The same page for another project. What goes on there is asked next.
    fn turn_to(&mut self, project: &str) {
        self.own = Some(project.into()); self.now = None; let Ok(mut u) = url::Url::parse(&self.panel) else { return }; let rest: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| k != "project").map(|(k, v)| (k.into(), v.into())).collect();
        u.query_pairs_mut().clear().extend_pairs(rest).append_pair("project", project); self.panel = u.into();
    }
}

/// Whether a step of an agent names this tool: its own address, or a tool of its MCP server.
fn uses(id: &str, panel: &str, s: &crate::model::Step) -> bool {
    if s.kind == "text" { return false } if s.tool.starts_with(&format!("mcp__{id}__")) { return true }
    let Some(port) = url::Url::parse(panel).ok().and_then(|u| u.port()) else { return false }; let text = format!("{} {} {}", s.text, s.target, s.detail);
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|h| { let a = format!("{h}:{port}"); text.match_indices(&a).any(|(i, _)| !text[i + a.len()..].starts_with(|c: char| c.is_ascii_digit())) })
}
#[derive(Clone)] struct Side { id: String, name: String, mark: Option<Arc<Image>>, word: Word }
/// What slides out while another tool takes its place: how it looked last. The browser itself cannot slide.
struct Out { side: Side, still: Option<Arc<RenderImage>>, _view: Option<Entity<WebView>> }
/// The width follows a change of what is shown; a drag or a resize of the window is followed at once.
#[derive(Default)] struct Glide { of: Option<Fit>, from: f32, last: f32, at: Option<Instant> }
const OUT: u64 = 260; const IN_AFTER: u64 = 170; const IN: u64 = 340;
/// The offer in the chat. It stays for a while after the work is done.
#[derive(Clone)] struct Offer { tool: String, id: String, title: String, step: String, now: bool, ended: Option<Instant> }
enum News { Still(u64, Vec<u8>), Link(String) }
pub struct LiveEvent(pub String);
pub struct Live { store: Entity<Store>, tools: Entity<Tools>, want: Option<String>, next: Option<String>, out: Option<Out>, turn: u64, pub open: bool, leaving: bool, tail: bool, sides: Vec<Side>, offer: Option<Offer>, dismissed: String, view: Option<(String, Entity<WebView>)>, making: bool, here: bool, covered: bool, still: Option<Arc<RenderImage>>, shot: u64, shape: Option<(Bounds<Pixels>, f32)>, width: f32, slim: Option<f32>, glide: Glide, project: std::path::PathBuf, kept: HashMap<std::path::PathBuf, Option<String>>, later: HashMap<String, Instant>, asking: bool, send: UnboundedSender<News> }
impl EventEmitter<LiveEvent> for Live {}

impl Live {
    pub fn new(store: Entity<Store>, tools: Entity<Tools>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (send, mut inbox) = unbounded(); cx.spawn_in(window, async move |this, cx| while let Some(n) = inbox.next().await { if this.update_in(cx, |s, w, cx| s.hear(n, w, cx)).is_err() { break } }).detach();
        cx.spawn_in(window, async move |this, cx| loop { cx.background_executor().timer(Duration::from_secs(2)).await; if this.update_in(cx, |s, w, cx| s.look(w, cx)).is_err() { break } }).detach();
        let width = crate::native::pref("live-width").and_then(|w| w.parse().ok()).unwrap_or(480.);
        Self { store, tools, want: None, next: None, out: None, turn: 0, open: false, leaving: false, tail: false, sides: vec![], offer: None, dismissed: String::new(), view: None, making: false, here: true, covered: false, still: None, shot: 0, shape: None, width, slim: None, glide: Glide::default(), project: Default::default(), kept: HashMap::new(), later: HashMap::new(), asking: false, send }
    }
    /// Asks the tools what they have. One that has no page for the side, or does not run, is left alone for half a minute.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.here || self.asking || crate::core::away() { return } let now = Instant::now(); let all = self.tools.read(cx).pages(); self.sides.retain(|s| all.iter().any(|a| a.0 == s.id));
        let due: Vec<_> = all.into_iter().filter(|a| self.later.get(&a.0).is_none_or(|t| *t <= now)).collect(); if due.is_empty() { return } self.asking = true;
        let of = self.project.clone(); let project = called(&of); let job = cx.background_spawn(async move { due.into_iter().map(|(id, name, page, mark)| { let w = ask_tool(&page, &project); (id, name, mark, w) }).collect::<Vec<_>>() });
        cx.spawn_in(window, async move |this, cx| { let r = job.await; let _ = this.update_in(cx, |s, _, cx| { s.asking = false; /* an answer about the project that was in front before is none about this one */ if s.project == of { s.learn(r, cx); } }); }).detach();
    }
    fn learn(&mut self, all: Vec<(String, String, Option<Arc<Image>>, Option<Word>)>, cx: &mut Context<Self>) {
        let works = { let s = self.store.read(cx); s.agents.iter().any(|a| s.working(&a.name)) }; let mut changed = false;
        for (id, name, mark, word) in all {
            let at = self.sides.iter().position(|s| s.id == id); let Some(word) = word else { self.later.insert(id, Instant::now() + Duration::from_secs(30)); if let Some(i) = at { let gone = self.sides.remove(i); changed = true; if let Some(o) = &mut self.offer && o.tool == gone.id && o.now { o.now = false; o.ended = Some(Instant::now()); } } continue };
            let mine = self.offer.as_ref().is_some_and(|o| o.tool == id);
            let used = self.used_here(&id, &word, cx); let strange = self.offer.as_ref().is_some_and(|o| !self.sides.iter().any(|s| s.id == o.tool && self.used_here(&s.id, &s.word, cx)));
            match &word.now {
                Some((key, title, step, quiet)) if used && (works || !quiet || mine) => { let new = Offer { tool: id.clone(), id: key.clone(), title: title.clone(), step: step.clone(), now: true, ended: None }; if self.offer.as_ref().is_none_or(|o| !o.now || strange || (mine && (o.id != new.id || o.step != new.step || o.title != new.title))) { self.offer = Some(new); changed = true; } }
                // It may still be watched in the project that uses it.
                Some(_) => {}
                None => if mine && let Some(o) = &mut self.offer && o.now { o.now = false; o.ended = Some(Instant::now()); changed = true; },
            }
            let side = Side { id, name, mark, word }; match at { Some(i) => self.sides[i] = side, None => { self.sides.push(side); self.sides.sort_by(|a, b| a.name.cmp(&b.name)); changed = true; } }
        }
        if self.offer.as_ref().and_then(|o| o.ended).is_some_and(|t| t.elapsed() > Duration::from_secs(600)) { self.offer = None; changed = true; }
        if changed { cx.notify(); }
    }
    /// Whether an agent of the project in front uses this tool, in its last turn or now. A tool that keeps the projects apart says it itself.
    fn used_here(&self, id: &str, word: &Word, cx: &App) -> bool { word.own.is_some() || self.store.read(cx).trails.values().any(|t| t.steps.iter().any(|s| uses(id, &word.panel, s))) }
    /// The tools with a page for the side: id, name, picture, and whether it is the one on the screen (or on its way there).
    pub fn choices(&self) -> Vec<(String, String, Option<Arc<Image>>, bool)> { let on = self.current(); self.sides.iter().map(|s| (s.id.clone(), s.name.clone(), s.mark.clone(), on.as_ref() == Some(&s.id))).collect() }
    fn current(&self) -> Option<String> { if !self.open || self.leaving { return None } self.next.clone().or_else(|| self.side().map(|s| s.id.clone())) }
    fn side(&self) -> Option<&Side> { let want = self.want.as_ref().or(self.view.as_ref().map(|v| &v.0)).or(self.offer.as_ref().map(|o| &o.tool)); self.sides.iter().find(|s| Some(&s.id) == want).or(self.sides.first()) }
    /// A tool's button: opens its page, closes it, or lets it take the place of another tool's.
    pub fn press(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) { if self.current().as_deref() == Some(id) { self.show(false, window, cx) } else { self.bring(id, window, cx) } }
    pub fn bring(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving || !self.sides.iter().any(|s| s.id == id) || self.current().as_deref() == Some(id) { return }
        if !self.open { self.want = Some(id.into()); return self.show(true, window, cx) }
        self.dismissed.clear();
        // Already changing: the last one pressed is the one that comes.
        if self.next.is_some() { self.next = Some(id.into()); return cx.notify() } if self.out.is_some() { self.want = Some(id.into()); return cx.notify() }
        self.next = Some(id.into()); self.shot += 1; let shot = self.shot; cx.notify();
        let Some((_, v)) = self.view.clone().filter(|_| !self.covered) else { return self.swap(window, cx) };
        let send = self.send.clone(); web::snap(v.read(cx).raw(), move |b| { let _ = send.unbounded_send(News::Still(shot, b)); });
        self.after(350, window, cx, move |s, w, cx| if s.shot == shot { s.swap(w, cx); });
    }
    /// The picture of the old page slides out, the new panel slides in; its browser is made once both stand still.
    fn swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.next.take() else { return }; let old = self.side().cloned(); let view = self.view.take().map(|v| v.1); if let Some(v) = &view { v.update(cx, |v, _| v.hide()); }
        self.want = Some(next); self.turn += 1; let turn = self.turn; self.shape = None; self.out = old.map(|side| Out { side, still: self.still.take(), _view: view }); self.still = None; cx.notify();
        self.after(IN_AFTER + IN + 40, window, cx, move |s, w, cx| if s.turn == turn { s.out = None; s.start(w, cx); cx.notify(); });
    }
    pub fn show(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.open || self.leaving { return } self.next = None; self.shape = None; self.shot += 1; let shot = self.shot;
        if on {
            // The panel slides in first; making the browser at the same time would hold up the frames.
            self.open = true; self.tail = false; self.view = None; self.still = None; self.dismissed.clear(); cx.notify();
            return self.after(420, window, cx, move |s, w, cx| if s.shot == shot || s.view.is_none() { s.start(w, cx); });
        }
        let Some((_, v)) = self.view.clone().filter(|_| !self.covered) else { return self.leave(window, cx) };
        // The browser lies over everything and cannot slide, so its picture goes in its place.
        self.leaving = true; let send = self.send.clone(); web::snap(v.read(cx).raw(), move |b| { let _ = send.unbounded_send(News::Still(shot, b)); });
        self.after(350, window, cx, move |s, w, cx| if s.leaving && s.shot == shot { s.leave(w, cx); });
    }
    fn after(&self, ms: u64, window: &mut Window, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) {
        cx.spawn_in(window, async move |this, cx| { cx.background_executor().timer(Duration::from_millis(ms)).await; let _ = this.update_in(cx, |s, w, cx| then(s, w, cx)); }).detach();
    }
    /// The panel slides out with the picture; the browser is let go once that is over.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, v)) = &self.view { v.update(cx, |v, _| v.hide()); } self.leaving = false; self.open = false; self.tail = true; cx.notify();
        self.after(700, window, cx, |s, _, cx| if !s.open { s.tail = false; s.view = None; s.still = None; s.out = None; s.want = None; cx.notify(); });
    }
    /// Still to be drawn: open, or on its way out.
    pub fn shown(&self) -> bool { self.open || self.tail }
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open || !self.here || self.making || self.view.is_some() || self.out.is_some() { return } let Some(side) = self.side().cloned() else { return }; self.making = true;
        let key = self.offer.as_ref().filter(|o| o.tool == side.id && !o.id.is_empty()).map(|o| format!("#{}", o.id)).unwrap_or_default(); let url = address(&format!("{}{key}", side.word.panel)).replace("&amp;", "&"); let send = self.send.clone(); let at = web::number(window);
        cx.spawn_in(window, async move |this, cx| {
            let made = web::make(at, move |w| web::dark(w).with_url(url).with_background_color((17, 17, 19, 255)).with_focused(false).with_new_window_req_handler(move |u, _| { if u.starts_with("http") { let _ = send.unbounded_send(News::Link(u)); } wry::NewWindowResponse::Deny })).await;
            let _ = this.update_in(cx, |s, window, cx| { s.making = false; match made {
                Ok(v) => { if !s.open || !s.here { return }
                    // Another tool was pressed while this page was being made.
                    if s.side().is_none_or(|x| x.id != side.id) { drop(v); return s.start(window, cx) } let v = WebView::new(v, window, cx); let v = cx.new(|_| v); v.update(cx, |v, _| v.hide()); s.view = Some((side.id, v)); s.shape = None; }
                Err(e) => { s.open = false; s.store.update(cx, |s, cx| { s.error = Some(format!("The page could not be shown: {e}")); cx.notify(); }); } } cx.notify(); });
        }).detach();
    }
    fn hear(&mut self, n: News, window: &mut Window, cx: &mut Context<Self>) {
        match n { News::Link(u) => cx.open_url(&u), News::Still(shot, png) => if shot == self.shot && (self.covered || self.leaving || self.next.is_some()) {
            let job = cx.background_spawn(async move { web::drawn(&png) }); cx.spawn_in(window, async move |this, cx| { let r = job.await; let _ = this.update_in(cx, |s, w, cx| { if s.shot != shot || !(s.covered || s.leaving || s.next.is_some()) { return } s.still = r; cx.notify();
                // The picture is on the screen before the browser leaves.
                cx.on_next_frame(w, |_, w, cx| { cx.notify(); cx.on_next_frame(w, |s, w, cx| if s.leaving { s.leave(w, cx) } else if s.next.is_some() { s.swap(w, cx) } else if s.covered && let Some((_, v)) = &s.view { v.update(cx, |v, _| v.hide()); }); }); }); }).detach();
        } }
    }
    /// Another project came to the front: each keeps its own side, one with Kiln, one with the simulator, one with none.
    fn turn_to(&mut self, to: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let had = self.current(); let old = std::mem::replace(&mut self.project, to); if !old.as_os_str().is_empty() { self.kept.insert(old, had.clone()); }
        let want = self.kept.get(&self.project).cloned().flatten(); let name = called(&self.project);
        // A tool with something of its own for each project: what it said was about the other one.
        for s in &mut self.sides { if s.word.own.is_some() { s.word.turn_to(&name); if self.offer.as_ref().is_some_and(|o| o.tool == s.id) { self.offer = None; } } }
        let apart = want.as_ref().is_some_and(|w| self.sides.iter().any(|s| s.id == *w && s.word.own.is_some())); if want == had && !apart { return }
        // At once, without the slide of one tool to the other: the whole page changes.
        self.shot += 1; self.turn += 1; self.next = None; self.out = None; self.leaving = false; self.tail = false; self.view = None; self.still = None; self.shape = None; self.dismissed.clear(); self.open = want.is_some(); self.want = want; cx.notify(); self.start(window, cx);
    }
    /// Is the chat on the screen, and does something lie over it?
    pub fn place(&mut self, here: bool, covered: bool, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.store.read(cx).project.clone(); if to != self.project { self.turn_to(to, window, cx); }
        if here != self.here { self.here = here; if here { self.start(window, cx); } else { if self.leaving { self.open = false; } if let Some(n) = self.next.take() { self.want = Some(n); } self.out = None; self.turn += 1; self.leaving = false; self.tail = false; self.view = None; self.still = None; } }
        if covered == self.covered { return } self.covered = covered; self.shot += 1; let Some((_, v)) = self.view.clone() else { return };
        if covered { let (send, shot) = (self.send.clone(), self.shot); web::snap(v.read(cx).raw(), move |b| { let _ = send.unbounded_send(News::Still(shot, b)); }); }
        else { v.update(cx, |v, _| v.show()); self.shape = None; cx.on_next_frame(window, |_, w, cx| { cx.notify(); cx.on_next_frame(w, |s, _, cx| if !s.covered { s.still = None; cx.notify(); }); }); }
    }
    fn fit(&self) -> Option<Fit> { self.side().and_then(|s| s.word.fit) }
    /// How wide the side is in the end, when it is `high` and there is this much room.
    pub fn wide(&self, high: f32, room: f32) -> f32 { match self.fit() { Some(f) => { let w = f.width(high); self.slim.map_or(w, |s| s.min(w)).min(room).max(300.) } None => self.width.min(room).max(320.) } }
    /// How wide it is in this frame, and whether it is still on its way.
    pub fn glide(&mut self, to: f32) -> (f32, bool) {
        let of = self.fit(); let g = &mut self.glide; if g.of != of { g.of = of; g.from = g.last; g.at = (self.open && g.last > 0.).then(Instant::now); }
        let v = g.at.map_or(1., |at| at.elapsed().as_secs_f32() * 1000. / (IN_AFTER + IN) as f32).min(1.); if v >= 1. { g.at = None; } let e = if v < 0.5 { 4. * v * v * v } else { 1. - (2. - 2. * v).powi(3) / 2. };
        g.last = if v >= 1. { to } else { g.from + (to - g.from) * e }; (g.last, v < 1.)
    }
    pub fn resize(&mut self, width: f32, cx: &mut Context<Self>) { if self.fit().is_some() { self.slim = Some(width.max(300.)); } else { self.width = width.max(340.); } cx.notify(); }
    pub fn keep_width(&self) { if self.fit().is_some() { return } crate::native::set_pref("live-width", &self.width.round().to_string()); }
    /// The card over the message box, while there is something to watch that is not on the screen.
    pub fn card(&self, me: &Entity<Self>, cx: &App) -> AnyElement {
        let on = self.offer.as_ref().is_some_and(|o| self.sides.iter().any(|s| s.id == o.tool && self.used_here(&s.id, &s.word, cx)) && self.current().as_ref() != Some(&o.tool) && self.dismissed != format!("{} {}", o.tool, o.id) && self.sides.iter().any(|s| s.id == o.tool));
        // It opens and closes by its height, so the messages above move with it.
        motion::fold(div().overflow_hidden().flex_none().children(self.offer_row(me, cx)), "live-card-fold", on, |e, v| { let v = v.clamp(0., 1.); e.h(px(56. * v)).opacity(v).when(v < 0.01, |e| e.invisible()) }).into_any_element()
    }
    fn offer_row(&self, me: &Entity<Self>, cx: &App) -> Option<AnyElement> {
        let o = self.offer.as_ref()?; let side = self.sides.iter().find(|s| s.id == o.tool)?; let th = t(cx); let (a, b, tool) = (me.clone(), me.clone(), o.tool.clone());
        let what = if o.now { if o.step.is_empty() { tr("Being made now") } else { o.step.clone().into() } } else { tr("Finished") };
        let card = row().id("live-card").mb(px(8.)).h(px(48.)).pl(px(14.)).pr(px(8.)).gap(px(11.)).rounded(px(th.shape.lg)).bg(th.raised).border_1().border_color(th.line_strong)
            .children(side.mark.clone().map(|m| img(m).size(px(22.)).flex_none())).child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(o.title.clone())).child(div().flex_1().min_w_0().truncate().text_size(px(13.)).text_color(th.text_2).child(what))
            .child(button("live-show", if o.now { "Show live" } else { "Show" }, true, false, cx).h(px(32.)).on_click(move |_, w, cx| a.update(cx, |s, cx| s.bring(&tool, w, cx))))
            .child(round("live-dismiss", "x", "Dismiss", cx).size(px(30.)).on_click(move |_, _, cx| b.update(cx, |s, cx| { if let Some(o) = &s.offer { s.dismissed = format!("{} {}", o.tool, o.id); } cx.notify(); })));
        Some(card.into_any_element())
    }
}
impl Live {
    /// The panel of one tool: its name, its two buttons, and its page or the picture of it.
    fn face(&self, side: Option<Side>, body: Div, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, id) = side.as_ref().map(|s| (s.name.clone(), s.id.clone())).unwrap_or_default();
        let head = row().h(px(42.)).flex_none().pl(px(16.)).pr(px(8.)).gap(px(10.)).children(side.and_then(|s| s.mark).map(|m| img(m).size(px(20.)).flex_none())).child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(name)).child(div().flex_1())
            .child(round("live-full", "external", "Open the whole page", cx).size(px(30.)).on_click(cx.listener(move |s, _, w, cx| { s.show(false, w, cx); cx.emit(LiveEvent(id.clone())); }))).child(round("live-close", "x", "Close", cx).size(px(30.)).on_click(cx.listener(|s, _, w, cx| s.show(false, w, cx))));
        panel(cx).id("live").size_full().child(head).child(div().flex_1().min_h_0().px(px(4.)).pb(px(4.)).child(body))
    }
}
impl Render for Live {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (me, scale, radius) = (cx.entity().downgrade(), window.scale_factor(), t(cx).shape.lg - 4.); let picture = move |s: Arc<RenderImage>| img(s).absolute().inset_0().size_full().rounded(px(radius));
        let meter = canvas(move |b, window, cx| { let me = me.clone(); window.defer(cx, move |_, cx| { let _ = me.update(cx, |s: &mut Self, cx| { if s.shape == Some((b, scale)) || s.covered || !s.open { return } if let Some((_, v)) = &s.view { let first = s.shape.is_none(); s.shape = Some((b, scale)); web::round_off(v.read(cx).raw(), b, scale, radius, false, f32::MAX); if first { v.update(cx, |v, _| v.show()); cx.notify(); /* shown, it still has to be given its place */ } } }); }); }, |_, _, _, _| {}).absolute().inset_0();
        let body = div().relative().size_full().children(self.view.as_ref().map(|v| web::seat(v.1.clone()))).child(meter).children(self.still.clone().map(picture)); let now = self.face(self.side().cloned(), body, cx);
        let Some((old, still)) = self.out.as_ref().map(|o| (o.side.clone(), o.still.clone())) else { return div().size_full().child(now) };
        // One goes as if it were closed, the other comes as if it were opened, a little before the first is gone.
        let old = self.face(Some(old), div().relative().size_full().children(still.map(picture)), cx).id("live-old"); let turn = self.turn as usize;
        let all = (IN_AFTER + IN) as f32; let part = move |v: f32, from: u64, long: u64| ((v * all - from as f32) / long as f32).clamp(0., 1.); let clock = || Animation::new(Duration::from_millis(IN_AFTER + IN));
        div().relative().size_full().overflow_hidden()
            .child(div().absolute().top_0().size_full().child(now).with_animation(("live-in", turn), clock(), move |e, v| { let v = 1. - (1. - part(v, IN_AFTER, IN)).powi(3); e.left(relative(1. - v)).opacity(v) }))
            .child(div().absolute().top_0().size_full().child(old).with_animation(("live-out", turn), clock(), move |e, v| { let v = part(v, 0, OUT); let v = v * v; e.left(relative(v)).opacity(1. - v) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*; use serde_json::json;
    #[::core::prelude::v1::test] fn only_a_step_that_names_the_tool_uses_it() {
        let step = |v: Value| { let g = |k: &str| v[k].as_str().unwrap_or("").to_string(); crate::model::Step { kind: g("kind"), tool: g("tool"), text: g("text"), target: g("target"), detail: v["detail"].clone(), ..Default::default() } }; let p = "http://127.0.0.1:3280/?panel=1";
        assert!(uses("simulator", p, &step(serde_json::json!({ "kind": "tool", "tool": "Bash", "detail": { "command": "B=http://127.0.0.1:3280; curl $B/api/look" } }))));
        assert!(uses("simulator", p, &step(serde_json::json!({ "kind": "tool", "tool": "Bash", "target": "curl localhost:3280/help" })))); assert!(uses("kiln", p, &step(serde_json::json!({ "kind": "tool", "tool": "mcp__kiln__make" }))));
        for v in [serde_json::json!({ "kind": "tool", "tool": "Bash", "target": "curl 127.0.0.1:32801" }), serde_json::json!({ "kind": "tool", "tool": "Bash", "target": "curl 127.0.0.1:3290" }), serde_json::json!({ "kind": "text", "text": "see 127.0.0.1:3280" })] { assert!(!uses("simulator", p, &step(v))); }
    }
    #[::core::prelude::v1::test] fn a_tool_only_shows_pages_of_its_own() {
        let at = "http://127.0.0.1:3290/";
        assert_eq!(word(at, &json!({ "panel": "/?panel=1", "live": { "id": "a", "title": "Tren", "step": "Kazan" } })), Some(Word { panel: "http://127.0.0.1:3290/?panel=1".into(), now: Some(("a".into(), "Tren".into(), "Kazan".into(), false)), fit: None, own: None }));
        assert_eq!(word(at, &json!({ "panel": "/", "live": null })).unwrap().now, None); assert_eq!(word(at, &json!({ "name": "Grab" })), None);
        for x in ["https://example.com/", "//example.com/x", "javascript:alert(1)", "file:///c:/x", "http://127.0.0.1:1/"] { assert_eq!(word(at, &json!({ "panel": x })), None, "{x}"); }
    }
    #[::core::prelude::v1::test] fn each_project_has_its_own_page_of_a_tool() {
        assert_eq!(called(std::path::Path::new("/x/FitGoblin")), "fitgoblin");
        let mut w = word("http://127.0.0.1:3280/", &json!({ "panel": "/?panel=1&project=a", "project": "a", "live": { "id": "1", "title": "iPhone", "step": "Tap" } })).unwrap(); assert_eq!(w.own.as_deref(), Some("a"));
        w.turn_to("peach cord"); assert_eq!(w.panel, "http://127.0.0.1:3280/?panel=1&project=peach+cord"); assert_eq!((w.own.as_deref(), w.now), (Some("peach cord"), None));
        assert_eq!(word("http://127.0.0.1:3280/", &json!({ "panel": "/", "project": "" })).unwrap().own, None);
    }
    #[::core::prelude::v1::test] fn a_phone_gets_no_more_room_than_it_needs() {
        let f = Fit::read(&json!({ "width": 400, "height": 800, "x": 28, "y": 100 })).unwrap(); assert_eq!(f.width(546.), 236f32.max(300.)); assert_eq!(f.width(746.), 336.); assert_eq!(f.width(4000.), 436.);
        for v in [json!(null), json!({ "width": 400 }), json!({ "width": 0, "height": 800, "x": 1, "y": 1 }), json!({ "width": -4, "height": 800, "x": 1, "y": 1 })] { assert_eq!(Fit::read(&v), None); }
    }
}
