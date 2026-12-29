//! The shelf: the line at the bottom with the servers the user pinned and the tools that run, and the panel over it with all the
//! others. Every tool has its own place in the panel: one that runs stands there bright on its plate, one that does not is faded.
//! Started, it also comes into the line; stopped, it leaves it. Nothing else changes its place, so nothing crosses anything.
use super::{kit::*, overlay::{Ask, Confirm, Item}, servers::{Drag, Servers}, tools::{Held, ToolEvent, Tools}};
use crate::{model::Store, motion::{self, Soft as _}, theme::t};
use gpui_kit::{component::input::{Input, InputEvent, InputState}, prelude::FluentBuilder as _, *};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::{HashMap, HashSet}, rc::Rc, time::Duration};

fn g(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
const CHIP: f32 = 30.; const GAP: f32 = 6.; const LINE: f32 = 32.; const TILE: f32 = 100.; const PIT: f32 = 46.; const LEAVES: u64 = 640;
/// So many servers can be pinned; until the user pins one, the first ones stand in the line.
const PINS: usize = 5;
/// So many running tools stand in the line, the others are in the panel.
const RUNNING: usize = 7;
/// The pictures of the panel: each time it opens, the last one slides out and the next one comes in. Whose turn it is is kept in the settings.
const ART: [&str; 2] = ["shelf-harbour.jpg", "shelf-workshop.jpg"];
/// The line at the bottom of the window.
const FOOT: f32 = 40.;

/// Something in the line. While it leaves, its place closes.
#[derive(Clone, Debug, PartialEq)] struct Slot { key: String, leaving: Option<u64>, fresh: bool }
pub enum ShelfEvent { Server(String), Opened(bool) }
impl EventEmitter<ShelfEvent> for Shelf {}
pub struct Shelf { store: Entity<Store>, tools: Entity<Tools>, servers: Entity<Servers>, pub open: bool, there: bool, turn: u64, query: Entity<InputState>, pins: Option<Vec<String>>, art: usize, ready: bool, began: std::time::Instant, left: Vec<Slot>, right: Vec<Slot>, more: usize, wide: Rc<RefCell<HashMap<String, f32>>>, lists: [ScrollHandle; 2], _subs: Vec<Subscription> }

/// The line as it should be next: what stays keeps its slot, what goes stays a moment beside the one before it.
fn arrange(old: &[Slot], want: &[String], n: u64, still: bool) -> Vec<Slot> {
    let mut out: Vec<Slot> = want.iter().map(|k| match old.iter().find(|s| s.key == *k) { Some(s) => Slot { leaving: None, ..s.clone() }, None => Slot { key: k.clone(), leaving: None, fresh: !still } }).collect();
    for (i, s) in old.iter().enumerate() { if want.contains(&s.key) || still { continue } let at = old[..i].iter().rev().find_map(|b| out.iter().position(|o| o.key == b.key)).map_or(0, |p| p + 1); out.insert(at, Slot { leaving: s.leaving.or(Some(n)), ..s.clone() }); }
    out
}
/// How many of each fit into `room`: the longer group gives way first. The second number of the pair is what is left out.
fn fit(a: &[f32], b: &[f32], room: f32, button: f32) -> (usize, usize) {
    let (mut i, mut j) = (a.len(), b.len()); let sum = |i: usize, j: usize| a[..i].iter().chain(&b[..j]).map(|w| w + GAP).sum::<f32>() + if i + j < a.len() + b.len() { button } else { 0. };
    while i + j > 0 && sum(i, j) > room { if a[..i].iter().sum::<f32>() > b[..j].iter().sum::<f32>() { i -= 1 } else { j -= 1 } } (i, j)
}
/// The part of a movement between `a` and `b`, soft at both ends. One spring drives two things after each other, and backwards in turn.
fn part(v: f32, a: f32, b: f32) -> f32 { let x = ((v - a) / (b - a)).clamp(0., 1.); x * x * (3. - 2. * x) }
fn slow() -> SpringConfig { SpringConfig::new(170., 26., 1.) }
fn short(x: &str) -> String { if x.chars().count() > 22 { x.chars().take(21).chain(['…']).collect() } else { x.into() } }

impl Shelf {
    pub fn new(store: Entity<Store>, tools: Entity<Tools>, servers: Entity<Servers>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search servers and tools"))); let _subs = vec![cx.observe(&tools, |_, _, cx| cx.notify()), cx.observe(&servers, |_, _, cx| cx.notify()), cx.subscribe(&query, |_, _, e: &InputEvent, cx| if let InputEvent::Change = e { cx.notify(); }),
            cx.observe_in(&store, window, |s: &mut Self, st, w, cx| { let on = st.read(cx).core.is_some(); if on == s.ready { return } s.ready = on; if on { ask(&st, "ui:get", json!([]), w, cx, |s: &mut Self, r, _, cx| if let Ok(v) = r { s.pins = v["shelfPins"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()); s.art = v["shelfArt"].as_u64().unwrap_or(0) as usize % ART.len(); cx.notify(); }); } })];
        Self { store, tools, servers, open: false, there: false, turn: 0, query, pins: None, art: 0, ready: false, began: std::time::Instant::now(), left: vec![], right: vec![], more: 0, wide: Rc::default(), lists: [ScrollHandle::new(), ScrollHandle::new()], _subs }
    }
    pub fn show(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.open { return } self.open = on; self.turn += 1; let turn = self.turn;
        if on { self.art = (self.art + 1) % ART.len(); let n = self.art; if self.ready { self.store.update(cx, |s, cx| s.act("ui:set", json!([{ "shelfArt": n }]), cx)); } }
        if on { self.there = true; self.query.update(cx, |q, cx| { q.set_value("", window, cx); q.focus(window, cx); }); }
        else { cx.spawn(async move |this, cx| { cx.background_executor().timer(Duration::from_millis(420)).await; let _ = this.update(cx, |s, cx| if s.turn == turn { s.there = false; cx.notify(); }); }).detach(); }
        cx.emit(ShelfEvent::Opened(on)); cx.notify();
    }
    fn pinned(&self, cx: &App) -> HashSet<String> { let l = &self.servers.read(cx).list; match &self.pins { Some(p) => l.iter().map(|x| g(x, "id")).filter(|x| p.contains(x)).take(PINS).collect(), None => l.iter().take(PINS).map(|x| g(x, "id")).collect() } }
    fn pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut now = self.pinned(cx); if !now.remove(id) { if now.len() >= PINS { return } now.insert(id.into()); } let l: Vec<String> = self.servers.read(cx).list.iter().map(|x| g(x, "id")).filter(|x| now.contains(x)).collect();
        self.pins = Some(l.clone()); self.store.update(cx, |s, cx| s.act("ui:set", json!([{ "shelfPins": l }]), cx)); cx.notify();
    }
    /// Starts or stops a tool. A call that runs in it is not cut off without asking.
    fn turn_tool(&mut self, id: &str, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (id, tools) = (id.to_string(), self.tools.clone()); if on || !tools.read(cx).calls(&id) { tools.update(cx, |t, cx| t.turn_on(&id, on, window, cx)); return }
        let name = tools.read(cx).known(&id).map(|x| g(x, "name")).unwrap_or_default(); let title = if crate::lang::turkish() { format!("{name} durdurulsun mu?") } else { format!("Stop {name}?") };
        let t2 = tools.clone(); tools.update(cx, |_, cx| cx.emit(Ask::Confirm(Confirm { title, text: tr("A call is running in it and would end.").to_string(), button: "Stop", danger: true, act: Rc::new(move |_, w, cx| t2.update(cx, |t, cx| t.turn_on(&id, false, w, cx))) })));
    }

    /// What stands in the line now, and what comes or goes because it just changed.
    fn follow(&mut self, window: &Window, cx: &mut Context<Self>) {
        let pins = self.pinned(cx); let a: Vec<String> = self.servers.read(cx).list.iter().map(|x| g(x, "id")).filter(|x| pins.contains(x)).map(|x| format!("s:{x}")).collect();
        let b: Vec<String> = { let t = self.tools.read(cx); t.plan().into_iter().filter(|id| t.known(id).is_some_and(|x| t.on(x))).map(|x| format!("t:{x}")).collect() };
        // The rest of the line: its padding, the button, the rules, and what stands at the right end.
        let room = f32::from(window.viewport_size().width) - 36. - 84. - 38. - 236. - 130.; let size = |l: &[String]| l.iter().map(|k| self.wide.borrow().get(k).copied().unwrap_or(48. + 7. * self.name(k, cx).chars().count() as f32)).collect::<Vec<_>>();
        let some = b.len().min(RUNNING); let (i, j) = fit(&size(&a), &size(&b[..some]), room - if some < b.len() { 48. } else { 0. }, 48.); self.more = a.len() + b.len() - i - j; let want = [a[..i].to_vec(), b[..j].to_vec()];
        let still = self.began.elapsed() < Duration::from_millis(2500) || !self.ready; let old = [std::mem::take(&mut self.left), std::mem::take(&mut self.right)]; let mut next = vec![];
        for (l, w) in old.iter().zip(&want) {
            let n = self.began.elapsed().as_micros() as u64; let new = arrange(l, w, n, still);
            if !still {
                if new.iter().any(|s| s.leaving == Some(n)) { cx.spawn(async move |this, cx| { cx.background_executor().timer(Duration::from_millis(LEAVES)).await; let _ = this.update(cx, |s, cx| { for l in [&mut s.left, &mut s.right] { l.retain(|x| x.leaving != Some(n)); } cx.notify(); }); }).detach(); }
            }
            next.push(new);
        }
        self.right = next.pop().unwrap_or_default(); self.left = next.pop().unwrap_or_default();
    }
    fn name(&self, key: &str, cx: &App) -> String { let id = &key[2..]; if key.starts_with("s:") { self.servers.read(cx).list.iter().find(|x| g(x, "id") == id).map(|x| g(x, "name")) } else { self.tools.read(cx).known(id).map(|x| g(x, "name")) }.map(|n| short(&n)).unwrap_or_default() }
    fn mark(&self, key: &str, size: f32, cx: &App) -> AnyElement {
        let id = &key[2..]; if key.starts_with("s:") { return self.servers.read(cx).face(id, size, cx) } let t = self.tools.read(cx); t.known(id).map(|x| t.mark(x, size, cx)).unwrap_or_else(|| div().size(px(size)).into_any_element())
    }
    /// Icon and name in the line.
    fn face(&self, key: &str, cx: &App) -> Div {
        let th = t(cx); let lit = key.starts_with("s:") || { let t = self.tools.read(cx); t.known(&key[2..]).is_none_or(|x| !t.on(x) || t.lit(x)) };
        let on = key.strip_prefix("t:").is_some_and(|id| self.tools.read(cx).in_front(id));
        let runs = !lit && !cx.reduce_motion(); let line = if on { th.text_2 } else { th.line_strong };
        row().h(px(CHIP)).pl(px(6.)).pr(px(12.)).gap(px(7.)).flex_none().rounded_full().border_1().border_color(if runs { transparent_black() } else { line }).text_size(px(12.5)).text_color(if on { th.text } else { th.text_2 }).whitespace_nowrap().soft(th.hover)
            // Until its page answers, the icon is faded and a light runs round the frame. A frame of the chip itself would be drawn over the light, so then it lies under it.
            .when(runs, |d| d.child(div().absolute().inset(px(-1.)).child(div().absolute().inset_0().rounded_full().border_1().border_color(line)).child(motion::orbit(SharedString::from(format!("wait-{key}")), CHIP / 2., th.text)))).child(div().flex_none().child(self.mark(key, 20., cx)).with_spring(SharedString::from(format!("lit-{key}")), SpringAnimation::new(SpringConfig::new(120., 22., 1.)).to(if lit { 1f32 } else { 0.6 }), |e, v| e.opacity(v.clamp(0., 1.)))).child(self.name(key, cx))
    }
    fn chip(&self, s: &Slot, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let key = s.key.clone(); let id = key[2..].to_string(); let name = self.name(&key, cx); let tool = key.starts_with("t:"); let off = if self.tools.read(cx).known(&id).is_some_and(|x| g(x, "command").is_empty()) { "Put away" } else { "Stop" };
        let (seen, k2, now) = (self.wide.clone(), key.clone(), self.wide.borrow().get(&key).copied().unwrap_or(48. + 7. * name.chars().count() as f32));
        let meter = canvas(move |b, w, _| { let x = f32::from(b.size.width); if (seen.borrow().get(&k2).copied().unwrap_or(0.) - x).abs() > 0.5 { seen.borrow_mut().insert(k2.clone(), x); let v = w.current_view(); w.on_next_frame(move |_, cx| cx.notify(v)); } }, |_, _, _, _| {}).absolute().inset_0();
        let group = SharedString::from(format!("chip-{key}")); let me = cx.entity().downgrade(); let (i1, i2, i3) = (id.clone(), id.clone(), id.clone());
        let body = self.face(&key, cx).relative().child(meter).id(SharedString::from(format!("shelf-{key}"))).control(if tool { name.clone() } else { format!("Open {name}") }).group(group.clone()).cursor_pointer()
            .on_click(cx.listener(move |s, _, w, cx| { s.show(false, w, cx); if tool { let i = i1.clone(); s.tools.update(cx, |_, cx| cx.emit(ToolEvent::Open(i))) } else { cx.emit(ShelfEvent::Server(i1.clone())) } }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                let (me, id, key) = (me.clone(), i2.clone(), if tool { "t" } else { "s" }); let program = tool && s.tools.read(cx).known(&id).is_some_and(|x| !g(x, "command").is_empty());
                let mut l = vec![]; if program { let (m, i) = (me.clone(), id.clone()); l.push(Item::new("Restart", move |_, w, cx| { let _ = m.update(cx, |s, cx| s.tools.update(cx, |t, cx| t.again(&i, w, cx))); })); }
                l.push(Item::new(if key == "s" { "Unpin" } else if program { "Stop" } else { "Put away" }, move |_, w, cx| { let _ = me.update(cx, |s, cx| if key == "s" { s.pin(&id, cx) } else { s.turn_tool(&id, false, w, cx) }); }));
                s.tools.update(cx, |_, cx| cx.emit(Ask::Menu(e.position, l)));
            }))
            // The cross sits on the frame, on its upper right corner. Half of it is outside the chip, so it also stays while the pointer is on itself.
            .when(tool, |d| { let (bg, edge) = (th.raised, th.text_3); d.child(div().absolute().right(px(-4.5)).top(px(-4.5)).size(px(16.)).rounded_full().bg(bg).border_1().border_color(edge).opacity(0.).group_hover(group, |s| s.opacity(1.)).hover(|s| s.opacity(1.)).child(row().size_full().id(SharedString::from(format!("stop-{key}"))).control(format!("{off} {name}")).justify_center().rounded_full().soft(th.hover).child(icon("x", 10., th.text)).on_click(cx.listener(move |s, _, w, cx| { cx.stop_propagation(); s.turn_tool(&i3, false, w, cx); })))) })
            .when(!tool, |d| { let (from, to, sv) = (id.clone(), id.clone(), self.servers.clone()); d.on_drag(Drag(from, name.clone().into()), |d, _, _, cx| { let d = d.clone(); cx.new(|_| d) }).on_drag_move(move |e: &DragMoveEvent<Drag>, w, cx| if e.bounds.contains(&e.event.position) { let f = e.drag(cx).0.clone(); sv.update(cx, |s, cx| s.pass(&f, &to, w, cx)); }) });
        // First its place opens, then it comes down into it; leaving, it lifts out first and the place closes after it.
        let goes = || SpringAnimation::new(slow()).to(if s.leaving.is_some() { 0f32 } else { 1. }).from(if s.fresh { 0. } else { 1. }); let (a, b) = (SharedString::from(format!("slot-{key}")), SharedString::from(format!("lift-{key}")));
        // As high as the line: what is cut off at its sides is cut off above it too, and the cross stands a little over the chip.
        div().h(px(FOOT)).pt(px((FOOT - CHIP) / 2.)).flex_none().overflow_x_hidden().with_spring(a, goes(), move |e, v| e.w(px((now + GAP) * part(v, 0., 0.6)))).map_element(move |e| e.child(div().flex().child(div().relative().flex_none().with_spring(b, goes(), |e, v| { let v = part(v, 0.4, 1.); e.top(px(-22. * (1. - v))).opacity(v) }).map_element(move |e| e.child(body))))).into_any_element()
    }

    /// A line of the panel at its place. When the list closes up, it glides there.
    fn at(key: &str, x: f32, y: f32, w: f32, el: AnyElement) -> AnyElement {
        let s = || SpringAnimation::new(SpringConfig::new(300., 34., 1.)); let (a, b) = (SharedString::from(format!("y-{key}")), SharedString::from(format!("x-{key}")));
        div().absolute().left_0().w_full().h_0().with_spring(a, s().to(y), |e, v| e.top(px(v))).map_element(move |e| e.child(div().absolute().top_0().w(px(w)).with_spring(b, s().to(x), |e, v| e.left(px(v))).map_element(move |e| e.child(el)))).into_any_element()
    }
    fn server_list(&self, w: f32, q: &str, cx: &mut Context<Self>) -> (usize, f32, Vec<AnyElement>) {
        let th = t(cx); let pins = self.pinned(cx); let l: Vec<(String, String)> = self.servers.read(cx).list.iter().map(|x| (g(x, "id"), g(x, "name"))).filter(|x| q.is_empty() || x.1.to_lowercase().contains(q)).collect();
        let rows = l.iter().enumerate().map(|(i, (id, name))| {
            let on = pins.contains(id); let full = !on && pins.len() >= PINS; let hint = if full { "At most 5 servers can be pinned" } else if on { "Unpin" } else { "Pin" }; let key = format!("s:{id}"); let (a, b) = (id.clone(), id.clone());
            let el = row().w_full().h(px(LINE)).pl(px(6.)).pr(px(10.)).gap(px(10.)).rounded(px(10.)).soft(th.hover).child(div().flex_none().child(self.mark(&key, 20., cx))).child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(self.name(&key, cx)))
                .id(SharedString::from(format!("row-{key}"))).control(format!("Open {name}")).cursor_pointer().on_click(cx.listener(move |s, _, w, cx| { s.show(false, w, cx); cx.emit(ShelfEvent::Server(a.clone())); }))
                .child(row().id(SharedString::from(format!("pin-{key}"))).control(format!("{} {name}", if on { "Unpin" } else { "Pin" })).size(px(26.)).flex_none().justify_center().rounded_full().soft(th.hover).child(icon(if on { "pin-full" } else { "pin" }, 15., if on { th.text } else if full { th.text_3.opacity(0.4) } else { th.text_3 })).tooltip(move |_, cx| super::picker::hint(tr(hint).to_string(), cx)).on_click(cx.listener(move |s, _, _, cx| { cx.stop_propagation(); s.pin(&b, cx); })));
            Self::at(&key, 0., i as f32 * LINE, w, el.into_any_element())
        }).collect(); (l.len(), l.len() as f32 * LINE, rows)
    }
    /// The place of a tool: faded while it is off; started, its plate comes up in full colour.
    fn pit(&self, key: &str, on: bool, lit: bool, cx: &App) -> Div {
        let th = t(cx); let goes = || SpringAnimation::new(slow()).to(if on { 1f32 } else { 0. }); let face = || div().absolute().left_0().size(px(PIT)).flex().items_center().justify_center().child(self.mark(key, 30., cx)); let id = |s: &str| SharedString::from(format!("{s}-{key}"));
        div().relative().flex_none().size(px(PIT)).rounded(px(13.)).overflow_hidden().child(div().absolute().inset_0().rounded(px(13.)).border_1().border_color(th.line_strong)).child(face().top_0().opacity(0.35))
            .child(div().absolute().left_0().size(px(PIT)).rounded(px(13.)).bg(th.raised).child(face().top_0()).with_spring(id("drop"), goes(), |e, v| e.top(px((PIT + 2.) * (1. - part(v, 0.3, 1.))))))
            .when(on && !lit && !cx.reduce_motion(), |d| d.child(motion::orbit(id("start"), 13., th.text)))
    }
    fn tool_list(&self, w: f32, q: &str, cx: &mut Context<Self>) -> (usize, f32, Vec<AnyElement>) {
        let th = t(cx); let tools = self.tools.clone(); let across = ((w / 104.) as usize).max(2); let wide = w / across as f32;
        let (plan, items): (_, HashMap<String, (Value, bool, bool, Option<String>)>) = { let r = tools.read(cx); (r.plan(), r.all().iter().map(|x| (g(x, "id"), (x.clone(), r.on(x), r.lit(x), r.trouble(x)))).collect()) };
        let l: Vec<&String> = plan.iter().filter(|id| items.get(*id).is_some_and(|(x, ..)| q.is_empty() || g(x, "name").to_lowercase().contains(q))).collect(); let mut out = vec![];
        for (i, id) in l.iter().copied().enumerate() {
            let (x, on, lit, bad) = &items[id]; let key = format!("t:{id}"); let (on, a, b, name) = (*on, id.clone(), id.clone(), g(x, "name")); let program = !g(x, "command").is_empty(); let held = tools.read(cx).held(id); let line = th.line_strong;
            let (word, sign) = match (on, program) { (true, true) => ("Stop", "stop"), (true, false) => ("Put away", "x"), (false, true) => ("Start", "play-full"), _ => ("Show", "plus") }; let why = bad.clone().filter(|_| !on); let group = SharedString::from(format!("tile-{key}"));
            // Its state in a word; under the pointer, what a click does.
            let small = || div().absolute().inset_0().text_center().text_size(px(11.)).line_height(px(14.)); let state = if why.is_some() { Some(("Did not start", th.danger)) } else if on { Some((if *lit { "Running" } else { "Starting" }, th.text_3)) } else { Some((word, th.text_2)) };
            let words = div().relative().w_full().h(px(14.)).when_some(state, |d, (s, c)| d.child(small().text_color(c).group_hover(group.clone(), |s| s.opacity(0.)).child(tr(s)))).child(small().text_color(th.text_2).opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)).child(tr(word)));
            let badge = div().absolute().right(px(-5.)).bottom(px(-4.)).size(px(20.)).rounded_full().bg(th.text).border_2().border_color(th.overlay).flex().items_center().justify_center().child(icon(sign, 9., th.bg)).opacity(0.).group_hover(group.clone(), |s| s.opacity(1.));
            let el = col().w(px(wide - 4.)).h(px(TILE - 4.)).pt(px(8.)).px(px(4.)).items_center().rounded(px(14.)).soft(th.hover).child(div().relative().flex_none().child(self.pit(&key, on, *lit, cx)).child(badge))
                .child(div().mt(px(6.)).w_full().truncate().text_center().text_size(px(12.5)).line_height(px(17.)).text_color(if on { th.text } else { th.text_3 }).child(name.clone())).child(words)
                .id(SharedString::from(format!("row-{key}"))).control(format!("{word} {name}")).group(group).cursor_pointer().drag_over::<Held>(move |s, _, _, _| s.border_1().border_color(line)).when_some(why, |d, f| d.tooltip(move |_, cx| super::picker::hint(f.clone(), cx)))
                .on_drag(held, |d, _, _, cx| { let d = d.clone(); cx.new(|_| d) }).on_drop(cx.listener(move |s, h: &Held, _, cx| { cx.stop_propagation(); let b = b.clone(); s.tools.update(cx, |t, cx| t.dropped(&b, h, cx)); })).on_click(cx.listener(move |s, _, w, cx| s.turn_tool(&a, !on, w, cx)));
            out.push(Self::at(&key, (i % across) as f32 * wide, (i / across) as f32 * TILE, wide, el.into_any_element()));
        }
        (l.len(), l.len().div_ceil(across) as f32 * TILE, out)
    }
    /// Two pictures beside each other, like a picture scroll: opening the panel rolls it on by one.
    fn art_strip(&self, w: f32) -> AnyElement {
        let one = |n: usize| crate::pic::img(ART[n % ART.len()]).w(px(w)).h(px(140.)).flex_none().rounded(px(14.)).object_fit(ObjectFit::Cover); let step = w + 12.;
        div().absolute().top_0().flex().gap(px(12.)).child(one(self.art + ART.len() - 1)).child(one(self.art)).with_spring(SharedString::from(format!("art-{}", self.art)), SpringAnimation::new(SpringConfig::new(60., 16., 1.)).to(1f32).from(0.), move |e, v| e.left(px(-step * part(v, 0.12, 1.)))).into_any_element()
    }
    fn panel(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let view = window.viewport_size(); let (vw, vh) = (f32::from(view.width), f32::from(view.height)); let w = 880f32.min(vw - 32.); let h = 500f32.min(vh - FOOT - 60.); let inner = w - 36. - 28.; let (lw, rw) = (inner / 3., inner * 2. / 3.);
        let q = self.query.read(cx).value().trim().to_lowercase(); let (sn, sh, servers) = self.server_list(lw, &q, cx); let (tn, high, tools) = self.tool_list(rw, &q, cx); let art = h > 430.; let bg = th.overlay; // darker than the page behind it, so the two do not run into each other
        let list = |i: usize, name: &'static str, about: String, n: usize, tall: f32, rows: Vec<AnyElement>, none: &'static str, cx: &mut Context<Self>| col().min_h_0().flex_1()
            .child(row().flex_none().h(px(28.)).pl(px(8.)).gap(px(8.)).child(display(name, 16., cx)).child(div().text_size(px(12.5)).text_color(th.text_3).min_w_0().truncate().child(about)))
            .child(div().relative().flex_1().min_h_0().child(div().id(("shelf-scroll", i)).size_full().overflow_y_scroll().track_scroll(&self.lists[i]).child(div().relative().w_full().h(px(tall + 12.)).children(rows)))
                .when(n == 0, |d| d.child(div().absolute().top(px(6.)).left(px(8.)).text_size(px(12.5)).text_color(th.text_3).child(tr(none))))
                .child(div().absolute().left_0().right_0().bottom_0().h(px(16.)).bg(linear_gradient(180., linear_color_stop(bg.opacity(0.), 0.), linear_color_stop(bg, 1.))))
                .when(self.lists[i].offset().y < px(-1.), |d| d.child(div().absolute().left_0().right_0().top_0().h(px(16.)).bg(linear_gradient(180., linear_color_stop(bg, 0.), linear_color_stop(bg.opacity(0.), 1.))))));
        let found = !q.is_empty(); let a = list(0, "Servers", sn.to_string(), sn, sh, servers, if found { "Nothing matches." } else { "Nothing here yet" }, cx).w(px(lw)).flex_none(); let b = list(1, "Tools", tr("Click one to start it. Those that run stand in the line below.").to_string(), tn, high, tools, if found { "Nothing matches." } else { "Nothing here yet" }, cx);
        let card = col().id("shelf-panel").occlude().w(px(w)).h(px(h)).p(px(16.)).pb(px(14.)).gap(px(12.)).rounded(px(22.)).bg(bg).border_1().border_color(th.line_strong).shadow_lg()
            .child(row().h(px(36.)).flex_none().px(px(12.)).gap(px(6.)).rounded_full().bg(th.surface).child(icon("search", 14., th.text_3)).child(div().flex_1().min_w_0().text_size(px(13.)).child(Input::new(&self.query).appearance(false))))
            .child(div().flex().flex_1().min_h_0().gap(px(28.)).child(a.h_full()).child(div().w(px(1.)).h_full().flex_none().mx(px(-14.5)).bg(th.line_strong)).child(col().w(px(rw)).h_full().min_h_0().gap(px(10.)).child(b).when(art, |d| d.child(div().relative().w_full().h(px(140.)).flex_none().overflow_hidden().child(self.art_strip(rw))
                // Its upper edge comes softly out of the panel.
                .child(div().absolute().left_0().right_0().top(px(-1.)).h(px(30.)).bg(linear_gradient(180., linear_color_stop(bg, 0.), linear_color_stop(bg.opacity(0.), 1.))))))));
        let open = self.open; let back = div().id("shelf-back").absolute().left_0().top_0().w(px(vw)).h(px(vh - FOOT)).when(open, |d| d.occlude().on_mouse_down(MouseButton::Left, cx.listener(|s, _, w, cx| s.show(false, w, cx))));
        div().absolute().left_0().top_0().w(px(vw)).h(px(vh)).child(back).child(div().absolute().left(px(12.)).with_spring("shelf-in", SpringAnimation::new(SpringConfig::new(420., 40., 1.)).to(if open { 1f32 } else { 0. }).from(0.), move |e, v| e.bottom(px(FOOT + 6. - 18. * (1. - v))).opacity(v.clamp(0., 1.))).map_element(move |e| e.child(card))).into_any_element()
    }
}
impl Render for Shelf {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow(window, cx); let th = t(cx); let open = self.open; let rule = || div().w(px(1.)).h(px(20.)).ml(px(6.)).mr(px(12.)).flex_none().bg(th.text_3.opacity(0.55)); let word = |s: Div| s.flex_none().mr(px(10.)).text_color(th.text_3); let (w1, w2) = (word(display("Servers", 13., cx)), word(display("Tools", 13., cx))); let (a, b) = (self.left.clone(), self.right.clone());
        let left: Vec<_> = a.iter().map(|s| self.chip(s, cx)).collect(); let right: Vec<_> = b.iter().map(|s| self.chip(s, cx)).collect(); let over = self.there.then(|| self.panel(window, cx)); let top = |e: AnyElement, n: usize| deferred(anchored().position(point(px(0.), px(0.))).child(e)).with_priority(n);
        let some = !self.tools.read(cx).all().is_empty() || !self.servers.read(cx).list.is_empty();
        row().min_w_0().flex_1().h(px(FOOT)).when(some, |d| d.child(row().id("shelf-all").control("Servers and tools").h(px(28.)).px(px(13.)).flex_none().rounded_full().cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).map(|d| if open { d.bg(th.text).text_color(th.bg) } else { d.border_1().border_color(th.line_strong).text_color(th.text).soft(th.hover) }).child(tr("All")).on_click(cx.listener(|s, _, w, cx| { let on = !s.open; s.show(on, w, cx); }))))
            .when(!left.is_empty(), |d| d.child(rule()).child(w1)).children(left).when(!right.is_empty(), |d| d.child(rule()).child(w2)).children(right)
            .when(self.more > 0, |d| d.child(row().id("shelf-more").control("More").h(px(28.)).px(px(11.)).flex_none().rounded_full().border_1().border_color(th.line_strong).cursor_pointer().soft(th.hover).text_size(px(12.5)).text_color(th.text_2).child(format!("+{}", self.more)).on_click(cx.listener(|s, _, w, cx| s.show(true, w, cx)))))
            .children(over.map(|e| top(e, 1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn keys(l: &[Slot]) -> Vec<(&str, bool)> { l.iter().map(|s| (s.key.as_str(), s.leaving.is_some())).collect() }
    fn words(l: &[&str]) -> Vec<String> { l.iter().map(|x| x.to_string()).collect() }
    #[::core::prelude::v1::test] fn what_leaves_closes_where_it_stood() {
        let l = arrange(&[], &words(&["a", "b", "c"]), 1, true); assert!(l.iter().all(|s| !s.fresh), "nothing moves at the start");
        let l = arrange(&l, &words(&["a", "c"]), 2, false); assert_eq!(keys(&l), [("a", false), ("b", true), ("c", false)]);
        let l = arrange(&l, &words(&["a", "c", "d"]), 3, false); assert_eq!(keys(&l), [("a", false), ("b", true), ("c", false), ("d", false)]); assert_eq!((l[1].leaving, l[3].fresh), (Some(2), true));
        assert_eq!(keys(&arrange(&l, &words(&["a", "b", "c", "d"]), 4, false)), [("a", false), ("b", false), ("c", false), ("d", false)], "back again before it was gone");
    }
    #[::core::prelude::v1::test] fn a_chip_lifts_out_before_its_place_closes() {
        assert_eq!((part(1., 0., 0.6), part(1., 0.4, 1.), part(0., 0., 0.6)), (1., 1., 0.)); assert!(part(0.65, 0.4, 1.) < 0.5 && part(0.65, 0., 0.6) == 1.); assert!(part(0.3, 0.4, 1.) == 0. && part(0.3, 0., 0.6) > 0.);
    }
    #[::core::prelude::v1::test] fn the_longer_group_gives_way_first() {
        assert_eq!(fit(&[50.; 3], &[50.; 2], 1000., 48.), (3, 2)); assert_eq!(fit(&[94.; 40], &[94.; 5], 1000., 48.), (5, 4)); assert_eq!(fit(&[94.; 2], &[94.; 40], 648., 48.), (2, 4)); assert_eq!(fit(&[94.], &[94.], 10., 48.), (0, 0));
    }
}
