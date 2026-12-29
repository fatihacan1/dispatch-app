//! Memory: what the boss remembers (entries, suggestions, activity, its index), and the scroll that asks before something is saved.
use crate::pic::img;
use super::{kit::*, overlay::{Ask, Confirm, select}};
use crate::{model::{Feed, Store}, motion::{self, Soft as _}, theme::t};
use gpui_kit::{component::input::{InputState, TextareaState}, prelude::FluentBuilder as _, *};
use serde_json::{Value, json};
use std::{rc::Rc, time::Duration};

fn g(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] { v[k].as_array().map(|a| a.as_slice()).unwrap_or(&[]) }
const SCOPES: [&str; 2] = ["project", "global"];
fn act(tool: &str) -> &str { match tool { "memory_search" => "Searched", "memory_open" => "Opened", "memory_overview" => "Read index", "create_entities" => "Created", "add_observations" => "Added facts", "update_entity" => "Updated", "create_relations" => "Linked", "delete_observations" => "Removed facts", "delete_entities" => "Deleted", "delete_relations" => "Unlinked", "proposed" => "Suggested", "rejected" => "Skipped", "undone" => "Undone", "memory_note_create" => "Created note", "memory_note_edit" => "Edited note", "memory_session_card" => "Session card", "memory_receipt" => "Recorded outcome", "memory_recap" => "Recap", "memory_task" => "Task", "memory_learn" => "Lesson", "memory_observation" => "Observation", "memory_triage" => "Triage", "memory_audit" => "Audit", "memory_compact" => "Compacted", x => x } }
pub fn when(x: &str) -> String { x.parse::<jiff::Timestamp>().map(|x| x.to_zoned(jiff::tz::TimeZone::system()).strftime("%b %-d, %H:%M").to_string()).unwrap_or_default() }

/// One line of a suggestion: whose entry, what is written, and whether it goes away.
#[derive(Debug, PartialEq)] pub struct Change { pub name: String, pub text: String, pub gone: bool }
/// Stored facts start with a date; people read them without it.
fn tidy(x: &str) -> String {
    let x = x.trim_start(); let y = x.strip_prefix('(').unwrap_or(x); let b = y.as_bytes(); let digits = |r: std::ops::Range<usize>| b.get(r).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    if !(digits(0..4) && b.get(4) == Some(&b'-') && digits(5..7) && b.get(7) == Some(&b'-') && digits(8..10)) { return x.into() }
    y[10..].trim_start_matches(|c: char| c != ':' && c != ')' && c != ' ' && c != ',').trim_start_matches([')', ' ', ':', ',', '-']).to_string()
}
pub fn changes(c: &Value) -> Vec<Change> {
    let a = &c["args"]; let gone = g(c, "tool").starts_with("delete"); let ch = |name: String, text: String, gone: bool| Change { name, text: tidy(&text), gone };
    let each = |l: &[Value], name: &str, facts: &str| l.iter().flat_map(|o| list(o, facts).iter().enumerate().map(|(i, x)| ch(if i == 0 { g(o, name) } else { String::new() }, x.as_str().unwrap_or("").into(), gone)).collect::<Vec<_>>()).collect::<Vec<_>>();
    let first = |v: Vec<String>| v.into_iter().find(|x| !x.is_empty()).unwrap_or_default();
    match g(c, "tool").as_str() {
        "create_entities" => list(a, "entities").iter().flat_map(|e| std::iter::once(ch(g(e, "name"), g(e, "summary"), false)).chain(list(e, "observations").iter().map(|o| ch(String::new(), o.as_str().unwrap_or("").into(), false))).collect::<Vec<_>>()).collect(),
        "add_observations" => each(list(a, "observations"), "entityName", "contents"), "delete_observations" => each(list(a, "deletions"), "entityName", "observations"),
        "update_entity" => { let mut p = vec![g(a, "summary")]; if !g(a, "entityType").is_empty() { p.push(format!("type: {}", g(a, "entityType"))); } if let Some(x) = a["pinned"].as_bool() { p.push(if x { "pinned" } else { "not pinned" }.into()); } p.retain(|x| !x.is_empty()); vec![ch(g(a, "name"), p.join(" · "), false)] }
        "delete_entities" => list(a, "entityNames").iter().map(|n| ch(n.as_str().unwrap_or("").into(), "whole entry".into(), true)).collect(),
        "create_relations" | "delete_relations" => list(a, "relations").iter().map(|r| ch(g(r, "from"), format!("{} {}", g(r, "relationType"), g(r, "to")), gone)).collect(),
        "memory_note_create" => vec![ch(g(a, "path"), first(vec![g(a, "content"), g(a, "body")]).chars().take(400).collect(), false)],
        "memory_note_edit" => if list(a, "edits").is_empty() { vec![ch(g(a, "path"), g(a, "content").chars().take(400).collect(), false)] } else { list(a, "edits").iter().enumerate().flat_map(|(i, e)| [ch(if i == 0 { g(a, "path") } else { String::new() }, g(e, "old"), true), ch(String::new(), g(e, "new"), false)]).collect() },
        "memory_session_card" => vec![ch(g(a, "label"), g(a, "body"), false)], "memory_receipt" => vec![ch(g(a, "project"), g(a, "summary"), false)], "memory_learn" => vec![ch(g(a, "title"), first(vec![g(a, "summary"), g(a, "body")]), false)],
        "memory_task" => vec![ch(first(vec![g(a, "title"), g(a, "id")]), if g(a, "action") == "update" { a["changes"].as_object().into_iter().flatten().map(|(k, v)| format!("{k}: {}", v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))).collect::<Vec<_>>().join(", ") } else { first(vec![g(a, "body"), g(a, "status")]) }, false)],
        "memory_observation" => { let mut v = vec![ch(g(a, "type"), g(a, "text"), false)]; if !g(a, "quote").is_empty() { v.push(ch(String::new(), format!("\"{}\"", g(a, "quote")), false)); } v }
        "memory_compact" => vec![ch(g(a, "file"), "old cards move to the archive, word for word".into(), false)], _ => vec![],
    }
}
fn change_lines(c: &Value, cx: &App) -> Div { let th = t(cx); col().gap(px(6.)).children(changes(c).into_iter().map(|l| col().gap(px(1.)).text_size(px(13.)).line_height(relative(1.45)).when(!l.name.is_empty(), |d| d.child(display(if l.name == "user" { "About you".into() } else { l.name.clone() }, 12., cx).text_color(th.text_3))).child(div().when(l.gone, |d| d.line_through().text_color(th.text_3)).child(l.text)))) }

/// The head of a suggestion: what it is and where it would be saved, on the solid colour of its kind.
fn place_head(c: &Value, big: bool, cx: &App) -> Div {
    let th = t(cx); let p = &c["place"]; let ink = th.card_ink; let kind = g(p, "kind"); let entry = !g(c, "tool").starts_with("memory_");
    // Memory has two colours of its own, by who sees it: mint for this project, pink for every project. The others belong to the vault's notes.
    let bg = match kind.as_str() { "gone" => th.danger, _ if entry => if g(p, "reach") == "all" { th.agents[4] } else { th.agents[3] }, "rule" => th.waiting, "user" => th.cards[3], "lesson" => th.cards[1], "log" => th.cards[4], _ => th.cards[0] };
    let all = g(p, "reach") == "all"; let path = g(p, "path"); let at = if p["vault"] == json!(true) { path } else { let store = tr(if all { "Global memory" } else { "Project memory" }); if path.is_empty() { store.to_string() } else { format!("{store} › {path}") } };
    let reach = match g(p, "reach").as_str() { "all" => tr("Every project sees it").to_string(), "other" => format!("{}: {}", tr("Another project"), g(p, "other")), _ => tr("Only this project").to_string() };
    col().gap(px(if big { 7. } else { 5. })).px(px(14.)).py(px(if big { 12. } else { 10. })).rounded(px(13.)).bg(bg).text_color(ink)
        .child(display(g(p, "what"), if big { 21. } else { 16. }, cx).when(big, |d| d.pr(px(46.))))
        .child(div().flex().items_start().gap(px(7.)).child(div().mt(px(2.)).child(icon(if kind == "gone" { "trash" } else { "folder-down" }, 14., ink))).child(div().flex_1().min_w_0().text_size(px(13.)).line_height(relative(1.4)).font_weight(FontWeight::SEMIBOLD).child(at)))
        .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).child(reach))
}

/// Where the card stands now: the suggestion's own place, or the one the user picked.
fn placed(c: &Value, to: Option<&String>) -> (Value, String) { let own = if g(c, "scope") == "global" { "global" } else { "project" }.to_string(); let at = to.cloned().unwrap_or(own); let mut c = c.clone(); if c["places"][&at].is_object() { c["place"] = c["places"][&at].clone(); } (c, at) }
/// This project or every project, with the agent's own suggestion marked. Nothing for what can only go to one place.
fn place_pick(id: &'static str, c: &Value, at: &str, pick: impl Fn(&'static str, &mut Window, &mut App) + 'static, cx: &App) -> Option<Div> {
    if !c["places"].is_object() { return None } let own = usize::from(g(c, "scope") == "global"); let name = |i: usize| { let n = tr(["This project", "Global"][i]); if i == own { format!("{n} ({})", tr("suggested")) } else { n.to_string() } }; let (a, b) = (name(0), name(1));
    Some(row().gap(px(10.)).child(div().flex_none().text_size(px(12.5)).text_color(t(cx).text_3).child(tr("Save to"))).child(segment(id, &[(&a, None), (&b, None)], usize::from(at == "global"), false, move |i, w, cx| pick(SCOPES[i], w, cx), cx)))
}

struct Draft { new: bool, pinned: bool, name: String, /// Its fields are open; otherwise it is there to be read.
    edit: bool }
pub struct Memory { store: Entity<Store>, data: Value, pending: Vec<Value>, picks: std::collections::HashMap<String, String>, quiet: Vec<Value>, error: String, scope: usize, tab: usize, turn: u64, query: Entity<InputState>, draft: Option<Draft>, name: Entity<InputState>, kind: Entity<InputState>, summary: Entity<InputState>, facts: Entity<TextareaState>, word: Entity<InputState>, to: String, _subs: Vec<Subscription> }
impl EventEmitter<Ask> for Memory {}
impl Memory {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut line = |h: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(h)); let (query, name, kind, summary, word) = (line("Filter"), line("build-system"), line("decision, preference, gotcha…"), line(""), line("depends on")); let facts = cx.new(|cx| TextareaState::new(window, cx).auto_grow(10, 24));
        let mut subs = vec![cx.subscribe_in(&store, window, |s: &mut Self, _, e: &Feed, w, cx| if let Feed::Note(c, _) = e && (c == "memory-changed" || c == "memory-candidates" || c == "opened") { s.load(w, cx); })]; for e in [&query, &name, &word] { subs.push(cx.observe(e, |_, _, cx| cx.notify())); }
        Self { store, data: Value::Null, pending: vec![], picks: Default::default(), quiet: vec![], error: String::new(), scope: 0, tab: 0, turn: 0, query, draft: None, name, kind, summary, facts, word, to: String::new(), _subs: subs }
    }
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ask(&self.store, "memory:get", json!([]), window, cx, |s: &mut Self, r, w, cx| match r { Ok(v) => { s.data = v; s.settle(w, cx); } Err(e) => s.error = e.to_string() });
        ask(&self.store, "memory:candidates", json!([]), window, cx, |s: &mut Self, r, _, _| if let Ok(Value::Array(l)) = r { s.pending = l; });
        ask(&self.store, "memory:quiet", json!([]), window, cx, |s: &mut Self, r, _, _| if let Ok(Value::Array(l)) = r { s.quiet = l; });
    }
    fn sorted(&self) -> Vec<Value> { let mut l = list(&self.data["scopes"][SCOPES[self.scope]], "entities").to_vec(); l.sort_by(|a, b| (b["pinned"] == json!(true)).cmp(&(a["pinned"] == json!(true))).then(g(b, "updatedAt").cmp(&g(a, "updatedAt")))); l }
    /// Something is always open to be read: what was, as it is now, or the first of the list.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) { if self.draft.as_ref().is_some_and(|d| d.edit) { return } let l = self.sorted(); let now = self.draft.as_ref().and_then(|d| l.iter().find(|e| g(e, "name") == d.name)).or(l.first()).cloned(); match now { Some(e) => { let turn = self.turn; let same = self.draft.as_ref().is_some_and(|d| d.name == g(&e, "name")); self.open(Some(&e), window, cx); if same { self.turn = turn; } } None => self.draft = None } }
    fn run(&mut self, channel: &'static str, args: Value, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static, window: &mut Window, cx: &mut Context<Self>) { self.error.clear(); ask(&self.store, channel, args, window, cx, move |s: &mut Self, r, w, cx| { match r { Ok(_) => then(s, w, cx), Err(e) => s.error = e.to_string() } s.load(w, cx); }); }
    fn open(&mut self, e: Option<&Value>, window: &mut Window, cx: &mut Context<Self>) {
        let none = json!({ "entityType": "note" }); let v = e.unwrap_or(&none); for (f, k) in [(&self.name, "name"), (&self.kind, "entityType"), (&self.summary, "summary")] { let x = g(v, k); f.update(cx, |i, cx| i.set_value(x, window, cx)); }
        let facts = list(v, "observations").iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("\n"); self.facts.update(cx, |i, cx| i.set_value(facts, window, cx)); self.draft = Some(Draft { new: e.is_none(), pinned: v["pinned"] == json!(true), name: g(v, "name"), edit: e.is_none() }); self.to.clear(); self.turn += 1; if e.is_none() { self.name.update(cx, |i, cx| i.focus(window, cx)); } cx.notify();
    }
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.draft else { return }; let val = |e: &Entity<InputState>| e.read(cx).value().to_string(); let name = if d.new { val(&self.name) } else { d.name.clone() }; if name.trim().is_empty() { return } let facts: Vec<String> = self.facts.read(cx).value().split('\n').map(String::from).collect();
        let args = json!([SCOPES[self.scope], { "name": name, "entityType": val(&self.kind), "summary": val(&self.summary).chars().take(200).collect::<String>(), "pinned": d.pinned, "observations": facts }, d.new]); self.run("memory:save", args, move |s, _, _| if let Some(d) = &mut s.draft { d.new = false; d.name = name; d.edit = false; }, window, cx);
    }
    fn remove(&self, cx: &mut Context<Self>) { let Some(d) = &self.draft else { return }; let (name, scope, me) = (d.name.clone(), SCOPES[self.scope], cx.entity().downgrade()); cx.emit(Ask::Confirm(Confirm { title: format!("Delete \"{name}\"?"), text: "Its facts and relations are removed from memory.".into(), button: "Delete", danger: true, act: Rc::new(move |_, w, cx| { let n = name.clone(); let _ = me.update(cx, |s, cx| s.run("memory:delete", json!([scope, n]), |s, _, _| s.draft = None, w, cx)); }) })); }
    fn entries(&self, foot: SharedString, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let cur = &self.data["scopes"][SCOPES[self.scope]]; let q = self.query.read(cx).value().trim().to_lowercase(); let mut rows = self.sorted();
        rows.retain(|e| q.is_empty() || format!("{} {} {} {}", g(e, "name"), g(e, "entityType"), g(e, "summary"), list(e, "observations").iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).to_lowercase().contains(&q)); let (hover, sel) = (th.text.opacity(0.045), th.raised); let none = rows.is_empty();
        let items = rows.into_iter().enumerate().map(|(i, e)| { let on = self.draft.as_ref().is_some_and(|d| !d.new && d.name == g(&e, "name")); let note = if !g(&e, "summary").is_empty() { g(&e, "summary") } else { e["observations"][0].as_str().unwrap_or("No facts yet").into() }; let pinned = e["pinned"] == json!(true);
            col().id(("mem", i)).control(g(&e, "name")).flex_none().gap(px(1.)).px(px(12.)).py(px(8.)).rounded(px(12.)).cursor_pointer().when(on, |d| d.bg(sel)).when(!on, |d| d.soft(hover)).child(row().gap(px(8.)).child(div().flex_1().min_w_0().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(g(&e, "name"))).when(pinned, |d| d.child(tag("Pinned", cx)))).child(div().truncate().text_size(px(12.5)).text_color(th.text_3).child(note)).on_click(cx.listener(move |s, _, w, cx| s.open(Some(&e), w, cx))) }).collect::<Vec<_>>();
        let left = col().w(px(pane(window))).flex_none().h_full().border_r_1().border_color(th.line).child(row().flex_none().px(px(20.)).pt(px(16.)).pb(px(10.)).gap(px(8.)).child(find(&self.query, cx)).child(round("mem-new", "plus", "New entry", cx).on_click(cx.listener(|s, _, w, cx| s.open(None, w, cx)))))
            .child(div().id("mem-rows").flex_1().min_h_0().overflow_y_scroll().px(px(20.)).pb(px(16.)).child(col().gap(px(2.)).children(items).when(none, |d| d.child(div().px(px(12.)).py(px(12.)).text_size(px(13.)).line_height(relative(1.5)).text_color(th.text_3).child(tr(if q.is_empty() { "No entries yet. The boss adds them while it works." } else { "No entries match." }))))))
            .child(div().flex_none().px(px(32.)).py(px(16.)).border_t_1().border_color(th.line).text_size(px(12.5)).line_height(relative(1.5)).text_color(th.text_3).child(foot));
        let beside = window.viewport_size().width >= px(1360.);
        let right = match &self.draft {
            None => div().flex_1().into_any_element(),
            Some(d) if d.edit => {
                let off = d.new && self.name.read(cx).value().trim().is_empty(); let new = d.new;
                let body = col().w_full().max_w(px(1180.)).gap(px(22.)).child(display(if new { "New entry".to_string() } else { d.name.clone() }, 34., cx))
                    .child(div().flex().gap(px(12.)).when(new, |x| x.child(labeled("Name", "", input_box(&self.name, cx), cx).flex_1())).child(labeled("Type", "", input_box(&self.kind, cx), cx).flex_1()))
                    .child(labeled("Summary", "One line. This is what the boss sees at start.", input_box(&self.summary, cx), cx)).child(labeled("Facts", "One per line. The boss gets matching lines when it searches.", area_box(&self.facts, cx).line_height(relative(1.5)), cx))
                    .child(row().gap(px(8.)).justify_end().child(button("mem-close", "Cancel", false, false, cx).on_click(cx.listener(|s, _, w, cx| { if let Some(d) = &mut s.draft { d.edit = false; if d.new { s.draft = None; } } s.settle(w, cx); cx.notify(); }))).child(button("mem-save", if new { "Create" } else { "Save" }, true, off, cx).on_click(cx.listener(|s, _, w, cx| s.save(w, cx)))));
                motion::rise(div().id("mem-editor").flex_1().min_w_0().h_full().overflow_y_scroll().px(px(40.)).pt(px(28.)).pb(px(32.)).child(body), ("mem-in", self.turn), 10., 0, cx).into_any_element()
            }
            Some(d) => {
                let name = d.name.clone(); let all = list(cur, "entities"); let e = all.iter().find(|e| g(e, "name") == name).cloned().unwrap_or(Value::Null); let rel: Vec<Value> = list(cur, "relations").iter().filter(|r| g(r, "from") == name || g(r, "to") == name).cloned().collect(); let others: Vec<(String, String)> = all.iter().map(|e| g(e, "name")).filter(|n| *n != name).map(|n| (n.clone(), n)).collect(); let scope = SCOPES[self.scope]; let pinned = d.pinned;
                let facts: Vec<String> = list(&e, "observations").iter().filter_map(|x| x.as_str().map(String::from)).collect(); let bare = facts.is_empty();
                // Every fact is a paragraph of its own, parted from the next by a line.
                let facts = facts.into_iter().enumerate().map(|(i, x)| div().py(px(13.)).when(i > 0, |d| d.border_t_1().border_color(th.line)).text_size(px(14.)).line_height(relative(1.55)).child(x)).collect::<Vec<_>>();
                let prop = |label: &'static str, c: AnyElement| row().min_h(px(38.)).gap(px(12.)).child(div().flex_none().text_size(px(13.)).text_color(th.text_2).child(tr(label))).child(row().flex_1().min_w_0().justify_end().text_size(px(13.)).child(c));
                let pin = switch("mem-pin", "Pin this entry", pinned, cx).on_click(cx.listener(|s, _, w, cx| { if let Some(d) = &mut s.draft { d.pinned = !d.pinned; } s.save(w, cx); }));
                let about = col().child(display("About", 20., cx)).child(col().mt(px(8.)).child(prop("Type", div().truncate().child(g(&e, "entityType")).into_any_element())).child(prop("Changed", div().child(when(&g(&e, "updatedAt"))).into_any_element())).child(prop("Pinned", pin.into_any_element())).child(div().text_size(px(12.5)).line_height(relative(1.5)).text_color(th.text_3).child(tr("A pinned entry is given to the boss with every fact when it starts."))));
                let to = |x: String| { let there = all.iter().find(|e| g(e, "name") == x).cloned(); div().id(SharedString::from(format!("rel-{x}"))).font_weight(FontWeight::MEDIUM).text_color(th.text).when(x != name && there.is_some(), |d| d.cursor_pointer().hover(|s| s.underline())).child(x.clone()).on_click(cx.listener(move |s, _, w, cx| if let Some(e) = &there { s.open(Some(e), w, cx) })) };
                let rels = rel.into_iter().enumerate().map(|(i, r)| { let line = row().flex_1().min_w_0().flex_wrap().gap_x(px(5.)).child(to(g(&r, "from"))).child(g(&r, "relationType")).child(to(g(&r, "to"))); row().py(px(5.)).gap(px(8.)).text_size(px(13.)).line_height(relative(1.45)).text_color(th.text_2).child(line).child(round(("rel-x", i), "x", "Remove relation", cx).size(px(26.)).on_click(cx.listener(move |s, _, w, cx| s.run("memory:relation", json!([scope, r, true]), |_, _, _| {}, w, cx)))) }).collect::<Vec<_>>(); let alone = rels.is_empty();
                let can = !self.to.is_empty() && !self.word.read(cx).value().trim().is_empty(); let has = !others.is_empty(); let from = name.clone(); let pick = select("rel-to", "Related entry", self.to.clone(), std::iter::once((String::new(), tr("Choose entry").to_string())).chain(others).collect(), None, |s: &mut Self, v, _, cx| { s.to = v; cx.notify(); }, cx);
                let link = button("rel-add", "Link", false, !can, cx).when(can, |b| b.bg(th.raised).on_click(cx.listener(move |s, _, w, cx| { let v = json!({ "from": from, "to": s.to, "relationType": s.word.read(cx).value().to_string() }); s.run("memory:relation", json!([scope, v]), |s, w, cx| { s.to.clear(); s.word.update(cx, |i, cx| i.set_value("", w, cx)); }, w, cx); })));
                let ties = col().child(display("Relations", 20., cx)).child(col().mt(px(8.)).children(rels).when(alone, |d| d.child(div().text_size(px(13.)).text_color(th.text_3).child(tr("None"))))).when(has, |d| d.child(col().mt(px(12.)).gap(px(8.)).child(input_box(&self.word, cx)).child(pick).child(row().justify_end().child(link))));
                let acts = row().flex_none().gap(px(6.)).child(quiet("mem-edit", "Edit", false, cx).on_click(cx.listener(|s, _, _, cx| { if let Some(d) = &mut s.draft { d.edit = true; } s.turn += 1; cx.notify(); }))).child(round("mem-del", "trash", "Delete", cx).on_click(cx.listener(|s, _, _, cx| s.remove(cx))));
                let sum = g(&e, "summary"); let head = div().flex().items_start().gap(px(20.)).child(col().flex_1().min_w_0().gap(px(8.)).child(super::kit::spelled(name.clone(), 34., cx)).when(!sum.is_empty(), |d| d.child(div().max_w(px(820.)).text_size(px(15.)).line_height(relative(1.5)).text_color(th.text_2).child(sum)))).child(acts);
                let main = col().w_full().child(head).child(div().mt(px(30.)).mb(px(4.)).child(display("Facts", 20., cx))).children(facts).when(bare, |d| d.child(div().py(px(10.)).text_size(px(13.5)).text_color(th.text_3).child(tr("No facts yet")))).when(!beside, |d| d.child(col().mt(px(28.)).pt(px(24.)).gap(px(28.)).border_t_1().border_color(th.line)));
                let page = div().id("mem-page").flex_1().min_w_0().h_full().overflow_y_scroll().px(px(40.)).pt(px(28.)).pb(px(32.));
                let whole = if beside { div().flex().size_full().child(page.child(main)).child(div().id("mem-side").w(px(pane(window).max(300.))).flex_none().h_full().overflow_y_scroll().border_l_1().border_color(th.line).px(px(24.)).pt(px(28.)).pb(px(90.)).child(col().gap(px(32.)).child(about).child(ties))) } else { div().flex().size_full().child(page.child(main.child(col().max_w(px(460.)).gap(px(28.)).child(about).child(ties)))) };
                motion::rise(whole.flex_1().min_w_0(), ("mem-in", self.turn), 10., 0, cx).into_any_element()
            }
        };
        div().flex().size_full().min_h_0().child(left).child(right).into_any_element()
    }
    fn suggestions(&self, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let ask_first = self.data["settings"]["askBeforeSave"] == json!(true);
        col().gap(px(30.)).child(div().max_w(px(680.)).text_size(px(13.5)).line_height(relative(1.5)).text_color(th.text_2).child(tr(if ask_first && self.data["settings"]["vaultEnabled"] == json!(true) && ["quietLog", "quietNotes"].iter().any(|k| self.data["settings"][*k] == json!(true)) { "Suggestions wait here until you press Save. What you let through in Settings is saved at once and listed below." } else if ask_first { "What the boss wants to remember or forget. Nothing here is saved until you press Save." } else { "Ask before saving is off, so the boss writes to memory directly." }))).child(div().flex().flex_wrap().items_start().gap_x(px(48.)).gap_y(px(40.)).children(self.pending.iter().enumerate().map(|(i, c)| { let id = c["id"].clone(); let id2 = id.clone(); let key = g(c, "id"); let (c, at) = placed(c, self.picks.get(&key)); let c = &c; let me = cx.entity().downgrade(); let to = at.clone();
            let pick = place_pick("cand-to", c, &at, move |v, _, cx| { let _ = me.update(cx, |s, cx| { s.picks.insert(key.clone(), v.into()); cx.notify(); }); }, cx).map(|d| div().id(("cand-pick", i)).child(d));
            motion::rise(col().w(px(480.)).max_w_full().gap(px(12.)).child(place_head(c, false, cx)).child(div().flex().gap(px(10.)).child(div().flex_1().min_w_0().text_size(px(14.)).line_height(relative(1.5)).child(g(c, "note"))).child(div().flex_none().text_size(px(11.5)).text_color(th.text_3).child(when(&g(c, "t"))))).child(change_lines(c, cx)).children(pick)
                .child(row().id(("cand", i)).justify_end().gap(px(6.)).child(button("cand-no", "Not now", false, false, cx).on_click(cx.listener(move |s, _, w, cx| s.run("memory:resolve", json!([id, false]), |_, _, _| {}, w, cx)))).child(button("cand-yes", "Save", true, false, cx).on_click(cx.listener(move |s, _, w, cx| s.run("memory:resolve", json!([id2, true, to]), |_, _, _| {}, w, cx))))), ("cand-in", i), 8., 40 * i as u64, cx) }).collect::<Vec<_>>()))
            .when(self.pending.is_empty(), |d| d.child(div().py(px(12.)).text_size(px(13.)).text_color(th.text_3).child(tr("No suggestions waiting."))))
            .when(!self.quiet.is_empty(), |d| d.child(display("Saved without asking", 17., cx).mt(px(14.))).child(col().children(self.quiet.iter().enumerate().map(|(i, c)| { let id = c["id"].clone(); let undone = c["undone"] == json!(true); let paths = list(c, "paths").iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ");
                row().id(("quiet", i)).gap(px(12.)).py(px(8.)).child(div().w(px(96.)).flex_none().text_size(px(12.)).text_color(th.text_3).child(when(&g(c, "t")))).child(col().flex_1().min_w_0().child(div().text_size(px(13.)).line_height(relative(1.45)).when(undone, |d| d.line_through().text_color(th.text_3)).child(g(c, "note"))).child(div().text_size(px(11.5)).text_color(th.text_3).child(format!("{}, {paths}", tr(act(&g(c, "tool")).to_string())))))
                    .child(if undone { div().flex_none().text_size(px(12.)).text_color(th.text_3).child(tr("Undone")).into_any_element() } else { button("quiet-undo", "Undo", false, false, cx).on_click(cx.listener(move |s, _, w, cx| s.run("memory:undo", json!([id]), |_, _, _| {}, w, cx))).into_any_element() }) }).collect::<Vec<_>>()))).into_any_element()
    }
    fn activity(&self, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let log = list(&self.data, "activity"); let wide = [110., 70., 120., 70.];
        let head = row().py(px(6.)).px(px(8.)).gap(px(12.)).border_b_1().border_color(th.line).children(["Time", "Who", "Action", "Scope", "Details", "Gave"].iter().enumerate().map(|(i, x)| { let d = display(*x, 13., cx).text_color(th.text_3); match i { 0..=3 => d.w(px(wide[i])).flex_none(), 4 => d.flex_1(), _ => d.w(px(90.)).flex_none() } }));
        let rows = log.iter().enumerate().map(|(i, a)| { let ok = a["ok"] == json!(true); let detail = if ok { format!("{}{}", g(a, "detail"), a["results"].as_i64().map(|n| format!(", {n} results")).unwrap_or_default()) } else { format!("Failed: {}", g(a, "error")) }; let cell = |i: usize, x: String| div().w(px(wide[i])).flex_none().child(x);
            let r = div().flex().py(px(7.)).px(px(8.)).gap(px(12.)).text_size(px(13.)).text_color(th.text_2).child(cell(0, when(&g(a, "t")))).child(cell(1, g(a, "by"))).child(cell(2, act(&g(a, "tool")).into())).child(cell(3, g(a, "scope"))).child(div().flex_1().min_w_0().text_color(if ok { th.text } else { th.danger }).child(detail)).child(div().w(px(90.)).flex_none().child(a["tokens"].as_i64().filter(|n| *n > 0).map(|n| format!("~{n} tokens")).unwrap_or_default()));
            if i < 12 { motion::rise(r, ("mem-log", i), 6., 30 * i.min(3) as u64, cx).into_any_element() } else { r.into_any_element() } }).collect::<Vec<_>>();
        col().child(row().gap(px(12.)).mb(px(8.)).child(div().flex_1().text_size(px(12.5)).text_color(th.text_3).child(crate::lang::literal("What the boss and you did with memory in this workspace, newest first. \"Gave\" is the size of what memory returned to the boss."))).when(!log.is_empty(), |d| d.child(button("mem-clear", "Clear", false, false, cx).on_click(cx.listener(|s, _, w, cx| s.run("memory:clear-activity", json!([]), |_, _, _| {}, w, cx)))))).child(head).children(rows).when(log.is_empty(), |d| d.child(div().py(px(12.)).text_size(px(13.)).text_color(th.text_3).child(crate::lang::literal("Nothing yet.")))).into_any_element()
    }
}
/// A quiet word in a list row.
pub fn tag(x: &'static str, cx: &App) -> Div { let th = t(cx); div().flex_none().text_size(px(12.)).text_color(th.text_3).child(tr(x)) }
/// A search field.
pub fn find(e: &Entity<InputState>, cx: &App) -> Div { let th = t(cx); row().flex_1().min_w_0().h(px(34.)).pl(px(12.)).rounded(px(12.)).bg(well_bg(cx)).text_size(px(13.)).child(icon("search", 14., th.text_3)).child(div().flex_1().min_w_0().child(gpui_kit::component::input::Input::new(e).appearance(false).bordered(false))) }
impl Render for Memory {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let d = &self.data; if d.is_null() { return col().size_full() }
        let cur = &d["scopes"][SCOPES[self.scope]]; let count = |i: usize| list(&d["scopes"][SCOPES[i]], "entities").len(); let start = &d["overview"]["tokens"]; let vault = &d["vault"];
        let name = ["Project", "Global"][self.scope]; let lead: SharedString = if !vault.is_null() { let at = if self.scope == 0 { format!("projeler/{}/hafiza", g(vault, "project")) } else { format!("{}/hafiza", g(vault, "companionDir")) }; localized!("Kept in the vault, under {at}. The boss starts with about {start} tokens and looks up the rest.", "Kasada, {at} altında durur. Yönetici yaklaşık {start} token ile başlar, gerisini arayıp bulur.").into() }
            else if cur["enabled"] != json!(true) { if self.scope == 0 { localized!("{name} memory is off, so the boss does not see these. Turn it on in Settings.", "Proje hafızası kapalı ({name}), yönetici bunları görmez. Ayarlardan açabilirsin.") } else { localized!("{name} memory is off, so the boss does not see these. Turn it on in Settings.", "Genel hafıza kapalı ({name}), yönetici bunları görmez. Ayarlardan açabilirsin.") }.into() } else { localized!("Only the boss reads and writes this. It starts with about {start} tokens and looks up the rest.", "Bunu yalnız yönetici okur ve yazar. Yaklaşık {start} token ile başlar, gerisini arayıp bulur.").into() };
        let (m1, m2) = (cx.entity().downgrade(), cx.entity().downgrade()); let wait = Some(self.pending.len()).filter(|n| *n > 0);
        let show = round("mem-show", "folder-down", "Show memory file in folder", cx).on_click(cx.listener(move |s, _, w, cx| { let n = SCOPES[s.scope]; s.run("memory:reveal", json!([n]), |_, _, _| {}, w, cx) }));
        let head = bar(cx).child(segment("mem-tab", &[("Entries", None), ("Suggestions", wait), ("Activity", None), ("Boss index", None)], self.tab, false, move |i, _, cx| { let _ = m2.update(cx, |s, cx| { s.tab = i; cx.notify(); }); }, cx)).child(div().flex_1()).child(segment("mem-scope", &[("Project", Some(count(0))), ("Global", Some(count(1)))], self.scope, false, move |i, w, cx| { let _ = m1.update(cx, |s, cx| { s.scope = i; s.draft = None; s.settle(w, cx); cx.notify(); }); }, cx)).child(show);
        let bad = (!self.error.is_empty()).then(|| div().px(px(32.)).py(px(12.)).text_size(px(13.5)).child(tr(self.error.clone())));
        let scroll = |x: AnyElement| div().id(("mem-scroll", self.tab)).flex_1().min_h_0().overflow_y_scroll().px(px(32.)).pt(px(24.)).pb(px(32.)).child(x).into_any_element();
        let body = match self.tab { 0 => self.entries(lead, window, cx), 1 => scroll(self.suggestions(cx)), 2 => scroll(self.activity(cx)), _ => { let o = &d["overview"]; let text = g(o, "text"); let off = d["settings"]["autoInject"] != json!(true);
            scroll(col().child(div().text_size(px(12.5)).text_color(th.text_3).child(format!("Exactly what is added to the boss prompt when it starts: {} of {} entries, about {} tokens.{}", o["shown"], o["total"], o["tokens"], if off { " Giving the index at start is off, so the boss gets none of this." } else { "" }))).child(div().mt(px(18.)).child(mono(if text.trim().is_empty() { "Memory is empty.".into() } else { text.trim().to_string() }, 12.5, cx).line_height(relative(1.6)))).into_any_element()) } };
        col().size_full().child(col().size_full().child(head).children(bad).child(motion::rise(col().flex_1().min_h_0().child(body), ("mem-part", self.tab * 2 + self.scope), 8., 0, cx)))
    }
}

/// The scroll at the bottom right: one suggestion at a time, Save or Not now. Folded to the brain until the pointer comes.
#[derive(Clone, Copy, PartialEq)] enum Phase { In, Saved, Out }
pub struct Bubble { place: std::path::PathBuf, store: Entity<Store>, items: Vec<Value>, shown: Option<Value>, phase: Phase, open: bool, over: bool, approved: bool, exact: bool, to: Option<String>, error: String, ready: bool, turn: usize, nudge: usize, /* over the message box of "Ask" when that stands in this corner */ pub high: bool, _subs: Vec<Subscription> }
impl Bubble {
    pub fn waits(&self) -> bool { self.shown.is_some() }
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.observe_in(&store, window, |s: &mut Self, st, w, cx| {
            if !s.ready && st.read(cx).core.is_some() { s.ready = true; s.place = st.read(cx).project.clone(); s.load(w, cx); }
            // Every project has suggestions of its own: those of the one before must not be answered here.
            else if s.ready && s.place != st.read(cx).project { s.place = st.read(cx).project.clone(); s.items.clear(); s.shown = None; s.phase = Phase::In; s.open = false; s.approved = false; s.error.clear(); s.load(w, cx); cx.notify(); }
        }), cx.subscribe_in(&store, window, |s: &mut Self, _, e: &Feed, w, cx| if let Feed::Note(c, _) = e && (c == "memory-changed" || c == "memory-candidates") { s.load(w, cx); })];
        cx.spawn(async move |this, cx| loop { cx.background_executor().timer(Duration::from_millis(2700)).await; if this.update(cx, |s: &mut Self, cx| if s.open || s.shown.is_none() { s.nudge = 0; } else { s.nudge += 1; cx.notify(); }).is_err() { break } }).detach();
        Self { place: Default::default(), store, items: vec![], shown: None, phase: Phase::In, open: false, over: false, approved: false, exact: false, to: None, error: String::new(), ready: false, turn: 0, nudge: 0, high: false, _subs: subs }
    }
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) { let place = self.place.clone(); ask(&self.store, "memory:candidates", json!([]), window, cx, move |s: &mut Self, r, _, _| if let Ok(Value::Array(l)) = r && s.place == place { s.items = l; if s.phase == Phase::In { s.settle(); } }); }
    /// Shows the oldest one that waits; keeps the one on screen while it is still there.
    fn settle(&mut self) { if let Some(x) = &self.shown && self.items.iter().any(|c| c["id"] == x["id"]) { return } self.shown = self.items.first().cloned(); self.phase = Phase::In; self.error.clear(); self.exact = false; self.to = None; self.turn += 1; }
    fn hover(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.over = on; if on { if !self.open { self.open = true; self.turn += 1; } cx.notify(); return }
        cx.spawn_in(window, async move |this, cx| { cx.background_executor().timer(Duration::from_millis(450)).await; let _ = this.update(cx, |s, cx| if !s.over && s.phase == Phase::In { s.open = false; cx.notify(); }); }).detach();
    }
    fn decide(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::In { return } let Some(c) = self.shown.clone() else { return }; let Some(core) = self.store.read(cx).core.clone() else { return }; self.error.clear(); self.approved = yes; let id = c["id"].clone(); let to = placed(&c, self.to.as_ref()).1; let job = cx.background_spawn({ let id = id.clone(); async move { core.invoke("memory:resolve", json!([id, yes, to])) } });
        cx.spawn_in(window, async move |this, cx| { let exec = cx.background_executor().clone(); let wait = move |ms| exec.timer(Duration::from_millis(ms)); if let Err(e) = job.await { let _ = this.update_in(cx, |s, w, cx| { if s.shown.as_ref().is_some_and(|c| c["id"] == id) { s.error = e.to_string(); } s.load(w, cx); cx.notify(); }); return }
            if yes { let _ = this.update(cx, |s, cx| { s.phase = Phase::Saved; cx.notify(); }); wait(650).await; } let _ = this.update(cx, |s, cx| { s.phase = Phase::Out; cx.notify(); }); wait(320).await;
            let _ = this.update_in(cx, |s, w, cx| { if s.shown.as_ref().is_some_and(|c| c["id"] != id) { return } s.items.retain(|x| x["id"] != id); s.phase = Phase::In; s.approved = false; s.settle(); if !s.over { s.open = false; } s.load(w, cx); cx.notify(); }); }).detach();
    }
}
impl Render for Bubble {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let Some(c) = self.shown.clone() else { return div().into_any_element() }; let (c, to) = placed(&c, self.to.as_ref()); let n = self.items.len().max(1); let forget = c["place"]["kind"] == json!("gone"); let art = |s: f32| img("rail/brain.png").size(px(s));
        if !self.open {
            // It comes in rolling from the right, then fidgets now and then while it waits.
            let turn = self.nudge; let scroll = div().relative().size(px(56.)); let scroll = if turn == 0 { scroll.with_animation("mb-tuck", Animation::new(Duration::from_millis(520)).with_easing(motion::bezier([0.16, 1., 0.3, 1.])), |e, v| e.left(px(70. * (1. - v))).opacity(v).child(motion::turned_scroll(30. * (1. - v), 56.))).into_any_element() } else { scroll.with_animation(("mb-nudge", turn), Animation::new(Duration::from_millis(918)), |e, v| { let (x, y, d) = motion::nudge(v * 918.); e.left(px(x)).top(px(y)).child(motion::turned_scroll(d, 56.)) }).into_any_element() };
            let badge = row().absolute().right(px(-2.)).bottom(px(0.)).min_w(px(24.)).h(px(24.)).px(px(5.)).justify_center().rounded_full().border_2().border_color(th.bg).bg(th.danger).text_color(white()).text_size(px(11.)).line_height(px(11.)).font_weight(FontWeight::BOLD).child(n.to_string());
            return deferred(row().id("mb-pill").control("Show memory suggestion").absolute().right(px(12.)).bottom(px(if self.high { 156. } else { 84. })).size(px(60.)).justify_center().cursor_pointer().child(scroll).child(badge).on_hover(cx.listener(|s, h: &bool, w, cx| if *h { s.hover(true, w, cx) })).on_click(cx.listener(|s, _, w, cx| s.hover(true, w, cx)))).with_priority(1).into_any_element()
        }
        let at = self.items.iter().position(|x| x["id"] == c["id"]).unwrap_or(0) + 1; let off = self.phase != Phase::In; let exact = self.exact; let note = if g(&c, "note").is_empty() { "The boss wants to change memory.".into() } else { g(&c, "note") };
        let seal = (self.approved && off).then(|| row().absolute().left(px(22.)).bottom(px(13.)).justify_center().rounded(px(9.)).bg(th.danger).text_color(white()).text_size(px(20.)).font_weight(FontWeight::BOLD).child(if forget { "消" } else { "記" }).with_spring("mb-seal", SpringAnimation::new(SpringConfig::new(520., 20., 1.)).to(1f32).from(1.9f32), |e, v| e.size(px(38. * v)).opacity((2.2 - v).clamp(0., 1.))));
        let sheet = col().w(px(410.)).gap(px(12.)).px(px(22.)).pt(px(12.)).pb(px(16.)).rounded(px(20.)).bg(th.raised).border_1().border_color(th.line_strong).shadow_lg()
            .child(place_head(&c, true, cx).mx(px(-10.)))
            .child(row().gap(px(10.)).child(display(if forget { "Forget this?" } else { "Remember this?" }, 16., cx).flex_1()).when(n > 1, |d| d.child(div().flex_none().text_size(px(12.)).text_color(th.text_3).child(format!("{at}/{n}"))))).child(div().pr(px(18.)).text_size(px(15.5)).line_height(relative(1.5)).child(note))
            .child(div().id("mb-exact").control("Exact wording").cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(if exact { th.text_2 } else { th.text_3 }).underline().child(tr(if exact { "Hide exact wording" } else { "Exact wording" })).on_click(cx.listener(|s, _, _, cx| { s.exact = !s.exact; cx.notify(); })))
            .when(exact, |d| d.child(motion::rise(div().id("mb-lines").max_h(px(190.)).overflow_y_scroll().child(change_lines(&c, cx)), "mb-more", -6., 0, cx))).when(!self.error.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(th.danger).child(self.error.clone())))
            .children({ let me = cx.entity().downgrade(); place_pick("mb-to", &c, &to, move |v, _, cx| { let _ = me.update(cx, |s, cx| if s.phase == Phase::In { s.to = Some(v.into()); cx.notify(); }); }, cx) })
            .child(row().justify_end().gap(px(4.)).when(off, |d| d.opacity(0.35)).child(button("mb-no", "Not now", false, false, cx).on_click(cx.listener(|s, _, w, cx| s.decide(false, w, cx)))).child(button("mb-yes", if forget { "Forget" } else { "Save" }, true, false, cx).on_click(cx.listener(|s, _, w, cx| s.decide(true, w, cx))))).children(seal);
        let out = self.phase == Phase::Out; let sheet = div().relative().child(sheet).child(div().absolute().right(px(-16.)).top(px(-30.)).child(art(76.)));
        deferred(div().id("mb").absolute().right(px(18.)).bottom(px(70.)).occlude().on_hover(cx.listener(|s, h: &bool, w, cx| s.hover(*h, w, cx))).child(sheet.with_spring(("mb-roll", self.turn), SpringAnimation::new(SpringConfig::new(260., 30., 1.)).to(if out { 0f32 } else { 1f32 }).from(0f32), |e, v| e.left(px(90. * (1. - v))).opacity(v.clamp(0., 1.))))).with_priority(2).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn dates_are_left_out_of_facts() { assert_eq!(tidy("2026-12-01: likes tea"), "likes tea"); assert_eq!(tidy("(2026-12-01) likes tea"), "likes tea"); assert_eq!(tidy("likes tea"), "likes tea"); assert_eq!(tidy("2026-12-01"), ""); assert_eq!(tidy("çay"), "çay"); }
    #[::core::prelude::v1::test]
    fn a_suggestion_reads_line_by_line() {
        let c = json!({ "tool": "create_entities", "args": { "entities": [{ "name": "user", "summary": "s", "observations": ["a", "b"] }] } }); assert_eq!(changes(&c).len(), 3); assert_eq!(changes(&c)[0].name, "user");
        let d = json!({ "tool": "delete_observations", "args": { "deletions": [{ "entityName": "x", "observations": ["1", "2"] }] } }); assert!(changes(&d).iter().all(|l| l.gone)); assert_eq!(changes(&d)[1].name, ""); assert!(changes(&json!({ "tool": "odd" })).is_empty());
    }
}
