//! A video in the chat. It plays in its place in the conversation, with its own light round it, grows from there over the whole
//! window and goes back into its place. One page of the browser does all of it (player.html), so the film never stops.
//! The page is as large as the window from the start and only the part over the message is let through (a window region). To
//! grow, that part opens; the browser never changes its size for it, so nothing can flash. Rust opens it and the page moves
//! the video, both by the same clock.
use super::{kit::*, strip::GROUND, web};
use crate::{lang::tr, motion, theme::t};
use futures::{StreamExt as _, channel::mpsc::{UnboundedSender, unbounded}};
use gpui_kit::{prelude::FluentBuilder as _, *};
use gpui_webview::WebView;
use serde_json::{Value, json};
use std::{cell::Cell, path::PathBuf, sync::Arc, time::{Duration, Instant, SystemTime}};

/// Room for the light left and right of the video in the chat, and over and under it.
pub const SIDE: f32 = 14.; pub const RIM: f32 = 20.;
/// Only Windows can let a part of a page through; elsewhere the page has the size of its place, and it opens at once.
const PARTS: bool = cfg!(windows); const GROWS: f64 = if PARTS { 440. } else { 1. }; const SHRINKS: f64 = if PARTS { 380. } else { 1. };
/// So long a film may take to open.
const PATIENCE: Duration = Duration::from_secs(20);
/// `since` is in milliseconds of the clock the page has, too.
#[derive(Clone, Copy, PartialEq)] enum At { Chat, Moving { up: bool, since: f64 }, Full }
pub enum FilmEvent { /** It takes the whole window. */ Grow, /** It is back in the chat, or closed when it was never there. */ Small }
enum News { Said(Value), Still(u64, Option<Arc<RenderImage>>) }
/// A place in real pixels: left, top, right, bottom.
type Box4 = (i32, i32, i32, i32);
/// Its place in the chat, what of it is seen, and the size of the window.
#[derive(Clone, Copy, PartialEq)] struct Spot { all: Box4, seen: Box4, w: i32, h: i32 }
pub struct Film {
    pub path: PathBuf, view: Option<Entity<WebView>>, at: At, /* it has a place in the chat */ home: bool, shown: bool, error: String, pub focus: FocusHandle,
    spot: Cell<Option<Spot>>, /* the chat drew it this time */ seen: Cell<bool>, away: bool, /* the top of the video's place inside the page, and the top of the page in the window */ base: Cell<i32>, top: Cell<i32>,
    told: Cell<Option<(i32, i32, i32, i32, i32, i32)>>, covered: bool, still: Option<Arc<RenderImage>>, shot: u64, born: Instant, send: UnboundedSender<News>,
}
impl EventEmitter<FilmEvent> for Film {}
fn css(c: Hsla) -> String { let c = Rgba::from(c); let n = |x: f32| (x * 255.).round() as u8; format!("rgb({},{},{})", n(c.r), n(c.g), n(c.b)) }
fn clock() -> f64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.) }
/// Starts and lands softly. The page has the same line.
fn glide(x: f64) -> f64 { let x = x.clamp(0., 1.); 1. - (1. - x).powi(3) * (1. + 3. * x) }
fn between(a: Box4, b: Box4, p: f64) -> Box4 { let f = |a: i32, b: i32| (a as f64 + (b - a) as f64 * p).round() as i32; (f(a.0, b.0), f(a.1, b.1), f(a.2, b.2), f(a.3, b.3)) }
/// The page, with its words in the language of the app.
pub fn page(kind: &str, class: &str, title: &str, ground: String) -> Vec<u8> {
    let words = ["Play", "Pause", "Mute", "Unmute", "Position", "Volume", "Speed", "Enlarge", "Make smaller", "Show in folder", "Open with default app", "Close"].map(|w| tr(w).to_string());
    // "<" could end the script.
    // On a Mac the buttons of the window stand at the left of the name.
    include_str!("player.html").replace("LEFT", if cfg!(target_os = "macos") { "88" } else { "20" }).replace("KIND", kind).replace("CLASS", class).replace("GROUND", &ground).replace("WORDS", &json!(words).to_string()).replace("TITLE", &json!(title).to_string().replace('<', "\\u003c")).into_bytes()
}
impl Film {
    /// `home`: it has a place in the chat; without one it opens over the window at once.
    pub fn new(title: String, path: PathBuf, home: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (send, mut inbox) = unbounded::<News>(); cx.spawn_in(window, async move |this, cx| while let Some(n) = inbox.next().await { if this.update_in(cx, |s: &mut Self, w, cx| s.hear(n, w, cx)).is_err() { break } }).detach();
        let page = page("video", if home { "small" } else { "full" }, &title, css(if home { t(cx).raised } else { super::strip::ground(GROUND) }));
        let (me, file, out, at) = (cx.entity().downgrade(), path.clone(), send.clone(), web::number(window)); cx.spawn_in(window, async move |_, cx| {
            let made = web::build("dispatch-play", String::new(), move |r| if r.uri().path() == "/file" { web::part(&file, r.headers().get("range").and_then(|v| v.to_str().ok())) } else { web::reply(200, "text/html; charset=utf-8", page.clone()) }, move |v| { let _ = out.unbounded_send(News::Said(v)); }, at).await;
            let _ = me.update_in(cx, |s, window, cx| { match made { Ok(v) => { let v = WebView::new(v, window, cx); s.view = Some(cx.new(|_| v)); } Err(e) => s.error = e.to_string() } cx.notify(); });
        }).detach();
        // One that does not open says so, and can be opened outside.
        if home { cx.spawn(async move |this, cx| loop { cx.background_executor().timer(PATIENCE).await; let more = this.update(cx, |s: &mut Self, cx| { if s.shown || !s.error.is_empty() { return false } if s.away || s.covered { return true } s.view = None; s.error = "This file cannot be played here.".into(); cx.notify(); false }); if !more.unwrap_or(false) { break } }).detach(); }
        Self { path, view: None, at: if home { At::Chat } else { At::Full }, home, shown: false, error: String::new(), focus: cx.focus_handle(), spot: Default::default(), seen: Default::default(), away: false, base: Cell::new(-1), top: Cell::new(0), told: Default::default(), covered: false, still: None, shot: 0, born: Instant::now(), send }
    }
    pub fn full(&self) -> bool { self.at != At::Chat }
    fn script(&self, js: String, cx: &App) { if let Some(v) = &self.view { let _ = v.read(cx).raw().evaluate_script(&js); } }
    fn hear(&mut self, n: News, window: &mut Window, cx: &mut Context<Self>) {
        let v = match n {
            News::Said(v) => v,
            // Something of ours lies over the chat: a picture stands in for the browser, which would lie over that.
            News::Still(shot, r) => { if shot != self.shot || !self.covered { return } self.still = r; cx.notify(); cx.on_next_frame(window, |_, w, cx| { cx.notify(); cx.on_next_frame(w, |s, _, cx| if s.covered { s.hide(cx); }); }); return }
        };
        let is = |k: &str| v[k] == json!(true);
        // The page is there: what was told before it could listen is told again.
        if is("here") { self.told.set(None); cx.notify(); }
        else if is("shown") { self.shown = true; cx.notify(); }
        else if is("error") { self.view = None; self.error = "This file cannot be played here.".into(); cx.notify(); }
        else if is("folder") { cx.reveal_path(&self.path); } else if is("outside") { self.script("m.pause()".into(), cx); cx.open_with_system(&self.path); }
        else if is("back") { self.focus_back(cx); } else if let Some(d) = v["wheel"].as_f64() { wheel(window, d as f32); }
        else if is("size") { self.turn(window, cx); }
        else if let Some(s) = v["still"].as_str() {
            use base64::Engine as _; let (s, send, shot) = (s.split_once(',').map_or("", |x| x.1).to_string(), self.send.clone(), self.shot);
            cx.background_spawn(async move { let r = base64::engine::general_purpose::STANDARD.decode(s).ok().and_then(|b| web::drawn(&b)); let _ = send.unbounded_send(News::Still(shot, r)); }).detach();
        }
    }
    /// Large, or back into the chat.
    pub fn turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.home { cx.emit(FilmEvent::Small); return } let Some(s) = self.spot.get().filter(|_| self.shown) else { if self.at == At::Full { self.at = At::Chat; self.rest(cx); self.focus_back(cx); cx.emit(FilmEvent::Small); } return }; let k = window.scale_factor() as f64; let c = |x: i32| x as f64 / k;
        let since = clock() + 30.;
        match self.at {
            At::Chat => { self.at = At::Moving { up: true, since }; self.script(format!("grow({},{since},{GROWS})", if PARTS { c(-self.top.get()) } else { 0. }), cx); cx.emit(FilmEvent::Grow); }
            At::Full => {
                // The message may stand somewhere else by now.
                let base = s.all.1 - self.top.get(); self.base.set(base); let told = (s.all.0, base, s.all.2 - s.all.0, s.all.3 - s.all.1, s.w, s.h); self.told.set(Some(told));
                self.at = At::Moving { up: false, since }; self.script(format!("shrink({},{},{},{},{since},{SHRINKS})", if PARTS { c(told.0) } else { 0. }, if PARTS { c(told.1) } else { 0. }, c(told.2), c(told.3)), cx);
            }
            At::Moving { .. } => {}
        }
        cx.notify();
    }
    fn focus_back(&self, cx: &App) { if let Some(v) = &self.view { let _ = v.read(cx).raw().focus_parent(); } }
    fn hide(&self, cx: &App) { if let Some(v) = &self.view { let _ = v.read(cx).raw().set_visible(false); } }
    /// Whether the chat is on screen, and whether something lies over it.
    pub fn place(&mut self, here: bool, covered: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.at != At::Chat { return } if here == self.away { self.away = !here; if !here { self.rest(cx); } }
        if covered == self.covered { return } self.covered = covered; self.shot += 1; if self.view.is_none() || self.away || !self.shown { return }
        if covered { self.script("still()".into(), cx); } else { cx.notify(); cx.on_next_frame(window, |_, w, cx| { cx.notify(); cx.on_next_frame(w, |s, _, cx| if !s.covered { s.still = None; cx.notify(); }); }); }
    }
    /// Out of sight: it waits.
    fn rest(&mut self, cx: &App) { self.script("m.pause()".into(), cx); self.hide(cx); }
    /// Drawn after the list: a video whose message was scrolled away has not been drawn, and rests.
    pub fn watch(me: &Entity<Self>) -> impl IntoElement + use<> { let me = me.clone(); canvas(move |_, _, cx| { let s = me.read(cx); if !s.seen.replace(false) && s.spot.replace(None).is_some() && s.at == At::Chat { me.update(cx, |s, cx| s.rest(cx)); } }, |_, _, _, _| {}).absolute().size_0() }
    /// The browser over its still, in the chat. It is a little larger than the still: the light needs room.
    pub fn seat(me: &Entity<Self>, cx: &App) -> AnyElement {
        let th = t(cx); let s = me.read(cx); let film = me.clone();
        if !s.error.is_empty() { return row().absolute().inset_0().justify_center().rounded(px(14.)).flex_col().gap(px(10.)).bg(black().opacity(0.72)).text_size(px(13.)).text_color(th.text).child(tr(&s.error))
            .child({ let p = s.path.clone(); row().id("film-outside").control("Open with default app").h(px(32.)).px(px(14.)).rounded_full().bg(th.text).text_color(th.bg).font_weight(FontWeight::MEDIUM).cursor_pointer().hover(|s| s.opacity(0.88)).child(tr("Open with default app")).on_click(move |_, _, cx| cx.open_with_system(&p)) }).into_any_element() }
        div().absolute().left(px(-SIDE)).right(px(-SIDE)).top(px(-RIM)).bottom(px(-RIM)).when(!s.shown, |d| d.child(opening(s.born, cx))).when_some(s.still.clone(), |d, i| d.child(img(i).absolute().inset_0().size_full()))
            .child(canvas(move |b, window, cx| { let s = film.read(cx); if s.away { return } s.seen.set(true); s.spot.set(Some(Spot::of(b, window))); if s.at == At::Chat && !(s.covered && s.still.is_some()) { s.lay_small(window, cx); } }, |_, _, _, _| {}).absolute().inset_0()).into_any_element()
    }
    /// Tells the page where the video stands, when that changed.
    fn tell(&self, s: Spot, k: f32, cx: &App) {
        let now = (s.all.0, self.base.get(), s.all.2 - s.all.0, s.all.3 - s.all.1, s.w, s.h); if self.told.replace(Some(now)) == Some(now) { return } let c = |x: i32| x as f64 / k as f64;
        self.script(format!("place({},{},{},{},{},{},{})", if PARTS { c(now.0) } else { 0. }, if PARTS { c(now.1) } else { 0. }, c(now.2), c(now.3), c(s.w), c(s.h), if PARTS { c(-self.top.get()) } else { 0. }), cx);
    }
    /// Over the message: scrolling moves the whole page, so the video keeps its place in it.
    fn lay_small(&self, window: &Window, cx: &App) {
        let (Some(s), Some(v)) = (self.spot.get(), &self.view) else { return }; let tall = s.all.3 - s.all.1; let lower = |base: i32| !(0..=s.h + tall).contains(&(base - s.all.1)); if self.base.get() < 0 || lower(self.base.get()) { self.base.set(s.h); }
        self.top.set(s.all.1 - self.base.get()); self.tell(s, window.scale_factor(), cx); let hole = if self.shown { s.seen } else { (0, 0, 0, 0) };
        #[cfg(windows)] lay(v, (0, self.top.get(), s.w, 2 * s.h + tall), Some((hole, 0)), cx);
        // Elsewhere there is no region: the page is only as large as its place, and only there while all of it is seen. Until it has its
        // first picture it lies beside the window: a hidden page draws nothing, so it would never say that it is ready.
        #[cfg(not(windows))] { if !self.shown { lay(v, (-(s.all.2 - s.all.0) - 200, s.all.1, s.all.2 - s.all.0, tall), None, cx) } else if s.seen == s.all { lay(v, (s.all.0, s.all.1, s.all.2 - s.all.0, tall), None, cx) } else { self.hide(cx) } }
    }
}
/// Over the still while the film is opened: the play button goes, and a light runs where the line of the player will be.
fn opening(since: Instant, cx: &App) -> Div {
    let th = t(cx); let low = |a: f32| black().opacity(a);
    div().absolute().left(px(SIDE)).right(px(SIDE)).top(px(RIM)).bottom(px(RIM)).rounded(px(14.)).overflow_hidden()
        .child(div().absolute().left_0().right_0().bottom_0().h(px(44.)).rounded_b(px(14.)).bg(linear_gradient(180., linear_color_stop(low(0.), 0.), linear_color_stop(low(0.7), 1.))).with_animation("film-dim", Animation::new(Duration::from_millis(400)), |d, v| d.opacity(v)))
        .child(row().absolute().inset_0().justify_center().child(row().justify_center().rounded_full().bg(th.text).child(icon("play", 17., th.bg)).with_animation("film-go", Animation::new(Duration::from_millis(200)), |d, v| { let v = 1. - (1. - v).powi(3); d.size(px(50. - 16. * v)).opacity(1. - v) })))
        .child(div().absolute().left(px(14.)).right(px(14.)).bottom(px(7.)).h(px(3.)).child(motion::threading("film-wait", since)))
}
impl Spot { fn of(b: Bounds<Pixels>, window: &Window) -> Self { let k = window.scale_factor(); let at = |b: Bounds<Pixels>| { let f = |x: Pixels| (f32::from(x) * k).round() as i32; (f(b.origin.x), f(b.origin.y), f(b.right()), f(b.bottom())) }; let size = window.viewport_size(); let f = |x: Pixels| (f32::from(x) * k).round() as i32; Self { all: at(b), seen: at(b.intersect(&window.content_mask().bounds)), w: f(size.width), h: f(size.height) } } }
impl Render for Film {
    /// Over the whole window.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let me = cx.entity(); let dim = match self.at { At::Moving { up, since } => { let p = glide((clock() - since) / if up { GROWS } else { SHRINKS }); if up { p } else { 1. - p } } _ => 1. } as f32;
        let base = div().absolute().inset_0().occlude().track_focus(&self.focus).on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| { let k = e.keystroke.key.as_str(); if k == "escape" || (k == "enter" && e.keystroke.modifiers.alt) { s.turn(w, cx); } else if ["space", "left", "right", "up", "down", "m"].contains(&k) { s.script(format!("key({})", json!(k)), cx); } else { return } cx.stop_propagation(); }));
        if !self.error.is_empty() { return base.bg(super::strip::ground(GROUND)).flex().flex_col().child(super::strip::head(String::new(), None, &self.path, { let me = me.downgrade(); move |_, cx| { let _ = me.update(cx, |_, cx| cx.emit(FilmEvent::Small)); } }, cx)).child(row().flex_1().justify_center().text_size(px(13.)).text_color(th.text_2).child(tr(&self.error))).into_any_element() }
        base.when(!self.home, |d| d.bg(super::strip::ground(GROUND))).when(self.home, |d| d.bg(black().opacity(0.7 * dim))).child(canvas(move |b, window, cx| {
            let now = Spot::of(b, window); let whole = now.all; let s = me.read(cx); let Some(v) = s.view.clone() else { return };
            #[cfg(not(windows))] { let _ = whole; lay(&v, now.all, None, cx); if let At::Moving { up, .. } = s.at { let me = me.clone(); window.defer(cx, move |_, cx| me.update(cx, |s, cx| s.landed(up, cx))); } return }
            #[cfg(windows)] {
                // The window has another size: the page follows, with the video where it is.
                let old = s.told.get().map(|t| (t.4, t.5)); if old != Some((now.w, now.h)) { let mut spot = s.spot.get().unwrap_or(now); (spot.w, spot.h) = (now.w, now.h); if s.home && s.at == At::Full { s.top.set(-now.h); } s.tell(spot, window.scale_factor(), cx); }
                let top = s.top.get(); let tall = if s.home { 2 * now.h + s.told.get().map_or(0, |t| t.3) } else { now.h };
                let hole = match s.at {
                    At::Moving { up, since } => {
                        let (ms, from) = (if up { GROWS } else { SHRINKS }, s.spot.get().map_or(whole, |s| s.seen)); let x = (clock() - since) / ms;
                        // The opening is a breath ahead on the way up and behind on the way down, so it never cuts the video.
                        let p = glide(if up { x + 16. / ms } else { x - 16. / ms }); let p = if up { p } else { 1. - p }; let round = (if window.is_maximized() { 1. - p } else { 1. } * 14. * window.scale_factor() as f64) as i32;
                        if x > 1. + 24. / ms { let me = me.clone(); window.defer(cx, move |_, cx| me.update(cx, |s, cx| s.landed(up, cx))); } window.request_animation_frame(); Some((between(from, whole, p), round))
                    }
                    _ => None,
                };
                lay(&v, (0, top, now.w, tall), hole, cx);
            }
        }, |_, _, _, _| {}).absolute().inset_0()).into_any_element()
    }
}
impl Film { fn landed(&mut self, up: bool, cx: &mut Context<Self>) { if !matches!(self.at, At::Moving { up: u, .. } if u == up) { return } self.at = if up { At::Full } else { At::Chat }; if !up { self.focus_back(cx); cx.emit(FilmEvent::Small); } cx.notify(); } }
/// Puts the browser at a place (left, top, width, height). `hole`: the only part of the window it is seen in, and how round.
fn lay(v: &Entity<WebView>, (x, y, w, h): (i32, i32, i32, i32), hole: Option<(Box4, i32)>, cx: &App) {
    let raw = v.read(cx).raw(); if w <= 0 || h <= 0 { return } let zoom = crate::zoom::now() as f64 / 100.; if (v.read(cx).zoom() - zoom).abs() > 0.001 { let _ = v.read(cx).set_zoom(zoom); }
    cut(raw, hole.map(|((a, b, c, d), r)| (a - x, b - y, c - x, d - y, r))); let _ = raw.set_bounds(wry::Rect { position: wry::dpi::PhysicalPosition::new(x, y).into(), size: wry::dpi::PhysicalSize::new(w as u32, h as u32).into() }); let _ = raw.set_visible(true);
}
#[cfg(windows)]
fn cut(web: &wry::WebView, part: Option<(i32, i32, i32, i32, i32)>) {
    use windows::Win32::{Foundation::HWND, Graphics::Gdi::{CreateRectRgn, CreateRoundRectRgn, SetWindowRgn}}; use wry::WebViewExtWindows as _;
    unsafe { let mut h = HWND::default(); if web.controller().ParentWindow(&mut h).is_ok() { let _ = SetWindowRgn(h, part.map(|(x, y, r, l, k)| if k > 0 { CreateRoundRectRgn(x, y, r.max(x) + 1, l.max(y) + 1, 2 * k, 2 * k) } else { CreateRectRgn(x, y, r.max(x), l.max(y)) }), true); } }
}
#[cfg(not(windows))] fn cut(_: &wry::WebView, _: Option<(i32, i32, i32, i32, i32)>) {}
/// The wheel over the video scrolls the chat, as it does beside it.
#[cfg(windows)]
fn wheel(window: &Window, by: f32) {
    use windows::Win32::{Foundation::{HWND, LPARAM, POINT, WPARAM}, UI::WindowsAndMessaging::{GetCursorPos, PostMessageW, WM_MOUSEWHEEL}};
    unsafe { let mut p = POINT::default(); if GetCursorPos(&mut p).is_ok() { let d = (-by * 1.2).round().clamp(-32000., 32000.) as i16; let _ = PostMessageW(Some(HWND(web::number(window) as *mut _)), WM_MOUSEWHEEL, WPARAM((d as u16 as usize) << 16), LPARAM(((p.y as u16 as isize) << 16) | p.x as u16 as isize)); } }
}
#[cfg(not(windows))] fn wheel(_: &Window, _: f32) {}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test] fn it_opens_from_its_place_to_the_whole_window() { let (a, b) = ((10, 20, 110, 80), (0, 0, 1440, 900)); assert_eq!(between(a, b, glide(-1.)), a); assert_eq!(between(a, b, glide(2.)), b); assert!((0..100).all(|i| glide(i as f64 / 100.) <= glide((i + 1) as f64 / 100.))); }
}
