//! The fixed parts around a page: top bar, rail, chat head and the line at the bottom. Sizes are the old app's.
use crate::pic::img;
use super::{Mode, Shell, cards, kit::*, pages, side};
use crate::{model::Link, motion::{self, Soft as _}, theme::t};
use gpui_kit::{prelude::FluentBuilder as _, *};
use serde_json::{Value, json};

const RAIL: f32 = 64.;
const RAIL_GAP: f32 = 2.;
pub const SITE: &str = "https://dispatch.mehmetfatihacan.com";

/// "Needs you" counts once it has lasted a moment: a question the app answers itself would only flash.
fn lasting(id: &Value, now: bool, cx: &mut Context<Shell>) -> bool {
    use std::{cell::RefCell, collections::HashMap, time::{Duration, Instant}}; thread_local! { static SINCE: RefCell<HashMap<String, Instant>> = Default::default(); } const HOLD: Duration = Duration::from_millis(1500); let key = id.to_string();
    if !now { SINCE.with_borrow_mut(|m| m.remove(&key)); return false }
    let mut fresh = false; let at = SINCE.with_borrow_mut(|m| *m.entry(key).or_insert_with(|| { fresh = true; Instant::now() })); if fresh { cx.spawn(async move |this, cx| { cx.background_executor().timer(HOLD + Duration::from_millis(20)).await; let _ = this.update(cx, |_, cx| cx.notify()); }).detach(); } at.elapsed() >= HOLD
}

/// The row over the chat.
pub const HEAD: f32 = 52.;
/// One half of the switch between chat and terminal.
const SEG: f32 = 90.;
/// The switch over the chat. What marks the chosen side is a bubble with the corners of the bubbles in the chat; on its way to the terminal
/// it becomes the square block of a cursor. Its front edge goes first and the back one catches up, and the words turn dark just where it lies.
fn switch(terminal: bool, cx: &App) -> impl IntoElement + use<> {
    let th = t(cx); let (track, line, thumb, low, ink) = (th.bg, th.line_strong, th.text, th.text_2, th.bg); let mono = th.fonts.mono.clone(); let (chat, term) = (tr("Chat"), tr("Terminal"));
    div().absolute().inset_0().with_spring("mode", SpringAnimation::new(SpringConfig::new(210., 27., 1.)).to(if terminal { 1f32 } else { 0. }), move |e, v| {
        let ease = |a: f32, b: f32| { let x = ((v - a) / (b - a)).clamp(0., 1.); x * x * (3. - 2. * x) }; let (left, right) = (ease(0.3, 1.) * SEG, ease(0., 0.7) * SEG + SEG); let k = ease(0.15, 0.85); let mix = |a: f32, b: f32| px(a + (b - a) * k);
        let shape = |d: Div, more: f32| d.rounded_tl(mix(4. + more, 4. + more)).rounded_tr(mix(13. + more, 4. + more)).rounded_bl(mix(13. + more, 4. + more)).rounded_br(mix(13. + more, 4. + more));
        let words = |c: Hsla| div().absolute().top_0().w(px(SEG * 2.)).h(px(32.)).flex().text_color(c).whitespace_nowrap()
            .child(row().w(px(SEG)).h_full().justify_center().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(chat.clone()))
            .child(row().w(px(SEG)).h_full().justify_center().gap(px(4.)).font_family(mono.clone()).text_size(px(12.)).font_weight(FontWeight::MEDIUM).child(term.clone()).child(div().w(px(6.)).h(px(12.)).flex_none().bg(c).opacity(ease(0.7, 1.))));
        e.child(shape(div().absolute().inset_0().bg(track).border_1().border_color(line), 3.)).child(words(low))
            .child(shape(div().absolute().top(px(3.)).left(px(left + 3.)).w(px(right - left - 6.)).h(px(26.)).bg(thumb), 0.))
            .child(div().absolute().top_0().h(px(32.)).left(px(left + 3.)).w(px(right - left - 6.)).overflow_hidden().child(words(ink).left(px(-left - 3.))))
    })
}

impl Shell {
    /// The open projects. A turning ring: agents work there; yellow: one needs you; green: they run; grey: none does.
    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = t(cx); let s = self.store.read(cx); let (starting, failed) = (s.link == Link::Starting, matches!(s.link, Link::Failed(_))); let hover = th.hover; let text2 = th.text_2;
        let mut list: Vec<Value> = s.tabs["tabs"].as_array().cloned().unwrap_or_default(); if list.is_empty() { list.push(json!({ "name": s.workspace, "active": true })); }
        let (many, full, telegram) = (list.len() > 1, s.tabs["max"].as_u64().is_some_and(|m| list.len() as u64 >= m), s.tabs["telegram"].clone()); let max = s.tabs["max"].as_u64().unwrap_or(0); let at = placed("ptabs"); let mut pill = None;
        let tabs = list.into_iter().enumerate().map(|(i, x)| {
            let (id, name, on) = (x["id"].clone(), x["name"].as_str().unwrap_or("").to_string(), x["active"] == json!(true)); let n = |k: &str| x[k].as_u64().unwrap_or(0); let (needs, working, running) = (if lasting(&id, n("needs") > 0, cx) { n("needs") } else { 0 }, n("working"), n("running"));
            let say = if on && failed { "Not connected".to_string() } else if on && starting { "Starting".into() } else if needs > 0 { format!("{needs} need you") } else if working > 0 { format!("{working} working") } else if running > 0 { format!("{running} running") } else { "No agents running".into() };
            let spot = |c: Hsla| div().size(px(7.)).flex_none().rounded_full().bg(c); let dot = if on && failed { spot(th.danger).into_any_element() } else if on && starting { motion::dot(7., th.waiting, None, 0.3, 900).into_any_element() } else if needs > 0 { spot(th.waiting).into_any_element() } else if working > 0 { div().mx(px(-2.)).child(motion::ring(("tab-ring", i), 11., th.working)).into_any_element() } else if running > 0 { spot(th.working).opacity(0.6).into_any_element() } else { spot(th.idle).opacity(0.55).into_any_element() };
            let key = SharedString::from(format!("ptab-{i}")); if on { let b = placed(&key); if b.size.width > px(0.) { pill = Some((f32::from(b.left() - at.left()), f32::from(b.size.width))); } }
            let full_name = x["path"].as_str().filter(|p| !p.is_empty()).unwrap_or(&name).to_string(); let tip = SharedString::from(format!("{full_name} · {say}")); let (c1, c2, n1, n2) = (id.clone(), id.clone(), name.clone(), name.clone());
            row().relative().id(("tab", i)).control(name.clone()).group("ptab").h_full().pl(px(10.)).pr(px(if many { 5. } else { 10. })).gap(px(7.)).max_w(px(210.)).rounded(px(7.)).cursor_pointer().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(if on { th.text } else { th.text_3 }).when(!on, |d| d.hover(move |s| s.text_color(text2)))
                .child(place(key)).child(dot).child(div().min_w_0().truncate().child(name)).when(many && telegram == id && !id.is_null(), |d| d.child(icon("send", 12., th.link)))
                .when(many, |d| d.child(row().id(("tab-x", i)).control("Close project").size(px(18.)).flex_none().justify_center().rounded(px(5.)).when(!on, |d| d.opacity(0.).group_hover("ptab", |s| s.opacity(1.))).soft(hover).child(icon("x", 12., th.text_3)).on_click(cx.listener(move |s, _, _, cx| { cx.stop_propagation(); s.close_tab(c1.clone(), &n1, running, cx); }))).on_mouse_down(MouseButton::Middle, cx.listener(move |s, _, _, cx| s.close_tab(c2.clone(), &n2, running, cx))))
                .tooltip(move |_, cx| super::picker::hint(tip.clone(), cx)).when(!on, |d| d.on_click(cx.listener(move |s, _, _, cx| s.tab("tabs:switch", id.clone(), cx))))
        }).collect::<Vec<_>>();
        let open = self.tab_menu; let plus = icon("plus", 14., th.text_2).with_spring(("tab-plus", 0usize), SpringAnimation::new(motion::spring(cx)).to(if open && self.menu.is_some() { 90f32 } else { 0f32 }), |e, v| e.with_transformation(Transformation::rotate(radians(v.to_radians()))));
        row().flex_none().gap(px(6.)).child(row().flex_none().relative().h(px(32.)).p(px(3.)).gap(px(2.)).rounded(px(10.)).border_1().border_color(th.line_strong).child(place("ptabs")).when_some(pill, |d, (x, w)| d.child(motion::glide_x(div().top(px(2.)).bottom(px(2.)).rounded(px(7.)).bg(th.selected), "ptab-pill", x - 1., w, cx))).children(tabs))
            .child(row().relative().id("tab-new").control("Open a project in a new tab").size(px(28.)).flex_none().justify_center().rounded(px(9.)).border_1().border_color(th.line_strong).child(place("tab-new")).when(full, |d| d.opacity(0.4)).when(!full, |d| d.cursor_pointer().soft(hover).on_click(cx.listener(|s, _, _, cx| s.project_menu(cx)))).child(plus)
                .when(self.menu.is_none(), |d| d.tooltip(move |_, cx| super::picker::hint(if full { format!("Up to {max} projects can be open") } else { keys("New tab (Ctrl+Tab switches)").into() }, cx))))
    }
    pub fn top(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = t(cx); let tabs = self.tabs(cx); let badge = self.remote_badge(cx); let s = self.store.read(cx); let need = s.attention.len(); let (h, h2) = (th.raised, th.hover);
        let usage = ["claude", "codex", "antigravity", "copilot", "opencode"].into_iter().filter_map(|p| {
            let windows=s.usage[p]["windows"].as_array()?;
            if windows.is_empty() && matches!(p, "copilot" | "opencode") {return None}
            let balance=windows.first().and_then(cards::quota_left);
            // Who pays for OpenCode Go works on when the free models are used up: then the plan counts.
            let paid = windows.iter().any(|w| w["limited"] != true); let now = jiff::Timestamp::now();
            let v = windows.iter().filter(|w| !paid || w["limited"] != true).map(|w| if p == "opencode" { cards::used(w, now) } else { w["usedPercent"].as_f64().unwrap_or(0.) }).fold(0f64, f64::max);
            Some(row().relative().id(p).control(pages::provider_name(p)).h(px(32.)).px(px(10.)).rounded_full().cursor_pointer().soft(h2).child(place(p)).on_hover(cx.listener(move |s, h: &bool, _, cx| s.hover_card(cards::About::Usage(p), *h, placed(p), cx))).child(side::meter(p, v as f32, cx)).when_some(balance,|d,q|d.child(div().ml(px(6.)).text_size(px(12.)).text_color(th.text_2).child(format!("{q} left")))).on_click(cx.listener(|s, _, w, cx| s.go("providers", w, cx))))
        }).collect::<Vec<_>>();
        let ctl = |id: &'static str, ic: &'static str, area: WindowControlArea| { let h = if id == "Close" { th.danger } else { h2 }; row().id(id).control(id).w(px(46.)).h(px(34.)).justify_center().window_control_area(area).soft(h).child(icon(ic, if ic == "square" { 11. } else { 15. }, th.text_2)) };
        let on = self.aside_open; let (ask_bg, ask_fg) = if on { (th.primary, th.on_primary) } else { (th.surface, th.text) };
        // What fits: the window's own buttons always do. First the search box gets small, then the limits go, then the words.
        let wide = |k: &str, or: f32| { let w = f32::from(placed(k).size.width); if w > 0. { w } else { or } }; let limits: f32 = ["claude", "codex", "antigravity", "copilot", "opencode"].into_iter().filter(|p| s.usage[*p]["windows"].as_array().is_some_and(|v| !matches!(*p, "copilot" | "opencode") || !v.is_empty())).map(|p| wide(p, if p=="copilot"{178.}else{90.}) + 6.).sum();
        let left = f32::from(window.viewport_size().width) - 140. - wide("ptabs", 120.) - 42. - if badge.is_some() { 170. } else { 0. } - if need > 0 { 182. } else { 0. } - 36. - 80. - 138. - 110.;
        let (roomy, meters, words) = (left > 202. + limits, left > 40. + limits, left > 40.);
        let needs = || motion::rise(row().gap(px(7.)).h(px(30.)).px(px(12.)).flex_none().rounded_full().bg(th.surface).text_size(px(12.5)).child(motion::dot(7., th.waiting, None, 0.35, 1200)).child(if words { format!("{need} {} you", if need == 1 { "agent needs" } else { "agents need" }) } else { need.to_string() }), "needs", -8., 0, cx);
        let (timed, asks, runs) = clock(s.pages.get("schedules:list").and_then(|r| r.as_ref().ok())); let clock_says = if asks > 0 { format!("Schedules, {asks} waiting for approval") } else if runs { "Schedules, active".into() } else { "Schedules".to_string() };
        // Only the empty parts move the window; everything else is a control.
        row().h(px(56.)).flex_none().gap(px(12.))
            .child(row().h_full().pl(px(if cfg!(target_os = "macos") && !window.is_fullscreen() { crate::zoom::lights(window); 90. / (crate::zoom::now() as f32 / 100.) } else { 16. })).gap(px(8.)).flex_none().window_control_area(WindowControlArea::Drag).on_mouse_down(MouseButton::Left, |e, w, cx| if e.click_count == 2 { crate::zoom::title_double_click(w); cx.stop_propagation(); }).child(img("logo-small.png").size(px(24.)).rounded(px(7.))).child(display("Dispatch", 22., cx)))
            .child(div().id("tabs-room").pl(px(8.)).min_w_0().overflow_x_scroll().child(div().flex().child(tabs))).children(badge).child(div().flex_1().h_full().min_w(px(20.)).window_control_area(WindowControlArea::Drag).on_mouse_down(MouseButton::Left, |e, w, cx| if e.click_count == 2 { crate::zoom::title_double_click(w); cx.stop_propagation(); }))
            .when(need > 0, |d| d.child(needs())).when(meters, |d| d.child(row().flex_none().gap(px(6.)).children(usage)))
            // Green while something will run by itself, with the count; the border turns when one waits for approval.
            .child(row().id("schedules").control(clock_says).min_w(px(36.)).h(px(28.)).px(px(9.)).gap(px(5.)).flex_none().justify_center().rounded_full().bg(th.surface).border_1().border_color(if asks > 0 { th.waiting } else { th.line_strong }).cursor_pointer().soft(h).child(icon("clock", 15., if asks == 0 && runs { th.working } else { th.text })).when(timed > 0, |d| d.text_size(px(12.)).child(timed.to_string())).on_click(cx.listener(|s, _, w, cx| s.open_automations(w, cx))))
            .child(row().id("ask").control("Ask").h(px(34.)).px(px(15.)).gap(px(8.)).flex_none().rounded_full().bg(ask_bg).text_color(ask_fg).cursor_pointer().text_size(px(13.)).font_weight(FontWeight::MEDIUM).when(!on, |d| d.soft(h)).child(icon("message-circle-more", 15., ask_fg)).child(tr("Ask")).on_click(cx.listener(|s, _, w, cx| s.toggle_aside(w, cx))))
            .child(row().id("search").control("Search").w(px(if roomy { 202. } else { 40. })).h(px(34.)).px(px(if roomy { 16. } else { 13. })).gap(px(8.)).flex_none().rounded_full().bg(th.surface).cursor_pointer().text_size(px(13.)).text_color(th.text_3).soft(h).child(icon("search", 14., th.text_3)).when(roomy, |d| d.child(tr("Search")).child(div().flex_1()).child(mono(keys("Ctrl K"), 11., cx).text_color(th.text_3))).on_click(cx.listener(|s, _, w, cx| s.toggle_search(w, cx))))
            .when(cfg!(target_os = "macos"), |d| d.child(div().w(px(4.)).flex_none()))
            .when(!window.is_fullscreen() && !cfg!(target_os = "macos"), |d| d.child(row().items_start().h_full().flex_none().child(ctl("Minimise", "minus", WindowControlArea::Min)).child(ctl("Maximise", "square", WindowControlArea::Max)).child(ctl("Close", "x", WindowControlArea::Close))))
    }

    fn rail_item(&self, i: usize, on: bool, high: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = t(cx); let p = &pages::PAGES[i]; let hover = th.hover; let text = th.text;
        let kind = self.store.read(cx).prefs["navIcons"].as_str().unwrap_or("mono").to_string(); let lit = if on || self.hot == Some(i) { th.text } else { th.text_3 };
        let menu_mark: AnyElement = match kind.as_str() { "mono" => row().size_full().justify_center().child(icon(&format!("nav-{}", p.art), 22., lit)).into_any_element(), "color" => row().size_full().justify_center().child(img(SharedString::from(format!("nav-color/{}.svg", match p.id { "chat" => "agent", "extensions" => "tools", x => x }))).size(px(22.))).into_any_element(), _ => img(SharedString::from(format!("rail/{}.png", p.art))).size_full().into_any_element() };
        let art = div().size(px(30.)).child(menu_mark).with_spring(("art", i), SpringAnimation::new(motion::spring(cx)).to(if on { 1f32 } else if self.hot == Some(i) { 0.74 } else { 0f32 }), move |e, v| e.opacity(if kind == "art" { 0.62 + 0.38 * v.clamp(0., 1.) } else { 1. }).relative().top(px(-1.5 * v)));
        col().id(p.id).control(p.label).h(px(high)).w(px(60.)).flex_none().items_center().justify_center().gap(px(if high < RAIL - 4. { 2. } else { 4. })).rounded(px(16.)).cursor_pointer().group("rail").on_hover(cx.listener(move |s, h: &bool, _, cx| { s.hot = if *h { Some(i) } else if s.hot == Some(i) { None } else { s.hot }; cx.notify(); })).when(!on, |d| d.soft(hover)).child(art)
            .child(div().text_size(px(10.5)).when(on, |d| d.font_weight(FontWeight::MEDIUM)).text_color(if on { th.text } else { th.text_3 }).group_hover("rail", move |s| s.text_color(text)).child(tr(p.label))).on_click(cx.listener(move |s, _, w, cx| s.go(p.id, w, cx)))
    }
    /// Pages from the top; Settings always sits at the very bottom. On a short window the buttons are lower, so every page stays in sight.
    pub fn rail(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let last = pages::PAGES.len() - 1; let at = pages::PAGES.iter().position(|p| p.id == self.page).unwrap_or(1); let settings = at == last;
        let high = (((f32::from(window.viewport_size().height) - 56. - 40. - 16. - 17. - 2.) - RAIL_GAP * last as f32) / (last + 1) as f32).floor().clamp(50., RAIL);
        let items: Vec<_> = (0..last).map(|i| self.rail_item(i, i == at && self.page != "tool", high, cx)).collect(); let foot = self.rail_item(last, settings, high, cx);
        let th = t(cx); let pill = || div().w(px(60.)).h(px(high)).rounded(px(16.)).bg(th.selected).border(px(1.5)).border_color(th.text);
        let list = div().relative().when(!settings && self.page != "tool", |d| d.child(motion::glide_y(pill(), "rail-pill", at as f32 * (high + RAIL_GAP), cx))).child(col().relative().items_center().gap(px(RAIL_GAP)).children(items));
        col().w(px(76.)).h_full().flex_none().p(px(8.)).bg(th.surface).rounded(px(26.)).child(div().id("rail").min_h_0().flex_1().overflow_y_scroll().child(list))
            .child(row().justify_center().py(px(8.)).child(div().w(px(34.)).h(px(1.)).bg(th.line_strong)))
            .child(div().relative().flex_none().when(settings, |d| d.child(div().absolute().inset_0().child(motion::rise(pill(), "settings-pill", 0., 0, cx)))).child(div().relative().child(foot)))
    }

    pub fn head(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = t(cx); let s = self.store.read(cx); let agent = s.agents.iter().find(|a| a.name == s.selected).cloned(); let (mode, side, h) = (self.mode, self.side_fits(window, cx) && !self.aside_docks(window, cx), th.hover);
        // With little room the words of the buttons go first, then the chips that would be cut off; the model stays longest.
        let wide = f32::from(window.viewport_size().width) - 100. - self.side_room(window, cx); let wide = wide - if self.files.read(cx).open { let (n, w) = self.files_width(window, cx); (if self.files.read(cx).compact() { n } else { w }) + 10. } else { 0. } - self.live_width(window, cx); let tiny = wide <= 620.;
        // The message box shows model, effort, access and context itself; in the terminal, and with the plain box, they stand here.
        let dials = self.mode == Mode::Chat && super::dials::on(&s.prefs); let routing = s.selected == "boss" && !tiny; let tools = self.live.read(cx).choices(); let few = tiny && tools.len() > 1;
        let seg = |label: &'static str, m: Mode| div().id(label).control(label).w(px(SEG)).h(px(32.)).cursor_pointer().on_click(cx.listener(move |s, _, w, cx| { if s.mode == m { return } s.mode = m; s.visit += 1; s.focus_body(w, cx); cx.notify(); }));
        let tabs = div().relative().flex_none().w(px(SEG * 2.)).h(px(32.)).child(switch(mode == Mode::Terminal, cx)).child(div().absolute().inset_0().flex().child(seg("Chat", Mode::Chat)).child(seg("Terminal", Mode::Terminal)));
        let mut title = row().gap(px(8.)).min_w_0().overflow_hidden();
        if let Some(a) = agent {
            // What everything else in this row takes, with the gaps; the button names what fits.
            let long = |x: &str| x.chars().count() as f32;
            let half = (wide - SEG * 2.) / 2. - 16. - 14. - 32. - if self.files.read(cx).open { 0. } else { 49. } - long(&a.name) * 8.2 - 26.;
            let rest = 32. + SEG * 2. + 14. * 7. + 44. + if routing { 100. } else { 0. } + 34. + 64. + if few { 1. } else { tools.len() as f32 } * 48. + if self.files.read(cx).open { 0. } else { 49. } + 32. + long(&a.name) * 8.2;
            let who = a.name.clone(); title = title.child(row().relative().id("agent-id").gap(px(8.)).mr(px(6.)).flex_none().child(place("agent-id")).on_hover(cx.listener(move |s, h: &bool, _, cx| s.hover_card(cards::About::Agent(who.clone()), *h, placed("agent-id"), cx))).child(provider(&a.provider, 18.)).when(dials && !few || wide > 600. + 100. * tools.len().saturating_sub(1) as f32, |d| d.child(div().font_weight(FontWeight::SEMIBOLD).child(a.name.clone())))).when(!dials && wide > 420., |d| d.child(self.setup_chip(&a, (wide - rest).min(half), cx)));
        }
        let files = self.files.read(cx).open;
        // Both sides take the same room, so the two buttons stand in the middle and stay there, whatever stands beside them.
        let left = row().flex_1().min_w_0().overflow_hidden().gap(px(14.)).when(!files, |d| d.child(row().id("show-files").control("Show files").h(px(30.)).px(px(10.)).gap(px(6.)).flex_none().rounded_full().cursor_pointer().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(th.text_2).soft(h).child(icon("code", 15., th.text_2)).tooltip(|_, cx| super::picker::hint("Files, editor and terminal (Ctrl E)", cx)).on_click(cx.listener(|s, _, w, cx| s.show_files(true, w, cx))))).child(title);
        let right = row().flex_1().justify_end().gap(px(14.))
            .when(!tiny && !dials, |d| d.child(self.ring(cx)))
            .when(routing, |d| d.child(self.routing_chip(cx)))
            .map(|d| d.child(row().id("new-chat").control("New chat").h(px(32.)).px(px(10.)).gap(px(7.)).flex_none().rounded_full().cursor_pointer().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(th.text_2).soft(h).child(icon("plus", 14., th.text_2)).tooltip(|_, cx| super::picker::hint(tr("New chat").to_string(), cx)).on_click(cx.listener(|s, _, _, cx| s.new_chat(cx)))))
            .when(few, |d| { let any = tools.iter().any(|x| x.3); d.child(round("live-all", "wrench", "Live views", cx).when(any, |d| d.bg(th.selected)).child(place("live-all")).on_click(cx.listener(|s, _, _, cx| {
                let l = s.live.read(cx).choices().into_iter().map(|(id, name, _, on)| super::overlay::Item::new(name, move |s, w, cx| s.live.update(cx, |l, cx| l.press(&id, w, cx))).on(on)).collect(); let b = placed("live-all"); s.open_menu(point(b.left(), b.bottom() + px(6.)), l, cx); }))) })
            .children(tools.into_iter().filter(|_| !few).map(|(id, name, mark, on)| { let label = if on { "Hide the live view" } else { "Live view beside the chat" }; let hint = format!("{name}: {}", tr(label));
                row().id(SharedString::from(format!("live-{id}"))).control(hint.clone()).justify_center().size(px(34.)).rounded_full().flex_none().cursor_pointer().when(on, |d| d.bg(th.selected)).soft(h).child(match mark { Some(m) => img(m).size(px(19.)).into_any_element(), None => icon("cube", 17., th.text_2).into_any_element() }).tooltip(move |_, cx| super::picker::hint(hint.clone(), cx)).on_click(cx.listener(move |s, _, w, cx| s.live.update(cx, |l, cx| l.press(&id, w, cx)))) }))
            .when(!tiny, |d| d.child({ let on = self.office.read(cx).open; round("office", "cube", if on { "Hide office" } else { "Office view (Ctrl J)" }, cx).when(on, |d| d.bg(th.selected)).on_click(cx.listener(|s, _, w, cx| s.office.update(cx, |o, cx| o.toggle(w, cx)))) }))
            .child(round("side", "panel-right", if side { "Hide side panel" } else { "Show side panel" }, cx).on_click(cx.listener(|s, _, w, cx| s.toggle_side(w, cx))));
        row().h(px(HEAD)).flex_none().px(px(16.)).gap(px(14.)).child(left).child(tabs).child(right)
    }
    /// How the models of the other agents are chosen.
    fn routing_chip(&self, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let s = self.store.read(cx); let tracking = s.prefs["usageTracking"] == true; let cfg = s.pages.get("routing:get").and_then(|r| r.as_ref().ok()); let is = |k: &str| cfg.is_some_and(|v| v[k] == true);
        let label = if !tracking && (is("auto") || is("hints")) { "Paused" } else if is("auto") { "Auto" } else if is("hints") { "Suggest" } else { "Manual" };
        row().id("routing").control("Model routing").relative().child(place("routing")).h(px(30.)).px(px(9.)).gap(px(5.)).flex_none().rounded_full().cursor_pointer().bg(th.raised).soft(th.hover).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(th.text_2).child(tr(label)).child(icon("chevron-down", 12., th.text_2))
            .tooltip(|_, cx| super::picker::hint(tr("How the models of the other agents are chosen").to_string(), cx)).on_click(cx.listener(|s, _, _, cx| s.routing_menu(placed("routing"), cx))).into_any_element()
    }
    pub fn foot(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let th = t(cx); row().h(px(40.)).flex_none().px(px(18.)).gap(px(18.)).child(self.shelf.clone())
            .children(self.notes_button(cx)).child(self.version(cx))
    }
}

/// What the clock shows: how many schedules are not done, how many wait for approval, and whether one is running.
fn clock(list: Option<&serde_json::Value>) -> (usize, usize, bool) {
    let all = list.and_then(|v| v.as_array()).map(Vec::as_slice).unwrap_or_default(); let n = |st: &str| all.iter().filter(|s| s["status"] == st).count(); (all.len() - n("done"), n("pending"), n("active") > 0)
}
#[cfg(test)]
mod clock_tests {
    use super::clock; use serde_json::json;
    #[::core::prelude::v1::test] fn the_clock_counts_what_is_still_to_run() {
        assert_eq!(clock(None), (0, 0, false)); assert_eq!(clock(Some(&json!([{ "status": "done" }]))), (0, 0, false));
        assert_eq!(clock(Some(&json!([{ "status": "active" }, { "status": "done" }, { "status": "paused" }]))), (2, 0, true)); assert_eq!(clock(Some(&json!([{ "status": "pending" }, { "status": "active" }]))), (2, 1, true));
    }
}
