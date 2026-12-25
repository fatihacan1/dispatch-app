//! Model, effort and access of the chosen agent behind one button of the chat's head. The panel stays open, so several can be
//! set in one go; a change that needs a restart asks first and closes it.
use super::{Shell, kit::*, overlay, picker::{access_name, effort_name, efforts_for, risky, small_window, strings}, windows};
use crate::{lang::tr, model::Agent, motion::{self, Soft as _}, theme::t};
use gpui_kit::{prelude::FluentBuilder as _, *};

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

impl Shell {
    /// The one button. With little room the access goes first, then the effort; behind it they are all there.
    pub fn setup_chip(&self, a: &Agent, room: f32, cx: &Context<Self>) -> AnyElement {
        let th = t(cx); let tpl = &self.store.read(cx).templates; let open = self.setup; let name = model_name(&a.model); let long = |x: &str| x.chars().count() as f32 * 7.4 + 14.;
        let effort = if efforts_for(&a.provider, &a.model, tpl).is_empty() { None } else { Some(tr(if a.effort.is_empty() { "Auto effort" } else { effort_name(&a.effort) }.to_string())) };
        let access = (!strings(&tpl["permissions"][&a.provider]).is_empty()).then(|| tr(access_name(&a.provider, &a.permission)));
        let mut left = room - long(&name) - 40.; let mut fits = |x: Option<SharedString>| x.filter(|x| { let w = long(x); let ok = w <= left; if ok { left -= w; } ok }); let effort = fits(effort); let access = fits(access);
        let dot = || div().size(px(3.)).flex_none().rounded_full().bg(th.text_3); let hot = risky(&a.permission);
        let chev = icon("chevron-down", 13., th.text_3).with_spring(("setup-chev", 0usize), SpringAnimation::new(motion::spring(cx)).to(if open { 180f32 } else { 0f32 }), |e, v| e.with_transformation(Transformation::rotate(radians(v.to_radians()))));
        row().id("agent-model").control("Model, effort and access").relative().h(px(30.)).pl(px(12.)).pr(px(9.)).gap(px(7.)).flex_none().rounded_full().cursor_pointer().bg(if open { th.selected } else { th.raised }).soft(th.hover).text_size(px(13.)).text_color(th.text_2).child(place("agent-model"))
            .child(div().flex_none().max_w(px(180.)).truncate().font_weight(FontWeight::MEDIUM).text_color(th.text).child(name))
            .when_some(effort, |d, e| d.child(dot()).child(div().flex_none().child(e))).when_some(access, |d, x| d.child(dot()).child(div().flex_none().when(hot, |d| d.text_color(th.waiting)).child(x))).child(chev)
            .on_click(cx.listener(|s, _, _, cx| { s.setup = !s.setup; s.card = None; s.card_over = false; cx.notify(); })).into_any_element()
    }
    fn setup_row(&self, id: &'static str, label: &'static str, field: &'static str, items: Vec<(String, SharedString)>, now: &str, cx: &mut Context<Self>) -> Div {
        let th = t(cx); let hi = th.text;
        let all = items.into_iter().enumerate().map(|(i, (v, name))| { let on = v == now; let (bg, fg) = if !on { (transparent_black(), th.text_2) } else if risky(&v) { (th.waiting, rgb(0x1a1205).into()) } else { (th.text, th.bg) };
            row().id((id, i)).control(name.clone()).h(px(26.)).px(px(10.)).flex_none().rounded_full().cursor_pointer().bg(bg).text_color(fg).text_size(px(12.)).font_weight(FontWeight::MEDIUM).when(!on, |d| d.hover(move |s| s.text_color(hi))).child(name).on_click(cx.listener(move |s, _, _, cx| s.change(field, v.clone(), cx))) }).collect::<Vec<_>>();
        col().gap(px(7.)).child(div().pl(px(2.)).text_size(px(12.)).text_color(th.text_3).child(tr(label))).child(row().flex_wrap().p(px(2.)).gap(px(2.)).rounded(px(15.)).bg(th.raised).children(all))
    }
    pub fn setup_panel(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.setup { return None } let th = t(cx); let hover = th.hover; let hi = th.text; let store = self.store.read(cx); let a = store.agents.iter().find(|a| a.name == store.selected)?.clone(); let tpl = store.templates.clone(); let p = a.provider.clone();
        let mut models = strings(&tpl["models"][&p]); if !models.contains(&a.model) { models.push(a.model.clone()); }
        let levels = efforts_for(&p, &a.model, &tpl); let access = strings(&tpl["permissions"][&p]);
        let rows = models.into_iter().enumerate().map(|(i, m)| { let on = m == a.model; let nice = model_name(&m); let same = nice == m; let small = small_window(&tpl, &p, &m, ("setup-ctx", i)); let v = m.clone();
            row().id(("setup-m", i)).control(m.clone()).w_full().min_h(px(34.)).flex_none().px(px(12.)).gap(px(8.)).rounded(px(11.)).cursor_pointer().text_size(px(13.)).text_color(if on { th.text } else { th.text_2 }).when(on, |d| d.bg(th.selected).font_weight(FontWeight::MEDIUM)).when(!on, |d| d.soft(hover).hover(move |s| s.text_color(hi)))
                .child(div().flex_none().child(nice)).children(small).child(div().flex_1().min_w_0().text_align(TextAlign::Right).when(!same, |d| d.child(mono(m.clone(), 11., cx).text_color(th.text_3).truncate()))).child(row().w(px(14.)).flex_none().when(on, |d| d.child(icon("check", 14., th.text))))
                .on_click(cx.listener(move |s, _, _, cx| s.change("model", v.clone(), cx))) }).collect::<Vec<_>>();
        let own = (!p.starts_with("local")).then(|| { let now = a.model.clone(); row().id("setup-own").control("Custom…").w_full().h(px(34.)).flex_none().px(px(12.)).rounded(px(11.)).cursor_pointer().text_size(px(13.)).text_color(th.text_3).soft(hover).hover(move |s| s.text_color(hi)).child(tr("Custom…")).on_click(cx.listener(move |s, _, w, cx| { s.setup = false; s.open_sheet(windows::Kind::Model(None), now.clone(), w, cx) })) });
        let b = placed("agent-model"); let view = window.viewport_size(); let high = (f32::from(view.height - b.bottom()) - 24.).max(160.);
        let mut foot = col().flex_none().px(px(14.)).pt(px(12.)).pb(px(14.)).gap(px(12.)).border_t_1().border_color(th.line); let any = !levels.is_empty() || !access.is_empty();
        if !levels.is_empty() { let mut l: Vec<String> = std::iter::once(String::new()).chain(levels).collect(); if !l.contains(&a.effort) { l.push(a.effort.clone()); } let items = l.into_iter().map(|x| { let n = tr(effort_name(&x).to_string()); (x, n) }).collect(); foot = foot.child(self.setup_row("setup-e", "Effort", "effort", items, &a.effort, cx)); }
        if !access.is_empty() { let items = access_of(&p, access, &a.permission).into_iter().map(|x| { let n = tr(access_name(&p, &x)); (x, n) }).collect(); foot = foot.child(self.setup_row("setup-a", "Access", "permission", items, &a.permission, cx)); }
        let card = col().id("setup").w(px(WIDE)).max_h(px(high.min(560.))).rounded(px(18.)).bg(th.overlay).border_1().border_color(th.line_strong).shadow_lg().overflow_hidden().occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().id("setup-models").flex_initial().min_h_0().overflow_y_scroll().child(col().p(px(6.)).gap(px(1.)).children(rows).children(own))).when(any, |d| d.child(foot));
        Some(overlay::scrim("setup-scrim", 0.).on_mouse_down(MouseButton::Left, cx.listener(|s, _, _, cx| { s.setup = false; cx.notify(); }))
            .child(anchored().position(point(b.left(), b.bottom() + px(6.))).anchor(Anchor::TopLeft).snap_to_window_with_margin(px(8.)).child(motion::rise(card, "setup-in", -8., 0, cx))).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test] fn models_read_like_on_the_phone() { for (a, b) in [("claude-opus-5-6", "Opus 5.6"), ("gpt-6.1-terra", "GPT 6.1 Terra"), ("gemini-4-hydrogen-low", "Gemini 4 Hydrogen Low"), ("claude-haiku-5-5-20260901", "Haiku 5.5 20260901"), ("glm-5.3", "glm-5.3"), ("default", "Default model")] { assert_eq!(model_name(a), b); } }
    #[::core::prelude::v1::test] fn full_access_stands_there_once() { let all: Vec<String> = ["read-only", "workspace-write", "danger-full-access", "never", "bypass"].map(String::from).to_vec(); let l = access_of("codex", all.clone(), ""); assert_eq!(l, ["", "read-only", "workspace-write", "never", "bypass"]); assert_eq!(access_of("codex", all, "danger-full-access"), ["", "read-only", "workspace-write", "danger-full-access", "never"]); }
}
