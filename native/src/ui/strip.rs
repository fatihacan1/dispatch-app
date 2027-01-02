//! Any number of pictures in one row, and the big view one of them opens in. They overlap like pages once they no longer
//! fit; the one under the pointer opens up and grows, its neighbours make room.
use crate::pic::img;
use super::{kit::*, parts::{Drawn, Load, Pic, picture}};
use crate::{motion, theme::t};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::{path::PathBuf, time::Instant};

pub enum StripEvent { Open(usize), Remove(usize) }
struct Card { path: PathBuf, name: String, pic: Load }
#[derive(Clone, Copy, Default)] struct Place { x: f32, g: f32 }
pub struct Strip { cards: Vec<Card>, w: f32, h: f32, grow: f32, removes: bool, pointer: Option<f32>, /* the card that is open */ held: Option<usize>, room: f32, now: Vec<Place>, last: Instant }
impl EventEmitter<StripEvent> for Strip {}

const GAP: f32 = 6.;
fn stride(n: usize, w: f32, room: f32) -> f32 { if n > 1 { (w + GAP).min((room - w) / (n - 1) as f32) } else { 0. } }
fn middle(i: usize, n: usize, w: f32, step: f32) -> f32 { i as f32 * step + if i + 1 == n { w } else { step.min(w) } / 2. }
/// The card under the pointer. An open card stands out over the row, and its cross lies in that part: it stays open until
/// the pointer leaves the card as it is drawn. Inside a row that overlaps, the pointer still goes from card to card.
fn aim(now: &[Place], (w, h, grow): (f32, f32, f32), room: f32, held: Option<usize>, stay: bool, (x, y): (f32, f32)) -> Option<usize> {
    let n = now.len(); let step = stride(n, w, room); let side = w * (grow - 1.) / 2.;
    if let Some((i, p)) = held.and_then(|i| Some((i, now.get(i)?))) { if x >= p.x - side && x <= p.x + w + side && y >= h * (1. - grow) && y <= h && (y < 0. || stay && (n == 1 || step >= w)) { return Some(i) } }
    if y < 0. || y > h || x < 0. || x > room { return None }
    (0..n).min_by(|a, b| (x - middle(*a, n, w, step)).abs().total_cmp(&(x - middle(*b, n, w, step)).abs()))
}
/// Where each card goes. `pointer` is measured from the left edge of the row.
fn goal(n: usize, w: f32, room: f32, pointer: Option<f32>) -> Vec<Place> {
    let gap = GAP; let step = stride(n, w, room);
    let near: Vec<f32> = (0..n).map(|i| pointer.map_or(0., |p| { let d = (p - middle(i, n, w, step)).abs() / step.max(30.); (-d * d / 1.1).exp() })).collect();
    let show: Vec<f32> = near.iter().enumerate().map(|(i, g)| if i + 1 == n { 0. } else { step + (step.max(w + gap) - step) * g }).collect(); let sum: f32 = show.iter().sum(); let space = room - w; let k = if sum > space && sum > 0. { space / sum } else { 1. };
    let mut x = 0.; near.iter().zip(show).map(|(g, s)| { let p = Place { x, g: *g }; x += s * k; p }).collect()
}
/// The name of a sent file without the number Dispatch puts in front of it.
pub fn own_name(p: &std::path::Path) -> String { let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(); let b = n.as_bytes(); if b.len() > 37 && b[36] == b'-' && b[8] == b'-' && b[..36].iter().all(|c| c.is_ascii_hexdigit() || *c == b'-') { n[37..].to_string() } else { n } }
impl Strip {
    pub fn new(paths: Vec<PathBuf>, w: f32, h: f32, grow: f32, removes: bool, cx: &mut Context<Self>) -> Self {
        let cards: Vec<Card> = paths.into_iter().map(|p| Card { name: own_name(&p), path: p, pic: Load::Wait }).collect();
        for (i, c) in cards.iter().enumerate() {
            let p = c.path.clone(); let job = cx.background_spawn(async move { let p = if removes { p } else { crate::core::fetch("sent", &p)? }; picture(&p, w * grow, h * grow, true) });
            cx.spawn(async move |this, cx| { let r = job.await; let _ = this.update(cx, |s: &mut Self, cx| { if let Some(c) = s.cards.get_mut(i) { c.pic = r.map_or(Load::Missing, Load::Ready); } cx.notify(); }); }).detach();
        }
        Self { cards, w, h, grow, removes, pointer: None, held: None, room: 0., now: vec![], last: Instant::now() }
    }
    pub fn files(&self) -> Vec<(String, PathBuf)> { self.cards.iter().map(|c| (c.name.clone(), match &c.pic { Load::Ready(p) if !self.removes => p.full.clone(), _ => c.path.clone() })).collect() }
    fn row(&self) -> f32 { let n = self.cards.len(); let natural = n as f32 * self.w + n.saturating_sub(1) as f32 * GAP; if self.room > 0. { self.room.min(natural) } else { natural } }
    fn over(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        let (n, room) = (self.cards.len(), self.row()); self.held = aim(&self.now, (self.w, self.h, self.grow), room, self.held, self.removes, (x, y)); let step = stride(n, self.w, room);
        // Above the row, and where a card can be taken away, the open card stands still.
        let still = y < 0. || self.removes && (n == 1 || step >= self.w); let to = self.held.map(|i| if still { middle(i, n, self.w, step) } else { x }); self.point(to, cx);
    }
    fn point(&mut self, x: Option<f32>, cx: &mut Context<Self>) { if self.pointer != x { if self.pointer.is_none() { self.last = Instant::now(); } self.pointer = x; cx.notify(); } }
}
impl Render for Strip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let (n, w, h) = (self.cards.len(), self.w, self.h); let natural = n as f32 * w + n.saturating_sub(1) as f32 * GAP; let room = self.row();
        let want = goal(n, w, room, self.pointer); if self.now.len() != n { self.now = want.clone(); } let dt = self.last.elapsed().as_secs_f32().min(0.05); self.last = Instant::now(); let f = 1. - (-dt / 0.07).exp(); let mut moving = false;
        for (a, b) in self.now.iter_mut().zip(&want) { if (a.x - b.x).abs() > 0.2 || (a.g - b.g).abs() > 0.003 { a.x += (b.x - a.x) * f; a.g += (b.g - a.g) * f; moving = true; } else { *a = *b; } } if moving { window.request_animation_frame(); }
        let me = cx.entity(); let key = SharedString::from(format!("strip-{}", me.entity_id())); let mut order: Vec<usize> = (0..n).collect(); order.sort_by(|a, b| self.now[*a].g.total_cmp(&self.now[*b].g).then(a.cmp(b)));
        let cards: Vec<AnyElement> = order.into_iter().map(|i| {
            let (c, p) = (&self.cards[i], self.now[i]); let s = 1. + (self.grow - 1.) * p.g; let group = SharedString::from(format!("card-{i}")); let shown = match &c.pic { Load::Ready(p) => Some(p.image.source()), _ => None };
            let card = div().id(("open", i)).control(format!("Open {}", c.name)).size_full().rounded(px(th.shape.sm)).overflow_hidden().bg(th.overlay).border_1().border_color(th.line_strong).shadow_md().cursor_pointer()
                .when_some(shown, |d, p| d.child(motion::rise(div().size_full().child(img(p).size_full().rounded(px(th.shape.sm - 1.)).object_fit(ObjectFit::Cover)), ("pic", i), 0., 0, cx))).when(matches!(c.pic, Load::Missing), |d| d.flex().items_center().justify_center().child(icon("file", 18., th.text_3))).on_click(cx.listener(move |_, _, _, cx| cx.emit(StripEvent::Open(i))));
            let cross = row().id(("remove", i)).control(format!("Remove {}", c.name)).absolute().top(px(4.)).right(px(4.)).size(px(20.)).justify_center().rounded_full().bg(th.bg).cursor_pointer().opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)).child(icon("x", 12., th.text)).on_click(cx.listener(move |_, _, _, cx| cx.emit(StripEvent::Remove(i))));
            // An open card lies over the instruments on the edge of the message box: a press on it is not for them.
            div().absolute().left(px(p.x - w * (s - 1.) / 2.)).top(px(h * (1. - s))).w(px(w * s)).h(px(h * s)).group(group).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(card).when(self.removes, |d| d.child(cross)).into_any_element()
        }).collect();
        let (a, k) = (me.downgrade(), key.clone()); let meter = canvas(move |b, _, cx| { let v = f32::from(b.size.width); let _ = a.update(cx, |s, cx| if (s.room - v).abs() > 0.5 { s.room = v; cx.notify(); }); }, |_, _, _, _| {}).absolute().inset_0();
        // The pointer is followed over all the room an open card can take, not only over the row.
        let side = px(-w * (self.grow - 1.) / 2.); let reach = div().id("strip-reach").absolute().top(px(h * (1. - self.grow))).bottom_0().left(side).right(side)
            .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| { let b = placed(&k); s.over(f32::from(e.position.x - b.left()), f32::from(e.position.y - b.top()), cx); })).on_hover(cx.listener(|s, h: &bool, _, cx| if !h { s.held = None; s.point(None, cx); }));
        div().id("strip").relative().w(px(natural)).max_w_full().h(px(h)).child(meter).child(place(key)).child(reach).children(cards)
    }
}

/// The ground round a picture or a video before its colour is known.
pub const GROUND: [u8; 3] = [16, 16, 17];
/// A dark ground in the picture's own colour. The page of the video player does the same sum.
pub fn tone(c: [f32; 3]) -> [u8; 3] { let k = (110. / c[0].max(c[1]).max(c[2]).max(1.)).min(1.); std::array::from_fn(|i| (GROUND[i] as f32 * 0.72 + c[i] * k * 0.28).round() as u8) }
pub fn ground(c: [u8; 3]) -> Hsla { rgb((c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).into() }
/// The colour of a picture on the whole: its bytes are blue, green, red, alpha.
fn mean(p: &Pic) -> Option<[u8; 3]> { let Drawn::Still(i) = &p.image else { return None }; let b = i.as_bytes(0)?; let n = (b.len() / 4).max(1) as f32; let mut c = [0f32; 3]; for x in b.chunks_exact(4) { for k in 0..3 { c[k] += x[2 - k] as f32 / n; } } Some(tone(c)) }
/// The line over a picture or a video: its name, and what can be done with the file.
pub fn head(name: String, count: Option<String>, path: &std::path::Path, close: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> Div {
    let th = t(cx); let (there, outside) = (path.to_path_buf(), path.to_path_buf());
    // On a Mac the buttons of the window stand at the left of the name.
    row().flex_none().w_full().h(px(56.)).pl(px(if cfg!(target_os = "macos") { 88. } else { 20. })).pr(px(12.)).gap(px(4.)).text_size(px(13.)).child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(name)).when_some(count, |d, c| d.child(div().flex_none().pl(px(8.)).text_color(th.text_2).child(c))).child(div().flex_1())
        .child(round("look-show", "folder-down", "Show in folder", cx).on_click(move |_, _, cx| { cx.stop_propagation(); cx.reveal_path(&there); })).child(round("look-outside", "external", "Open with default app", cx).on_click(move |_, _, cx| { cx.stop_propagation(); cx.open_with_system(&outside); })).child(round("look-close", "x", "Close preview", cx).on_click(move |_, w, cx| { cx.stop_propagation(); close(w, cx); }))
}

/// One picture over the whole window, on a ground of its own colour; the others wait in a row under it.
pub struct Look { items: Vec<(String, PathBuf)>, at: usize, sizes: Vec<Option<(u32, u32)>>, small: Vec<(Load, Option<[u8; 3]>)>, /* the ground it comes from */ from: [u8; 3], turn: u64, focus: FocusHandle, row: ScrollHandle }
pub struct Shut;
impl EventEmitter<Shut> for Look {}
impl Look {
    pub fn new(items: Vec<(String, PathBuf)>, at: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle(); focus.focus(window, cx);
        for (i, (_, p)) in items.iter().enumerate() {
            let p = p.clone(); let job = cx.background_spawn(async move { let r = picture(&p, 72., 48., true).ok(); let c = r.as_ref().and_then(mean); (r, c) });
            cx.spawn(async move |this, cx| { let (r, c) = job.await; let _ = this.update(cx, |s: &mut Self, cx| { if i == s.at { s.turn += 1; } s.small[i] = (r.map_or(Load::Missing, Load::Ready), c); cx.notify(); }); }).detach();
        }
        Self { sizes: items.iter().map(|(_, p)| image::image_dimensions(p).ok()).collect(), small: items.iter().map(|_| (Load::Wait, None)).collect(), items, at, from: GROUND, turn: 0, focus, row: ScrollHandle::new() }
    }
    fn go(&mut self, to: usize, cx: &mut Context<Self>) { if to == self.at { return } self.from = self.small[self.at].1.unwrap_or(GROUND); self.at = to; self.turn += 1; self.row.scroll_to_item(to); cx.notify(); }
    fn step(&mut self, by: isize, cx: &mut Context<Self>) { let n = self.items.len() as isize; if n > 1 { self.go((self.at as isize + by).rem_euclid(n) as usize, cx); } }
}
impl Render for Look {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let v = window.viewport_size(); let n = self.items.len(); let many = n > 1; let foot = if many { 80. } else { 24. };
        let (bw, bh) = ((f32::from(v.width) - if many { 136. } else { 48. }).max(80.), (f32::from(v.height) - 56. - foot).max(80.)); let (name, path) = self.items[self.at].clone();
        let (w, h) = self.sizes[self.at].map_or((bw, bh), |(w, h)| (w as f32, h as f32)); let k = (bw / w).min(bh / h).min(1.); let (w, h) = (w * k, h * k);
        let me = cx.entity().downgrade(); let bar = head(name, many.then(|| format!("{} / {n}", self.at + 1)), &path, move |_, cx| { let _ = me.update(cx, |_, cx| cx.emit(Shut)); }, cx);
        let pic = div().id("look-pic").child(img(path).w(px(w)).h(px(h)).rounded(px(th.shape.md)).object_fit(ObjectFit::Contain)).on_click(|_, _, cx| cx.stop_propagation());
        let arrow = |id: &'static str, sign: &'static str, label: &'static str, by: isize, cx: &mut Context<Self>| round(id, sign, label, cx).size(px(44.)).on_click(cx.listener(move |s, _, _, cx| { cx.stop_propagation(); s.step(by, cx); }));
        let stage = row().flex_1().min_h_0().w_full().px(px(12.)).justify_center().when(many, |d| d.child(arrow("look-prev", "chevron-left", "Previous image", -1, cx))).child(row().flex_1().min_w_0().h_full().justify_center().child(motion::rise(div().child(pic), ("look-in", self.at), 8., 0, cx))).when(many, |d| d.child(arrow("look-next", "chevron-right", "Next image", 1, cx)));
        let line = many.then(|| div().id("look-row").flex_none().w_full().h(px(foot)).overflow_x_scroll().track_scroll(&self.row).child(row().mx_auto().w(px(n as f32 * 80. + 32.)).h_full().px(px(16.)).gap(px(8.)).children(self.items.iter().enumerate().map(|(i, (name, _))| {
            let on = i == self.at; let shown = match &self.small[i].0 { Load::Ready(p) => Some(p.image.source()), _ => None };
            div().id(("look-at", i)).control(format!("Show {name}")).flex_none().w(px(72.)).h(px(48.)).rounded(px(th.shape.sm)).overflow_hidden().border_2().border_color(if on { th.text } else { transparent_black() }).cursor_pointer().opacity(if on { 1. } else { 0.5 }).when(!on, |d| d.hover(|s| s.opacity(0.85))).when_some(shown, |d, p| d.child(img(p).size_full().rounded(px(th.shape.sm - 2.)).object_fit(ObjectFit::Cover))).on_click(cx.listener(move |s, _, _, cx| { cx.stop_propagation(); s.go(i, cx); }))
        }))));
        let now = ground(self.small[self.at].1.unwrap_or(self.from));
        let back = col().id("look").occlude().track_focus(&self.focus).size_full().relative().bg(ground(self.from)).on_click(cx.listener(|_, _, _, cx| cx.emit(Shut)))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| { match e.keystroke.key.as_str() { "escape" => cx.emit(Shut), "right" => s.step(1, cx), "left" => s.step(-1, cx), _ => return } cx.stop_propagation(); }))
            .child(div().absolute().inset_0().child(motion::rise(div().size_full().bg(now), ("look-ground", self.turn), 0., 0, cx))).child(bar).child(stage).when_none(&line, |d| d.pb(px(foot))).children(line);
        div().absolute().inset_0().child(motion::rise(div().size_full().child(back), "look-back", 0., 0, cx))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test] fn the_ground_stays_dark_under_any_picture() { for c in [[255., 255., 255.], [255., 0., 0.], [0., 0., 0.]] { assert!(tone(c).iter().all(|x| *x <= 43), "{c:?}"); } }
    #[::core::prelude::v1::test] fn cards_that_fit_lie_side_by_side_and_others_overlap_inside_the_row() {
        let g = goal(3, 100., 312., None); assert_eq!(g.iter().map(|p| p.x).collect::<Vec<_>>(), [0., 106., 212.]);
        let g = goal(10, 100., 400., Some(200.)); assert!(g.windows(2).all(|w| w[1].x > w[0].x) && g[9].x <= 300.5, "{:?}", g.iter().map(|p| p.x).collect::<Vec<_>>());
        assert_eq!(own_name(std::path::Path::new("D:/x/0a1b2c3d-1111-4222-8333-0123456789ab-foto.png")), "foto.png");
    }
    #[::core::prelude::v1::test] fn an_open_card_stays_open_on_the_way_to_its_cross() {
        let size = (76., 76., 1.5); let g = goal(2, 76., 158., Some(38.)); let at = |held, x, y| aim(&g, size, 158., held, true, (x, y));
        assert_eq!(at(None, 38., 40.), Some(0)); assert_eq!(at(Some(0), 81., -24.), Some(0)); assert_eq!(at(Some(0), 88., 10.), Some(0)); assert_eq!(at(Some(0), 100., 10.), Some(1));
        assert_eq!(at(Some(1), 163., -24.), Some(1)); assert_eq!(at(None, 81., -24.), None); assert_eq!(at(Some(0), 38., -40.), None);
        // Overlapping: free in the row, held above it.
        let g = goal(10, 76., 400., Some(20.)); assert_eq!(aim(&g, size, 400., Some(0), true, (60., 40.)), Some(1)); assert_eq!(aim(&g, size, 400., Some(0), true, (80., -24.)), Some(0));
    }
}
