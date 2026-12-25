//! The slider of the effort. It is filled up to its knob, and what fills it is another scene for every level: still water, a stream, comets,
//! lightning, the fire of a rocket. A new level breaks out of the knob as a ring, and the new scene stands where the ring has been. Left to
//! the model nothing is filled, and a light walks up and down the whole way. All of it is small squares, like the wave of the microphone.
use super::{glow::{self, Look}, kit::*};
use crate::{motion, theme::t};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{cell::RefCell, collections::HashMap, f32::consts::TAU, rc::Rc, time::{Duration, Instant}};

const HIGH: f32 = 44.;
const CELL: f32 = 4.;
/// How fast the ring runs, in points a second, and how long it is seen.
const RING: f32 = 620.; const RINGS: f32 = 0.9;

/// One place on the slider: the level that gives it its scene ("" is left to the model) and its name.
pub struct Stop { pub level: String, pub name: SharedString }
struct Run { x: f32, level: String, old: String, since: Option<Instant>, drag: Option<f32>, held: Option<(usize, Instant)>, last: Instant, born: Instant, grip: f32, auto: f32 }
thread_local! { static RUNS: RefCell<HashMap<&'static str, Run>> = Default::default(); }
/// The stop nearest to `x` (0 to 1).
fn near(x: f32, n: usize) -> usize { (x.clamp(0., 1.) * n.saturating_sub(1) as f32).round() as usize }
fn place_of(i: usize, n: usize) -> f32 { if n < 2 { 0. } else { i as f32 / (n - 1) as f32 } }
/// What it shows: where the knob is held, then what was just chosen until the agent has it, then what the agent has.
fn aim(id: &'static str, now: usize, n: usize) -> usize {
    RUNS.with_borrow_mut(|m| { let Some(r) = m.get_mut(id) else { return now }; if let Some(x) = r.drag { return near(x, n) } if r.held.is_some_and(|(i, s)| i == now || i >= n || s.elapsed() > Duration::from_millis(2500)) { r.held = None; } r.held.map_or(now, |h| h.0) })
}

fn hash(x: i32, y: i32) -> f32 { let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca6b); h ^= h >> 15; h = h.wrapping_mul(0xc2b2_ae35); h ^= h >> 13; (h & 0xffff) as f32 / 65535. }
fn noise(x: f32, y: f32) -> f32 { let (i, j) = (x.floor(), y.floor()); let s = |v: f32| v * v * (3. - 2. * v); let (u, v) = (s(x - i), s(y - j)); let (i, j) = (i as i32, j as i32); let l = |a: f32, b: f32, k: f32| a + (b - a) * k; l(l(hash(i, j), hash(i + 1, j), u), l(hash(i, j + 1), hash(i + 1, j + 1), u), v) }
fn bell(d: f32, w: f32) -> f32 { (-d * d / (w * w)).exp() }
/// How bright the square at `x`, `y` is after `s` seconds; over 1 it turns white. `head` is where the knob stands.
fn scene(level: &str, x: f32, y: f32, head: f32, s: f32) -> f32 {
    let (cx, cy) = ((x / CELL) as i32, (y / CELL) as i32); let mid = HIGH / 2.;
    match level {
        // Hardly awake: single lights that come and go.
        "none" | "minimal" => 0.1 + 0.8 * (s * 0.9 + hash(cx, cy) * TAU).sin().max(0.).powi(8),
        // Still water with a slow swell.
        "low" => { let top = mid - 2. + 5. * (x / 38. + s * 1.1).sin() + 3. * (x / 17. - s * 0.8).sin(); if y < top - 2. { 0.05 } else { 0.2 + 0.85 * (-(y - top).max(0.) / 8.).exp() + 0.18 * noise(x / 14. - s * 0.7, y / 5.) } }
        // Three currents that cross each other.
        "medium" => 0.1 + (0..3).map(|k| { let k = k as f32; bell(y - mid - 15. * (x / 42. - s * (2.1 + k * 0.35) + k * 2.1).sin(), 4.2) * (0.65 + 0.35 * (x / 30. - s * 3. + k).sin()) }).sum::<f32>(),
        // Comets, each row with its own.
        "high" => { let r = hash(cy, 7); let long = 120. + 90. * r; let d = (s * (110. + 130. * hash(cy, 3)) + r * 400. - x).rem_euclid(long); 0.07 + 1.15 * (-d / (16. + 22. * r)).exp() }
        // Lightning: a new way ten times a second, and the air glows after it.
        "xhigh" => {
            let bolt = |k: i32| { let tick = (s * 10.) as i32 + k * 31; let on = hash(tick / 2, k + 50); if on < 0.38 { return 0. } let step = 20.; let i = (x / step).floor(); let f = x / step - i; let at = |n: i32| (hash(n, tick * 7 + k) - 0.5) * HIGH * 0.95; let yy = mid + at(i as i32) + (at(i as i32 + 1) - at(i as i32)) * f; let d = y - yy; on * (1.25 * bell(d, 2.6) + 0.3 * bell(d, 9.)) };
            0.1 + 0.28 * noise(x / 22. - s * 1.6, y / 12. + s * 0.6).powi(2) + bolt(0) + bolt(1) * 0.8
        }
        // The knob is a rocket and this is its fire: white and calm at the engine, torn further back.
        "max" => { let d = (head - x).max(0.); let far = (d / 330.).min(1.); let n = 0.62 * noise(x / 24. + s * 9., y / 8. + s * 0.8) + 0.38 * noise(x / 10. + s * 15., y / 5. - s * 1.4); let edge = 1. - ((y - mid).abs() / mid).powi(2) * (0.35 + 0.65 * far); (0.25 + 1.35 * n.powf(1.1 + 1.6 * far)) * edge * (1.1 - 0.2 * far) + 0.75 * bell(d, 46.) }
        // Fireworks.
        "ultra" => { let mut v = 0.2 + 0.22 * noise(x / 30. - s, y / 14.) + 0.8 * (s * 3. + hash(cx, cy) * TAU).sin().max(0.).powi(20); for k in 0..8 { let p = s * 0.7 + k as f32 / 8.; let (n, age) = (p.floor() as i32, p.fract()); let (bx, by) = (hash(n, k) * (head + 20.), HIGH * (0.25 + 0.5 * hash(k, n + 9))); let (dx, dy) = (x - bx, y - by); let ray = 0.55 + 0.45 * (dy.atan2(dx) * 7.).cos(); let far = (dx * dx + dy * dy).sqrt(); v += 2.1 * bell(far - age * 66., 4. + 4. * age) * (1. - age).powf(0.9) * ray + 1.8 * bell(far, 7.) * (1. - age * 5.).max(0.); } v }
        _ => 0.,
    }
}
/// How much of the square lies in a pill from 0 to `w`.
fn inside(x: f32, y: f32, w: f32) -> f32 { let r = HIGH / 2.; let c = x.clamp(r, (w - r).max(r)); (r - ((x - c).powi(2) + (y - r).powi(2)).sqrt() - 0.5).clamp(0., 1.) }

fn draw(id: &'static str, b: Bounds<Pixels>, at: usize, levels: &[String], ground: Hsla, edge: Hsla, dim: Hsla, still: bool, window: &mut Window) {
    let (w, n) = (f32::from(b.size.width), levels.len()); if w < HIGH { return } let level = &levels[at.min(n - 1)];
    let (x, old, age, s, grip, auto) = RUNS.with_borrow_mut(|m| {
        let now = Instant::now(); let r = m.entry(id).or_insert_with(|| Run { x: 0., level: level.clone(), old: level.clone(), since: None, drag: None, held: None, last: now - Duration::from_secs(9), born: now, grip: 0., auto: 0. });
        let gap = now.duration_since(r.last).as_secs_f32(); r.last = now; let to = r.drag.unwrap_or(place_of(at, n)); let left = level.is_empty() as u8 as f32;
        // It was shut, or belongs to another agent now: everything is in its place at once.
        if gap > 0.4 || still { r.x = to; r.level = level.clone(); r.since = None; r.auto = left; r.born = now; }
        if r.level != *level { r.old = std::mem::replace(&mut r.level, level.clone()); r.since = Some(now); }
        let k = |speed: f32| 1. - (-gap.min(0.1) * speed).exp(); r.x += (to - r.x) * k(if r.drag.is_some() { 38. } else { 15. }); r.grip += (r.drag.is_some() as u8 as f32 - r.grip) * k(18.); r.auto += (left - r.auto) * k(7.);
        let age = r.since.map_or(9., |t| t.elapsed().as_secs_f32()); (r.x, r.old.clone(), age, if still { 3. } else { now.duration_since(r.born).as_secs_f32() + 3. }, r.grip, r.auto)
    });
    let head = HIGH / 2. + x * (w - HIGH); let full = head + HIGH / 2.; let (new, was, pearl): (Look, Look, Look) = (glow::effort(level), glow::effort(&old), glow::effort("")); let ring = age * RING; let mid = HIGH / 2.;
    let o = b.origin; let put = |x: f32, y: f32, w: f32, h: f32, r: f32, c: Hsla, window: &mut Window| window.paint_quad(fill(Bounds::new(point(o.x + px(x), o.y + px(y)), size(px(w), px(h))), c).corner_radii(px(r)));
    window.paint_quad(quad(Bounds::new(o, size(px(w), px(HIGH))), px(mid), transparent_black(), px(1.), edge, BorderStyle::Solid));
    for i in 0..n { let c = mid + place_of(i, n) * (w - HIGH); if c > full { put(c - 2., mid - 2., 4., 4., 2., dim, window); } }
    let filled = 1. - auto; if filled > 0.01 { let c: Hsla = motion::mix(ground, new.tint(0.5, 0.), 0.16).into(); put(0., 0., full, HIGH, mid, c.opacity(filled), window); }
    let (cols, rows) = ((w / CELL) as i32, (HIGH / CELL) as i32); let walk = w * (0.5 + 0.44 * (s * 0.75).sin());
    for i in 0..cols { let x = (i as f32 + 0.5) * CELL; let hue = x / w; for j in 0..rows {
        let y = (j as f32 + 0.5) * CELL; let whole = inside(x, y, w); if whole <= 0. { continue } let d = ((x - head).powi(2) + (y - mid).powi(2)).sqrt(); let passed = d < ring;
        let (look, name) = if passed { (new, level.as_str()) } else { (was, old.as_str()) }; let part = inside(x, y, full) * filled;
        let mut v = if part > 0. { scene(name, x, y, head, s) * part } else { 0. }; let mut c = look.tint(hue, s);
        if auto > 0.01 && part < 0.5 { let p = bell(x - walk, 62.) * (0.25 + 0.75 * (s * 2.4 + hash(i, j) * TAU).sin().max(0.)); v = v.max(p * auto * whole); if part <= 0. { c = pearl.tint(hue, s); } }
        if age < RINGS { let flash = bell(d - ring, 11. + 18. * age) * (1. - age / RINGS).powi(2) * whole; if part <= 0. && flash > v { c = new.tint(hue, s); } v += 1.5 * flash; }
        if v < 0.03 { continue } let c: Hsla = if v > 1. { motion::mix(c, white(), ((v - 1.) * 1.3).min(0.9)).into() } else { c.opacity(v) }; put(i as f32 * CELL + 0.5, j as f32 * CELL + 0.5, CELL - 1., CELL - 1., 0.8, c, window);
    } }
    // The knob: it presses the scene aside, and swells while it is held.
    let r = 14. + 2. * grip; let halo = new.tint(x, s); for (k, a) in [(7., 0.10), (4., 0.2)] { put(head - r - k, mid - r - k, 2. * (r + k), 2. * (r + k), r + k, halo.opacity(a), window); } put(head - r, mid - r, 2. * r, 2. * r, r, white(), window);
}

/// `now` is the stop the agent has, `set` is told the new one when the knob is let go: a change can restart an agent, so not on the way.
pub fn slider(id: &'static str, stops: Vec<Stop>, now: usize, set: impl Fn(&usize, &mut Window, &mut App) + 'static, cx: &App) -> Div {
    let th = t(cx); let n = stops.len(); let at = aim(id, now, n); let still = cx.reduce_motion(); let set = Rc::new(set); let levels: Rc<Vec<String>> = Rc::new(stops.iter().map(|s| s.level.clone()).collect()); let (ground, edge, dim) = (th.overlay, th.line_strong, th.text_3); let label = stops.get(at).map(|s| s.name.clone()).unwrap_or_default();
    let choose = { let set = set.clone(); move |i: usize, window: &mut Window, cx: &mut App| { RUNS.with_borrow_mut(|m| if let Some(r) = m.get_mut(id) { r.drag = None; r.held = Some((i, Instant::now())); }); if i != now { set(&i, window, cx); } } };
    let let_go = choose.clone(); let let_go = Rc::new(let_go);
    let paint = move || { let (levels, let_go) = (levels.clone(), let_go.clone()); canvas(|b, window, _| window.insert_hitbox(b, HitboxBehavior::Normal), move |b, hit, window, _| {
        draw(id, b, aim(id, now, n), &levels, ground, edge, dim, still, window); let view = window.current_view(); let part = move |x: Pixels| ((f32::from(x - b.left()) - HIGH / 2.) / (f32::from(b.size.width) - HIGH).max(1.)).clamp(0., 1.);
        let hold = move |x: Pixels, cx: &mut App| { RUNS.with_borrow_mut(|m| if let Some(r) = m.get_mut(id) { r.drag = Some(part(x)); }); cx.notify(view); };
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && hit.is_hovered(window) { hold(e.position.x, cx); cx.stop_propagation(); });
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| if phase == DispatchPhase::Capture && RUNS.with_borrow(|m| m.get(id).is_some_and(|r| r.drag.is_some())) { if e.pressed_button == Some(MouseButton::Left) { hold(e.position.x, cx); } else { RUNS.with_borrow_mut(|m| if let Some(r) = m.get_mut(id) { r.drag = None; }); cx.notify(view); } });
        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| if phase == DispatchPhase::Capture && e.button == MouseButton::Left { if RUNS.with_borrow(|m| m.get(id).is_some_and(|r| r.drag.is_some())) { let_go(near(part(e.position.x), n), window, cx); cx.notify(view); } });
    }).size_full() };
    let bar = div().id(id).control("Effort").aria_label(format!("{}: {label}", crate::lang::tr("Effort"))).relative().w_full().h(px(HIGH)).cursor_pointer().map(|d| if still { d.child(paint()) } else { d.child(div().absolute().inset_0().with_animation((id, 1usize), Animation::new(Duration::from_secs(4)).repeat(), move |e, _| e.child(paint()))) });
    let names = div().relative().mx(px(HIGH / 2.)).h(px(18.)).children(stops.into_iter().enumerate().map(|(i, s)| { let choose = choose.clone(); let on = i == at;
        div().id((id, i + 10)).control(s.name.clone()).absolute().top_0().left(relative(place_of(i, n))).ml(px(-32.)).w(px(64.)).h(px(18.)).flex().justify_center().cursor_pointer().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(th.text_3).hover({ let hi = th.text; move |s| s.text_color(hi) }).map(|d| if on { d.child(glow::word((id, i + 40), s.name.clone(), glow::effort(&s.level), 1., None)) } else { d.child(div().whitespace_nowrap().child(s.name)) })
            .on_click(move |_, window, cx| choose(i, window, cx)) }));
    col().w_full().gap(px(8.)).child(bar).child(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test] fn the_knob_takes_the_nearest_stop() { assert_eq!(near(0., 6), 0); assert_eq!(near(0.29, 6), 1); assert_eq!(near(0.31, 6), 2); assert_eq!(near(7., 6), 5); for i in 0..6 { assert_eq!(near(place_of(i, 6), 6), i); } assert_eq!(place_of(0, 1), 0.); }
    /// Every level is another picture, and each of them moves.
    #[::core::prelude::v1::test] fn every_level_is_a_scene_of_its_own() {
        let shot = |l: &str, s: f32| (0..100).flat_map(|i| (0..11).map(move |j| (i, j))).map(|(i, j)| scene(l, (i as f32 + 0.5) * CELL, (j as f32 + 0.5) * CELL, 380., s).clamp(0., 1.)).collect::<Vec<_>>(); let off = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32;
        let all = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra"]; for (i, a) in all.iter().enumerate() { assert!(off(&shot(a, 4.), &shot(a, 4.6)) > 0.02, "{a} stands still"); assert!(shot(a, 4.).iter().all(|v| v.is_finite())); for b in &all[i + 1..] { assert!(off(&shot(a, 4.), &shot(b, 4.)) > 0.05, "{a} looks like {b}"); } }
    }
    #[::core::prelude::v1::test] fn what_was_chosen_stays_until_the_agent_has_it() { let n = Instant::now(); let run = |drag, held| Run { x: 0., level: String::new(), old: String::new(), since: None, drag, held, last: n, born: n, grip: 0., auto: 0. }; RUNS.with_borrow_mut(|m| m.insert("t", run(None, Some((4, n))))); assert_eq!(aim("t", 1, 6), 4); assert_eq!(aim("t", 4, 6), 4); assert_eq!(aim("t", 2, 6), 2); RUNS.with_borrow_mut(|m| m.insert("t", run(Some(1.), None))); assert_eq!(aim("t", 1, 6), 5); }
}
