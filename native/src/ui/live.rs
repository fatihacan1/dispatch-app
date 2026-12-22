//! A tool's live view beside the chat: what an agent makes (a 3D model, for now) while it makes it. Any tool may have one. Its
//! `/dispatch.json` names the page with `"panel": "/?panel=1"`, and while there is something to watch it says
//! `"live": {"id", "title", "step"}`; the chat then offers "Show live". With `"quiet": true` it is only offered while an agent works.
use crate::pic::img;
use super::{kit::*, tools::{Tools, address}, web};
use crate::{model::Store, motion::{self, Soft as _}, theme::t};
use futures::{StreamExt as _, channel::mpsc::{UnboundedSender, unbounded}};
use gpui_kit::{prelude::FluentBuilder as _, *};
use gpui_webview::WebView;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc, time::{Duration, Instant}};

/// What a tool says about itself: its page for the side, and what can be watched now (id, title, step, quiet).
#[derive(Clone, Debug, PartialEq)] struct Word { panel: String, now: Option<(String, String, String, bool)> }
/// Only a page of the tool itself counts, never another address.
fn word(page: &str, v: &Value) -> Option<Word> {
    let base = url::Url::parse(page).ok()?; let panel = base.join(v["panel"].as_str()?).ok()?; if panel.origin() != base.origin() || !panel.scheme().starts_with("http") { return None }
    let l = &v["live"]; let s = |k: &str| l[k].as_str().unwrap_or("").chars().take(80).collect::<String>(); let now = (!s("title").is_empty()).then(|| (s("id"), s("title"), s("step"), l["quiet"] == true)); Some(Word { panel: panel.into(), now })
}
fn ask_tool(page: &str) -> Option<Word> {
    let at = url::Url::parse(page).ok()?.join("/dispatch.json").ok()?; if !matches!(at.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) { return None }
    let net = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_millis(2500))).tls_config(crate::back::net::tls()).build()); let text = net.get(at.as_str()).call().ok()?.body_mut().with_config().limit(1 << 16).read_to_string().ok()?; word(page, &serde_json::from_str(&text).ok()?)
}

#[derive(Clone)] struct Side { id: String, name: String, mark: Option<Arc<Image>>, word: Word }
/// The offer in the chat. It stays for a while after the work is done.
#[derive(Clone)] struct Offer { tool: String, id: String, title: String, step: String, now: bool, ended: Option<Instant> }
enum News { Still(u64, Vec<u8>), Link(String) }
pub struct LiveEvent(pub String);
pub struct Live { store: Entity<Store>, tools: Entity<Tools>, pub open: bool, leaving: bool, tail: bool, sides: Vec<Side>, offer: Option<Offer>, dismissed: String, view: Option<(String, Entity<WebView>)>, making: bool, here: bool, covered: bool, still: Option<Arc<RenderImage>>, shot: u64, shape: Option<(Bounds<Pixels>, f32)>, pub width: f32, later: HashMap<String, Instant>, asking: bool, send: UnboundedSender<News> }
impl EventEmitter<LiveEvent> for Live {}

impl Live {
    pub fn new(store: Entity<Store>, tools: Entity<Tools>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (send, mut inbox) = unbounded(); cx.spawn_in(window, async move |this, cx| while let Some(n) = inbox.next().await { if this.update_in(cx, |s, w, cx| s.hear(n, w, cx)).is_err() { break } }).detach();
        cx.spawn_in(window, async move |this, cx| loop { cx.background_executor().timer(Duration::from_secs(2)).await; if this.update_in(cx, |s, w, cx| s.look(w, cx)).is_err() { break } }).detach();
        let width = crate::native::pref("live-width").and_then(|w| w.parse().ok()).unwrap_or(480.);
        Self { store, tools, open: false, leaving: false, tail: false, sides: vec![], offer: None, dismissed: String::new(), view: None, making: false, here: true, covered: false, still: None, shot: 0, shape: None, width, later: HashMap::new(), asking: false, send }
    }
    /// Asks the tools what they have. One that has no page for the side, or does not run, is left alone for half a minute.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.here || self.asking || crate::core::away() { return } let now = Instant::now(); let all = self.tools.read(cx).pages(); self.sides.retain(|s| all.iter().any(|a| a.0 == s.id));
        let due: Vec<_> = all.into_iter().filter(|a| self.later.get(&a.0).is_none_or(|t| *t <= now)).collect(); if due.is_empty() { return } self.asking = true;
        let job = cx.background_spawn(async move { due.into_iter().map(|(id, name, page, mark)| { let w = ask_tool(&page); (id, name, mark, w) }).collect::<Vec<_>>() });
        cx.spawn_in(window, async move |this, cx| { let r = job.await; let _ = this.update_in(cx, |s, _, cx| { s.asking = false; s.learn(r, cx); }); }).detach();
    }
    fn learn(&mut self, all: Vec<(String, String, Option<Arc<Image>>, Option<Word>)>, cx: &mut Context<Self>) {
        let works = { let s = self.store.read(cx); s.agents.iter().any(|a| s.working(&a.name)) }; let mut changed = false;
        for (id, name, mark, word) in all {
            let at = self.sides.iter().position(|s| s.id == id); let Some(word) = word else { self.later.insert(id, Instant::now() + Duration::from_secs(30)); if let Some(i) = at { let gone = self.sides.remove(i); changed = true; if let Some(o) = &mut self.offer && o.tool == gone.id && o.now { o.now = false; o.ended = Some(Instant::now()); } } continue };
            let mine = self.offer.as_ref().is_some_and(|o| o.tool == id);
            match &word.now {
                Some((key, title, step, quiet)) if works || !quiet || mine => { let new = Offer { tool: id.clone(), id: key.clone(), title: title.clone(), step: step.clone(), now: true, ended: None }; if self.offer.as_ref().is_none_or(|o| !o.now || (mine && (o.id != new.id || o.step != new.step || o.title != new.title))) { self.offer = Some(new); changed = true; } }
                _ => if mine && let Some(o) = &mut self.offer && o.now { o.now = false; o.ended = Some(Instant::now()); changed = true; },
            }
            let side = Side { id, name, mark, word }; match at { Some(i) => self.sides[i] = side, None => { self.sides.push(side); changed = true; } }
        }
        if self.offer.as_ref().and_then(|o| o.ended).is_some_and(|t| t.elapsed() > Duration::from_secs(600)) { self.offer = None; changed = true; }
        if changed { cx.notify(); }
    }
    /// Whether any tool here has a page for the side.
    pub fn any(&self) -> bool { self.open || !self.sides.is_empty() }
    pub fn mark(&self) -> Option<Arc<Image>> { self.side().and_then(|s| s.mark.clone()) }
    fn side(&self) -> Option<&Side> { let want = self.view.as_ref().map(|v| &v.0).or(self.offer.as_ref().map(|o| &o.tool)); self.sides.iter().find(|s| Some(&s.id) == want).or(self.sides.first()) }
    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) { let on = !self.open; self.show(on, window, cx); }
    pub fn show(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.open || self.leaving { return } self.shape = None; self.shot += 1; let shot = self.shot;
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
        self.after(700, window, cx, |s, _, cx| if !s.open { s.tail = false; s.view = None; s.still = None; cx.notify(); });
    }
    /// Still to be drawn: open, or on its way out.
    pub fn shown(&self) -> bool { self.open || self.tail }
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open || !self.here || self.making || self.view.is_some() { return } let Some(side) = self.side().cloned() else { return }; self.making = true;
        let key = self.offer.as_ref().filter(|o| o.tool == side.id && !o.id.is_empty()).map(|o| format!("#{}", o.id)).unwrap_or_default(); let url = address(&format!("{}{key}", side.word.panel)).replace("&amp;", "&"); let send = self.send.clone(); let at = web::number(window);
        cx.spawn_in(window, async move |this, cx| {
            let made = web::make(at, move |w| web::dark(w).with_url(url).with_background_color((17, 17, 19, 255)).with_focused(false).with_new_window_req_handler(move |u, _| { if u.starts_with("http") { let _ = send.unbounded_send(News::Link(u)); } wry::NewWindowResponse::Deny })).await;
            let _ = this.update_in(cx, |s, window, cx| { s.making = false; match made {
                Ok(v) => { if !s.open || !s.here { return } let v = WebView::new(v, window, cx); let v = cx.new(|_| v); v.update(cx, |v, _| v.hide()); s.view = Some((side.id, v)); s.shape = None; }
                Err(e) => { s.open = false; s.store.update(cx, |s, cx| { s.error = Some(format!("The page could not be shown: {e}")); cx.notify(); }); } } cx.notify(); });
        }).detach();
    }
    fn hear(&mut self, n: News, window: &mut Window, cx: &mut Context<Self>) {
        match n { News::Link(u) => cx.open_url(&u), News::Still(shot, png) => if shot == self.shot && (self.covered || self.leaving) {
            let job = cx.background_spawn(async move { web::drawn(&png) }); cx.spawn_in(window, async move |this, cx| { let r = job.await; let _ = this.update_in(cx, |s, w, cx| { if s.shot != shot || !(s.covered || s.leaving) { return } s.still = r; cx.notify();
                // The picture is on the screen before the browser leaves.
                cx.on_next_frame(w, |_, w, cx| { cx.notify(); cx.on_next_frame(w, |s, w, cx| if s.leaving { s.leave(w, cx) } else if s.covered && let Some((_, v)) = &s.view { v.update(cx, |v, _| v.hide()); }); }); }); }).detach();
        } }
    }
    /// Is the chat on the screen, and does something lie over it?
    pub fn place(&mut self, here: bool, covered: bool, window: &mut Window, cx: &mut Context<Self>) {
        if here != self.here { self.here = here; if here { self.start(window, cx); } else { if self.leaving { self.open = false; } self.leaving = false; self.tail = false; self.view = None; self.still = None; } }
        if covered == self.covered { return } self.covered = covered; self.shot += 1; let Some((_, v)) = self.view.clone() else { return };
        if covered { let (send, shot) = (self.send.clone(), self.shot); web::snap(v.read(cx).raw(), move |b| { let _ = send.unbounded_send(News::Still(shot, b)); }); }
        else { v.update(cx, |v, _| v.show()); self.shape = None; cx.on_next_frame(window, |_, w, cx| { cx.notify(); cx.on_next_frame(w, |s, _, cx| if !s.covered { s.still = None; cx.notify(); }); }); }
    }
    pub fn resize(&mut self, width: f32, cx: &mut Context<Self>) { self.width = width.max(340.); cx.notify(); }
    pub fn keep_width(&self) { crate::native::set_pref("live-width", &self.width.round().to_string()); }
    /// The card over the message box, while there is something to watch that is not on the screen.
    pub fn card(&self, me: &Entity<Self>, cx: &App) -> AnyElement {
        let on = self.offer.as_ref().is_some_and(|o| !self.open && self.dismissed != format!("{} {}", o.tool, o.id) && self.sides.iter().any(|s| s.id == o.tool));
        // It opens and closes by its height, so the messages above move with it.
        motion::fold(div().overflow_hidden().flex_none().children(self.offer_row(me, cx)), "live-card-fold", on, |e, v| { let v = v.clamp(0., 1.); e.h(px(56. * v)).opacity(v).when(v < 0.01, |e| e.invisible()) }).into_any_element()
    }
    fn offer_row(&self, me: &Entity<Self>, cx: &App) -> Option<AnyElement> {
        let o = self.offer.as_ref()?; let side = self.sides.iter().find(|s| s.id == o.tool)?; let th = t(cx); let (a, b) = (me.clone(), me.clone());
        let what = if o.now { if o.step.is_empty() { tr("Being made now") } else { o.step.clone().into() } } else { tr("Finished") };
        let card = row().id("live-card").mb(px(8.)).h(px(48.)).pl(px(14.)).pr(px(8.)).gap(px(11.)).rounded(px(th.shape.lg)).bg(th.raised).border_1().border_color(th.line_strong)
            .children(side.mark.clone().map(|m| img(m).size(px(22.)).flex_none())).child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(o.title.clone())).child(div().flex_1().min_w_0().truncate().text_size(px(13.)).text_color(th.text_2).child(what))
            .child(button("live-show", if o.now { "Show live" } else { "Show" }, true, false, cx).h(px(32.)).on_click(move |_, w, cx| a.update(cx, |s, cx| s.show(true, w, cx))))
            .child(round("live-dismiss", "x", "Dismiss", cx).size(px(30.)).on_click(move |_, _, cx| b.update(cx, |s, cx| { if let Some(o) = &s.offer { s.dismissed = format!("{} {}", o.tool, o.id); } cx.notify(); })));
        Some(card.into_any_element())
    }
}
impl Render for Live {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let (me, scale, radius) = (cx.entity().downgrade(), window.scale_factor(), th.shape.lg - 4.); let side = self.side().cloned(); let (name, id) = side.as_ref().map(|s| (s.name.clone(), s.id.clone())).unwrap_or_default();
        let meter = canvas(move |b, window, cx| { let me = me.clone(); window.defer(cx, move |_, cx| { let _ = me.update(cx, |s: &mut Self, cx| { if s.shape == Some((b, scale)) || s.covered || !s.open { return } if let Some((_, v)) = &s.view { let first = s.shape.is_none(); s.shape = Some((b, scale)); web::round_off(v.read(cx).raw(), b, scale, radius, false, f32::MAX); if first { v.update(cx, |v, _| v.show()); } } }); }); }, |_, _, _, _| {}).absolute().inset_0();
        let head = row().h(px(42.)).flex_none().pl(px(16.)).pr(px(8.)).gap(px(10.)).children(side.and_then(|s| s.mark).map(|m| img(m).size(px(20.)).flex_none())).child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(name)).child(div().flex_1())
            .child(round("live-full", "external", "Open the whole page", cx).size(px(30.)).on_click(cx.listener(move |s, _, w, cx| { s.show(false, w, cx); cx.emit(LiveEvent(id.clone())); }))).child(round("live-close", "x", "Close", cx).size(px(30.)).on_click(cx.listener(|s, _, w, cx| s.show(false, w, cx))));
        panel(cx).id("live").size_full().child(head).child(div().flex_1().min_h_0().px(px(4.)).pb(px(4.)).child(div().relative().size_full().children(self.view.as_ref().map(|v| web::seat(v.1.clone()))).child(meter).children(self.still.clone().map(|s| img(s).absolute().inset_0().size_full().rounded(px(radius))))))
    }
}

#[cfg(test)]
mod tests {
    use super::*; use serde_json::json;
    #[::core::prelude::v1::test] fn a_tool_only_shows_pages_of_its_own() {
        let at = "http://127.0.0.1:3290/";
        assert_eq!(word(at, &json!({ "panel": "/?panel=1", "live": { "id": "a", "title": "Tren", "step": "Kazan" } })), Some(Word { panel: "http://127.0.0.1:3290/?panel=1".into(), now: Some(("a".into(), "Tren".into(), "Kazan".into(), false)) }));
        assert_eq!(word(at, &json!({ "panel": "/", "live": null })).unwrap().now, None); assert_eq!(word(at, &json!({ "name": "Grab" })), None);
        for x in ["https://example.com/", "//example.com/x", "javascript:alert(1)", "file:///c:/x", "http://127.0.0.1:1/"] { assert_eq!(word(at, &json!({ "panel": x })), None, "{x}"); }
    }
}
