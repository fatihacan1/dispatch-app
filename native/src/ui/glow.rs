//! Words in living colour: every effort and every kind of access has a look of its own, the same in the chat's head, its menu and the
//! form of a new agent. The two do not do the same: effort is energy, many colours that run through the letters, and a new word rises letter by
//! letter; access is a lock, one colour, a light that goes from letter to letter, and a new word is deciphered. In a row of choices the chosen
//! one is a pill filled with its look. At rest a word stands still; it moves under the pointer and while its agent works.
use crate::{motion::{self, clock}, theme::t};
use super::kit::*;
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{f32::consts::TAU, time::{Duration, Instant}};

/// How the colours of a word move besides drifting along.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Way { Drift, Gleam(f32), Scan(f32), Ember }
/// `stops` run in a circle, `span` is how much of it a word shows, `lap` how many seconds one turn takes (a part of the clock's 26).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look { stops: &'static [u32], span: f32, lap: f32, way: Way }
const PEARL: Look = Look { stops: &[0xc4d2ea, 0xe4d2ee, 0xf2e2d0, 0xcfe8dc], span: 0.6, lap: 6.5, way: Way::Drift };
const EMBER: Look = Look { stops: &[0xff8a1f, 0xffb02e, 0xffd670, 0xff6a3a], span: 0.8, lap: 5.2, way: Way::Ember };

pub fn effort(v: &str) -> Look {
    let (stops, span, lap, way): (&'static [u32], f32, f32, Way) = match v {
        "none" | "minimal" => (&[0xa9ecd4, 0xdaf7ea, 0x86dcc6], 0.6, 6.5, Way::Gleam(1.)),
        "low" => (&[0x6fe0a0, 0x4fd2c2, 0xb4ee9c], 0.6, 6.5, Way::Drift),
        "medium" => (&[0x5ccbff, 0x5fe3dc, 0x82b4ff], 0.65, 5.2, Way::Drift),
        "high" => (&[0x62a4ff, 0x8a8cff, 0x5fd0ff], 0.7, 5.2, Way::Gleam(1.)),
        "xhigh" => (&[0x8f86ff, 0xbd74ff, 0xf46fdc, 0x7a9bff], 0.7, 2.6, Way::Gleam(2.)),
        "max" => (&[0x5ccbff, 0x9a86ff, 0xdc6cf4, 0xff6ba4, 0xffa05a, 0xffd866], 0.8, 2.6, Way::Gleam(1.)),
        "ultra" => (&[0xfff0b8, 0xffc94d, 0xff8466, 0xff6cc4, 0xb296ff], 0.9, 2., Way::Gleam(2.)),
        _ => return PEARL,
    };
    Look { stops, span, lap, way }
}
pub fn access(v: &str) -> Look {
    if super::picker::risky(v) { return EMBER }
    let (stops, way): (&'static [u32], Way) = match v {
        "acceptEdits" | "accept-edits" => (&[0x86dd86], Way::Scan(1.)),
        "auto" => (&[0x4fd6c4], Way::Scan(2.)),
        "autopilot" => (&[0x7cb8ff], Way::Scan(3.)),
        "plan" => (&[0xe6d774], Way::Scan(1.)),
        "read-only" => (&[0xaec3dc], Way::Scan(1.)),
        "workspace-write" => (&[0x58d0a8], Way::Scan(1.)),
        _ => (&[0xc9c9d0], Way::Scan(1.)),
    };
    Look { stops, span: 0., lap: 5.2, way }
}
pub fn speed(v: &str) -> Look { match v { "ultra" => effort("ultra"), "" => PEARL, _ => effort("xhigh") } }
/// The look of a choice by the setting it belongs to.
pub fn of(field: &str, v: &str) -> Look { match field { "effort" => effort(v), "speed" => speed(v), _ => access(v) } }

fn mix(a: Rgba, b: Rgba, k: f32) -> Rgba { let f = |x: f32, y: f32| x + (y - x) * k; Rgba { r: f(a.r, b.r), g: f(a.g, b.g), b: f(a.b, b.b), a: f(a.a, b.a) } }
impl Look {
    /// The colour at `x` (0 to 1 over the word) after `s` seconds.
    fn at(&self, x: f32, s: f32) -> Rgba {
        let n = self.stops.len(); let p = (x * self.span - s / self.lap).rem_euclid(1.) * n as f32; let i = p as usize % n; let k = p.fract(); let c = mix(rgb(self.stops[i]), rgb(self.stops[(i + 1) % n]), k * k * (3. - 2. * k));
        match self.way {
            Way::Gleam(times) => { let d = x - ((s * times / 5.2).fract() * 1.8 - 0.4); mix(c, rgb(0xffffff), 0.75 * (-d * d / 0.018).exp()) }
            // One light, a letter wide, that has left the word when it starts again.
            Way::Scan(times) => { let d = x - ((s * times / 5.2).fract() * 1.9 - 0.45); mix(c, rgb(0xffffff), 0.85 * (-d * d / 0.02).exp()) }
            // Coals: two waves that never meet at the same place, brighter where they do.
            Way::Ember => { let f = 0.5 + 0.28 * (x * 9. + s * TAU / 1.3).sin() + 0.22 * (x * 17. - s * TAU / 2.).sin(); mix(c, rgb(0xfff0c2), 0.45 * f * f) }
            _ => c,
        }
    }
    /// The same for something that is not a word.
    pub fn tint(&self, x: f32, s: f32) -> Hsla { self.at(x, s).into() }
    /// A lock colours whole letters and deciphers its word.
    fn lock(&self) -> bool { matches!(self.way, Way::Scan(_) | Way::Ember) }
}
/// A letter that is not deciphered yet: another one every twentieth of a second.
fn cipher(n: usize, s: f32) -> &'static str { const SIGNS: [&str; 24] = ["a", "x", "7", "e", "#", "k", "3", "n", "%", "s", "4", "z", "+", "u", "9", "c", "=", "o", "2", "v", "&", "h", "5", "r"]; let mut h = (n as u32 + 1).wrapping_mul(0x9e37_79b1) ^ ((s * 20.) as u32).wrapping_mul(0x85eb_ca6b); h ^= h >> 13; h = h.wrapping_mul(0xc2b2_ae35); SIGNS[(h >> 16) as usize % SIGNS.len()] }
/// How far the letter at `x` has come in, when the whole word is at `e`.
fn come(x: f32, e: f32) -> f32 { let k = ((e * 1.7 - x) / 0.7).clamp(0., 1.); 1. - (1. - k).powi(3) }

/// Paints the word: thin upright pieces, each in its own colour, so the colour runs through the letters and not from one to the next.
#[derive(Clone, Copy)]
struct Ink { look: Look, alpha: f32, flow: f32, enter: f32 }
fn write(b: Bounds<Pixels>, text: &SharedString, ink: Ink, style: &TextStyle, line: Pixels, window: &mut Window, cx: &mut App) {
    // A menu paints after the page, without the page's font: it is asked for by name.
    let font = Font { family: t(cx).fonts.ui.clone(), ..style.font() }; let size = style.font_size.to_pixels(window.rem_size()); let run = |color: Hsla| [TextRun { len: text.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None }];
    let whole = window.text_system().shape_line(text.clone(), size, &run(white()), None); let w = f32::from(whole.width()); if w <= 0. { return }
    let scale = window.scale_factor(); let snap = |x: f32| (x * scale).round() / scale; let left = f32::from(b.left()); let now = clock();
    let ends: Vec<f32> = text.char_indices().map(|(i, _)| i).skip(1).chain([text.len()]).map(|i| f32::from(whole.x_for_index(i))).collect(); let mut from = 0f32;
    for (n, end) in ends.iter().copied().enumerate() {
        let mid = (from + end) / 2. / w; let k = come(mid, ink.enter); let lock = ink.look.lock(); let dy = if lock { 0. } else { (1. - k) * 7. };
        if lock && k < 0.6 {
            // Not a gap: the place of the word is full from the start, it only cannot be read yet.
            if text[..].chars().nth(n).is_some_and(|c| !c.is_whitespace()) { let sign = cipher(n, now); let mut c: Hsla = ink.look.at(mid, 0.).into(); c.a = ink.alpha * 0.7; let piece = window.text_system().shape_line(sign.into(), size, &[TextRun { len: sign.len(), ..run(c)[0].clone() }], None); let at = left + mid * w - f32::from(piece.width()) / 2.; let _ = piece.paint(point(px(at), b.top()), line, TextAlign::Left, None, window, cx); }
            from = end; continue
        } let k = if lock { 1. } else { k }; let spark = if lock { 1. - come(mid, ink.enter) } else { 1. - k };
        let (mut a, z) = (if n == 0 { snap(left - 1.) } else { snap(left + from) }, if n + 1 == ends.len() { snap(left + w + 1.) } else { snap(left + end) }); from = end;
        while a < z && k > 0. {
            let to = snap(a + 2.).max(a + 1. / scale).min(z); let x = if lock { mid } else { ((a + to) / 2. - left) / w }; let mut c = mix(ink.look.at(x, 0.), ink.look.at(x, now), ink.flow);
            // The light that runs ahead while it comes in.
            c = mix(c, rgb(0xffffff), spark * 0.9); let mut c: Hsla = c.into(); c.a = k * ink.alpha;
            let mask = ContentMask { bounds: Bounds::new(point(px(a), b.top() - px(8.)), size_of(to - a, f32::from(b.size.height) + 16.)) }; let piece = window.text_system().shape_line(text.clone(), size, &run(c), None);
            window.with_content_mask(Some(mask), |window| { let _ = piece.paint(point(b.left(), b.top() + px(dy)), line, TextAlign::Left, None, window, cx); }); a = to;
        }
    }
}
fn size_of(w: f32, h: f32) -> Size<Pixels> { size(px(w), px(h)) }
thread_local! { static SHOWN: std::cell::RefCell<std::collections::HashMap<String, (SharedString, Option<Instant>)>> = Default::default(); }
/// How far the word at this place has come in. Only another word than the last one there comes in: not the first, and not the same one again
/// after its agent restarted and was gone for a moment.
fn arriving(place: &str, text: &SharedString) -> f32 {
    SHOWN.with_borrow_mut(|m| { let e = m.entry(place.to_string()).or_insert_with(|| (text.clone(), None)); if e.0 != *text { *e = (text.clone(), Some(Instant::now())); } e.1.map_or(1., |t| (t.elapsed().as_secs_f32() / 0.7).min(1.)) })
}
/// A word in its look. `rest` is how strong it stands there without the pointer. With a `place` it comes in when it is another one than before.
pub fn word(id: impl Into<ElementId>, text: SharedString, look: Look, rest: f32, place: Option<String>) -> Stateful<Div> {
    let shown = text.clone();
    div().id(id).relative().flex_none().whitespace_nowrap().child(div().text_color(transparent_black()).child(text))
        .child(canvas(|b, window, _| window.insert_hitbox(b, HitboxBehavior::Normal), move |b, hit, window, cx| {
            let still = cx.reduce_motion(); let (over, _) = motion::follow("glow", &hit, window); let flow = if still { 0. } else { over }; let enter = place.as_ref().map_or(1., |p| arriving(p, &shown)); let enter = if still { 1. } else { enter };
            if flow > 0. || enter < 1. { window.request_animation_frame(); }
            let (style, line) = (window.text_style(), window.line_height()); write(b, &shown, Ink { look, alpha: rest + (1. - rest) * over, flow, enter }, &style, line, window, cx);
        }).absolute().inset_0())
}
/// Lets a word flow for as long as its agent works. It is painted by the thin layer over the window, so nothing else is drawn again.
pub fn working(el: Stateful<Div>, owner: &'static str, id: &'static str, text: SharedString, look: Look, on: bool, cx: &App) -> Stateful<Div> {
    el.when(on && !cx.reduce_motion(), |d| d.child(motion::mover(owner, id, true, move |b, style, line, fade, window, cx| write(b, &text, Ink { look, alpha: fade, flow: 1., enter: 1. }, style, line, window, cx))))
}
/// Fills its parent with the look, moving.
pub fn fill_with(id: impl Into<ElementId>, look: Look, radius: f32) -> impl IntoElement {
    div().absolute().inset_0().with_animation(id, Animation::new(Duration::from_secs(4)).repeat().with_max_fps(30.), move |e, _| e.child(canvas(|_, _, _| (), move |b, _, window, cx| {
        let s = if cx.reduce_motion() { 0. } else { clock() }; let scale = window.scale_factor(); let snap = |x: f32| (x * scale).round() / scale; let (left, w) = (f32::from(b.left()), f32::from(b.size.width)); if w <= 0. { return } let r = px(radius).min(b.size.width.min(b.size.height) / 2.);
        let (mut a, z) = (snap(left), snap(left + w)); while a < z { let to = snap(a + 1.).max(a + 1. / scale).min(z); let c = look.at(((a + to) / 2. - left) / w, s); let mask = ContentMask { bounds: Bounds::new(point(px(a), b.top()), size_of(to - a, f32::from(b.size.height))) }; window.with_content_mask(Some(mask), |window| window.paint_quad(fill(b, c).corner_radii(r))); a = to; }
    }).size_full()))
}
/// One choice of a row: the chosen one is filled with its look, the others show theirs in the letters and wake up under the pointer.
pub fn choice(id: impl Into<ElementId>, name: SharedString, look: Look, on: bool, high: f32) -> Press {
    let ink: Hsla = rgb(0x14110c).into();
    row().id(id).control(name.clone()).relative().h(px(high)).px(px(10.)).flex_none().rounded_full().cursor_pointer().text_size(px(12.)).font_weight(FontWeight::MEDIUM)
        .map(|d| if on { d.text_color(ink).child(fill_with("fill", look, high / 2.)).child(div().relative().child(name)) } else { d.child(word("word", name, look, 0.86, None)) })
}

#[cfg(test)]
mod tests {
    use super::*;
    const EFFORTS: [&str; 9] = ["", "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
    #[::core::prelude::v1::test] fn every_level_has_a_look_of_its_own() { let l: Vec<Look> = EFFORTS.iter().filter(|x| **x != "none").map(|x| effort(x)).collect(); for (i, a) in l.iter().enumerate() { for b in &l[i + 1..] { assert_ne!(a.stops, b.stops); } } }
    #[::core::prelude::v1::test] fn full_access_glows_alike_everywhere() { for v in ["bypassPermissions", "bypass", "danger-full-access", "never"] { assert_eq!(access(v), EMBER); } assert_ne!(access("plan"), EMBER); }
    #[::core::prelude::v1::test] fn access_does_not_move_like_effort() { for a in ["", "acceptEdits", "auto", "autopilot", "plan", "read-only", "workspace-write", "bypass"] { assert!(access(a).lock()); } for e in EFFORTS { assert!(!effort(e).lock()); } assert_ne!((0..20).map(|i| cipher(0, i as f32 / 20.)).collect::<std::collections::HashSet<_>>().len(), 1); }
    /// Read on the dark ground, and dark letters on the pill: at least 4.5 to 1 both ways, at any moment.
    #[::core::prelude::v1::test] fn every_colour_can_be_read() {
        let lum = |c: Rgba| { let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }; 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b) };
        for look in EFFORTS.iter().map(|x| effort(x)).chain(["", "acceptEdits", "auto", "autopilot", "plan", "read-only", "workspace-write", "bypass"].iter().map(|x| access(x))) { for i in 0..40 { for s in 0..26 { let l = lum(look.at(i as f32 / 40., s as f32)); assert!((l + 0.05) / (lum(rgb(0x2a2a2a)) + 0.05) > 4.5 && (l + 0.05) / (lum(rgb(0x14110c)) + 0.05) > 4.5, "{look:?}"); } } }
    }
    #[::core::prelude::v1::test] fn only_another_word_comes_in() { let w = |x: &str| SharedString::from(x.to_string()); assert_eq!(arriving("t", &w("Low")), 1.); assert!(arriving("t", &w("Max")) < 0.5); std::thread::sleep(Duration::from_millis(750)); assert_eq!(arriving("t", &w("Max")), 1.); }
    #[::core::prelude::v1::test] fn a_word_comes_in_from_the_left_and_is_all_there_at_the_end() { assert_eq!(come(0.5, 0.), 0.); assert!(come(0.1, 0.4) > come(0.9, 0.4)); assert_eq!(come(1., 1.), 1.); }
}
