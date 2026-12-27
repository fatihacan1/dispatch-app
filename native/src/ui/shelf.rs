//! The shelf: the line at the bottom with the servers the user pinned and the tools that run, and the panel over it with all the
//! others. Where a tool stands says whether it runs: started, it flies down into the line; stopped, it flies back up.
use super::{kit::*, overlay::{Ask, Confirm, Item}, servers::{Drag, Servers}, tools::{Held, Spot, ToolEvent, Tools}};
use crate::{model::Store, motion::{self, Soft as _}, theme::t};
use gpui_kit::{component::input::{Input, InputEvent, InputState}, prelude::FluentBuilder as _, *};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::{HashMap, HashSet}, rc::Rc, time::Duration};

fn g(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
const CHIP: f32 = 30.; const GAP: f32 = 6.; const LINE: f32 = 32.; const HEAD: f32 = 30.; const FLIGHT: u64 = 520;
/// Until the user pins one, so many servers stand in the line.
const FIRST: usize = 9;
/// The line at the bottom of the window.
const FOOT: f32 = 40.;

/// Something in the line. While it leaves, its place closes.
#[derive(Clone, Debug, PartialEq)] struct Slot { key: String, leaving: Option<u64>, fresh: bool }
/// On its way between the panel and the line.
#[derive(Clone)] struct Flight { key: String, n: u64, from: Point<Pixels>, down: bool, fades: bool, at: Rc<RefCell<Point<Pixels>>> }
pub enum ShelfEvent { Server(String), Opened(bool) }
impl EventEmitter<ShelfEvent> for Shelf {}
pub struct Shelf { store: Entity<Store>, tools: Entity<Tools>, servers: Entity<Servers>, pub open: bool, there: bool, turn: u64, query: Entity<InputState>, pins: Option<Vec<String>>, ready: bool, began: std::time::Instant, left: Vec<Slot>, right: Vec<Slot>, more: usize, flights: Vec<Flight>, wide: Rc<RefCell<HashMap<String, f32>>>, lists: [ScrollHandle; 2], _subs: Vec<Subscription> }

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
fn short(x: &str) -> String { if x.chars().count() > 22 { x.chars().take(21).chain(['…']).collect() } else { x.into() } }

impl Shelf {
    pub fn new(store: Entity<Store>, tools: Entity<Tools>, servers: Entity<Servers>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search servers and tools"))); let _subs = vec![cx.observe(&tools, |_, _, cx| cx.notify()), cx.observe(&servers, |_, _, cx| cx.notify()), cx.subscribe(&query, |_, _, e: &InputEvent, cx| if let InputEvent::Change = e { cx.notify(); }),
            cx.observe_in(&store, window, |s: &mut Self, st, w, cx| { let on = st.read(cx).core.is_some(); if on == s.ready { return } s.ready = on; if on { ask(&st, "ui:get", json!([]), w, cx, |s: &mut Self, r, _, cx| if let Ok(v) = r { s.pins = v["shelfPins"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()); cx.notify(); }); } })];
        Self { store, tools, servers, open: false, there: false, turn: 0, query, pins: None, ready: false, began: std::time::Instant::now(), left: vec![], right: vec![], more: 0, flights: vec![], wide: Rc::default(), lists: [ScrollHandle::new(), ScrollHandle::new()], _subs }
    }
    pub fn show(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.open { return } self.open = on; self.turn += 1; let turn = self.turn;
        if on { self.there = true; self.query.update(cx, |q, cx| { q.set_value("", window, cx); q.focus(window, cx); }); }
        else { cx.spawn(async move |this, cx| { cx.background_executor().timer(Duration::from_millis(420)).await; let _ = this.update(cx, |s, cx| if s.turn == turn { s.there = false; cx.notify(); }); }).detach(); }
        cx.emit(ShelfEvent::Opened(on)); cx.notify();
    }
    fn pinned(&self, cx: &App) -> HashSet<String> { let l = &self.servers.read(cx).list; match &self.pins { Some(p) => l.iter().map(|x| g(x, "id")).filter(|x| p.contains(x)).collect(), None => l.iter().take(FIRST).map(|x| g(x, "id")).collect() } }
    fn pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut now = self.pinned(cx); if !now.remove(id) { now.insert(id.into()); } let l: Vec<String> = self.servers.read(cx).list.iter().map(|x| g(x, "id")).filter(|x| now.contains(x)).collect();
        self.pins = Some(l.clone()); self.store.update(cx, |s, cx| s.act("ui:set", json!([{ "shelfPins": l }]), cx)); cx.notify();
    }
    /// Starts or stops a tool. A call that runs in it is not cut off without asking.
    fn turn_tool(&mut self, id: &str, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (id, tools) = (id.to_string(), self.tools.clone()); if on || !tools.read(cx).calls(&id) { tools.update(cx, |t, cx| t.turn_on(&id, on, window, cx)); return }
        let name = tools.read(cx).known(&id).map(|x| g(x, "name")).unwrap_or_default(); let title = if crate::lang::turkish() { format!("{name} durdurulsun mu?") } else { format!("Stop {name}?") };
        let t2 = tools.clone(); tools.update(cx, |_, cx| cx.emit(Ask::Confirm(Confirm { title, text: tr("A call is running in it and would end.").to_string(), button: "Stop", danger: true, act: Rc::new(move |_, w, cx| t2.update(cx, |t, cx| t.turn_on(&id, false, w, cx))) })));
    }

    /// What stands in the line now, and what flies there or back because it just changed.
    fn follow(&mut self, window: &Window, cx: &mut Context<Self>) {
        let pins = self.pinned(cx); let a: Vec<String> = self.servers.read(cx).list.iter().map(|x| g(x, "id")).filter(|x| pins.contains(x)).map(|x| format!("s:{x}")).collect();
        let b: Vec<String> = { let t = self.tools.read(cx); let l = t.plan(); l.order.iter().flat_map(|k| match l.folders.iter().find(|f| k.strip_prefix("f:") == Some(&f.id)) { Some(f) => f.items.clone(), None => vec![k.clone()] }).filter(|id| t.known(id).is_some_and(|x| t.on(x))).map(|x| format!("t:{x}")).collect() };
        // The rest of the line: its padding, the button, the rules, and what stands at the right end.
        let room = f32::from(window.viewport_size().width) - 36. - 84. - 26. - 236.; let size = |l: &[String]| l.iter().map(|k| self.wide.borrow().get(k).copied().unwrap_or(48. + 7. * self.name(k, cx).chars().count() as f32)).collect::<Vec<_>>();
        let (i, j) = fit(&size(&a), &size(&b), room, 48.); self.more = a.len() + b.len() - i - j; let want = [a[..i].to_vec(), b[..j].to_vec()];
        let still = self.began.elapsed() < Duration::from_millis(2500) || !self.ready; let old = [std::mem::take(&mut self.left), std::mem::take(&mut self.right)]; let mut next = vec![];
        for (l, w) in old.iter().zip(&want) {
            let n = self.began.elapsed().as_micros() as u64; let new = arrange(l, w, n, still);
            if !still {
                for s in new.iter().filter(|s| s.leaving.is_none() && !l.iter().any(|o| o.key == s.key && o.leaving.is_none())) { self.fly(&s.key, true, cx); }
                let gone: Vec<&Slot> = new.iter().filter(|s| s.leaving == Some(n)).collect(); for s in &gone { self.fly(&s.key, false, cx); }
                if !gone.is_empty() { cx.spawn(async move |this, cx| { cx.background_executor().timer(Duration::from_millis(FLIGHT + 80)).await; let _ = this.update(cx, |s, cx| { for l in [&mut s.left, &mut s.right] { l.retain(|x| x.leaving != Some(n)); } cx.notify(); }); }).detach(); }
            }
            next.push(new);
        }
        self.right = next.pop().unwrap_or_default(); self.left = next.pop().unwrap_or_default();
    }
    /// The mark of its line in the panel, if that is in sight.
    fn spot(key: &str) -> Option<Point<Pixels>> { let (b, list) = (placed(&format!("shelf-row-{key}")), placed(if key.starts_with("s:") { "shelf-list-0" } else { "shelf-list-1" })); (b.size.width > px(0.) && b.top() >= list.top() - px(8.) && b.bottom() <= list.bottom() + px(8.)).then_some(b.origin) }
    fn fly(&mut self, key: &str, down: bool, cx: &mut Context<Self>) {
        let n = self.flights.iter().map(|f| f.n + 1).max().unwrap_or(0).max(self.began.elapsed().as_micros() as u64); let old = self.flights.iter().position(|f| f.key == key).map(|i| self.flights.remove(i));
        let chip = placed(&format!("shelf-chip-{key}")); let row = if self.open { Self::spot(key) } else { None };
        // Turned round on its way, it goes on from where it is. Started by somebody else while the panel is shut, it just appears.
        let from = match (&old, down) { (Some(f), _) => *f.at.borrow(), (None, true) => match row { Some(p) => p, None => return }, (None, false) => if chip.size.width > px(0.) { chip.origin } else { return } };
        self.flights.push(Flight { key: key.into(), n, from, down, fades: !down && row.is_none(), at: Rc::new(RefCell::new(from)) });
        cx.spawn(async move |this, cx| { cx.background_executor().timer(Duration::from_millis(FLIGHT)).await; let _ = this.update(cx, |s, cx| { s.flights.retain(|f| f.n != n); cx.notify(); }); }).detach();
    }
    fn flying(&self, key: &str) -> bool { self.flights.iter().any(|f| f.key == key) }
    fn name(&self, key: &str, cx: &App) -> String { let id = &key[2..]; if key.starts_with("s:") { self.servers.read(cx).list.iter().find(|x| g(x, "id") == id).map(|x| g(x, "name")) } else { self.tools.read(cx).known(id).map(|x| g(x, "name")) }.map(|n| short(&n)).unwrap_or_default() }
    fn mark(&self, key: &str, cx: &App) -> AnyElement {
        let id = &key[2..]; if key.starts_with("s:") { return self.servers.read(cx).face(id, 20., cx) } let t = self.tools.read(cx); t.known(id).map(|x| t.mark(x, 20., cx)).unwrap_or_else(|| div().size(px(20.)).into_any_element())
    }
    /// Icon and name, the same in the line and on the way there, so nothing jumps when it lands.
    fn face(&self, key: &str, live: bool, cx: &App) -> Div {
        let th = t(cx); let lit = key.starts_with("s:") || { let t = self.tools.read(cx); t.known(&key[2..]).is_none_or(|x| !t.on(x) || t.lit(x)) };
        let on = key.strip_prefix("t:").is_some_and(|id| self.tools.read(cx).in_front(id));
        row().h(px(CHIP)).pl(px(6.)).pr(px(12.)).gap(px(7.)).flex_none().rounded_full().bg(if on { th.selected } else { th.surface }).text_size(px(12.5)).text_color(if on { th.text } else { th.text_2 }).whitespace_nowrap().when(live, |d| d.soft(th.hover))
            .child(div().flex_none().child(self.mark(key, cx)).with_spring(SharedString::from(format!("lit-{key}")), SpringAnimation::new(SpringConfig::new(120., 22., 1.)).to(if lit { 1f32 } else { 0.35 }), |e, v| e.opacity(v.clamp(0., 1.)))).child(self.name(key, cx))
    }
    fn chip(&self, s: &Slot, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let key = s.key.clone(); let hidden = s.leaving.is_some() || self.flying(&key); let id = key[2..].to_string(); let name = self.name(&key, cx); let tool = key.starts_with("t:"); let off = if self.tools.read(cx).known(&id).is_some_and(|x| g(x, "command").is_empty()) { "Put away" } else { "Stop" };
        let (seen, k2, now) = (self.wide.clone(), key.clone(), self.wide.borrow().get(&key).copied().unwrap_or(48. + 7. * name.chars().count() as f32));
        let meter = canvas(move |b, w, _| { let x = f32::from(b.size.width); if (seen.borrow().get(&k2).copied().unwrap_or(0.) - x).abs() > 0.5 { seen.borrow_mut().insert(k2.clone(), x); let v = w.current_view(); w.on_next_frame(move |_, cx| cx.notify(v)); } }, |_, _, _, _| {}).absolute().inset_0();
        let group = SharedString::from(format!("chip-{key}")); let me = cx.entity().downgrade(); let (i1, i2, i3) = (id.clone(), id.clone(), id.clone());
        let body = self.face(&key, true, cx).relative().child(meter).child(place(format!("shelf-chip-{key}"))).id(SharedString::from(format!("shelf-{key}"))).control(if tool { name.clone() } else { format!("Open {name}") }).group(group.clone()).cursor_pointer()
            .on_click(cx.listener(move |s, _, w, cx| { s.show(false, w, cx); if tool { let i = i1.clone(); s.tools.update(cx, |_, cx| cx.emit(ToolEvent::Open(i))) } else { cx.emit(ShelfEvent::Server(i1.clone())) } }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                let (me, id, key) = (me.clone(), i2.clone(), if tool { "t" } else { "s" }); let program = tool && s.tools.read(cx).known(&id).is_some_and(|x| !g(x, "command").is_empty());
                let mut l = vec![]; if program { let (m, i) = (me.clone(), id.clone()); l.push(Item::new("Restart", move |_, w, cx| { let _ = m.update(cx, |s, cx| s.tools.update(cx, |t, cx| t.again(&i, w, cx))); })); }
                l.push(Item::new(if key == "s" { "Unpin" } else if program { "Stop" } else { "Put away" }, move |_, w, cx| { let _ = me.update(cx, |s, cx| if key == "s" { s.pin(&id, cx) } else { s.turn_tool(&id, false, w, cx) }); }));
                s.tools.update(cx, |_, cx| cx.emit(Ask::Menu(e.position, l)));
            }))
            .when(tool, |d| { let bg = th.raised; d.child(div().absolute().right(px(4.)).top(px(4.)).size(px(22.)).rounded_full().bg(bg).opacity(0.).group_hover(group, |s| s.opacity(1.)).child(row().size_full().id(SharedString::from(format!("stop-{key}"))).control(format!("{off} {name}")).justify_center().rounded_full().soft(th.hover).child(icon("x", 12., th.text)).on_click(cx.listener(move |s, _, w, cx| { cx.stop_propagation(); s.turn_tool(&i3, false, w, cx); })))) })
            .when(!tool, |d| { let (from, to, sv) = (id.clone(), id.clone(), self.servers.clone()); d.on_drag(Drag(from, name.clone().into()), |d, _, _, cx| { let d = d.clone(); cx.new(|_| d) }).on_drag_move(move |e: &DragMoveEvent<Drag>, w, cx| if e.bounds.contains(&e.event.position) { let f = e.drag(cx).0.clone(); sv.update(cx, |s, cx| s.pass(&f, &to, w, cx)); }) });
        // The place opens and closes while its chip is in the air; the chip itself shows only once it has landed.
        div().h(px(CHIP)).flex_none().overflow_hidden().with_spring(SharedString::from(format!("slot-{key}")), SpringAnimation::new(SpringConfig::new(260., 32., 1.)).to(if s.leaving.is_some() { 0f32 } else { 1. }).from(if s.fresh { 0. } else { 1. }), move |e, v| e.w(px((now + GAP) * v.max(0.)))).map_element(move |e| e.child(div().flex().child(div().flex_none().when(hidden, |d| d.opacity(0.)).child(body)))).into_any_element()
    }
    fn ghosts(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.flights.iter().map(|f| {
            let (x, y) = (motion::bezier([0.3, 0., 0.15, 1.]), motion::bezier([0.5, 0., 0.15, 1.])); let (from, down, fades, at) = (f.from, f.down, f.fades, f.at.clone()); let goal = if down { format!("shelf-chip-{}", f.key) } else if fades { "shelf-all".into() } else { format!("shelf-row-{}", f.key) };
            self.face(&f.key, false, cx).absolute().shadow_lg().with_animation(("shelf-flight", f.n), Animation::new(Duration::from_millis(FLIGHT)), move |e, v| {
                let to = placed(&goal); let to = if to.size.width > px(0.) { to.origin } else { from }; let p = point(from.x + (to.x - from.x) * x(v), from.y + (to.y - from.y) * y(v)); *at.borrow_mut() = p; e.left(p.x).top(p.y).when(fades, |e| e.opacity(1. - ((v - 0.45) / 0.4).clamp(0., 1.)))
            }).into_any_element()
        }).collect()
    }

    /// A line of the panel at its place. When the list closes up, it glides there.
    fn at(key: &str, x: f32, y: f32, w: f32, el: AnyElement) -> AnyElement {
        let s = || SpringAnimation::new(SpringConfig::new(300., 34., 1.)); let (a, b) = (SharedString::from(format!("y-{key}")), SharedString::from(format!("x-{key}")));
        div().absolute().left_0().w_full().h_0().with_spring(a, s().to(y), |e, v| e.top(px(v))).map_element(move |e| e.child(div().absolute().top_0().w(px(w)).with_spring(b, s().to(x), |e, v| e.left(px(v))).map_element(move |e| e.child(el)))).into_any_element()
    }
    /// Icon and name in the panel. The icon stays away while it is in the air.
    fn line(&self, key: &str, words: Option<String>, cx: &App) -> Div {
        let th = t(cx); let away = key.starts_with("t:") && self.flying(key); let bad = words.is_some();
        // The mark lies in it as in a chip, so a flight begins and ends exactly on it.
        row().relative().w_full().h(px(LINE)).pl(px(6.)).pr(px(10.)).gap(px(10.)).rounded(px(10.)).soft(th.hover).child(div().absolute().left_0().top(px(1.)).w(px(32.)).h(px(CHIP)).child(place(format!("shelf-row-{key}")))).child(div().flex_none().when(away, |d| d.opacity(0.)).child(self.mark(key, cx)))
            .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).when(away, |d| d.opacity(0.)).child(self.name(key, cx))).when(bad, |d| d.child(div().min_w_0().max_w(px(130.)).truncate().text_size(px(12.)).text_color(th.danger).child(words.unwrap_or_default())))
    }
    fn server_list(&self, w: f32, q: &str, cx: &mut Context<Self>) -> (usize, f32, Vec<AnyElement>) {
        let th = t(cx); let pins = self.pinned(cx); let mut l: Vec<(String, String)> = self.servers.read(cx).list.iter().map(|x| (g(x, "id"), g(x, "name"))).filter(|x| q.is_empty() || x.1.to_lowercase().contains(q)).collect(); l.sort_by_key(|x| !pins.contains(&x.0));
        let rows = l.iter().enumerate().map(|(i, (id, name))| {
            let on = pins.contains(id); let key = format!("s:{id}"); let (a, b) = (id.clone(), id.clone());
            let el = self.line(&key, None, cx).id(SharedString::from(format!("row-{key}"))).control(format!("Open {name}")).cursor_pointer().on_click(cx.listener(move |s, _, w, cx| { s.show(false, w, cx); cx.emit(ShelfEvent::Server(a.clone())); }))
                .child(row().id(SharedString::from(format!("pin-{key}"))).control(format!("{} {name}", if on { "Unpin" } else { "Pin" })).size(px(26.)).flex_none().justify_center().rounded_full().soft(th.hover).child(icon(if on { "pin-full" } else { "pin" }, 15., if on { th.text } else { th.text_3 })).tooltip(move |_, cx| super::picker::hint(tr(if on { "Unpin" } else { "Pin" }).to_string(), cx)).on_click(cx.listener(move |s, _, _, cx| { cx.stop_propagation(); s.pin(&b, cx); })));
            Self::at(&key, 0., i as f32 * LINE, w, el.into_any_element())
        }).collect(); (l.len(), l.len() as f32 * LINE, rows)
    }
    fn tool_list(&self, w: f32, q: &str, cx: &mut Context<Self>) -> (usize, f32, Vec<AnyElement>) {
        let th = t(cx); let tools = self.tools.clone(); let half = (w - 14.) / 2.; let below: HashSet<&str> = self.right.iter().filter(|s| s.leaving.is_none()).map(|s| &s.key[2..]).collect();
        // Those in the line below are not here too; the search finds them all the same.
        let (plan, items): (_, HashMap<String, (Value, bool, Option<String>)>) = { let r = tools.read(cx); (r.plan(), r.all().iter().map(|x| (g(x, "id"), (x.clone(), r.on(x), r.trouble(x)))).collect()) };
        let shown = |id: &String| items.get(id).is_some_and(|(x, ..)| if q.is_empty() { !below.contains(id.as_str()) } else { g(x, "name").to_lowercase().contains(q) });
        let (mut out, mut y, mut n) = (vec![], 0f32, 0usize);
        // Down the first column, then the second: when one leaves, the others move up and only one crosses over.
        let put = |group: &mut Vec<&String>, y: &mut f32, out: &mut Vec<AnyElement>, cx: &mut Context<Self>| { let tall = group.len().div_ceil(2); for (i, id) in group.drain(..).enumerate() {
            let (x, on, bad) = &items[id]; let key = format!("t:{id}"); let (on, a, b, name) = (*on, id.clone(), id.clone(), g(x, "name")); let program = !g(x, "command").is_empty(); let word = match (on, program) { (true, true) => "Stop", (true, false) => "Put away", (false, true) => "Start", _ => "Show" }; let held = tools.read(cx).held(id); let line = th.line_strong;
            let why = bad.clone().filter(|_| !on); let full = why.clone();
            let el = self.line(&key, why, cx).id(SharedString::from(format!("row-{key}"))).control(format!("{word} {name}")).cursor_pointer().drag_over::<Held>(move |s, _, _, _| s.border_1().border_color(line)).child(div().flex_none().text_size(px(12.)).text_color(th.text_3).child(tr(word)))
                .when_some(full, |d, f| d.tooltip(move |_, cx| super::picker::hint(f.clone(), cx)))
                .on_drag(held, |d, _, _, cx| { let d = d.clone(); cx.new(|_| d) }).on_drop(cx.listener(move |s, h: &Held, _, cx| { cx.stop_propagation(); let b = b.clone(); s.tools.update(cx, |t, cx| t.dropped(Spot::Tool(b), h, cx)); })).on_click(cx.listener(move |s, _, w, cx| s.turn_tool(&a, !on, w, cx)));
            out.push(Self::at(&key, (i / tall) as f32 * (half + 14.), *y + (i % tall) as f32 * LINE, half, el.into_any_element()));
        } *y += tall as f32 * LINE; };
        // Those without a folder come first: under a folder they would look as if they were in it.
        let mut loose: Vec<&String> = plan.order.iter().filter(|k| !plan.folders.iter().any(|f| k.strip_prefix("f:") == Some(&f.id)) && shown(k)).collect(); if !loose.is_empty() { n += loose.len(); put(&mut loose, &mut y, &mut out, cx); }
        for k in &plan.order {
            let Some(f) = plan.folders.iter().find(|f| k.strip_prefix("f:") == Some(&f.id)) else { continue };
            let mut inside: Vec<&String> = f.items.iter().filter(|i| shown(i)).collect(); if inside.is_empty() { continue } n += inside.len(); if y > 0. { y += 6.; }
            let open = f.open || !q.is_empty(); let (a, b, c, nm, line) = (f.id.clone(), f.id.clone(), f.id.clone(), f.name.clone(), th.line_strong);
            let head = row().id(SharedString::from(format!("folder-{}", f.id))).control(format!("{} folder", f.name)).w_full().h(px(HEAD)).px(px(8.)).gap(px(6.)).rounded(px(10.)).cursor_pointer().soft(th.hover).text_size(px(12.)).text_color(th.text_3).drag_over::<Held>(move |s, _, _, _| s.border_1().border_color(line)).child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., th.text_3)).child(f.name.clone()).when(!open, |d| d.child(inside.len().to_string()))
                .on_click(cx.listener(move |s, _, _, cx| s.tools.update(cx, |t, cx| t.fold(&a, cx)))).on_drop(cx.listener(move |s, h: &Held, _, cx| { cx.stop_propagation(); let b = b.clone(); s.tools.update(cx, |t, cx| t.dropped(Spot::Folder(b), h, cx)); }))
                .on_mouse_down(MouseButton::Right, cx.listener(move |s, e: &MouseDownEvent, _, cx| s.tools.update(cx, |t, cx| t.folder_menu(c.clone(), nm.clone(), e.position, cx))));
            out.push(Self::at(&format!("f:{}", f.id), 0., y, w, head.into_any_element())); y += HEAD; if open { put(&mut inside, &mut y, &mut out, cx); }
        }
        (n, y, out)
    }
    fn panel(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let view = window.viewport_size(); let (vw, vh) = (f32::from(view.width), f32::from(view.height)); let w = 880f32.min(vw - 32.); let h = 500f32.min(vh - FOOT - 60.); let inner = w - 36. - 28.; let (lw, rw) = (inner / 3., inner * 2. / 3.);
        let q = self.query.read(cx).value().trim().to_lowercase(); let (sn, sh, servers) = self.server_list(lw, &q, cx); let (tn, th_, tools) = self.tool_list(rw, &q, cx); let art = h > 430.; let bg = th.surface;
        let list = |i: usize, name: &'static str, n: usize, tall: f32, rows: Vec<AnyElement>, none: &'static str, cx: &mut Context<Self>| col().min_h_0().flex_1()
            .child(row().flex_none().h(px(28.)).pl(px(8.)).gap(px(8.)).child(display(name, 16., cx)).child(div().text_size(px(12.5)).text_color(th.text_3).child(n.to_string())))
            .child(div().relative().flex_1().min_h_0().child(place(format!("shelf-list-{i}"))).child(div().id(("shelf-scroll", i)).size_full().overflow_y_scroll().track_scroll(&self.lists[i]).when(i == 1, |d| d.on_drop(cx.listener(|s, h: &Held, _, cx| s.tools.update(cx, |t, cx| t.dropped(Spot::Loose, h, cx))))).child(div().relative().w_full().h(px(tall + 12.)).children(rows)))
                .when(n == 0, |d| d.child(div().absolute().top(px(6.)).left(px(8.)).text_size(px(12.5)).text_color(th.text_3).child(tr(none))))
                .child(div().absolute().left_0().right_0().bottom_0().h(px(16.)).bg(linear_gradient(180., linear_color_stop(bg.opacity(0.), 0.), linear_color_stop(bg, 1.)))));
        let found = !q.is_empty(); let a = list(0, "Servers", sn, sh, servers, if found { "Nothing matches." } else { "Nothing here yet" }, cx).w(px(lw)).flex_none(); let b = list(1, "Tools", tn, th_, tools, if found { "Nothing matches." } else { "All tools are running." }, cx);
        let card = col().id("shelf-panel").occlude().w(px(w)).h(px(h)).p(px(16.)).pb(px(14.)).gap(px(12.)).rounded(px(22.)).bg(bg).border_1().border_color(th.line_strong).shadow_lg()
            .child(row().h(px(36.)).flex_none().px(px(12.)).gap(px(6.)).rounded_full().bg(th.bg).child(icon("search", 14., th.text_3)).child(div().flex_1().min_w_0().text_size(px(13.)).child(Input::new(&self.query).appearance(false))))
            .child(div().flex().flex_1().min_h_0().gap(px(28.)).child(a.h_full()).child(col().w(px(rw)).h_full().min_h_0().gap(px(10.)).child(b).when(art, |d| d.child(crate::pic::img("shelf-harbour.jpg").w_full().h(px(140.)).flex_none().rounded(px(14.)).object_fit(ObjectFit::Cover)))));
        let open = self.open; let back = div().id("shelf-back").absolute().left_0().top_0().w(px(vw)).h(px(vh - FOOT)).when(open, |d| d.occlude().on_mouse_down(MouseButton::Left, cx.listener(|s, _, w, cx| s.show(false, w, cx))));
        div().absolute().left_0().top_0().w(px(vw)).h(px(vh)).child(back).child(div().absolute().left(px(12.)).with_spring("shelf-in", SpringAnimation::new(SpringConfig::new(420., 40., 1.)).to(if open { 1f32 } else { 0. }).from(0.), move |e, v| e.bottom(px(FOOT + 6. - 18. * (1. - v))).opacity(v.clamp(0., 1.))).map_element(move |e| e.child(card))).into_any_element()
    }
}
impl Render for Shelf {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow(window, cx); let th = t(cx); let open = self.open; let rule = || div().w(px(1.)).h(px(16.)).mx(px(6.)).flex_none().bg(th.line_strong); let (a, b) = (self.left.clone(), self.right.clone());
        let left: Vec<_> = a.iter().map(|s| self.chip(s, cx)).collect(); let right: Vec<_> = b.iter().map(|s| self.chip(s, cx)).collect(); let (over, flies) = (self.there.then(|| self.panel(window, cx)), self.ghosts(cx)); let top = |e: AnyElement, n: usize| deferred(anchored().position(point(px(0.), px(0.))).child(e)).with_priority(n);
        let full = window.viewport_size(); let some = !self.tools.read(cx).all().is_empty() || !self.servers.read(cx).list.is_empty();
        row().min_w_0().flex_1().h(px(FOOT)).when(some, |d| d.child(row().id("shelf-all").control("Servers and tools").relative().child(place("shelf-all")).h(px(28.)).px(px(13.)).flex_none().rounded_full().cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).map(|d| if open { d.bg(th.text).text_color(th.bg) } else { d.bg(th.raised).text_color(th.text).soft(th.hover) }).child(tr("All")).on_click(cx.listener(|s, _, w, cx| { let on = !s.open; s.show(on, w, cx); }))))
            .when(!left.is_empty(), |d| d.child(rule())).children(left).when(!right.is_empty(), |d| d.child(rule())).children(right)
            .when(self.more > 0, |d| d.child(row().id("shelf-more").control("More").h(px(28.)).px(px(11.)).flex_none().rounded_full().bg(th.surface).cursor_pointer().soft(th.hover).text_size(px(12.5)).text_color(th.text_2).child(format!("+{}", self.more)).on_click(cx.listener(|s, _, w, cx| s.show(true, w, cx)))))
            .child(self.tools.clone()).children(over.map(|e| top(e, 1))).when(!flies.is_empty(), |d| d.child(top(div().absolute().left_0().top_0().w(full.width).h(full.height).children(flies).into_any_element(), 2)))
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
    #[::core::prelude::v1::test] fn the_longer_group_gives_way_first() {
        assert_eq!(fit(&[50.; 3], &[50.; 2], 1000., 48.), (3, 2)); assert_eq!(fit(&[94.; 40], &[94.; 5], 1000., 48.), (5, 4)); assert_eq!(fit(&[94.; 2], &[94.; 40], 648., 48.), (2, 4)); assert_eq!(fit(&[94.], &[94.], 10., 48.), (0, 0));
    }
}
