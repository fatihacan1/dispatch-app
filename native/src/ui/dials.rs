//! The instruments of the message box. Its own line leaves the straight way, rises, draws a dial and goes on: effort on the left, how full
//! the conversation is on the right, and between them a small tab with the model and the access. The dials keep their size and only the
//! line between them gets longer or shorter, so nothing inside the box moves or gets less room. At rest nothing moves here.
use super::{chat::{Chat, Want}, glow::{self, Look}, kit::*, picker::{access_name, effort_name, efforts_for, strings}, setup::{family, level, model_name, short}};
use crate::{lang::tr, model::{Agent, Store}, motion::{self, clock}, theme::t};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{cell::RefCell, collections::HashMap, f32::consts::{FRAC_PI_2, PI, TAU}, rc::Rc, time::Instant};

/// How far a dial rises over the box.
pub const RISE: f32 = 26.;
/// The circle of a dial, how far its middle lies under the line, and how round the line turns into it.
const R: f32 = 38.; const DEEP: f32 = 12.; const TURN: f32 = 12.;
/// Half the width a dial takes from the line.
const HALF: f32 = 43.863;
const TAB: f32 = 20.; const BEND: f32 = 8.;
const TICKS: usize = 17; const FROM: f32 = -PI * 0.86; const TO: f32 = -PI * 0.14;

/// The old look has the settings over the chat and a plain box.
pub fn on(prefs: &serde_json::Value) -> bool { prefs["composerDials"] != false }

/// The line of the box, clockwise from its left side. `left` says whether there is a dial for the effort, `tab` how wide the tab is.
pub fn line(w: f32, h: f32, r: f32, left: bool, tab: Option<f32>) -> Vec<(f32, f32)> {
    let mut l: Vec<(f32, f32)> = vec![]; let arc = |l: &mut Vec<(f32, f32)>, x: f32, y: f32, r: f32, a: f32, b: f32| { let n = ((b - a).abs() * r / 1.5).ceil().max(2.) as usize; for i in 0..=n { let v = a + (b - a) * i as f32 / n as f32; l.push((x + r * v.cos(), y + r * v.sin())); } };
    let lean = (TURN + DEEP).atan2(HALF);
    let dome = |l: &mut Vec<(f32, f32)>, x: f32| { arc(l, x - HALF, -TURN, TURN, FRAC_PI_2, lean); arc(l, x, DEEP, R, PI + lean, TAU - lean); arc(l, x + HALF, -TURN, TURN, PI - lean, FRAC_PI_2); };
    arc(&mut l, r, r, r, PI, PI + FRAC_PI_2); if left { dome(&mut l, r + HALF); }
    if let Some(t) = tab { let (a, z) = ((w - t) / 2., (w + t) / 2.); arc(&mut l, a - BEND, -BEND, BEND, FRAC_PI_2, 0.); arc(&mut l, a + BEND, BEND - TAB, BEND, PI, PI + FRAC_PI_2); arc(&mut l, z - BEND, BEND - TAB, BEND, -FRAC_PI_2, 0.); arc(&mut l, z + BEND, -BEND, BEND, PI, FRAC_PI_2); }
    dome(&mut l, w - r - HALF); arc(&mut l, w - r, r, r, -FRAC_PI_2, 0.); arc(&mut l, w - r, h - r, r, 0., FRAC_PI_2); arc(&mut l, r, h - r, r, FRAC_PI_2, PI); let first = l[0]; l.push(first); l
}
fn far(a: (f32, f32), b: (f32, f32)) -> f32 { (a.0 - b.0).hypot(a.1 - b.1) }
pub fn length(l: &[(f32, f32)]) -> f32 { l.windows(2).map(|p| far(p[0], p[1])).sum() }
/// The part of a line between two lengths.
pub fn part(l: &[(f32, f32)], from: f32, to: f32) -> Vec<(f32, f32)> {
    let mut out = vec![]; let mut s = 0.; let at = |a: (f32, f32), b: (f32, f32), k: f32| (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
    for p in l.windows(2) { let d = far(p[0], p[1]); if d <= 0. { continue } let e = s + d; if e > from && s < to { if out.is_empty() { out.push(at(p[0], p[1], ((from - s) / d).max(0.))); } out.push(at(p[0], p[1], ((to - s) / d).min(1.))); } s = e; if s >= to { break } } out
}
fn stroke(l: &[(f32, f32)], o: Point<Pixels>, wide: f32, color: Hsla, window: &mut Window) { let Some(a) = l.first() else { return }; let at = |p: &(f32, f32)| point(o.x + px(p.0), o.y + px(p.1)); let mut p = PathBuilder::stroke(px(wide)); p.move_to(at(a)); for x in &l[1..] { p.line_to(at(x)); } if let Ok(p) = p.build() { window.paint_path(p, color); } }

/// How far a dial is lit and where its needle stands, between the last value and the new one.
struct Move { from: f32, to: f32, since: Instant }
thread_local! { static VALUES: RefCell<HashMap<&'static str, (String, Move)>> = Default::default(); static START: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) }; }
fn ease(v: f32) -> f32 { 1. - (1. - v.clamp(0., 1.)).powi(3) }
/// As in a car when the key is turned: once to the end and back to where it belongs. `s` is 0 to 1.
fn ignite(s: f32, v: f32) -> f32 { if s < 0.45 { ease(s / 0.45) } else { 1. + (v - 1.) * ease((s - 0.45) / 0.55) } }
/// Seconds since the box was first there; the opening is over after `OPEN`.
fn opened() -> f32 { START.with(|s| s.get().unwrap_or_else(|| { let n = Instant::now(); s.set(Some(n)); n })).elapsed().as_secs_f32() }
const OPEN: f32 = 1.7;
/// The loading screen goes: what it covered of the opening is played now. Only once.
pub fn begin() -> bool { static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false); let first = !DONE.swap(true, std::sync::atomic::Ordering::Relaxed); if first { START.set(Some(Instant::now())); } first }
/// The value to show now, and whether it still moves. Another agent's value is there at once.
fn value(dial: &'static str, who: &str, to: f32) -> (f32, bool) {
    let s = opened(); if s < OPEN { return (ignite(((s - 0.35) / (OPEN - 0.35)).clamp(0., 1.), to), true) }
    VALUES.with_borrow_mut(|m| { let e = m.entry(dial).or_insert_with(|| (who.into(), Move { from: to, to, since: Instant::now() })); if e.0 != who { *e = (who.into(), Move { from: to, to, since: Instant::now() }); }
        let now = |x: &Move| { let k = x.since.elapsed().as_secs_f32() / 0.55; (x.from + (x.to - x.from) * ease(k), k < 1. && x.from != x.to) }; if e.1.to != to { let from = now(&e.1).0; e.1 = Move { from, to, since: Instant::now() }; } now(&e.1) })
}

/// Paints one dial round the middle `c` of its circle. `tint` gives the colour of a lit tick.
fn dial(c: Point<Pixels>, v: Option<f32>, tint: &dyn Fn(f32) -> Hsla, dark: &dyn Fn(f32) -> Hsla, needle: Option<Hsla>, window: &mut Window) {
    let at = |a: f32, r: f32| (r * a.cos(), r * a.sin()); let v = v.unwrap_or(0.);
    for i in 0..TICKS { let n = TICKS as f32; let f = (i as f32 + 0.5) / n; let a = |k: f32| FROM + (TO - FROM) * (i as f32 + k) / n; stroke(&[at(a(0.15), 31.), at(a(0.5), 31.), at(a(0.85), 31.)], c, 3., if f <= v + 0.001 { tint(f) } else { dark(f) }, window); }
    if let Some(color) = needle { let a = FROM + (TO - FROM) * v.clamp(0., 1.); stroke(&[at(a, 21.), at(a, 28.)], c, 2., color, window); }
}

/// What the box shows of its agent.
struct Shown { strength: String, effort: Option<(SharedString, f32)>, name: SharedString, access: Option<(SharedString, String)>, full: Option<f32>, words: String, label: String }
fn shown(s: &Store, a: &Agent) -> Shown {
    let tpl = &s.templates; let levels = efforts_for(&a.provider, &a.model, tpl); let kin = if levels.is_empty() { family(&a.model, &strings(&tpl["models"][&a.provider])) } else { None };
    let strength = if kin.is_some() { level(&a.model).to_string() } else { a.effort.clone() }; let all: Vec<String> = kin.as_ref().map(|k| k.1.iter().map(|x| x.0.clone()).collect()).unwrap_or(levels);
    let place = all.iter().position(|x| *x == strength).map_or(1., |i| (i + 1) as f32 / all.len() as f32); let effort = (!all.is_empty()).then(|| (tr(short(&strength).to_string()), place));
    let access = (!strings(&tpl["permissions"][&a.provider]).is_empty()).then(|| (tr(access_name(&a.provider, &a.permission)), a.permission.clone()));
    let (words, label, p) = super::context::said(s, &a.name); let name = model_name(kin.as_ref().map_or(a.model.as_str(), |k| k.0.as_str())).into();
    Shown { strength, effort, name, access, full: p.map(|p| (p as f32 / 100.).clamp(0., 1.)), words, label }
}
/// How wide a word of 12 points is.
pub fn wide(text: &SharedString, window: &Window, cx: &App) -> f32 { let font = Font { weight: FontWeight::MEDIUM, ..font(t(cx).fonts.ui.clone()) }; f32::from(window.text_system().shape_line(text.clone(), px(12.), &[TextRun { len: text.len(), font, color: white(), background_color: None, underline: None, strikethrough: None }], None).width()) }

/// The line, for the light that runs along it while an agent works.
pub type Line = Rc<dyn Fn(f32, f32) -> Vec<(f32, f32)>>;
/// The box with its instruments: lies under everything else in the message box, which gives it its size.
pub fn frame(s: &Store, agent: &str, focused: bool, free: bool, window: &Window, cx: &Context<Chat>) -> Option<(Vec<AnyElement>, Line)> {
    let a = s.agents.iter().find(|a| a.name == agent)?; let th = t(cx); let r = th.shape.lg; let x = shown(s, a); let live = s.working(&a.name) && !cx.reduce_motion(); let w = f32::from(placed("composer").size.width); let left = x.effort.is_some();
    // The tab stands in the middle, so the wider side decides how much it can take. The access stays longest; without one the model does.
    let room = w - 2. * (r + 2. * HALF) - 2. * BEND; let (mw, aw) = (wide(&x.name, window, cx), x.access.as_ref().map(|y| wide(&y.0, window, cx))); let pad = 24.;
    let (name, access, tab) = match aw { Some(aw) if mw + aw + 15. + pad <= room => (true, true, Some(mw + aw + 15. + pad)), Some(aw) if aw + pad <= room => (false, true, Some(aw + pad)), None if mw + pad <= room => (true, false, Some(mw + pad)), _ => (false, false, None) }; let tab = tab.map(|t| t.ceil());
    let path: Line = Rc::new(move |w, h| line(w, h, r, left, tab));
    let (ground, edge) = (th.raised, if focused { motion::mix(th.line_strong, th.text_3, 0.55).into() } else { th.line_strong }); let draw = path.clone(); let still = cx.reduce_motion();
    let back = canvas(move |b, window, _| if (f32::from(b.size.width) - w).abs() > 0.5 { let v = window.current_view(); window.on_next_frame(move |_, cx| cx.notify(v)); }, move |b, _, window, _| {
        let l = draw(f32::from(b.size.width) - 1., f32::from(b.size.height) - 1.); let o = point(b.left() + px(0.5), b.top() + px(0.5)); let mut p = PathBuilder::fill(); p.move_to(point(o.x + px(l[0].0), o.y + px(l[0].1))); for q in &l[1..] { p.line_to(point(o.x + px(q.0), o.y + px(q.1))); } p.close(); if let Ok(p) = p.build() { window.paint_path(p, ground); }
        // The first time the line draws itself.
        let k = if still { 1. } else { (opened() / 1.1).min(1.) }; if k < 1. { let all = length(&l); let k = k * k * (3. - 2. * k); stroke(&part(&l, 0., all * k), o, 1., edge, window); window.request_animation_frame(); } else { stroke(&l, o, 1., edge, window); }
    }).absolute().inset_0(); let mut out = vec![back.into_any_element(), place("composer").into_any_element()];
    let spot = |right: bool| { let d = div().absolute().top(px(-RISE)).w(px(2. * HALF - 12.)).h(px(RISE + 13.)); if right { d.right(px(r + 6.)) } else { d.left(px(r + 6.)) } }; let middle = |b: Bounds<Pixels>| point(b.center().x, b.top() + px(RISE + DEEP));
    let word = || div().absolute().left_0().right_0().bottom_0().h(px(17.)).flex().items_center().justify_center().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).line_height(px(17.)); let track = th.line_strong; let hand = th.text;
    if let Some((e, v)) = x.effort.clone() {
        let look: Look = glow::effort(&x.strength); let who = a.name.clone(); let auto = x.strength.is_empty();
        let marks = canvas(|_, _, _| (), move |b, _, window, _| { let (now, moving) = if still { (v, false) } else { value("effort", &who, v) }; if moving { window.request_animation_frame(); } let c = middle(b);
            // Left to the model: every tick waits in pearl and no needle points anywhere.
            if auto { dial(c, Some(now), &|f| look.tint(f, 0.).opacity(0.45), &|_| track, None, window) } else { dial(c, Some(now), &|f| look.tint(f, 0.), &|_| track, Some(hand), window) } }).absolute().inset_0();
        let run = (live && !auto).then(|| motion::mover("chat", "dial-live", free, move |b, _, _, fade, window, _| { let s = clock(); dial(middle(b), Some(v), &|f| look.tint(f, s).opacity(fade), &|_| transparent_black(), None, window) }));
        out.push(spot(false).id("dial-effort").control(format!("{}: {}", tr("Effort"), tr(effort_name(&x.strength).to_string()))).cursor_pointer().child(marks).children(run).child(place("dial-effort"))
            .child(word().child(glow::working(glow::word("dial-e-word", e.clone(), look, 1., Some(format!("{}-e", a.name))), "chat", "dial-e-live", e, look, live && free, cx))).on_click(cx.listener(|_, _, _, cx| cx.emit(Want::Setup(true)))).into_any_element());
    }
    if let Some(t) = tab {
        let part = row().id("agent-model").control("Model, effort and access").absolute().top(px(-TAB)).left(px((w - t) / 2.)).w(px(t)).h(px(TAB + 3.)).pt(px(2.)).justify_center().gap(px(6.)).cursor_pointer().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.text).whitespace_nowrap().hover(|s| s.opacity(0.75)).child(place("agent-model"))
            .when(name, |d| d.child(div().flex_none().child(x.name.clone()))).when(name && access, |d| d.child(div().size(px(3.)).flex_none().rounded_full().bg(th.text_3)))
            .when_some(x.access.clone().filter(|_| access), |d, (n, v)| { let look = glow::access(&v); d.child(glow::working(glow::word("dial-a-word", n.clone(), look, 1., Some(format!("{}-a", a.name))), "chat", "dial-a-live", n, look, live && free, cx)) });
        out.push(part.on_click(cx.listener(|_, _, _, cx| cx.emit(Want::Setup(false)))).into_any_element());
    }
    let (ok, warn, bad) = (th.working, th.waiting, th.danger); let (full, who) = (x.full, a.name.clone()); let tint = move |f: f32| if f > 0.85 { bad } else if f > 0.65 { warn } else { ok };
    let marks = canvas(|_, _, _| (), move |b, _, window, _| { let (now, moving) = if still { (full.unwrap_or(0.), false) } else { value("context", &who, full.unwrap_or(0.)) }; if moving { window.request_animation_frame(); } dial(middle(b), Some(now), &tint, &|f| if f > 0.85 { bad.opacity(0.35) } else { track }, (moving || full.is_some()).then_some(hand), window) }).absolute().inset_0();
    out.push(spot(true).id("ctx-ring").control(x.label).cursor_pointer().child(marks).child(place("ctx-ring")).child(word().text_color(if full.is_some() { th.text } else { th.text_3 }).child(x.words)).on_hover(cx.listener(|_, h: &bool, _, cx| cx.emit(Want::Context(Some(*h))))).on_click(cx.listener(|_, _, _, cx| cx.emit(Want::Context(None)))).into_any_element());
    Some((out, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test] fn the_line_is_one_smooth_way_round() {
        for (w, left, tab) in [(944., true, Some(140.)), (380., true, Some(68.)), (700., false, None)] {
            let l = line(w, 92., 22., left, tab); assert!(far(l[0], *l.last().unwrap()) < 0.01); assert!(l.iter().all(|p| p.0 >= -0.01 && p.0 <= w + 0.01 && p.1 >= -RISE - 0.01 && p.1 <= 92.01), "it stays in its place");
            // No corner anywhere: from one short piece to the next the line never turns by more than a few degrees.
            let d: Vec<f32> = l.windows(2).filter(|p| far(p[0], p[1]) > 0.02).map(|p| (p[1].1 - p[0].1).atan2(p[1].0 - p[0].0)).collect(); for p in d.windows(2) { let t = (p[1] - p[0] + PI).rem_euclid(TAU) - PI; assert!(t.abs() < 0.3, "a corner of {t} at width {w}"); }
        }
    }
    #[::core::prelude::v1::test] fn a_part_is_as_long_as_asked() { let l = line(944., 92., 22., true, Some(140.)); let all = length(&l); assert!((length(&part(&l, 100., 340.)) - 240.).abs() < 0.1); assert!((length(&part(&l, 0., all)) - all).abs() < 0.1); assert!(part(&l, all + 5., all + 9.).is_empty()); }
    #[::core::prelude::v1::test] fn the_needle_goes_to_the_end_and_comes_back() { assert_eq!(ignite(0., 0.4), 0.); assert!(ignite(0.45, 0.4) > 0.99); assert!((ignite(1., 0.4) - 0.4).abs() < 0.001); }
    #[::core::prelude::v1::test] fn the_plain_box_is_a_choice() { assert!(on(&serde_json::Value::Null)); assert!(on(&serde_json::json!({ "composerDials": true }))); assert!(!on(&serde_json::json!({ "composerDials": false }))); }
}
