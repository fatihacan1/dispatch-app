//! The automations: what ran, what runs now and what comes next, in the order of the day, and the form for a new one.
use super::{kit::*, overlay::{Ask, Confirm, scrim, select}};
use crate::{back::schedules::{next_run, parse_at, parse_every}, lang::{literal, turkish}, model::Store, motion::{self, Soft as _}, pic::img, theme::t};
use gpui_kit::{component::input::{Input, InputState, Textarea, TextareaState}, prelude::FluentBuilder as _, *};
use serde_json::{Value, json};
use std::{rc::Rc, time::Duration};

const DAY: i64 = 86_400_000;
const EVERY: [(&str, &str); 6] = [("30m", "Every 30 minutes"), ("1h", "Every hour"), ("6h", "Every 6 hours"), ("1d", "Every day"), ("1w", "Every week"), ("", "Once")];
/// Name, task, how often, at.
const PRESETS: [(&str, &str, &str, &str); 3] = [
    ("Morning summary", "Summarise what changed in this project since yesterday: commits, open problems, and what you suggest doing next. Keep it short.", "1d", "09:00"),
    ("Nightly tests", "Run the test suite. If anything fails, find the cause and report it with the failing output. Do not change code.", "1d", "02:00"),
    ("Weekly dependency check", "Check the project's dependencies for updates and known security advisories. Report what to update and the risk of each.", "1w", "10:00"),
];

fn g(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
fn n(v: &Value, k: &str) -> i64 { v[k].as_i64().or_else(|| v[k].as_f64().map(|f| f as i64)).unwrap_or(0) }
fn say(en: &str, tr: &str) -> String { if turkish() { tr } else { en }.to_string() }
fn zoned(ms: i64) -> jiff::Zoned { jiff::Timestamp::from_millisecond(ms).unwrap_or_default().to_zoned(jiff::tz::TimeZone::system()) }
fn clock(ms: i64) -> String { zoned(ms).strftime("%H:%M").to_string() }
/// Whole days from today: 0 today, -1 yesterday, 1 tomorrow.
fn days(ms: i64, now: i64) -> i64 { zoned(now).date().until(zoned(ms).date()).map(|s| i64::from(s.get_days())).unwrap_or(0) }
fn weekday(ms: i64, long: bool) -> &'static str {
    let i = zoned(ms).weekday().to_monday_zero_offset() as usize;
    match (turkish(), long) { (false, false) => ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][i], (false, true) => ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][i], (true, false) => ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"][i], (true, true) => ["Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi", "Pazar"][i] }
}
fn date(ms: i64) -> String { let z = zoned(ms); let m = z.month() as usize - 1; let names = if turkish() { ["Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara"] } else { ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"] }; format!("{} {}", z.day(), names[m]) }
/// The day in short: today, yesterday, tomorrow, a weekday within the week, else a date.
fn day(ms: i64, now: i64) -> String { match days(ms, now) { 0 => say("Today", "Bugün"), -1 => say("Yesterday", "Dün"), 1 => say("Tomorrow", "Yarın"), -6..=6 => weekday(ms, false).into(), _ => date(ms) } }
/// How long something took or is away: 40 s, 24 min, 2 h 14 min, 3 days.
fn long(ms: i64) -> String {
    let s = ms.max(0) / 1000; let m = s / 60; let (h, d) = (m / 60, m / 1440);
    if m < 1 { say(&format!("{s} s"), &format!("{s} sn")) } else if h < 1 { say(&format!("{m} min"), &format!("{m} dk")) }
    else if d < 1 { let r = m % 60; if r == 0 || h > 5 { say(&format!("{h} h"), &format!("{h} sa")) } else { say(&format!("{h} h {r} min"), &format!("{h} sa {r} dk")) } }
    else { say(&format!("{d} {}", if d == 1 { "day" } else { "days" }), &format!("{d} gün")) }
}
fn until(ms: i64, now: i64) -> String { if ms <= now { return say("any moment", "birazdan") } let l = long(ms - now); say(&format!("in {l}"), &format!("{l} sonra")) }
/// How often, in words.
fn often(s: &Value) -> String {
    let (e, once) = (n(s, "every"), n(s, "once")); if once != 0 { return say("once", "bir kez") } let next = n(s, "next");
    if e == 7 * DAY && next > 0 { let w = weekday(next, true); return say(&format!("every {w}"), &format!("her {w}")) }
    let (k, en, tr) = [(7 * DAY, "week", "hafta"), (DAY, "day", "gün"), (3_600_000, "hour", "saat"), (60_000, "minute", "dakika")].into_iter().find(|u| e > 0 && e % u.0 == 0).map(|u| (e / u.0, u.1, u.2)).unwrap_or((1, "day", "gün"));
    if k == 1 { say(&format!("every {en}"), &format!("her {tr}")) } else { say(&format!("every {k} {en}s"), &format!("{k} {tr}da bir")) }
}
fn upper(s: String) -> String { let mut c = s.chars(); match c.next() { Some('i') if turkish() => format!("İ{}", c.as_str()), Some(f) => f.to_uppercase().collect::<String>() + c.as_str(), None => s } }

#[derive(Clone, Copy, PartialEq, Debug)] enum State { Done, Failed, Running, Sent, Ahead, Asks, Off }
/// Runs of older versions only say that the task was sent.
fn state(run: &Value) -> State { match run["state"].as_str() { Some("done") => State::Done, Some("failed") => State::Failed, Some("running") => State::Running, _ => { let x = g(run, "text"); if x.starts_with("Failed") || x.starts_with("Skipped") { State::Failed } else { State::Sent } } } }
/// One line of the list. at: when; run: the run it stands for, none for what is still to come.
struct Line { s: Value, at: i64, state: State, run: Option<Value> }
#[derive(Default)] struct Board { asks: Vec<Line>, past: Vec<Line>, today: Vec<Line>, tomorrow: Vec<Line>, later: Vec<Line>, off: Vec<Line> }
impl Board {
    fn count(&self, st: State) -> usize { self.past.iter().chain(&self.today).filter(|l| l.state == st).count() }
    fn next(&self) -> Option<&Line> { self.today.iter().chain(&self.tomorrow).chain(&self.later).find(|l| l.state == State::Ahead) }
}
/// Sorts the schedules into the day.
fn board(list: &[Value], now: i64) -> Board {
    let mut b = Board::default();
    for s in list {
        let line = |at: i64, state: State, run: Option<Value>| Line { s: s.clone(), at, state, run }; let status = g(s, "status"); let next = n(s, "next");
        if status == "pending" { b.asks.push(line(next, State::Asks, None)); continue }
        let last = s["history"].get(0).cloned(); let mut shown = false;
        if let Some(r) = last { let (at, st) = (n(&r, "t"), state(&r)); if st == State::Failed { shown = true; b.asks.push(line(at, st, Some(r))); } else if days(at, now) == 0 || st == State::Running { shown = true; b.past.push(line(at, st, Some(r))); } }
        if status == "active" && next > 0 { let l = line(next, State::Ahead, None); match days(next, now) { ..=0 => b.today.push(l), 1 => b.tomorrow.push(l), _ => b.later.push(l) } }
        else if status == "paused" || !shown { b.off.push(line(if status == "paused" { next } else { n(s, "last") }, State::Off, None)); }
    }
    for l in [&mut b.asks, &mut b.past, &mut b.today, &mut b.tomorrow, &mut b.later, &mut b.off] { l.sort_by_key(|x| x.at); } b
}
/// The sign of a state: a tick, a cross, a turning ring, an empty ring.
fn sign(st: State, cx: &App) -> AnyElement {
    let th = t(cx); let disc = |c: Hsla, ic: &str| row().size(px(18.)).flex_none().justify_center().rounded_full().bg(c).child(icon(ic, 13., black())).into_any_element();
    match st {
        State::Done => disc(th.working, "check"), State::Failed => disc(th.danger, "x"),
        State::Asks => row().size(px(18.)).flex_none().justify_center().rounded_full().bg(th.waiting).text_color(black()).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("!").into_any_element(),
        State::Running => motion::ring("auto-ring", 18., th.text).into_any_element(), State::Off => row().size(px(18.)).flex_none().justify_center().child(icon("pause-full", 15., th.text_3)).into_any_element(),
        State::Ahead | State::Sent => div().size(px(18.)).flex_none().rounded_full().border_2().border_color(th.text_3).into_any_element(),
    }
}

pub struct Automations { store: Entity<Store>, title: Entity<InputState>, task: Entity<TextareaState>, at: Entity<InputState>, date: Entity<InputState>, to: String, every: String, sel: Option<String>, /// The form is open; with an id it changes that one.
    form: Option<Option<String>>, _subs: Vec<Subscription>, _tick: Task<()> }
pub struct Closed;
impl EventEmitter<Closed> for Automations {}
impl EventEmitter<Ask> for Automations {}

impl Automations {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        store.update(cx, |s, cx| s.load_page("schedules:list", cx));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder(literal("Morning summary")));
        let task = cx.new(|cx| TextareaState::new(window, cx).auto_grow(9, 12).placeholder(literal("What the agent gets each time, as you would write it in chat.")));
        let at = cx.new(|cx| InputState::new(window, cx).default_value("09:00")); let date = cx.new(|cx| InputState::new(window, cx).placeholder("2026-12-31 09:00"));
        let subs = vec![cx.observe(&store, |_, _, cx| cx.notify()), cx.observe(&title, |_, _, cx| cx.notify()), cx.observe(&task, |_, _, cx| cx.notify()), cx.observe(&at, |_, _, cx| cx.notify()), cx.observe(&date, |_, _, cx| cx.notify())];
        // The minutes on the page go on while it is open.
        let tick = cx.spawn(async move |this, cx| loop { cx.background_executor().timer(Duration::from_secs(15)).await; if this.update(cx, |_, cx| cx.notify()).is_err() { break } });
        Self { store, title, task, at, date, to: "boss".into(), every: "1d".into(), sel: None, form: None, _subs: subs, _tick: tick }
    }
    fn list(&self, cx: &App) -> Vec<Value> { self.store.read(cx).pages.get("schedules:list").and_then(|r| r.as_ref().ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default() }
    fn run(&self, channel: &'static str, args: Value, cx: &mut Context<Self>) { self.store.update(cx, |s, cx| s.call(channel, args, cx, |s, _, cx| s.load_page("schedules:list", cx))); }
    fn fill(&mut self, title: &str, task: &str, every: &str, at: &str, window: &mut Window, cx: &mut Context<Self>) {
        let once = every.is_empty(); self.every = every.into(); self.title.update(cx, |i, cx| i.set_value(title.to_string(), window, cx)); self.task.update(cx, |i, cx| i.set_value(task.to_string(), window, cx));
        let field = if once { &self.date } else { &self.at }; field.update(cx, |i, cx| i.set_value(at.to_string(), window, cx)); cx.notify();
    }
    fn fresh(&mut self, window: &mut Window, cx: &mut Context<Self>) { self.to = "boss".into(); self.fill("", "", "1d", "09:00", window, cx); self.form = Some(None); self.title.update(cx, |i, cx| i.focus(window, cx)); }
    fn edit(&mut self, s: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let (e, once) = (n(s, "every"), n(s, "once")); let every = if once != 0 { String::new() } else { [(7 * DAY, "w"), (DAY, "d"), (3_600_000, "h"), (60_000, "m")].iter().find(|u| e > 0 && e % u.0 == 0).map(|u| format!("{}{}", e / u.0, u.1)).unwrap_or_else(|| "1d".into()) };
        let at = if once != 0 { zoned(once).strftime("%Y-%m-%d %H:%M").to_string() } else { g(s, "time") }; self.to = g(s, "to"); self.fill(&g(s, "title"), &g(s, "task"), &every, &at, window, cx); self.form = Some(Some(g(s, "id")));
    }
    /// What the form says, as the core wants it; and when it would run first, or why it cannot.
    fn typed(&self, cx: &App) -> (Value, Result<i64, String>) {
        let v = |e: &Entity<InputState>| e.read(cx).value().trim().to_string(); let once = self.every.is_empty(); let at = if once { v(&self.date) } else { v(&self.at) }; let (title, task) = (v(&self.title), self.task.read(cx).value().trim().to_string());
        let first = || -> Result<i64, String> {
            let wrong = || if once { say("Write the day and time as 2026-12-31 09:00", "Gün ve saati 2026-12-31 09:00 gibi yaz") } else { say("Write the time as 09:00", "Saati 09:00 gibi yaz") }; if once && at.is_empty() { return Err(wrong()) }
            let a = parse_at(&at).map_err(|_| wrong())?; if a["once"].is_number() != once && !at.is_empty() { return Err(wrong()) } let now = jiff::Timestamp::now().as_millisecond();
            next_run(&json!({ "every": parse_every(&self.every).unwrap_or(0), "time": a["time"].as_str().unwrap_or(""), "once": a["once"].as_i64().unwrap_or(0) }), now).ok_or_else(|| say("That time is already past", "Bu zaman geçti"))
        }();
        (json!({ "title": title, "task": task, "to": self.to, "every": self.every, "at": at }), first)
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let (mut v, first) = self.typed(cx); if first.is_err() || v["task"] == "" || v["title"] == "" { return }
        match self.form.take().flatten() { Some(id) => { let why = self.list(cx).iter().find(|s| g(s, "id") == id).map(|s| g(s, "why")).unwrap_or_default(); v["why"] = why.into(); self.sel = Some(id.clone()); self.run("schedules:edit", json!([id, v]), cx) } None => { v["why"] = "".into(); self.run("schedules:add", json!([v]), cx) } } cx.notify();
    }
    fn delete(&self, s: &Value, cx: &mut Context<Self>) {
        let (id, me) = (g(s, "id"), cx.entity().downgrade()); let title = g(s, "title");
        cx.emit(Ask::Confirm(Confirm { title: say(&format!("Delete \"{title}\"?"), &format!("\"{title}\" silinsin mi?")), text: "It will not run again.".into(), button: "Delete", danger: true, act: Rc::new(move |_, _, cx| { let id = id.clone(); let _ = me.update(cx, |s, cx| { s.sel = None; s.run("schedules:remove", json!([id]), cx); }); }) }));
    }
    fn act(&self, id: String, label: &'static str, main: bool, channel: &'static str, args: Value, cx: &mut Context<Self>) -> Press {
        quiet(id, label, main, cx).on_click(cx.listener(move |s, _, _, cx| { cx.stop_propagation(); s.run(channel, args.clone(), cx); }))
    }
    fn line(&self, key: &str, i: usize, l: &Line, now: i64, chosen: &str, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let id = g(&l.s, "id"); let to = l.run.as_ref().map(|r| g(r, "to")).filter(|x| !x.is_empty()).unwrap_or_else(|| g(&l.s, "to")); let every = often(&l.s); let mut end = row().flex_none().gap(px(6.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM);
        let took = l.run.as_ref().filter(|r| n(r, "end") > 0).map(|r| long(n(r, "end") - n(r, "t")));
        let (sub, late) = match l.state {
            State::Done => (took.map(|x| say(&format!("{to}, took {x}"), &format!("{to}, {x} sürdü"))).unwrap_or(to), true), State::Sent => (format!("{to}, {every}"), true),
            State::Failed => { let x = l.run.as_ref().map(|r| g(r, "text")).unwrap_or_default(); (tr(x.strip_prefix("Failed: ").unwrap_or(&x).to_string()).to_string(), false) }
            State::Asks => { let (by, at) = (g(&l.s, "by"), g(&l.s, "time")); let at = if at.is_empty() { String::new() } else { say(&format!(" at {at}"), &format!(" {at}")) }; (say(&format!("{by} wants to run this {every}{at}"), &format!("{by} bunu çalıştırmak istiyor: {every}{at}")), false) }
            State::Off => (format!("{to}, {every}"), true), _ => (format!("{to}, {every}"), false),
        };
        let soon = days(l.at, now).abs() <= 1; let when = if l.state == State::Off && g(&l.s, "status") != "paused" || !soon || (l.state == State::Failed && days(l.at, now) != 0) { if days(l.at, now) == -1 { weekday(l.at, false).into() } else { day(l.at, now) } } else { clock(l.at) };
        end = match l.state {
            State::Done => end.text_color(th.working).child(tr("Done")), State::Sent => end.text_color(th.text_2).child(tr("Sent")), State::Running => end.child(say(&format!("Running, {}", long(now - l.at)), &format!("Çalışıyor, {}", long(now - l.at)))),
            State::Ahead => { let far = days(l.at, now) > 1; end.text_color(th.text_2).child(if far { clock(l.at) } else { until(l.at, now) }) }
            State::Off => end.text_color(th.text_2).child(tr(if g(&l.s, "status") == "paused" { "Paused" } else { "Finished" })),
            State::Failed => end.child(self.act(format!("auto-again-{id}"), "Run again", false, "schedules:run-now", json!([id]), cx)),
            State::Asks => end.child(refuse(SharedString::from(format!("auto-no-{id}")), "Decline", false, cx).h(px(30.)).px(px(14.)).on_click({ let s2 = l.s.clone(); cx.listener(move |s, _, _, cx| { cx.stop_propagation(); s.run("schedules:remove", json!([s2["id"]]), cx); }) })).child(self.act(format!("auto-yes-{id}"), "Approve", true, "schedules:status", json!([id, "active"]), cx)),
        };
        let h = th.hover; let on = chosen == format!("{key}{id}") ; let pick = id.clone();
        let r = row().id((SharedString::from(format!("auto-{key}")), i)).control(g(&l.s, "title")).h(px(48.)).flex_none().px(px(12.)).gap(px(14.)).rounded(px(12.)).cursor_pointer().when(on, |d| d.bg(th.selected)).when(!on, |d| d.soft(h))
            .child(display(when, 25., cx).w(px(64.)).flex_none().when(late, |d| d.text_color(th.text_3))).child(sign(l.state, cx))
            .child(col().flex_1().min_w_0().child(div().truncate().text_size(px(14.)).line_height(relative(1.3)).font_weight(FontWeight::MEDIUM).child(g(&l.s, "title"))).child(div().truncate().text_size(px(12.)).line_height(relative(1.3)).text_color(th.text_2).child(sub))).child(end)
            .on_click(cx.listener(move |s, _, _, cx| { s.sel = Some(pick.clone()); cx.notify(); }));
        r.into_any_element()
    }
    fn detail(&self, s: &Value, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let now = jiff::Timestamp::now().as_millisecond(); let (id, status) = (g(s, "id"), g(s, "status")); let runs = s["history"].as_array().cloned().unwrap_or_default(); let known = runs.iter().filter(|r| matches!(state(r), State::Done | State::Failed)).count(); let done = runs.iter().filter(|r| state(r) == State::Done).count();
        let mut buttons = row().flex_none().gap(px(8.)); let again = status != "done" || runs.first().is_some_and(|r| state(r) == State::Failed);
        if status == "pending" { buttons = buttons.child(self.act("auto-approve".into(), "Approve", true, "schedules:status", json!([id, "active"]), cx)); } else if again { buttons = buttons.child(self.act("auto-run".into(), "Run now", true, "schedules:run-now", json!([id]), cx)); }
        if status == "active" { buttons = buttons.child(self.act("auto-pause".into(), "Pause", false, "schedules:status", json!([id, "paused"]), cx)); } if status == "paused" { buttons = buttons.child(self.act("auto-resume".into(), "Resume", false, "schedules:status", json!([id, "active"]), cx)); }
        let (s1, s2) = (s.clone(), s.clone()); let buttons = buttons.child(quiet("auto-edit".into(), "Edit", false, cx).on_click(cx.listener(move |s, _, w, cx| s.edit(&s1, w, cx)))).child(div().flex_1())
            .child(round("auto-del", "trash", "Delete", cx).on_click(cx.listener(move |s, _, _, cx| s.delete(&s2, cx))));
        let at = g(s, "time"); let every = upper(often(s)); let once = n(s, "once"); let (to, when) = (g(s, "to"), if once != 0 { format!("{} {}", day(once, now), clock(once)) } else if at.is_empty() { every } else { say(&format!("{every} at {at}"), &format!("{every} {at}")) });
        let lines = runs.iter().map(|r| { let st = state(r); let (a, z) = (n(r, "t"), n(r, "end")); let note = match st { State::Done => long(z - a), State::Running => tr("Running").to_string(), State::Sent => tr("Sent").to_string(), _ => { let x = g(r, "text"); tr(x.strip_prefix("Failed: ").unwrap_or(&x).to_string()).to_string() } };
            row().flex_none().h(px(31.)).gap(px(10.)).child(sign(st, cx)).child(div().flex_none().font_weight(FontWeight::MEDIUM).child(format!("{} {}", day(a, now), clock(a)))).child(div().flex_1().min_w_0().truncate().text_right().text_color(th.text_2).child(note)) }).collect::<Vec<_>>();
        let why = Some(g(s, "why")).filter(|w| !w.is_empty() && w != "undefined" && w != "null");
        col().size_full().p(px(20.)).rounded(px(18.)).bg(th.raised).text_size(px(13.)).child(display(g(s, "title"), 26., cx).flex_none())
            .child(div().flex_none().mt(px(6.)).text_color(th.text_2).child(say(&format!("{when}, for {to}"), &format!("{when}, {to} için"))))
            .child(col().id("auto-detail").flex_1().min_h_0().overflow_y_scroll().mt(px(14.)).child(div().flex_none().p(px(14.)).rounded(px(12.)).bg(th.surface).text_size(px(13.5)).line_height(relative(1.5)).child(g(s, "task")))
                .children(why.map(|w| div().flex_none().mt(px(12.)).text_color(th.text_2).line_height(relative(1.5)).child(w)))
                .child(row().flex_none().mt(px(20.)).mb(px(6.)).child(display("Last runs", 17., cx)).child(div().flex_1()).when(known > 0, |d| d.child(div().text_color(th.text_2).child(say(&format!("{done} of {known} done"), &format!("{known} çalışmanın {done} tanesi bitti"))))))
                .when(lines.is_empty(), |d| d.child(div().flex_none().text_color(th.text_2).child(tr("It has not run yet.")))).children(lines))
            .child(buttons.pt(px(14.))).into_any_element()
    }
    fn day_view(&self, list: &[Value], cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let now = jiff::Timestamp::now().as_millisecond(); let b = board(list, now);
        // What is shown on the right: the chosen one, else what needs the user, else what ran last or comes next.
        let first = b.asks.first().or(b.past.last()).or(b.next()).or(b.off.first()).map(|l| g(&l.s, "id")); let sel = self.sel.clone().filter(|id| list.iter().any(|s| g(s, "id") == *id)).or(first); let current = sel.as_ref().and_then(|id| list.iter().find(|s| g(s, "id") == *id)).cloned();
        // An automation can stand in the list twice (it ran, and it comes again): only its first line is marked.
        let mark = sel.map(|id| [("asks", &b.asks), ("past", &b.past), ("today", &b.today), ("tomorrow", &b.tomorrow), ("later", &b.later), ("off", &b.off)].into_iter().find(|(_, l)| l.iter().any(|x| g(&x.s, "id") == id)).map(|(k, _)| format!("{k}{id}")).unwrap_or_default()).unwrap_or_default();
        let mut rows: Vec<AnyElement> = vec![]; let head = |name: &'static str, cx: &App| display(name, 17., cx).flex_none().px(px(12.)).mb(px(6.));
        let put = |key: &str, lines: &[Line], rows: &mut Vec<AnyElement>, cx: &mut Context<Self>| for (i, l) in lines.iter().enumerate() { rows.push(self.line(key, i, l, now, &mark, cx)); };
        let gap = |rows: &Vec<AnyElement>| px(if rows.is_empty() { 0. } else { 14. });
        if !b.asks.is_empty() { rows.push(head("Needs you", cx).into_any_element()); put("asks", &b.asks, &mut rows, cx); }
        if !b.past.is_empty() || !b.today.is_empty() {
            let (done, runs, left) = (b.count(State::Done), b.count(State::Running), b.today.len()); let mut words = vec![]; if done > 0 { words.push(say(&format!("{done} done"), &format!("{done} bitti"))); } if runs > 0 { words.push(say(&format!("{runs} running"), &format!("{runs} çalışıyor"))); } if left > 0 { words.push(say(&format!("{left} to go"), &format!("{left} sırada"))); }
            rows.push(row().flex_none().mt(gap(&rows)).child(head("Today", cx)).child(div().flex_1()).child(div().px(px(12.)).mb(px(6.)).text_size(px(12.5)).text_color(th.text_2).child(words.join(", "))).into_any_element()); put("past", &b.past, &mut rows, cx);
            let red = th.cards.get(2).copied().unwrap_or(th.danger);
            rows.push(row().flex_none().h(px(22.)).px(px(12.)).gap(px(14.)).child(display(clock(now), 15., cx).w(px(64.)).flex_none().text_color(red)).child(div().flex_1().h(px(1.)).bg(red)).into_any_element()); put("today", &b.today, &mut rows, cx);
        }
        for (name, key, lines) in [("Tomorrow", "tomorrow", &b.tomorrow), ("Later", "later", &b.later), ("Off", "off", &b.off)] { if lines.is_empty() { continue } rows.push(head(name, cx).mt(gap(&rows)).when(key == "off", |d| d.text_color(th.text_3)).into_any_element()); put(key, lines, &mut rows, cx); }
        row().items_stretch().flex_1().min_h_0().child(div().id("auto-list").flex_1().min_w_0().h_full().overflow_y_scroll().child(col().px(px(14.)).pt(px(16.)).pb(px(16.)).children(rows)))
            .when_some(current, |d, s| d.child(div().w(relative(0.4)).flex_none().h_full().pt(px(16.)).pr(px(16.)).pb(px(16.)).child(self.detail(&s, cx)))).into_any_element()
    }
    fn form_view(&self, agents: Vec<String>, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let now = jiff::Timestamp::now().as_millisecond(); let once = self.every.is_empty(); let (typed, first) = self.typed(cx); let filled = typed["title"] != "" && typed["task"] != ""; let ready = filled && first.is_ok(); let editing = matches!(self.form, Some(Some(_))); let h = th.hover;
        let label = |x: &'static str| div().flex_none().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(th.text_2).child(tr(x)); let field = || div().flex_none().px(px(6.)).py(px(1.)).rounded(px(12.)).bg(th.bg).border_1().border_color(th.line_strong);
        let presets = PRESETS.iter().enumerate().map(|(i, p)| { let on = typed["task"] == p.1; col().id(("auto-preset", i)).control(p.0).flex_none().h(px(52.)).justify_center().px(px(12.)).rounded(px(12.)).cursor_pointer().when(on, |d| d.bg(th.selected)).when(!on, |d| d.soft(h)).child(div().truncate().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(tr(p.0))).child(div().text_size(px(12.)).text_color(th.text_2).child(match (p.2, turkish()) { ("1w", false) => format!("Every week at {}", p.3), ("1w", true) => format!("Her hafta {}", p.3), (_, false) => format!("Every day at {}", p.3), _ => format!("Her gün {}", p.3) }))
            .on_click(cx.listener(move |s, _, w, cx| s.fill(&tr(p.0), &tr(p.1), p.2, p.3, w, cx))) }).collect::<Vec<_>>();
        let mut names = agents; for x in ["boss", self.to.as_str()] { if !names.iter().any(|a| a == x) { names.push(x.into()); } } let mut every: Vec<(String, String)> = EVERY.iter().map(|e| (e.0.into(), e.1.into())).collect(); if !every.iter().any(|e| e.0 == self.every) { every.insert(0, (self.every.clone(), upper(often(&json!({ "every": parse_every(&self.every).unwrap_or(DAY) }))))); }
        let to = select("auto-to", "Agent", self.to.clone(), names.into_iter().map(|a| (a.clone(), a)).collect(), None, |s: &mut Self, v, _, cx| { s.to = v; cx.notify(); }, cx); let every = select("auto-every", "Repeat", self.every.clone(), every, None, |s: &mut Self, v, _, cx| { s.every = v; cx.notify(); }, cx);
        let (note, bad) = match &first { Ok(at) => (match days(*at, now) { 0 => say(&format!("First run today at {}, if Dispatch is open", clock(*at)), &format!("İlk çalışma bugün {}, Dispatch açıksa", clock(*at))), 1 => say(&format!("First run tomorrow at {}, if Dispatch is open", clock(*at)), &format!("İlk çalışma yarın {}, Dispatch açıksa", clock(*at))), _ => say(&format!("First run on {} at {}, if Dispatch is open", date(*at), clock(*at)), &format!("İlk çalışma {} {}, Dispatch açıksa", date(*at), clock(*at))) }, false), Err(e) => (e.clone(), true) };
        row().items_stretch().flex_1().min_h_0().child(col().w(px(330.)).flex_none().px(px(14.)).pt(px(20.)).child(display("Ready-made", 17., cx).px(px(12.)).mb(px(6.))).children(presets))
            .child(col().id("auto-form").flex_1().min_w_0().h_full().overflow_y_scroll().pt(px(20.)).pb(px(20.)).pl(px(12.)).pr(px(26.)).gap(px(7.))
                .child(label("Name")).child(field().child(Input::new(&self.title).appearance(false).bordered(false))).child(label("What should the agent do?").mt(px(11.))).child(field().child(Textarea::new(&self.task).appearance(false).bordered(false)))
                .child(row().flex_none().mt(px(11.)).items_start().gap(px(12.)).child(col().flex_1().gap(px(7.)).child(label("Agent")).child(to)).child(col().flex_1().gap(px(7.)).child(label("Repeat")).child(every)).child(col().w(px(if once { 200. } else { 130. })).gap(px(7.)).child(label("Time")).child(field().when(bad, |d| d.border_color(th.danger)).child(Input::new(if once { &self.date } else { &self.at }).appearance(false).bordered(false)))))
                .child(row().flex_none().mt(px(14.)).gap(px(10.)).child(div().flex_1().min_w_0().text_size(px(13.)).text_color(if bad && filled { th.danger } else { th.text_2 }).child(note)).child(quiet("auto-cancel".into(), "Cancel", false, cx).on_click(cx.listener(|s, _, _, cx| { s.form = None; cx.notify(); })))
                    .child(button("auto-create", if editing { "Save" } else { "Create" }, true, !ready, cx).on_click(cx.listener(|s, _, _, cx| s.save(cx)))))
                .child(div().flex_none().mt(px(8.)).text_size(px(11.5)).line_height(relative(1.5)).text_color(th.text_3).child(literal("Runs with nobody at the keyboard. Some providers expect an API key for that instead of a personal subscription.")))).into_any_element()
    }
}
/// A button that is filled: white for the main one, grey for the others.
fn quiet(id: String, label: &'static str, main: bool, cx: &App) -> Press {
    let th = t(cx); let d = row().id(SharedString::from(id)).control(label).h(px(34.)).px(px(15.)).flex_none().justify_center().rounded_full().cursor_pointer().text_size(px(13.)).font_weight(FontWeight::MEDIUM);
    let d = if main { d.bg(th.primary).text_color(th.on_primary).feel(black().opacity(0.14), black().opacity(0.16)) } else { d.bg(white().opacity(0.1)).text_color(th.text).feel(white().opacity(0.09), white().opacity(0.12)) }; d.child(tr(label))
}
impl Render for Automations {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let list = self.list(cx); let agents: Vec<String> = self.store.read(cx).agents.iter().map(|a| a.name.clone()).collect(); let now = jiff::Timestamp::now().as_millisecond(); let soft = Hsla::from(rgb(0xc9c5ba)); let r = px(th.shape.lg - 1.);
        // With nothing planned yet the form is the page.
        let form = self.form.is_some() || list.is_empty(); let name = if !form { "Automations" } else if matches!(self.form, Some(Some(_))) { "Edit automation" } else { "New automation" };
        let b = board(&list, now); let words = row().flex_none().gap(px(4.)).text_size(px(14.)).text_color(soft).map(|d| match b.next().filter(|_| !form) {
            Some(l) => { let (title, at) = (div().font_weight(FontWeight::SEMIBOLD).text_color(th.text).child(g(&l.s, "title")), clock(l.at)); let near = until(l.at, now); let when = match days(l.at, now) { ..=0 => String::new(), 1 => say("tomorrow ", "yarın "), _ => format!("{} ", day(l.at, now)) }; if turkish() { d.child("Sıradaki:").child(title).child(format!("{when}{at}, {near}")) } else { d.child("Next is").child(title).child(format!("{when}at {at}, {near}")) } }
            None if form => d.child(tr("Give an agent a task that repeats, or runs once at a set time")), None => d.child(tr("Nothing is planned")) });
        let band = div().relative().flex_none().h(px(140.)).rounded_t(r).bg(rgb(0x1b1e1c)).overflow_hidden().child(img("automations.jpg").absolute().right_0().top_0().w(px(640.)).h(px(140.)).object_fit(ObjectFit::Fill).rounded_tr(r))
            // It runs out into the window; the corner of the cross is darker, so that it needs no ground of its own.
            .child(div().absolute().left_0().right_0().bottom_0().h(px(100.)).bg(linear_gradient(180., linear_color_stop(th.surface.opacity(0.), 0.), linear_color_stop(th.surface, 0.96))))
            .child(div().absolute().right_0().top_0().bottom_0().w(px(170.)).bg(linear_gradient(90., linear_color_stop(th.surface.opacity(0.), 0.), linear_color_stop(th.surface.opacity(0.85), 1.))))
            .child(col().absolute().inset_0().px(px(26.)).py(px(22.)).justify_between().child(row().gap(px(18.)).child(display(name, 26., cx)).when(!form, |d| d.child(row().id("auto-new").control("New automation").h(px(34.)).px(px(15.)).gap(px(8.)).flex_none().rounded_full().cursor_pointer().bg(th.primary).text_color(th.on_primary).text_size(px(13.)).font_weight(FontWeight::MEDIUM).feel(black().opacity(0.14), black().opacity(0.16)).child(icon("plus", 14., th.on_primary)).child(tr("New automation")).on_click(cx.listener(|s, _, w, cx| s.fresh(w, cx))))).child(div().flex_1())
                .child(round("auto-close", "x", "Close automations", cx).on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))))).child(words));
        let body = if form { self.form_view(agents, cx) } else { self.day_view(&list, cx) };
        let card = col().w(px(1200.)).max_w(relative(0.94)).h(px(760.)).max_h(relative(0.92)).rounded(px(th.shape.lg)).bg(th.surface).border_1().border_color(th.line_strong).shadow_lg().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(band).child(body);
        scrim("auto-scrim", 0.6).flex().items_center().justify_center().on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(Closed))).child(motion::rise(card, "auto-card", 16., 0, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(h: i8, m: i8, d: i64) -> i64 { zoned(jiff::Timestamp::now().as_millisecond()).date().at(h, m, 0, 0).to_zoned(jiff::tz::TimeZone::system()).unwrap().timestamp().as_millisecond() + d * DAY }
    #[::core::prelude::v1::test] fn the_day_says_what_is_done_what_runs_and_what_comes() {
        let now = at(15, 46, 0); let one = |id: &str, status: &str, next: i64, run: Value| json!({ "id": id, "status": status, "next": next, "last": 0, "every": DAY, "history": if run.is_null() { json!([]) } else { json!([run]) } });
        let b = board(&[one("done", "active", at(8, 0, 1), json!({ "t": at(8, 0, 0), "end": at(8, 24, 0), "state": "done" })), one("runs", "active", at(16, 40, 0), json!({ "t": at(15, 40, 0), "state": "running" })), one("broke", "active", at(14, 0, 3), json!({ "t": at(14, 0, 0), "state": "failed" })), one("asks", "pending", at(10, 0, 1), Value::Null), one("off", "paused", at(9, 0, 1), Value::Null), one("over", "done", 0, json!({ "t": at(8, 0, -2), "state": "done" })), one("old", "active", at(18, 0, 0), json!({ "t": at(18, 0, -1), "text": "Sent to boss" }))], now);
        let ids = |l: &[Line]| l.iter().map(|x| g(&x.s, "id")).collect::<Vec<_>>();
        assert_eq!(ids(&b.asks).len(), 2); assert_eq!(ids(&b.past), ["done", "runs"]); assert_eq!(ids(&b.today), ["runs", "old"]); assert_eq!(ids(&b.tomorrow), ["done"]); assert_eq!(ids(&b.later), ["broke"]); assert_eq!(ids(&b.off).len(), 2);
        assert_eq!((b.count(State::Done), b.count(State::Running)), (1, 1)); assert_eq!(b.next().map(|l| g(&l.s, "id")).as_deref(), Some("runs"));
    }
    #[::core::prelude::v1::test] fn times_read_like_words() { let now = at(15, 46, 0); assert_eq!(until(at(18, 0, 0), now), "in 2 h 14 min"); assert_eq!(long(24 * 60_000), "24 min"); assert_eq!(long(40_000), "40 s"); assert_eq!(day(now - DAY, now), "Yesterday"); assert_eq!(often(&json!({ "every": 7_200_000 })), "every 2 hours"); }
}
