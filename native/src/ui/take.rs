//! A sound in the chat. It is drawn as it really is and played where it stands: pull anywhere over it to go there. A sound of ElevenLabs lies on
//! white paper with their two bars, and the words that are spoken fill with ink as the voice reads them.
use super::{kit::*, makers::{self, Made}};
use crate::{motion, pic::img, play::{Player, Shape, Tape}, theme::t};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::{Duration, Instant}};

const WIDE: f32 = 400.;
/// The line of the words, and how many lines of them are seen at once.
const LINE: f32 = 22.; const LINES: f32 = 4.;
pub enum TakeEvent { /* it starts to play: everything else is quiet now */ Starts, /* it cannot be played here */ Refuses(String) }
/// What the drawing knows between two frames.
struct Feel { born: Instant, last: Instant, on: f32, lit: f32, swell: f32, hover: Option<f32>, drag: Option<f32>, glyph: f32, /* how far down the words are read, and how tall they are */ line: (f32, f32) }
pub struct Take { n: usize, /* nothing of the chat lies over it, so it may move without the page being drawn again */ pub free: bool, /* its maker has been looked up */ pub known: bool, pub title: String, file: PathBuf, shape: Arc<Shape>, pub made: Option<Made>, tint: Hsla, player: Option<Rc<Player>>, tape: Option<Arc<Tape>>, at: f32, loading: bool, over: bool, watching: bool, feel: Rc<RefCell<Feel>>, top: f32, tall: f32, shown: (usize, u32) }
impl EventEmitter<TakeEvent> for Take {}

pub fn clock(s: f32) -> String { let s = s.max(0.) as u32; format!("{}:{:02}", s / 60, s % 60) }
fn ease(a: &mut f32, to: f32, k: f32) { *a += (to - *a) * k; if (to - *a).abs() < 0.004 { *a = to; } }
/// A triangle that parts into two bars: play and pause are one sign.
fn sign(b: Bounds<Pixels>, k: f32, ink: Hsla, window: &mut Window) {
    let (x, y, w, h) = (f32::from(b.left()), f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height)); let l = |a: f32, b: f32| a + (b - a) * k;
    let mut half = |p: [(f32, f32); 4]| { let mut path = PathBuilder::fill(); for (i, (a, c)) in p.iter().enumerate() { let q = point(px(x + a * w), px(y + c * h)); if i == 0 { path.move_to(q) } else { path.line_to(q) } } path.close(); if let Ok(p) = path.build() { window.paint_path(p, ink); } };
    half([(l(0.12, 0.12), 0.), (l(0.56, 0.4), l(0.25, 0.)), (l(0.56, 0.4), l(0.75, 1.)), (l(0.12, 0.12), 1.)]); half([(l(0.55, 0.62), l(0.245, 0.)), (l(1., 0.9), l(0.5, 0.)), (l(1., 0.9), l(0.5, 1.)), (l(0.55, 0.62), l(0.755, 1.))]);
}
/// The sound itself. Our own is made of small squares, one of ElevenLabs of solid bars like those in their sign.
#[allow(clippy::too_many_arguments)]
fn draw(b: Bounds<Pixels>, shape: &Shape, at: f32, loud: f32, paper: bool, ink: Hsla, tint: Hsla, still: bool, feel: &RefCell<Feel>, window: &mut Window) {
    let mut f = feel.borrow_mut(); let now = Instant::now(); let k = |v: f32, gap: f32| 1. - (-gap * v).exp(); let gap = now.duration_since(f.last).as_secs_f32().min(0.1); f.last = now; let on = f.on; ease(&mut f.lit, on, k(9., gap)); let to = (loud * 5.).min(1.); let fast = if to > f.swell { 30. } else { 9. }; ease(&mut f.swell, to, k(fast, gap));
    let age = if still { 9. } else { f.born.elapsed().as_secs_f32() }; let time = motion::clock(); let scale = window.scale_factor(); let (w, h) = (f32::from(b.size.width) * scale, f32::from(b.size.height) * scale); let (left, mid) = (f32::from(b.left()) * scale, (f32::from(b.top()) * scale + h / 2.).round());
    let cell = (3. * scale).round(); let (bar, step) = if paper { ((3. * scale).round(), (6. * scale).round()) } else { (cell, cell + scale.round().max(1.)) }; let n = (w / step) as usize; if n == 0 { return } let at = f.drag.unwrap_or(at); let head = at * n as f32; let aim = f.hover.filter(|_| f.drag.is_none()).map(|x| x * n as f32);
    let mut put = |x: f32, y: f32, w: f32, h: f32, c: Hsla| window.paint_quad(fill(Bounds::new(point(px(x / scale), px(y / scale)), size(px(w / scale), px(h / scale))), c));
    for i in 0..n {
        let x = i as f32 + 0.5; let near = (-((x - head) / 7.).powi(2)).exp() * f.lit; let live = near * f.swell * (0.55 + 0.45 * (time * 17. + i as f32 * 1.9).sin());
        // It arrives from the left, every bar a little late.
        let come = ((age - i as f32 / n as f32 * 0.55) / 0.38).clamp(0., 1.); let come = 1. - (1. - come).powi(3); let v = (shape.between(i as f32 / n as f32, (i as f32 + 0.9) / n as f32) * (1. - 0.25 * near) + 0.42 * live).min(1.) * come;
        // Before it has played it is all there; then what is still to come steps back.
        let gone = (head - x + 0.5).clamp(0., 1.); let rest = if paper { 0.2 } else { 0.26 }; let mut a = 1. + (rest + (1. - rest) * gone - 1.) * f.lit; if let Some(p) = aim && f.lit > 0.5 { let (lo, hi) = if p > head { (head, p) } else { (p, head) }; if x > lo && x < hi { a = if p > head { a.max(0.5) } else { 0.62 }; } }
        let px_x = (left + i as f32 * step).round();
        if paper { let tall = (v * h).max(bar).round(); put(px_x, (mid - tall / 2.).round(), bar, tall, ink.opacity(a)); continue }
        let half = ((v * h / 2.) / step).round() as i32; let color: Hsla = if gone > 0. && f.lit > 0. { motion::mix(ink, tint, gone * f.lit).into() } else { ink };
        for j in 0..=half { let edge = j as f32 / half.max(1) as f32; let c = if half > 0 && !half.is_negative() { a * (1. - 0.55 * edge * edge) } else { a * 0.45 }; let c: Hsla = if near > 0.05 { motion::mix(color, white(), near * f.swell * 0.9 * (1. - edge)).into() } else { color }.opacity(c); let y = mid - cell / 2.; put(px_x, (y - j as f32 * step).round(), cell, cell, c); if j > 0 { put(px_x, (y + j as f32 * step).round(), cell, cell, c); } }
    }
}

impl Take {
    pub fn new(n: usize, title: String, file: PathBuf, shape: Shape, made: Option<Made>, tint: Hsla) -> Self {
        let now = Instant::now(); Self { n, free: false, known: false, title, file, shape: Arc::new(shape), made, tint, player: None, tape: None, at: 0., loading: false, over: false, watching: false, top: 0., tall: 0., shown: (0, 0), feel: Rc::new(RefCell::new(Feel { born: now, last: now, on: 0., lit: 0., swell: 0., hover: None, drag: None, glyph: 0., line: (0., 0.) })) }
    }
    pub fn on(&self) -> bool { self.loading || self.player.as_ref().is_some_and(|p| p.on()) }
    fn at(&self) -> f32 { self.player.as_ref().map_or(self.at, |p| p.at()) }
    fn paper(&self) -> bool { self.made.as_ref().is_some_and(|m| m.id == "elevenlabs") }
    fn spoken(&self) -> Option<&str> { self.made.as_ref().filter(|m| m.spoken).and_then(|m| m.words.as_deref()) }
    pub fn pause(&mut self, cx: &mut Context<Self>) { self.loading = false; if let Some(p) = &self.player { p.pause(); } cx.notify(); }
    pub fn turn(&mut self, cx: &mut Context<Self>) {
        if self.on() { return self.pause(cx) } cx.emit(TakeEvent::Starts); self.feel.borrow_mut().on = 1.;
        if let Some(p) = &self.player { if self.over { p.seek(0.); } self.over = false; p.play(); self.watch(cx); cx.notify(); return }
        self.loading = true; let file = self.file.clone(); let job = cx.background_spawn(async move { crate::play::read(&file) });
        cx.spawn(async move |this, cx| { let r = job.await; let _ = this.update(cx, |s, cx| { match r { Ok(t) => { let t = Arc::new(t); let p = Player::new(t.clone(), s.at); if !s.loading { p.pause(); } s.tape = Some(t); s.player = Some(Rc::new(p)); s.over = false; s.watch(cx); } Err(e) => { s.feel.borrow_mut().on = 0.; cx.emit(TakeEvent::Refuses(e.to_string())); } } s.loading = false; cx.notify(); }); }).detach(); cx.notify();
    }
    fn seek(&mut self, x: f32, cx: &mut Context<Self>) { self.at = x; self.over = false; self.feel.borrow_mut().on = 1.; if let Some(p) = &self.player { p.seek(x); } cx.notify(); }
    /// How many letters have been spoken.
    fn letters(&self, at: f32) -> usize { self.spoken().map_or(0, |w| (self.shape.said(at) * w.chars().count() as f32).round() as usize) }
    /// While it plays: the time and the words are drawn anew when they change, not with every frame.
    fn watch(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.watching, true) { return }
        cx.spawn(async move |this, cx| loop { cx.background_executor().timer(Duration::from_millis(45)).await; let Ok(go) = this.update(cx, |s, cx| {
            let at = s.at(); if !s.on() { let done = at >= 0.999; if done { s.over = true; s.at = 0.; s.feel.borrow_mut().on = 0.; } s.watching = false; cx.notify(); return false }
            let seen = (s.letters(at), (at * s.shape.secs) as u32); if seen != s.shown { s.shown = seen; cx.notify(); } s.follow(cx); true
        }) else { return }; if !go { return } }).detach();
    }
    /// Long words: the line that is read stays in sight.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let (y, tall) = self.feel.borrow().line; self.tall = tall; let want = (y - LINE).clamp(0., (tall - LINE * LINES).max(0.)); if (want - self.top).abs() > 0.5 { self.top += (want - self.top) * 0.22; cx.notify(); }
    }
    fn wave(&self, tall: f32, ink: Hsla, moving: bool, free: bool, cx: &mut Context<Self>) -> AnyElement {
        let (shape, feel, player, rest, paper, tint, still) = (self.shape.clone(), self.feel.clone(), self.player.clone(), if self.over { 0. } else { self.at }, self.paper(), self.tint, cx.reduce_motion()); let over = self.over;
        let paint = move |b: Bounds<Pixels>, window: &mut Window| { let at = player.as_ref().filter(|_| !over).map_or(rest, |p| p.at()); let loud = player.as_ref().map_or(0., |p| p.loud()); draw(b, &shape, at, loud, paper, ink, tint, still, &feel, window); };
        let me = cx.entity(); let f = self.feel.clone();
        let hands = canvas(|b, window, _| window.insert_hitbox(b, HitboxBehavior::Normal), move |b, hit, window, _| {
            let part = move |x: Pixels| (f32::from(x - b.left()) / f32::from(b.size.width).max(1.)).clamp(0., 1.); let (f1, f2, f3, m1, m2, m3) = (f.clone(), f.clone(), f.clone(), me.clone(), me.clone(), me.clone());
            window.on_mouse_event({ let hit = hit.clone(); move |e: &MouseDownEvent, phase, window, cx| if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && hit.is_hovered(window) { f1.borrow_mut().drag = Some(part(e.position.x)); m1.update(cx, |s, cx| { s.feel.borrow_mut().on = 1.; cx.notify(); }); cx.stop_propagation(); } });
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| if phase == DispatchPhase::Capture { let mut f = f2.borrow_mut(); let was = (f.hover, f.drag); f.hover = hit.is_hovered(window).then(|| part(e.position.x)); if f.drag.is_some() { f.drag = (e.pressed_button == Some(MouseButton::Left)).then(|| part(e.position.x)); } let now = (f.hover, f.drag); drop(f); if was != now { m2.update(cx, |_, cx| cx.notify()); } });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| if phase == DispatchPhase::Capture && e.button == MouseButton::Left { let held = f3.borrow_mut().drag.take(); if held.is_some() { m3.update(cx, |s, cx| s.seek(part(e.position.x), cx)); } });
        }).absolute().inset_0().size_full();
        let art = if moving { motion::mover("chat", ("take", self.n), free, move |b, _, _, _, window, _| paint(b, window)) } else { canvas(|_, _, _| (), move |b, _, window, _| paint(b, window)).absolute().inset_0().size_full().into_any_element() };
        div().id(("take-wave", self.n)).relative().w_full().h(px(tall)).cursor_pointer().child(art).child(hands).into_any_element()
    }
    fn build(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let free = self.free; let th = t(cx); let paper = self.paper(); let (ground, ink) = if paper { (Hsla::from(rgb(0xffffff)), Hsla::from(rgb(0x0b0b0c))) } else { (th.raised, th.text) }; let low = ink.opacity(if paper { 0.56 } else { 0.5 }); let on = self.on(); let secs = self.shape.secs;
        let (drag, moving) = { let f = self.feel.borrow(); (f.drag, on || f.drag.is_some() || f.born.elapsed() < Duration::from_millis(1200) || (f.lit - f.on).abs() > 0.01 || f.swell > 0.01) }; let at = drag.unwrap_or(if self.over { 0. } else { self.at() });
        // It comes to rest once more after the last movement.
        if moving && !on { cx.spawn(async move |this, cx| { cx.background_executor().timer(Duration::from_millis(400)).await; let _ = this.update(cx, |_, cx| cx.notify()); }).detach(); }
        let size = 34.; let feel = self.feel.clone(); let on2 = on;
        let button = div().id(("take-play", self.n)).control(format!("{} {}", if on { "Pause" } else { "Play" }, self.title)).size(px(size)).flex_none().relative().flex().items_center().justify_center().rounded_full().bg(ink).cursor_pointer().active(|s| s.opacity(0.75))
            .child(div().size(px(size * 0.32)).with_spring(("take-sign", self.n), SpringAnimation::new(motion::spring(cx)).to(if on2 { 1f32 } else { 0f32 }), move |e, v| { feel.borrow_mut().glyph = v; let v = v.clamp(0., 1.); e.child(canvas(|_, _, _| (), move |b, _, window, _| sign(b, v, ground, window)).size_full()) })).on_click(cx.listener(|s, _, _, cx| s.turn(cx)));
        let wave = self.wave(if paper { 30. } else { 34. }, ink, moving, free, cx); let time = |s: f32| mono(clock(s), 11.5, cx).flex_none().text_color(low);
        if !paper {
            let by = self.made.as_ref().map(|m| makers::by(&m.id, cx));
            return row().items_start().mt(px(8.)).w(px(WIDE)).max_w_full().gap(px(12.)).child(button)
                .child(col().flex_1().min_w_0().gap(px(2.)).child(wave).child(row().h(px(20.)).gap(px(10.)).child(time(at * secs)).child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).text_color(low).child(self.title.clone())).children(by).child(time(secs)))).into_any_element()
        }
        let made = self.made.clone().unwrap(); let words = made.words.clone().map(|w| {
            let all = w.chars().count(); let far = self.shape.said(at) * all as f32; let begun = self.feel.borrow().on > 0. && made.spoken; let rest = if made.spoken { 0.3 } else { 0.72 };
            // Letters take the ink one after the other, the last few are still drying.
            let mut runs: Vec<(std::ops::Range<usize>, HighlightStyle)> = vec![]; for (i, (b, c)) in w.char_indices().enumerate() { let v = if begun { ((far - i as f32) / 7.).clamp(0., 1.) } else if made.spoken { 1. } else { 0. }; let v = (v * 5.).round() / 5.; /* a colour of its own, not a clear one: a clear one would lie over the ink */ let color: Hsla = motion::mix(ground, ink, rest + (1. - rest) * v).into(); let end = b + c.len_utf8(); match runs.last_mut() { Some((r, s)) if s.color == Some(color) => r.end = end, _ => runs.push((b..end, HighlightStyle { color: Some(color), ..Default::default() })) } }
            let w2 = w.clone(); let text = StyledText::new(w).with_highlights(runs); let (layout, seen, ix) = (text.layout().clone(), self.feel.clone(), w2.char_indices().nth(far as usize).map_or(w2.len(), |x| x.0)); let top = if begun { self.top } else { 0. }; let long = if self.tall > 0. { self.tall - top > LINE * LINES + 2. } else { all > 200 };
            div().relative().w_full().overflow_hidden().max_h(px(LINE * LINES)).text_size(px(if made.spoken { 15. } else { 13. })).line_height(px(LINE)).font_weight(FontWeight::MEDIUM).child(div().relative().mt(px(-top)).child(text).child(canvas(|_, _, _| (), move |b, _, _, _| if let Some(p) = layout.position_for_index(ix) { seen.borrow_mut().line = (f32::from(p.y - b.top()), f32::from(b.size.height)); }).absolute().inset_0().size_full())).when(long, |d| d.child(div().absolute().left_0().right_0().bottom_0().h(px(LINE)).bg(linear_gradient(180., linear_color_stop(ground.opacity(0.), 0.), linear_color_stop(ground, 1.)))))
        });
        let head = row().gap(px(9.)).text_size(px(12.5)).when_some(makers::logo("elevenlabs"), |d, l| d.child(img(SharedString::from(l)).size(px(22.)).flex_none().ml(px(-6.)))).child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(ink).child(makers::title("elevenlabs"))).child(div().flex_1().min_w_0().truncate().text_color(low).child(made.voice.clone().unwrap_or_default()));
        col().my(px(8.)).w(px(WIDE)).max_w_full().gap(px(8.)).px(px(14.)).pt(px(8.)).pb(px(12.)).rounded(px(16.)).bg(ground).text_color(ink).child(head).children(words)
            .child(row().gap(px(12.)).child(button).child(div().flex_1().min_w_0().child(wave)).child(time(if at > 0. { at * secs } else { secs }).w(px(34.)).text_right())).into_any_element()
    }
}

impl Render for Take { fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement { self.build(cx) } }

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test] fn the_time_is_short() { assert_eq!(clock(0.4), "0:00"); assert_eq!(clock(65.9), "1:05"); assert_eq!(clock(-1.), "0:00"); }
}
