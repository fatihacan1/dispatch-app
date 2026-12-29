//! Overview: a wall of agent monitors, the task board, and what agents say to each other.
use super::{kit::*, setup::model_name};
use crate::{model::Store, motion::{self, Soft as _}, term::TerminalView, theme::t};
use gpui_kit::{component::text::{TextView, TextViewState}, prelude::FluentBuilder as _, *};
use serde_json::Value;
use std::{rc::Rc, collections::{BTreeMap, HashMap}, time::Duration};

pub enum OverviewEvent { About(String, bool, Bounds<Pixels>), Message(String), Open(String), Home }
pub struct Overview { store: Entity<Store>, tab: usize, thread: Option<(String, String)>, read: HashMap<String, Entity<TextViewState>>, screens: HashMap<String, Entity<TerminalView>>, shown: bool, _sub: Subscription }
impl EventEmitter<OverviewEvent> for Overview {}
fn g(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }

struct Column { name: &'static str, holds: &'static [&'static str], empty: &'static str }
const COLUMNS: [Column; 4] = [
    Column { name: "Working", holds: &["working"], empty: "No agent is on a task." }, Column { name: "Waiting", holds: &["waiting"], empty: "Nobody is waiting for you." },
    Column { name: "Stalled", holds: &["stalled"], empty: "No stalled agents." }, Column { name: "Done", holds: &["done", "stopped"], empty: "Finished tasks show up here." },
];
pub fn elapsed(secs: i64) -> String {
    let s = secs.max(0); let m = s / 60; let h = m / 60;
    if s < 60 { format!("{s}s") } else if m < 60 { format!("{m}m {:02}s", s % 60) } else if h < 24 { format!("{h}h {:02}m", m % 60) } else { format!("{}d {}h", h / 24, h % 24) }
}
fn at(iso: &str) -> Option<i64> { iso.parse::<jiff::Timestamp>().ok().map(|t| t.as_second()) }
/// A message in a line or two of a list: its words without the signs of Markdown, tables and code left out.
pub fn gist(text: &str) -> String {
    let mut out = String::new(); let mut code = false;
    for l in text.lines() {
        let l = l.trim(); if l.starts_with("```") { code = !code; continue } if code || l.is_empty() || l.starts_with('|') || l.starts_with("---") { continue }
        let l = l.trim_start_matches(['#', '>']).trim_start(); let l = l.strip_prefix("- ").or(l.strip_prefix("* ")).unwrap_or(l).replace("**", "").replace('`', "");
        if !out.is_empty() { out.push_str(if out.ends_with(['.', ':', '!', '?', ';', ',']) { " " } else { " · " }); } out.push_str(&l); if out.chars().count() > 400 { break }
    }
    if out.is_empty() { text.split_whitespace().take(60).collect::<Vec<_>>().join(" ") } else { out }
}
/// Longer than what the list shows: it opens with a click.
fn long(text: &str) -> bool { text.chars().count() > 240 || text.trim().lines().filter(|l| !l.trim().is_empty()).count() > 3 }
/// Two names, always in the same order, so both directions are one thread.
fn pair(a: &str, b: &str) -> (String, String) { if a < b { (a.into(), b.into()) } else { (b.into(), a.into()) } }

/// The lowest a monitor gets before the wall scrolls.
const LOW: f32 = 225.;
/// How many rows a wall of `n` monitors takes, so that each comes as near as it can to a screen of eighty by twenty-four.
fn wall(n: usize, w: f32, h: f32) -> usize {
    let fit = |r: usize| { let cols = n.div_ceil(r); let (each, high) = (w / cols as f32, h / r as f32); if each < 340. && cols > 1 { return 0. } let s = (each / 600.).min(high.max(LOW) / 450.); if high < LOW { s * 0.6 } else { s } };
    (1..=n).fold((n, 0f32), |best, r| { let s = fit(r); if s > best.1 { (r, s) } else { best } }).0
}

impl Overview {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_, _, cx| cx.notify());
        // Running tasks count up once a second while the board is on screen.
        cx.spawn(async move |this, cx| loop { cx.background_executor().timer(Duration::from_secs(1)).await; if this.update(cx, |s, cx| if s.shown && s.tab == 1 { cx.notify(); }).is_err() { break } }).detach();
        Self { store, tab: 0, thread: None, read: HashMap::new(), screens: HashMap::new(), shown: false, _sub: sub }
    }
    pub fn show(&mut self, on: bool, cx: &mut Context<Self>) { self.shown = on; if on { self.store.update(cx, |s, cx| s.load_page("tasks:list", cx)); } else { self.screens.clear(); } }
    fn team(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let store = self.store.read(cx); let agents = store.agents.clone(); let status: Vec<_> = agents.iter().map(|a| (store.working(&a.name), store.attention.get(&a.name).cloned())).collect();
        if agents.is_empty() { return col().size_full().items_center().justify_center().gap(px(16.)).child(empty("No active agents", "Start an operation to see your team here.", cx).h(px(90.))).child(button("to-home", "New operation", false, false, cx).bg(th.raised).on_click(cx.listener(|_, _, _, cx| cx.emit(OverviewEvent::Home)))).into_any_element() }
        self.screens.retain(|n, _| agents.iter().any(|a| a.name == *n));
        // Every row is full from edge to edge, whatever the screen: the first ones hold fewer and wider monitors.
        let size = window.viewport_size(); let n = agents.len(); let rows = wall(n, f32::from(size.width) - 450., f32::from(size.height) - 165.); let (each, more) = (n / rows, n % rows);
        let tasks = self.store.read(cx).pages.get("tasks:list").and_then(|r| r.as_ref().ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let tiles = agents.iter().zip(status).enumerate().map(|(i, (a, (busy, need)))| {
            let store = self.store.clone(); let screen = self.screens.entry(a.name.clone()).or_insert_with(|| cx.new(|cx| TerminalView::mini(a.name.clone(), store, cx))).clone(); let (n1, n2) = (a.name.clone(), a.name.clone());
            // What it does, in words: the question it asks, the task it is on, or that it has none.
            let task = tasks.iter().find(|x| g(x, "agent") == a.name && matches!(x["status"].as_str(), Some("working" | "waiting" | "stalled"))).map(|x| g(x, "title")).filter(|x| !x.is_empty());
            let (say, ink): (SharedString, Hsla) = match need { Some(q) => (tr(q), th.waiting), None if a.stopped => (tr("Stopped"), th.text_3), None if busy => (task.map(SharedString::from).unwrap_or_else(|| tr("Working")), th.text), None => (tr("Idle"), th.text_3) };
            let word = |id: &'static str, label: &'static str| { let hi = th.text; row().id((id, i)).control(format!("{label} {}", a.name)).h_full().px(px(8.)).flex_none().cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(th.text_2).hover(move |s| s.text_color(hi)).child(tr(label)) };
            // The head is the first line of the monitor itself: the same ground, and a fine line under it.
            let who = { let (key, who) = (SharedString::from(format!("tile-id-{}", a.name)), a.name.clone()); row().relative().id(("tile-id", i)).gap(px(8.)).flex_none().child(place(key.clone())).on_hover(cx.listener(move |_, h: &bool, _, cx| cx.emit(OverviewEvent::About(who.clone(), *h, placed(&key))))).child(provider(&a.provider, 15.)).child(spelled(a.name.clone(), 16., cx).mt(px(-2.))) };
            let head = row().h(px(38.)).flex_none().pl(px(16.)).pr(px(8.)).gap(px(10.)).border_b_1().border_color(th.line).child(who).child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).text_color(ink).child(say))
                .child(div().flex_shrink(1.).min_w_0().truncate().text_size(px(12.5)).text_color(th.text_3).child(model_name(&a.model)))
                .child(row().h_full().flex_none().child(word("tile-message", "Message").on_click(cx.listener(move |_, _, _, cx| cx.emit(OverviewEvent::Message(n1.clone()))))).child(word("tile-open", "Open").on_click(cx.listener(move |_, _, _, cx| cx.emit(OverviewEvent::Open(n2.clone()))))));
            let (line, strong) = (th.line, th.line_strong);
            let tile = col().id(("tile", i)).relative().size_full().rounded(px(22.)).bg(th.term_bg).border_1().border_color(line).hover(move |s| s.border_color(strong).shadow(vec![BoxShadow { color: black().opacity(0.45), offset: point(px(0.), px(22.)), blur_radius: px(50.), spread_radius: px(0.), inset: false }]))
                .child(head).child(div().flex_1().min_h_0().pl(px(16.)).pt(px(12.)).pb(px(12.)).rounded_bl(px(22.)).rounded_br(px(22.)).child(screen));
            // A working agent's monitor breathes with a soft white ring.
            let tile = tile.when(busy, |d| d.child(motion::breath("overview", ("tile-live", i), 22., 2., th.text.opacity(0.55), 2400)));
            motion::rise(div().flex_1().min_w_0().h_full().child(motion::lift(tile, ("tile-lift", i), div().size_full(), (0., -3.))), ("tile-in", i), 16., 70 * i.min(3) as u64, cx)
        }).collect::<Vec<_>>();
        let mut tiles = tiles.into_iter(); let lines = (0..rows).map(|r| { let k = if r < rows - more { each } else { each + 1 }; div().flex().w_full().flex_grow(1.).flex_shrink_0().flex_basis(px(LOW)).gap(px(14.)).children(tiles.by_ref().take(k).collect::<Vec<_>>()) }).collect::<Vec<_>>();
        div().id("wall").size_full().overflow_y_scroll().child(col().w_full().min_h_full().h_full().gap(px(14.)).p(px(16.)).children(lines)).into_any_element()
    }
    fn tasks(&self, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let now = jiff::Timestamp::now().as_second(); let all = self.store.read(cx).pages.get("tasks:list").and_then(|r| r.as_ref().ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let board = COLUMNS.iter().enumerate().map(|(ci, c)| {
            let mut cards: Vec<&Value> = all.iter().filter(|x| c.holds.contains(&x["status"].as_str().unwrap_or(""))).collect(); let total = cards.len();
            if c.name == "Done" { cards.sort_by_key(|x| std::cmp::Reverse(g(x, "endedAt"))); cards.truncate(60); } else { cards.sort_by_key(|x| g(x, "startedAt")); }
            let list: Vec<AnyElement> = if cards.is_empty() { vec![div().px(px(8.)).py(px(6.)).text_size(px(12.5)).text_color(th.text_3).child(c.empty).into_any_element()] } else { cards.into_iter().enumerate().map(|(i, x)| {
                let status = g(x, "status"); let note = match status.as_str() { "waiting" => g(x, "waitReason"), "stalled" => "No progress".into(), "stopped" if g(x, "reason").is_empty() => "Stopped".into(), _ => g(x, "reason") }; let warn = matches!(status.as_str(), "waiting" | "stalled");
                let time = at(&g(x, "startedAt")).map(|s| elapsed(at(&g(x, "endedAt")).unwrap_or(now) - s)).unwrap_or_default(); let agent = g(x, "agent"); let hover = th.hover;
                let card = col().id(("task", ci * 1000 + i)).control(g(x, "title")).w_full().px(px(14.)).py(px(12.)).gap(px(3.)).rounded(px(14.)).bg(th.bg).cursor_pointer().soft(hover)
                    .child(row().gap(px(8.)).text_size(px(12.5)).child(div().font_weight(FontWeight::SEMIBOLD).text_color(th.agent(&agent)).child(agent.clone())).when(!note.is_empty(), |d| d.child(div().min_w_0().truncate().text_color(if warn { th.waiting } else { th.text_3 }).child(note))).child(div().flex_1()).child(mono(time, 11., cx).flex_none().text_color(th.text_3)))
                    .child(div().text_size(px(13.)).line_height(relative(1.45)).line_clamp(3).child(g(x, "title"))).child(div().text_size(px(12.)).text_color(th.text_3).child(format!("from {}", g(x, "lead")))).on_click(cx.listener(move |_, _, _, cx| cx.emit(OverviewEvent::Message(agent.clone()))));
                motion::rise(div().w_full().child(motion::lift(card, ("task-lift", ci * 1000 + i), div().w_full(), (0., -2.))), ("task-in", ci * 1000 + i), 16., 30 * i.min(8) as u64, cx).into_any_element()
            }).collect() };
            col().flex_1().min_w(px(200.)).h_full().rounded(px(22.)).bg(th.raised).overflow_hidden().child(row().px(px(16.)).pt(px(16.)).pb(px(10.)).child(display(c.name, 17., cx).text_color(th.text_3)).child(div().flex_1()).child(mono(total.to_string(), 11., cx).text_color(th.text_3)))
                .child(div().id(("task-list", ci)).flex_1().min_h_0().overflow_y_scroll().child(col().gap(px(6.)).px(px(8.)).pb(px(8.)).children(list)))
        }).collect::<Vec<_>>();
        col().size_full().child(div().px(px(32.)).pt(px(24.)).pb(px(14.)).child(display("Tasks", 46., cx))).child(div().px(px(32.)).mb(px(12.)).text_size(px(13.5)).line_height(relative(1.5)).text_color(th.text_2).child(crate::lang::literal("This board is how the boss keeps track of its agents; it is shown here so you can follow along. A card moves to Done when the agent reports back to its lead.")))
            .child(div().flex().flex_1().min_h_0().gap(px(14.)).px(px(24.)).pt(px(8.)).pb(px(24.)).children(board)).into_any_element()
    }
    fn messages(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let feed: Vec<_> = self.store.read(cx).messages.iter().filter(|m| m.from != "you" && m.to != "you" && m.to != "orchestrator").cloned().collect();
        let mut threads: BTreeMap<(String, String), String> = BTreeMap::new(); let mut order = vec![]; for m in &feed { let k = pair(&m.from, &m.to); if threads.insert(k.clone(), gist(&m.text).chars().take(80).collect()).is_none() { order.push(k); } }
        let item = |i: usize, name: String, note: Option<String>, count: Option<usize>, on: bool, key: Option<(String, String)>, cx: &mut Context<Self>| { let h = th.hover;
            row().id(("thread", i)).control(name.clone()).w_full().min_h(px(36.)).px(px(10.)).py(px(6.)).gap(px(10.)).rounded(px(12.)).cursor_pointer().when(on, |d| d.bg(th.selected)).when(!on, |d| d.soft(h))
                .child(col().flex_1().min_w_0().child(div().truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(name)).when_some(note, |d, n| d.child(div().truncate().text_size(px(12.)).text_color(th.text_3).child(n.replace('\n', " "))))).when_some(count, |d, n| d.child(div().text_size(px(12.5)).text_color(th.text_3).child(n.to_string())))
                .on_click(cx.listener(move |s, _, _, cx| { s.thread = key.clone(); cx.notify(); })) };
        let mut rows = vec![item(0, "All messages".into(), None, Some(feed.len()), self.thread.is_none(), None, cx)];
        for (i, k) in order.iter().enumerate() { rows.push(item(i + 1, format!("{} ↔ {}", k.0, k.1), threads.get(k).cloned(), None, self.thread.as_ref() == Some(k), Some(k.clone()), cx)); }
        let left = col().id("threads").w(px(pane(window) - 16.)).flex_none().my(px(12.)).ml(px(12.)).px(px(8.)).py(px(16.)).gap(px(2.)).rounded(px(18.)).bg(th.raised).overflow_y_scroll().child(display("Threads", 22., cx).text_color(th.text_3).ml(px(8.)).mb(px(8.))).children(rows);
        let key = self.thread.as_ref().map(|k| k.0.len() + k.1.len() * 31 + k.0.bytes().map(usize::from).sum::<usize>()).unwrap_or(0);
        let right: AnyElement = if feed.is_empty() { empty("No messages yet", "When agents talk to each other, their threads show up here.", cx).into_any_element() } else {
            // Newest first, each a card of a few lines; one that says more opens with a click. Words by one agent in a row carry its name once.
            let shown: Vec<_> = feed.iter().rev().filter(|m| self.thread.as_ref().is_none_or(|k| pair(&m.from, &m.to) == *k)).take(200).collect();
            let list = shown.iter().enumerate().map(|(i, m)| {
                let time = m.time.parse::<jiff::Timestamp>().map(|s| s.to_zoned(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string()).unwrap_or_default(); let again = i > 0 && shown[i - 1].from == m.from && shown[i - 1].to == m.to;
                let (more, open) = (long(&m.text), self.read.get(&m.id)); let (id, text, h) = (m.id.clone(), m.text.clone(), th.hover);
                let body = match open { Some(v) => div().text_size(px(13.5)).line_height(relative(1.55)).child(TextView::new(v).selectable(true)).into_any_element(), None => div().text_size(px(13.5)).line_height(relative(1.5)).text_color(th.text_2).line_clamp(2).text_ellipsis().child(gist(&m.text)).into_any_element() };
                let turn = cx.listener(move |s: &mut Self, _: &ClickEvent, _, cx| { if s.read.remove(&id).is_none() { let v = cx.new(|cx| TextViewState::markdown(&text, cx)); s.read.insert(id.clone(), v); } cx.notify(); }); let turn = Rc::new(turn); let t2 = turn.clone(); let shut = open.is_none();
                let memo = col().w_full().when(!again, |d| d.mt(px(if i == 0 { 0. } else { 10. })).child(row().gap(px(8.)).px(px(16.)).pb(px(6.)).text_size(px(12.5)).child(div().size(px(8.)).rounded_full().bg(th.agent(&m.from))).child(div().font_weight(FontWeight::SEMIBOLD).text_color(th.agent(&m.from)).child(m.from.clone())).child(div().text_color(th.text_3).child(format!("to {}", m.to)))))
                    .child(row().id(("memo-card", i)).items_start().gap(px(14.)).px(px(16.)).py(px(11.)).rounded(px(16.)).bg(th.raised).when(more && shut, |d| d.cursor_pointer().soft(h).on_click(move |e, w, cx| turn(e, w, cx)))
                        .child(col().flex_1().min_w_0().gap(px(6.)).child(div().max_w(px(1000.)).child(body)).when(more, |d| d.child(div().id(("memo-more", i)).control(format!("{} of {}", if shut { "Show all" } else { "Show less" }, m.from)).text_size(px(12.)).text_color(th.text_3).when(!shut, |d| d.cursor_pointer().on_click(move |e, w, cx| { cx.stop_propagation(); t2(e, w, cx) })).child(crate::lang::literal(if shut { "Show all" } else { "Show less" })))))
                        .child(mono(time, 11., cx).flex_none().pt(px(2.)).text_color(th.text_3)));
                motion::rise(memo, ("memo", key * 10_000 + i), 8., 20 * i.min(12) as u64, cx)
            }).collect::<Vec<_>>();
            div().id("conversation").size_full().overflow_y_scroll().child(col().px(px(28.)).py(px(20.)).gap(px(4.)).children(list)).into_any_element()
        };
        div().flex().size_full().min_h_0().child(left).child(div().flex_1().min_w_0().h_full().child(right)).into_any_element()
    }
    pub fn team_tab(&self) -> bool { self.tab != 1 }
}
impl Render for Overview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        motion::layer_clear("overview"); let me = cx.entity().downgrade(); let tab = self.tab; let body = match tab { 0 => self.team(window, cx), 1 => self.tasks(cx), _ => self.messages(window, cx) };
        col().size_full().child(section_tabs("overview-tab", &["Team", "Tasks", "Messages"], tab, move |i, _, cx| { let _ = me.update(cx, |s, cx| { s.tab = i; if i != 0 { s.screens.clear(); } if i == 1 { s.store.update(cx, |s, cx| s.load_page("tasks:list", cx)); } s.store.update(cx, |_, cx| cx.notify()); cx.notify(); }); }, cx))
            .child(motion::rise(div().flex_1().min_h_0().child(body), ("overview-in", tab), 8., 0, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn the_wall_fills_its_room() { assert_eq!(wall(5, 2110., 1235.), 2); assert_eq!(wall(5, 990., 735.), 3); assert_eq!(wall(1, 990., 735.), 1); assert_eq!(wall(2, 2110., 1235.), 1); assert_eq!(wall(3, 500., 900.), 3); }
    #[::core::prelude::v1::test] fn times_on_the_board() { assert_eq!(elapsed(-4), "0s"); assert_eq!(elapsed(59), "59s"); assert_eq!(elapsed(125), "2m 05s"); assert_eq!(elapsed(3 * 3600 + 240), "3h 04m"); assert_eq!(elapsed(90_000), "1d 1h"); }
    #[::core::prelude::v1::test] fn a_report_is_told_in_a_line() {
        assert_eq!(gist("## Done\n\n- **Cart** works\n- `Layout.tsx` fixed.\n\n| a | b |\n|---|---|\n```\nlet x;\n```\nAll green"), "Done · Cart works · Layout.tsx fixed. All green"); assert_eq!(gist("```\nonly code\n```"), "``` only code ```");
        assert!(long(&"a".repeat(241)) && long("a\nb\nc\nd") && !long("Tests pass."));
    }
    #[::core::prelude::v1::test] fn both_directions_are_one_thread() { assert_eq!(pair("writer", "boss"), pair("boss", "writer")); }
}
