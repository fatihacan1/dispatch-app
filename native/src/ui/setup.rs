//! Model, effort and access of the chosen agent behind one button of the chat's head. The panel stays open, so several can be
//! set in one go; a change that needs a restart asks first and closes it.
use super::{Shell, glow, kit::*, overlay, picker::{access_name, effort_name, efforts_for, line_of, risky, small_window, strings}, windows};
use crate::{lang::tr, model::Agent, motion::{self, Soft as _}, theme::t};
use gpui_kit::{component::input::{Input, InputState}, prelude::FluentBuilder as _, *};

const WIDE: f32 = 440.;
/// claude-opus-5-6 -> Opus 5.6, gpt-6.1-terra -> GPT 6.1 Terra. A name this does not know stays as it is.
pub fn model_name(id: &str) -> String {
    if !["claude-", "gpt-", "gemini-"].iter().any(|p| id.starts_with(p)) { return if id.is_empty() || id == "default" { "Default model".into() } else { id.into() } }
    let number = |x: &str| x.chars().all(|c| c.is_ascii_digit() || c == '.'); let mut out: Vec<String> = vec![];
    for p in id.trim_start_matches("claude-").split('-').filter(|p| !p.is_empty()) {
        match out.last_mut() { Some(l) if number(p) && number(l) && p.len() < 3 => { l.push('.'); l.push_str(p); } _ => out.push(if p == "gpt" { "GPT".into() } else { let mut c = p.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }) }
    }
    out.join(" ")
}
/// The access modes worth a button: codex has two words for full access, and the one in use is always there.
fn access_of(provider: &str, all: Vec<String>, now: &str) -> Vec<String> { let mut l: Vec<String> = std::iter::once(String::new()).chain(all.into_iter().filter(|x| provider != "codex" || matches!(x.as_str(), "read-only" | "workspace-write" | "never" | "bypass") && !(x == "bypass" && now == "danger-full-access") || x == now)).collect(); if !l.iter().any(|x| x == now) { l.push(now.into()); } l }

/// Some CLIs have no effort setting but one model per level (gemini-4-hydrogen-low, …-high). Those are one model with an effort here:
/// the name without the level, and the levels it comes in, lowest first, each with the model it stands for.
pub fn family(model: &str, all: &[String]) -> Option<(String, Vec<(String, String)>)> {
    use crate::back::effort::LEVELS; let split = |m: &str| m.rsplit_once('-').and_then(|(b, l)| LEVELS.iter().position(|x| *x == l).map(|i| (i, b.to_string())));
    let (_, base) = split(model)?; let mut l: Vec<(usize, &String)> = all.iter().filter_map(|m| split(m).filter(|x| x.1 == base).map(|x| (x.0, m))).collect(); l.sort_by_key(|x| x.0); l.dedup_by_key(|x| x.0);
    (l.len() > 1 && l.iter().any(|x| x.1 == model)).then(|| (base, l.into_iter().map(|(i, m)| (LEVELS[i].to_string(), m.clone())).collect()))
}
/// The word of an effort where there is little room.
pub fn short(v: &str) -> &str { match v { "" => "Auto", "xhigh" => "X-high", v => effort_name(v) } }
/// The level this model of a family stands for.
pub fn level(model: &str) -> &str { model.rsplit('-').next().unwrap_or("") }

impl Shell {
    /// The one button: model, effort and access side by side.
    pub fn setup_chip(&self, a: &Agent, room: f32, cx: &Context<Self>) -> AnyElement {
        let th = t(cx); let tpl = &self.store.read(cx).templates; let open = self.setup; let levels = efforts_for(&a.provider, &a.model, tpl); let kin = if levels.is_empty() { family(&a.model, &strings(&tpl["models"][&a.provider])) } else { None }; let name = model_name(kin.as_ref().map_or(a.model.as_str(), |k| k.0.as_str())); let long = |x: &str| x.chars().count() as f32 * 7.4 + 14.;
        let live = self.store.read(cx).working(&a.name); let strength = if kin.is_some() { level(&a.model) } else { a.effort.as_str() };
        let effort = if kin.is_some() { Some(tr(effort_name(strength).to_string())) } else if levels.is_empty() { None } else { Some(tr(if a.effort.is_empty() { "Auto effort" } else { effort_name(&a.effort) }.to_string())) };
        let access = (!strings(&tpl["permissions"][&a.provider]).is_empty()).then(|| tr(access_name(&a.provider, &a.permission)));
        // Both stand there. With little room the effort takes its short word first; if that is not enough, the one that says nothing special goes.
        let left = room - long(&name) - 40.; let wide = |x: &Option<SharedString>| x.as_ref().map_or(0., |x| long(x)); let brief = effort.is_some().then(|| tr(short(strength).to_string()));
        let (effort, access) = if wide(&effort) + wide(&access) <= left { (effort, access) } else if wide(&brief) + wide(&access) <= left { (brief, access) }
            else if (strength.is_empty() || risky(&a.permission)) && wide(&access) <= left { (None, access) } else if wide(&brief) <= left { (brief, None) } else { (None, None) };
        let dot = || div().size(px(3.)).flex_none().rounded_full().bg(th.text_3);
        let chev = icon("chevron-down", 13., th.text_3).with_spring(("setup-chev", 0usize), SpringAnimation::new(motion::spring(cx)).to(if open { 180f32 } else { 0f32 }), |e, v| e.with_transformation(Transformation::rotate(radians(v.to_radians()))));
        row().id("agent-model").control("Model, effort and access").relative().h(px(30.)).pl(px(12.)).pr(px(9.)).gap(px(7.)).flex_none().rounded_full().cursor_pointer().bg(if open { th.selected } else { th.raised }).soft(th.hover).text_size(px(13.)).text_color(th.text_2).child(place("agent-model"))
            .child(div().flex_none().max_w(px(180.)).truncate().font_weight(FontWeight::MEDIUM).text_color(th.text).child(name))
            .when_some(effort, |d, e| { let look = glow::effort(strength); d.child(dot()).child(glow::working(glow::word("setup-e-word", e.clone(), look, 1., Some(format!("{}-e", a.name))), "head", "setup-e-live", e, look, live, cx)) })
            .when_some(access, |d, x| { let look = glow::access(&a.permission); d.child(dot()).child(glow::working(glow::word("setup-a-word", x.clone(), look, 1., Some(format!("{}-a", a.name))), "head", "setup-a-live", x, look, live, cx)) }).child(chev)
            .on_click(cx.listener(|s, _, w, cx| { s.setup = !s.setup; s.setup_low = false; s.find_model(w, cx); s.card = None; s.card_over = false; cx.notify(); })).into_any_element()
    }
    fn setup_row(&self, id: &'static str, label: &'static str, field: &'static str, items: Vec<(String, SharedString)>, now: &str, cx: &mut Context<Self>) -> Div {
        let th = t(cx);
        let all = items.into_iter().enumerate().map(|(i, (v, name))| { let on = v == now; let look = glow::of(field, &v);
            glow::choice((id, i), name, look, on, 26.).on_click(cx.listener(move |s, _, _, cx| s.change(field, v.clone(), cx))) }).collect::<Vec<_>>();
        col().gap(px(7.)).child(div().pl(px(2.)).text_size(px(12.)).text_color(th.text_3).child(tr(label))).child(row().flex_wrap().ml(px(-8.)).gap(px(2.)).children(all))
    }
    /// The effort as a slider; `field` is "model" where every level is a model of its own.
    fn setup_effort(&self, field: &'static str, items: Vec<(String, String)>, now: &str, cx: &mut Context<Self>) -> Div {
        let at = items.iter().position(|x| x.0 == now).unwrap_or(0); let (values, stops): (Vec<_>, Vec<_>) = items.into_iter().map(|(v, l)| (v, super::effort::Stop { name: tr(short(&l).to_string()), level: l })).unzip();
        let bar = super::effort::slider("setup-e", stops, at, cx.listener(move |s, i: &usize, _, cx| s.change(field, values[*i].clone(), cx)), cx); col().gap(px(9.)).child(div().pl(px(2.)).text_size(px(12.)).text_color(t(cx).text_3).child(tr("Effort"))).child(bar)
    }
    /// The search over a long list of models, empty and ready to write in when the panel opens.
    pub fn find_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setup_find = None; if !self.setup || self.setup_low { return } let s = self.store.read(cx); let Some(a) = s.agents.iter().find(|a| a.name == s.selected) else { return };
        if strings(&s.templates["models"][&a.provider]).len() < 9 { return }
        let i = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search models"))); i.update(cx, |i, cx| i.focus(window, cx)); cx.observe(&i, |_, _, cx| cx.notify()).detach(); self.setup_find = Some(i);
    }
    pub fn setup_panel(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.setup { return None } let th = t(cx); let hover = th.hover; let hi = th.text; let store = self.store.read(cx); let a = store.agents.iter().find(|a| a.name == store.selected)?.clone(); let tpl = store.templates.clone(); let p = a.provider.clone();
        let mut models = strings(&tpl["models"][&p]); if !models.contains(&a.model) { models.push(a.model.clone()); }
        let levels = efforts_for(&p, &a.model, &tpl); let all = models.clone(); let kin = if levels.is_empty() { family(&a.model, &all) } else { None }; let access = strings(&tpl["permissions"][&p]);
        // A family is one row; choosing it keeps the level when it has it.
        let mut seen: Vec<String> = vec![]; let flat = levels.is_empty(); let rows: Vec<(String, String, bool)> = models.into_iter().filter_map(|m| match if flat { family(&m, &all) } else { None } {
            Some((base, l)) => { if seen.contains(&base) { return None } seen.push(base.clone()); let on = kin.as_ref().is_some_and(|k| k.0 == base); let want = if on { a.model.clone() } else { ["", "medium"].iter().find_map(|x| { let x = if x.is_empty() { level(&a.model) } else { x }; l.iter().find(|y| y.0 == x) }).unwrap_or(&l[0]).1.clone() }; Some((base, want, on)) }
            None => { let on = m == a.model; Some((m.clone(), m, on)) } }).collect();
        let q = self.setup_find.as_ref().map(|i| i.read(cx).value().trim().to_string()).unwrap_or_default(); let rows: Vec<_> = rows.into_iter().filter(|r| super::picker::fits(&r.0, &q) || super::picker::fits(&r.1, &q)).collect(); let none = rows.is_empty();
        let rows = rows.into_iter().enumerate().map(|(i, (m, v, on))| { let nice = model_name(&m); let same = nice == m; let small = small_window(&tpl, &p, &m, ("setup-ctx", i));
            row().id(("setup-m", i)).control(m.clone()).w_full().min_h(px(34.)).flex_none().px(px(12.)).gap(px(8.)).rounded(px(11.)).cursor_pointer().text_size(px(13.)).text_color(if on { th.text } else { th.text_2 }).when(on, |d| d.bg(th.selected).font_weight(FontWeight::MEDIUM)).when(!on, |d| d.soft(hover).hover(move |s| s.text_color(hi)))
                .child(div().flex_none().child(nice)).children(small).child(div().flex_1().min_w_0().text_align(TextAlign::Right).when(!same, |d| d.child(mono(m.clone(), 11., cx).text_color(th.text_3).truncate()))).child(row().w(px(14.)).flex_none().when(on, |d| d.child(icon("check", 14., th.text))))
                .on_click(cx.listener(move |s, _, _, cx| s.change("model", v.clone(), cx))) }).collect::<Vec<_>>();
        let own = (!p.starts_with("local")).then(|| { let now = a.model.clone(); row().id("setup-own").control("Custom…").w_full().h(px(34.)).flex_none().px(px(12.)).rounded(px(11.)).cursor_pointer().text_size(px(13.)).text_color(th.text_3).soft(hover).hover(move |s| s.text_color(hi)).child(tr("Custom…")).on_click(cx.listener(move |s, _, w, cx| { s.setup = false; s.open_sheet(windows::Kind::Model, now.clone(), w, cx) })) });
        // Under the button over the chat, or over the message box when its line carries the instruments. The dial of the effort opens the effort alone.
        let low = self.setup_low && (!levels.is_empty() || kin.is_some()); let b = placed(if low { "dial-effort" } else { "agent-model" }); let view = window.viewport_size(); let up = b.top() > view.height / 2.; let high = (f32::from(if up { b.top() } else { view.height - b.bottom() }) - 24.).max(160.);
        let mut foot = col().flex_none().px(px(14.)).pt(px(12.)).pb(px(14.)).gap(px(12.)).when(!low, |d| d.border_t_1().border_color(th.line)); let any = !levels.is_empty() || kin.is_some() || !access.is_empty();
        if let Some((_, l)) = kin { foot = foot.child(self.setup_effort("model", l.into_iter().map(|(x, m)| (m, x)).collect(), &a.model, cx)); }
        if !levels.is_empty() { let mut l: Vec<String> = std::iter::once(String::new()).chain(levels).collect(); if !l.contains(&a.effort) { l.push(a.effort.clone()); } foot = foot.child(self.setup_effort("effort", l.into_iter().map(|x| (x.clone(), x)).collect(), &a.effort, cx)); }
        let mut broad = WIDE; // all access modes stand in one line, in every language
        if !access.is_empty() && !low { let items: Vec<(String, SharedString)> = access_of(&p, access, &a.permission).into_iter().map(|x| { let n = tr(access_name(&p, &x)); (x, n) }).collect(); broad = (line_of(items.iter().map(|x| x.1.clone()), window, cx) + 28.).clamp(WIDE, (f32::from(view.width) - 16.).clamp(WIDE, 680.)); foot = foot.child(self.setup_row("setup-a", "Access", "permission", items, &a.permission, cx)); }
        let card = col().id("setup").w(px(broad)).max_h(px(high.min(560.))).rounded(px(18.)).bg(th.overlay).border_1().border_color(th.line_strong).shadow_lg().overflow_hidden().occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when_some(self.setup_find.as_ref().filter(|_| !low), |d, i| d.child(row().h(px(40.)).flex_none().px(px(16.)).gap(px(8.)).border_b_1().border_color(th.line).child(icon("search", 14., th.text_3)).child(div().flex_1().text_size(px(13.)).child(Input::new(i).appearance(false).bordered(false)))))
            .when(!low, |d| d.child(div().id("setup-models").flex_initial().min_h_0().overflow_y_scroll().child(col().p(px(6.)).gap(px(1.)).when(none, |d| d.child(div().px(px(12.)).py(px(9.)).text_size(px(12.5)).text_color(th.text_3).child(tr("No model matches.")))).children(rows).children(own)))).when(any, |d| d.child(foot));
        Some(overlay::scrim("setup-scrim", 0.).on_mouse_down(MouseButton::Left, cx.listener(|s, _, _, cx| { s.setup = false; cx.notify(); }))
            .child(anchored().position(if !up { point(b.left(), b.bottom() + px(6.)) } else if low { point(b.left(), b.top() - px(8.)) } else { point(b.center().x - px(broad / 2.), b.top() - px(8.)) }).anchor(if up { Anchor::BottomLeft } else { Anchor::TopLeft }).snap_to_window_with_margin(px(8.)).child(motion::rise(card, "setup-in", if up { 8. } else { -8. }, 0, cx))).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test] fn one_model_per_level_is_one_model() {
        let all: Vec<String> = ["gemini-helium-high", "gemini-helium-xhigh", "gemini-helium-low", "gemini-4-hydrogen-low", "qwen-max", "default"].map(String::from).to_vec(); let (base, l) = family("gemini-helium-low", &all).unwrap();
        assert_eq!(base, "gemini-helium"); assert_eq!(l.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["low", "high", "xhigh"]); assert_eq!(l[2].1, "gemini-helium-xhigh");
        for alone in ["gemini-4-hydrogen-low", "qwen-max", "default", "gemini-helium-medium"] { assert_eq!(family(alone, &all), None); }
    }
    #[::core::prelude::v1::test] fn models_read_like_on_the_phone() { for (a, b) in [("claude-opus-5-6", "Opus 5.6"), ("gpt-6.1-terra", "GPT 6.1 Terra"), ("gemini-4-hydrogen-low", "Gemini 4 Hydrogen Low"), ("claude-haiku-5-5-20260901", "Haiku 5.5 20260901"), ("glm-5.3", "glm-5.3"), ("default", "Default model")] { assert_eq!(model_name(a), b); } }
    #[::core::prelude::v1::test] fn full_access_stands_there_once() { let all: Vec<String> = ["read-only", "workspace-write", "danger-full-access", "never", "bypass"].map(String::from).to_vec(); let l = access_of("codex", all.clone(), ""); assert_eq!(l, ["", "read-only", "workspace-write", "never", "bypass"]); assert_eq!(access_of("codex", all, "danger-full-access"), ["", "read-only", "workspace-write", "danger-full-access", "never"]); }
}
