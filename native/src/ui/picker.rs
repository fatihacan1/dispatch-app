//! Provider, model and effort in one control: closed it is one line; open, providers on the left, the chosen
//! provider's models on the right, and effort, access and speed along the bottom.
use super::{glow, kit::*, pages::provider_name};
use crate::{model::Store, motion::{self, Soft as _}, theme::t};
use gpui_kit::{component::input::{Input, InputEvent, InputState}, prelude::FluentBuilder as _, *};
use serde_json::Value;
use std::{cell::Cell, rc::Rc};

pub const PROVIDERS: [&str; 6] = ["claude", "codex", "antigravity", "opencode", "qoder", "copilot"];
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Choice { pub provider: String, pub model: String, pub effort: String, pub permission: String, pub speed: String }
pub struct Changed;
pub struct Picker { store: Entity<Store>, pub value: Choice, open: bool, opens: u64, browse: String, from_below: bool, query: Entity<InputState>, flat: bool, plain: bool, slim: bool, framed: bool, chip: bool, pub health: std::collections::HashMap<String, String>, rail: Rc<Cell<Bounds<Pixels>>>, _subs: [Subscription; 2] }
impl EventEmitter<Changed> for Picker {}

pub fn effort_name(v: &str) -> &str { match v { "" => "Auto", "minimal" => "Minimal", "low" => "Low", "medium" => "Medium", "high" => "High", "xhigh" => "Extra high", "max" => "Max", "ultra" => "Ultra", "none" => "None", v => v } }
/// Each CLI's own words for its modes.
pub fn access_name(provider: &str, v: &str) -> String {
    match (provider, v) {
        ("codex", "") => "Auto", (_, "") => "Default", (_, "acceptEdits" | "accept-edits") => "Accept edits", (_, "auto") => "Auto", (_, "plan") => "Plan", ("claude", "bypassPermissions") => "Bypass", ("codex", "read-only") => "Read only", ("codex", "workspace-write") => "Workspace",
        ("codex", "danger-full-access" | "bypass") => "Full access", ("codex", "never") => "Never ask", ("antigravity", "bypass") => "YOLO", ("copilot", "bypass") => "Allow all", (_, "autopilot") => "Autopilot", (_, v) => v,
    }.into()
}
pub fn risky(v: &str) -> bool { matches!(v, "bypassPermissions" | "bypass" | "danger-full-access" | "never") }
/// The levels a model really takes.
pub fn efforts_for(provider: &str, model: &str, templates: &Value) -> Vec<String> {
    if matches!(provider, "antigravity") { return vec![] }
    crate::back::effort::levels(&templates["effortsByModel"][provider], provider, model)
}
/// The providers the user added: entry, provider, model. One entry per model.
pub fn own_models(templates: &Value) -> Vec<(String, String, String)> { templates["localProviders"].as_array().into_iter().flatten().filter_map(|p| { let name = p["name"].as_str().unwrap_or("Local AI"); Some((p["id"].as_str()?.to_string(), p["group"].as_str().filter(|g| !g.is_empty()).unwrap_or(name.split(" · ").next().unwrap_or(name)).to_string(), p["model"].as_str().unwrap_or("").to_string())) }).collect() }
/// What to say about a context window that is small for agents (true: too small), as the old app did.
pub fn window_warning(size: u64, guessed: bool) -> Option<(bool, String)> {
    let k = if size >= 1024 * 1024 { format!("{:.0}M", size as f64 / 1048576.) } else { format!("{:.0}K", size as f64 / 1024.) }; let lead = if guessed { format!("Context window not read yet (the server was off); agents get {k}.") } else { format!("{k} context window.") };
    if size == 0 || size >= 300_000 { None } else if size < 128 * 1024 { Some((true, format!("{lead} Too small for agents: the Dispatch prompt and tools alone take about 25K, so it compacts after a few steps. Fine for Ask aside and short questions."))) }
    else { Some((false, format!("{lead} Fine for most tasks, but long chats and the boss compact now and then, losing older detail. 500K or more is comfortable."))) }
}
/// The small mark next to a model of the user's own whose context window is too small.
pub fn small_window(templates: &Value, provider: &str, model: &str, id: impl Into<ElementId>) -> Option<AnyElement> {
    if provider != "local" && !provider.starts_with("local:") { return None } let p = templates["localProviders"].as_array()?.iter().find(|p| p["id"].as_str() == Some(provider) && model.is_empty() || p["model"].as_str() == Some(model))?;
    let known = p["context"].as_u64().unwrap_or(0); window_mark(if known > 0 { known } else if p["local"] == Value::Bool(true) { 16 * 1024 } else { 0 }, known == 0, id)
}
/// The mark itself, for a window of this size.
pub fn window_mark(size: u64, guessed: bool, id: impl Into<ElementId>) -> Option<AnyElement> {
    let (red, text) = window_warning(size, guessed)?; let ink: Hsla = rgb(if red { 0xd33a3a } else { 0xc99000 }).into(); let text = SharedString::from(text);
    Some(div().id(id).role(Role::Image).aria_label(text.clone()).relative().top(px(-4.)).ml(px(3.)).size(px(11.)).flex_none().rounded_full().bg(rgb(0xc9c9c9)).border_1().border_color(ink).child(div().absolute().top(px(1.5)).left(px(3.75)).w(px(1.5)).h(px(3.5)).rounded_full().bg(ink)).child(div().absolute().top(px(6.)).left(px(3.75)).size(px(1.5)).rounded_full().bg(ink)).tooltip(move |_, cx| { let x = text.clone(); cx.new(|_| Hint(x)).into() }).into_any_element())
}
pub struct Hint(SharedString);
/// A small note under the mouse.
pub fn hint(text: impl Into<SharedString>, cx: &mut App) -> AnyView { let text = text.into(); cx.new(|_| Hint(text)).into() }
impl Render for Hint { fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement { let th = t(cx); motion::rise(div().max_w(px(280.)).px(px(10.)).py(px(8.)).rounded(px(8.)).bg(th.overlay).border_1().border_color(th.line_strong).shadow_lg().text_color(th.text_2).text_size(px(12.)).line_height(relative(1.45)).child(self.0.clone()), "hint-in", 4., 0, cx) } }
/// The model to begin with, out of a list that has the strongest on top: the one meant for everyday work, not the dearest.
pub fn usual(provider: &str, models: &[String]) -> Option<String> {
    let has = |w: &str| models.iter().find(|m| m.split('-').any(|x| x == w)); match provider { "claude" => has("opus"), "codex" => has("sol").or_else(|| has("terra")), "antigravity" => has("high"), _ => None }.or(models.first()).cloned()
}
/// Every word stands somewhere in the model's id; dots, dashes and slashes do not count, so "opus 5.6" finds claude-opus-5-6.
pub fn fits(model: &str, q: &str) -> bool { let bare = |x: &str| x.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>(); let m = bare(model); q.split_whitespace().all(|w| m.contains(&bare(w))) }
/// How wide a panel must be for these buttons to stand in one line; it wraps only when the window has no room for that.
pub fn line_of(names: impl IntoIterator<Item = SharedString>, window: &Window, cx: &App) -> f32 { names.into_iter().map(|n| super::dials::wide(&n, window, cx) + 23.).sum::<f32>() + 4. }
pub fn strings(v: &Value) -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect() }

impl Picker {
    pub fn new(store: Entity<Store>, value: Choice, window: &mut Window, cx: &mut Context<Self>) -> Self { let query = cx.new(|cx| InputState::new(window, cx)); let subs = [cx.observe(&query, |_, _, cx| cx.notify()), cx.subscribe(&query, |s: &mut Self, _, e: &InputEvent, cx| if matches!(e, InputEvent::PressEnter { .. }) { s.first(cx) })]; Self { store, browse: value.provider.clone(), value, open: false, opens: 0, from_below: true, query, flat: false, plain: false, slim: false, framed: false, chip: false, health: Default::default(), rail: Rc::default(), _subs: subs } }
    /// Always open, as a part of a form.
    pub fn inline(mut self) -> Self { self.flat = true; self }
    /// Only who and which model.
    pub fn simple(mut self) -> Self { self.plain = true; self }
    /// A quiet word in the bottom line of a message box; the list opens over it and stays as narrow as a side panel.
    pub fn chip(mut self) -> Self { self.chip = true; self.plain = true; self }
    /// One line high, for a row of fields.
    pub fn slim(mut self) -> Self { self.slim = true; self.plain = true; self }
    /// Slim, with the ground and the line of the fields beside it on Home.
    pub fn framed(self) -> Self { let mut s = self.slim(); s.framed = true; s }
    /// Shows a choice that was made elsewhere. Not while the list is open: it would jump under the pointer.
    pub fn follow(&mut self, provider: &str, model: &str, effort: &str, cx: &mut Context<Self>) { if self.open || (self.value.provider == provider && self.value.model == model && self.value.effort == effort) { return } self.value = Choice { provider: provider.into(), model: model.into(), effort: effort.into(), ..Default::default() }; self.browse = provider.into(); cx.notify(); }
    /// How hard it may think, where the narrow list can say that: these CLIs take it with a question.
    fn levels(&self, p: &str, model: &str, cx: &App) -> Vec<String> { if self.chip && !matches!(p, "claude" | "codex" | "antigravity") { return vec![] } efforts_for(p, model, &self.store.read(cx).templates) }
    /// What the search finds: the models of the provider shown, then those of all the others.
    fn found(&self, q: &str, cx: &App) -> Vec<(String, String)> {
        let of = |p: &str| self.models(p, cx).into_iter().filter(|m| fits(m, q)).map(|m| (p.to_string(), m)).collect::<Vec<_>>(); let mut l = of(&self.browse);
        if !q.is_empty() { for (p, _) in self.providers(cx) { if !self.same(&p, &self.browse, cx) { l.extend(of(&p)); } } } l
    }
    /// Enter takes the first one found.
    fn first(&mut self, cx: &mut Context<Self>) {
        let q = self.query.read(cx).value().trim().to_string(); if q.is_empty() { return }
        if let Some((p, m)) = self.found(&q, cx).into_iter().next() { self.browse = p; self.choose(m, cx); } else if self.own_words(&q) { self.choose(q, cx); }
    }
    /// A model that is not on the list can be written by its id where nothing else offers that.
    fn own_words(&self, q: &str) -> bool { self.plain && !q.is_empty() && !q.contains(' ') && !self.browse.starts_with("local") }
    /// Shows another choice without counting as a change.
    pub fn show(&mut self, v: Choice, window: &mut Window, cx: &mut Context<Self>) { self.browse = v.provider.clone(); self.value = v; self.opens += 1; let hint = format!("Search {} models", self.name(&self.browse, cx)); self.query.update(cx, |q, cx| { q.set_value("", window, cx); q.set_placeholder(hint, window, cx); }); cx.notify(); }
    /// The CLIs, then the providers the user added.
    fn providers(&self, cx: &App) -> Vec<(String, String)> {
        let mut l: Vec<(String, String)> = PROVIDERS.iter().map(|p| (p.to_string(), provider_name(p).to_string())).collect(); if self.flat || self.plain { l.insert(5, ("gemini".into(), provider_name("gemini").into())); }
        // A provider the user added is saved once per model; here it is one row with its models.
        let now = self.group(&self.value.provider, cx); for (id, g, _) in self.own(cx) { if l.iter().any(|x| x.1 == g && x.0.starts_with("local:")) { continue } let id = if g == now { self.value.provider.clone() } else { id }; l.push((id, g)); } l
    }
    fn own(&self, cx: &App) -> Vec<(String, String, String)> { own_models(&self.store.read(cx).templates) }
    /// The added provider this entry belongs to; nothing for the CLIs.
    fn group(&self, id: &str, cx: &App) -> String { if !id.starts_with("local:") { return String::new() } self.own(cx).into_iter().find(|p| p.0 == id).map(|p| p.1).unwrap_or_default() }
    fn same(&self, a: &str, b: &str, cx: &App) -> bool { a == b || { let g = self.group(a, cx); !g.is_empty() && g == self.group(b, cx) } }
    fn models(&self, p: &str, cx: &App) -> Vec<String> { let g = self.group(p, cx); if g.is_empty() { self.list("models", p, cx) } else { self.own(cx).into_iter().filter(|x| x.1 == g).map(|x| x.2).collect() } }
    fn name(&self, id: &str, cx: &App) -> String { let g = self.group(id, cx); if !g.is_empty() { return g } self.providers(cx).into_iter().find(|p| p.0 == id).map(|p| p.1).unwrap_or_else(|| provider_name(id).into()) }
    pub fn close(&mut self, cx: &mut Context<Self>) -> bool { cx.notify(); std::mem::take(&mut self.open) }
    fn put(&mut self, v: Choice, cx: &mut Context<Self>) { self.value = v; cx.emit(Changed); cx.notify(); }
    fn list(&self, key: &str, provider: &str, cx: &App) -> Vec<String> { strings(&self.store.read(cx).templates[key][provider]) }
    pub fn is_open(&self) -> bool { self.open }
    fn hint(&self, cx: &App) -> SharedString { if self.chip { tr("Search models") } else { format!("Search {} models", self.name(&self.browse, cx)).into() } }
    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) { self.open = !self.open; if self.open { self.opens += 1; self.browse = self.value.provider.clone(); let hint = self.hint(cx); self.query.update(cx, |q, cx| { q.set_value("", window, cx); q.set_placeholder(hint, window, cx); q.focus(window, cx); }); } cx.notify(); }
    fn look(&mut self, p: &str, window: &mut Window, cx: &mut Context<Self>) { if self.browse == p { return } let all = self.providers(cx); let at = |x: &str| all.iter().position(|y| y.0 == x).unwrap_or(0); self.from_below = at(p) >= at(&self.browse); self.browse = p.into(); self.opens += 1; let hint = self.hint(cx); self.query.update(cx, |q, cx| { q.set_value("", window, cx); q.set_placeholder(hint, window, cx); }); cx.notify(); }
    fn choose(&mut self, model: String, cx: &mut Context<Self>) {
        let g = self.group(&self.browse, cx); let p = if g.is_empty() { self.browse.clone() } else { self.own(cx).into_iter().find(|x| x.1 == g && x.2 == model).map_or(self.browse.clone(), |x| x.0) }; if self.plain && !self.chip { self.open = false; } self.browse = p.clone(); let levels = self.levels(&p, &model, cx); let access = self.list("permissions", &p, cx); let same = p == self.value.provider; let old = self.value.clone();
        let keep = |v: String, l: &[String]| if l.contains(&v) { v } else { String::new() };
        if levels.is_empty() && (self.chip || access.is_empty() && p != "codex") { self.open = false; }
        self.put(Choice { effort: keep(old.effort, &levels), permission: if same { keep(old.permission, &access) } else { String::new() }, speed: if p == "codex" { old.speed } else { String::new() }, provider: p, model }, cx);
    }
    fn modes(&self, id: &'static str, items: Vec<(String, String)>, now: &str, set: impl Fn(&mut Choice, String) + Clone + 'static, cx: &mut Context<Self>) -> Div {
        row().flex_1().min_w_0().flex_wrap().gap(px(2.)).children(items.into_iter().enumerate().map(|(i, (v, name))| { let on = v == now; let set = set.clone();
            glow::choice((id, i), name.into(), glow::of(id, &v), on, 24.).on_click(cx.listener(move |s, _, _, cx| { let mut c = s.value.clone(); set(&mut c, v.clone()); s.put(c, cx); })) }))
    }
    fn foot(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let th = t(cx); let v = self.value.clone(); let flat = self.flat; let line = |d: Div| d.px(px(if flat { 0. } else { 18. })).pt(px(12.)).pb(px(if flat { 0. } else { 14. })).when(!flat, |d| d.border_t_1().border_color(th.line));
        if self.plain && !self.chip { return None } if self.chip && !self.same(&self.browse, &v.provider, cx) { return None } if !self.same(&self.browse, &v.provider, cx) { return Some(line(div()).text_size(px(12.5)).text_color(th.text_3).child(format!("Pick a {} model to set its effort and mode.", self.name(&self.browse, cx))).into_any_element()) }
        let levels = self.levels(&v.provider, &v.model, cx); let mut access = self.list("permissions", &v.provider, cx); if self.chip { access.clear(); if levels.is_empty() { return None } } if v.provider == "codex" { access.retain(|x| matches!(x.as_str(), "read-only" | "bypass") || *x == v.permission); }
        if levels.is_empty() && access.is_empty() && v.provider != "codex" { return None }
        let label = |x: &'static str, cx: &App| mono(x, 11., cx).w(px(64.)).flex_none().text_color(t(cx).text_3); let mut out = line(col()).gap(px(10.));
        if !levels.is_empty() {
            let l: Vec<String> = std::iter::once(String::new()).chain(levels).collect(); let at = l.iter().position(|x| *x == v.effort).unwrap_or(0); let stops = l.iter().map(|x| super::effort::Stop { level: x.clone(), name: crate::lang::tr(super::setup::short(x).to_string()) }).collect();
            out = out.child(col().gap(px(8.)).child(label("Effort", cx)).child(super::effort::slider("effort", stops, at, cx.listener(move |s, i: &usize, _, cx| s.put(Choice { effort: l[*i].clone(), ..s.value.clone() }, cx)), cx)));
        }
        if !access.is_empty() { let items = std::iter::once(String::new()).chain(access).map(|x| { let n = access_name(&v.provider, &x); (x, n) }).collect(); out = out.child(row().child(label("Access", cx)).child(self.modes("access", items, &v.permission, |c, v| c.permission = v, cx))); }
        if v.provider == "codex" && !self.chip { let items = [("", "Normal"), ("on", "Fast"), ("ultra", "Ultra")].map(|(a, b)| (a.to_string(), b.to_string())).to_vec(); out = out.child(row().child(label("Speed", cx)).child(self.modes("speed", items, &v.speed, |c, v| c.speed = v, cx))); }
        Some(out.into_any_element())
    }
    /// Wide enough for the access modes of the chosen provider side by side.
    fn width(&self, window: &Window, cx: &App) -> f32 {
        if self.chip { return 374. } let v = &self.value; let l = self.list("permissions", &v.provider, cx); if self.plain || l.is_empty() { return 480. }
        let names = std::iter::once(String::new()).chain(l.into_iter().filter(|x| v.provider != "codex" || matches!(x.as_str(), "read-only" | "bypass") || *x == v.permission)).map(|x| SharedString::from(access_name(&v.provider, &x)));
        (line_of(names, window, cx) + 64. + 36. + 10.).clamp(480., 680.)
    }
    fn panel(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let hover = th.hover; let hi = th.text; let q = self.query.read(cx).value().trim().to_string(); let tpl = self.store.read(cx).templates.clone(); let list = self.found(&q, cx); let write = self.own_words(&q) && !list.iter().any(|x| x.1.eq_ignore_ascii_case(&q)); let dx = if self.from_below { 14. } else { -14. };
        let left = col().id("mp-providers").w(px(if self.chip { 150. } else { 190. })).flex_none().h_full().p(px(8.)).gap(px(2.)).border_r_1().border_color(th.line).overflow_y_scroll().children(self.providers(cx).into_iter().enumerate().map(|(i, (p, n))| { let on = self.same(&self.browse, &p, cx); let health = self.health.get(&p).cloned();
            row().id(("mp-p", i)).control(n.clone()).min_h(px(42.)).flex_none().px(px(10.)).gap(px(10.)).rounded(px(12.)).cursor_pointer().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(if on { th.text } else { th.text_2 }).when(on, |d| d.bg(th.selected)).when(!on, |d| d.soft(hover).hover(move |s| s.text_color(hi))).child(provider(&p, 22.)).child(col().min_w_0().child(div().truncate().child(n)).children(health.map(|h| div().text_size(px(11.)).font_weight(FontWeight::NORMAL).text_color(th.text_3).child(h)))).on_click(cx.listener(move |s, _, w, cx| s.look(&p, w, cx))) }));
        let none = if q.is_empty() { "No models listed. Refresh models in Providers." } else { "No model matches." };
        let rows = list.iter().take(300).enumerate().map(|(i, (p, m))| { let on = self.value.model == *m && self.same(&self.value.provider, p, cx); let small = if p.starts_with("local:") { small_window(&tpl, p, m, ("mp-ctx", i)) } else { None }; let other = !self.same(p, &self.browse, cx); let (p2, m2) = (p.clone(), m.clone());
            let r = row().id(("mp-m", i)).control(m.clone()).w_full().min_h(px(36.)).flex_none().px(px(12.)).gap(px(8.)).rounded(px(12.)).cursor_pointer().text_color(if on { th.text } else { th.text_2 }).when(on, |d| d.bg(th.selected)).when(!on, |d| d.soft(hover).hover(move |s| s.text_color(hi))).when(other, |d| d.child(provider(p, 16.))).child(row().flex_1().min_w_0().child(mono(if self.chip { m.strip_prefix(&format!("{p}/")).unwrap_or(m).to_string() } else { m.clone() }, 12.5, cx).min_w_0().truncate()).children(small)).when(on, |d| d.child(icon("check", 14., th.text))).on_click(cx.listener(move |s, _, _, cx| { s.browse = p2.clone(); s.choose(m2.clone(), cx); }));
            motion::slide(r, ("mp-in", self.opens * 1000 + i as u64), dx, 16 * i.min(10) as u64, cx) }).collect::<Vec<_>>();
        let write = write.then(|| { let q2 = q.clone(); row().id("mp-write").control("Use this model").w_full().min_h(px(36.)).flex_none().px(px(12.)).gap(px(8.)).rounded(px(12.)).cursor_pointer().text_size(px(12.5)).text_color(th.text_2).soft(hover).hover(move |s| s.text_color(hi)).child(tr("Use")).child(mono(q.clone(), 12.5, cx).min_w_0().truncate()).child(div().flex_1()).child(div().flex_none().text_color(th.text_3).child(self.name(&self.browse, cx))).on_click(cx.listener(move |s, _, _, cx| s.choose(q2.clone(), cx))) });
        let right = col().flex_1().min_w_0().h_full().child(div().child(row().h(px(40.)).flex_none().px(px(14.)).gap(px(8.)).map(|d| if self.flat { d.h(px(36.)).rounded(px(12.)).bg(well_bg(cx)) } else { d.border_b_1().border_color(th.line) }).child(icon("search", 14., th.text_3)).child(div().flex_1().text_size(px(13.)).child(Input::new(&self.query).appearance(false).bordered(false)))))
            .child(div().id("mp-models").flex_1().min_h_0().overflow_y_scroll().child(col().px(px(if self.flat { 0. } else { 8. })).py(px(8.)).gap(px(2.)).when(rows.is_empty(), |d| d.child(div().px(px(12.)).py(px(10.)).text_size(px(12.5)).text_color(th.text_3).child(tr(none)))).children(rows).children(write)));
        if self.flat {
            let pills = row().flex_wrap().gap(px(6.)).children(self.providers(cx).into_iter().enumerate().map(|(i, (p, n))| { let on = self.same(&self.browse, &p, cx); row().id(("mp-pill", i)).control(n.clone()).h(px(30.)).pl(px(7.)).pr(px(11.)).gap(px(7.)).rounded_full().cursor_pointer().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).bg(if on { th.text } else { th.raised }).text_color(if on { th.bg } else { th.text_2 }).when(!on, |d| d.soft(hover).hover(move |s| s.text_color(hi))).child(provider(&p, 18.)).child(n).on_click(cx.listener(move |s, _, w, cx| s.look(&p, w, cx))) }));
            return col().w_full().gap(px(10.)).child(pills).child(div().flex().h(px(230.)).min_h_0().child(right)).children(self.foot(cx)).into_any_element()
        }
        col().id("mp").w(px(self.width(window, cx))).rounded(px(18.)).bg(th.overlay).border_1().border_color(th.line_strong).shadow_lg().overflow_hidden().occlude().capture_key_down(cx.listener(|s, k: &KeyDownEvent, _, cx| if k.keystroke.key == "escape" { s.close(cx); cx.stop_propagation(); })).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_mouse_down_out(cx.listener(|s, e: &MouseDownEvent, _, cx| { if !s.rail.get().contains(&e.position) { s.open = false; cx.notify(); } }))
            .child(div().flex().h(px(300.)).min_h_0().child(left).child(right)).children(self.foot(cx)).into_any_element()
    }
}
impl Picker {
    fn drop(&self, top: f32, window: &Window, cx: &mut Context<Self>) -> Div { div().absolute().top(px(top)).left_0().child(deferred(anchored().snap_to_window_with_margin(px(12.)).child(motion::rise(div().child(self.panel(window, cx)), "mp-open", -6., 0, cx))).with_priority(2)) }
}
impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.flat { return div().w_full().child(self.panel(window, cx)) }
        let th = t(cx); let v = self.value.clone(); let open = self.open;
        if self.chip {
            let name = if v.model.is_empty() { self.name(&v.provider, cx) } else { super::setup::model_name(&v.model) };
            let trigger = row().id("mp-trigger").control("Model").max_w_full().h(px(30.)).pl(px(9.)).pr(px(10.)).gap(px(7.)).rounded_full().bg(if open { th.selected } else { th.surface }).cursor_pointer().soft(th.hover).text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(provider(&v.provider, 15.)).child(div().min_w_0().truncate().child(name)).when(!v.effort.is_empty(), |d| d.child(div().flex_none().text_color(th.text_3).child(tr(effort_name(&v.effort).to_string())))).child(div().pl(px(2.)).child(icon("chevron-down", 11., th.text_3))).on_click(cx.listener(|s, _, w, cx| s.toggle(w, cx)));
            return div().relative().min_w_0().child(trigger).when(open, |d| { let panel = self.panel(window, cx); d.child(div().absolute().bottom(px(38.)).left_0().child(deferred(anchored().anchor(Anchor::BottomLeft).snap_to_window_with_margin(px(12.)).child(motion::rise(div().child(panel), "mp-open", 6., 0, cx))).with_priority(2))) })
        }
        if self.slim {
            let trigger = row().id("mp-trigger").control("Model").w_full().h(px(34.)).px(px(10.)).gap(px(8.)).rounded(px(12.)).cursor_pointer().map(|d| if self.framed { let line = th.text_3; d.bg(th.bg).border_1().border_color(th.line_strong).hover(move |s| s.border_color(line)) } else { d.bg(well_bg(cx)).soft(th.hover) }).text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(provider(&v.provider, 18.)).child(div().flex_none().child(self.name(&v.provider, cx))).child(mono(if v.model.is_empty() { "default".into() } else { v.model.clone() }, 12., cx).flex_1().min_w_0().text_color(th.text_2).truncate()).child(icon("chevron-down", 12., th.text_3)).on_click(cx.listener(|s, _, w, cx| s.toggle(w, cx)));
            return div().relative().w_full().child(trigger).when(open, |d| d.child(self.drop(40., window, cx)))
        }
        let tag = |x: String, warn: bool| row().h(px(22.)).px(px(9.)).flex_none().rounded_full().bg(if warn { th.waiting } else { th.raised }).text_color(if warn { rgb(0x1a1205).into() } else { th.text_2 }).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).child(x);
        let chev = icon("chevron-down", 14., th.text_3).with_spring(("mp-chev", 0usize), SpringAnimation::new(motion::spring(cx)).to(if open { 180f32 } else { 0f32 }), |e, v| e.with_transformation(Transformation::rotate(radians(v.to_radians()))));
        let trigger = row().id("mp-trigger").control("Model").w_full().h(px(48.)).px(px(12.)).gap(px(10.)).rounded(px(18.)).bg(well_bg(cx)).cursor_pointer().soft(th.hover).child(provider(&v.provider, 22.))
            .child(col().flex_1().min_w_0().child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(self.name(&v.provider, cx))).child(row().min_w_0().child(mono(if v.model.is_empty() { "default".into() } else { v.model.clone() }, 11., cx).min_w_0().text_color(th.text_3).truncate()).children(small_window(&self.store.read(cx).templates, &v.provider, &v.model, "mp-ctx-now"))))
            .when(v.speed == "on" || v.speed == "ultra", |d| d.child(tag(if v.speed == "on" { "Fast".into() } else { "Ultrafast".into() }, false))).when(!v.permission.is_empty(), |d| d.child(tag(access_name(&v.provider, &v.permission), risky(&v.permission)))).when(!v.effort.is_empty(), |d| d.child(tag(effort_name(&v.effort).into(), false))).child(chev)
            .on_click(cx.listener(|s, _, w, cx| s.toggle(w, cx)));
        div().relative().w_full().child(trigger).when(open, |d| d.child(self.drop(54., window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test] fn levels_come_from_the_selected_model() { let t = serde_json::json!({"effortsByModel":{"claude":{"claude-haiku-5-5":["low","high"],"claude-sonnet-5-5":["high","xhigh","max"]},"codex":{"gpt-5.6-terra":["low","medium","high","xhigh","max","ultra"]}}}); assert_eq!(efforts_for("claude","claude-haiku-5-5",&t),["low","high"]); assert_eq!(efforts_for("claude","claude-sonnet-5-5",&t).len(),3); assert_eq!(efforts_for("codex","gpt-5.6-terra",&t).len(),6); assert!(efforts_for("antigravity","gemini-high",&t).is_empty()); }
    #[::core::prelude::v1::test] fn small_windows_are_marked() { assert!(window_warning(16 * 1024, true).is_some_and(|w| w.0 && w.1.contains("16K"))); assert!(window_warning(200_000, false).is_some_and(|w| !w.0)); assert!(window_warning(1 << 20, false).is_none()); assert!(window_warning(0, false).is_none()); }
    #[::core::prelude::v1::test] fn a_word_anywhere_in_the_id_finds_it() { assert!(fits("opencode/muse-ember-1.1-free", "muse")); assert!(fits("opencode/muse-ember-1.1-free", "free MUSE")); assert!(fits("claude-opus-5-6", "opus 5.6")); assert!(!fits("opencode/big-pickle", "muse")); assert!(fits("x", "")); }
    #[::core::prelude::v1::test] fn one_row_per_added_provider() { let v = serde_json::json!({ "localProviders": [{ "id": "local:a", "name": "Evren · a", "group": "Evren", "model": "a" }, { "id": "local:b", "name": "Evren · b", "model": "b" }] }); assert!(own_models(&v).iter().all(|p| p.1 == "Evren")); }
    #[::core::prelude::v1::test] fn the_dearest_model_is_not_the_first_choice() { let l = |x: &[&str]| x.iter().map(|m| m.to_string()).collect::<Vec<_>>(); assert_eq!(usual("claude", &l(&["claude-fable-5-2", "claude-opus-5-6", "claude-opus-5-5"])).unwrap(), "claude-opus-5-6"); assert_eq!(usual("antigravity", &l(&["gemini-helium-xhigh", "gemini-helium-high"])).unwrap(), "gemini-helium-high"); assert_eq!(usual("codex", &l(&["gpt-6-luna"])).unwrap(), "gpt-6-luna"); assert_eq!(usual("qoder", &[]), None); }
    #[::core::prelude::v1::test] fn modes_use_each_cli_s_words() { assert_eq!(access_name("antigravity", "bypass"), "YOLO"); assert_eq!(access_name("codex", ""), "Auto"); assert_eq!(access_name("claude", "bypassPermissions"), "Bypass"); }
}
