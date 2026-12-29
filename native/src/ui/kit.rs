//! Small building blocks every screen uses. They only know theme tokens.
use crate::pic::{Pic, img};
use crate::theme::t; pub use crate::lang::tr;
use crate::motion::Soft as _;
use gpui_kit::{base::{ObservedElement, TestSupportExt as _}, prelude::FluentBuilder as _, *};

/// A sentence with values in it, in both languages.
macro_rules! localized {
    ($en:literal, $tr:literal $(, $value:expr)* $(,)?) => {
        if crate::lang::turkish() { format!($tr $(, $value)*) } else { format!($en $(, $value)*) }
    }
}
pub(crate) use localized;
/// The modifiers as the app's shortcuts read them: Cmd on the mac is what Ctrl is on Windows.
pub fn app_keys(m: Modifiers) -> Modifiers { if cfg!(target_os = "macos") && m.platform { Modifiers { control: true, platform: false, ..m } } else { m } }
/// An app shortcut as it is written on screen: Cmd (⌘) on the mac where Windows says Ctrl.
pub fn keys(s: &str) -> String { if cfg!(target_os = "macos") { s.replace("Ctrl", "⌘") } else { s.to_string() } }
pub fn icon(name: &str, size: f32, color: Hsla) -> Svg { svg().path(SharedString::from(format!("icons/{name}.svg"))).size(px(size)).flex_none().text_color(color) }
pub fn row() -> Div { div().flex().items_center() }
pub fn col() -> Div { div().flex().flex_col() }
pub fn display(text: impl Into<SharedString>, size: f32, cx: &App) -> Div { div().font_family(t(cx).fonts.display.clone()).font_weight(FontWeight::BOLD).text_size(px(size)).line_height(relative(1.05)).child(SharedString::from(crate::lang::heading(text))) }
/// A name the user gave, in the type of the headlines. It keeps its own spelling in every language.
pub fn spelled(text: impl Into<SharedString>, size: f32, cx: &App) -> Div { div().font_family(t(cx).fonts.display.clone()).font_weight(FontWeight::BOLD).text_size(px(size)).line_height(relative(1.05)).child(SharedString::from(text.into().to_uppercase())) }
pub fn mono(text: impl Into<SharedString>, size: f32, cx: &App) -> Div { div().font_family(t(cx).fonts.mono.clone()).text_size(px(size)).child(text.into()) }
pub fn panel(cx: &App) -> Div { let th = t(cx); col().bg(th.surface).rounded(px(th.shape.lg)).overflow_hidden() }
pub fn provider(id: &str, size: f32) -> Pic { match id { "claude" | "codex" | "antigravity" | "gemini" | "copilot" | "opencode" | "qoder" => img(SharedString::from(format!("providers/{id}.svg"))), _ => crate::assets::own_icon(id) }.size(px(size)).flex_none() }
/// A round button that answers the pointer at once.
/// Says what a control is: to screen readers, and to the tests that click through the app.
pub type Press = ObservedElement<Stateful<Div>>;
pub trait Control { fn control(self, label: impl Into<SharedString>) -> Press; }
impl Control for Stateful<Div> { fn control(self, label: impl Into<SharedString>) -> Press { self.role(Role::Button).aria_label(tr(label)).test_support() } }
pub fn round(id: impl Into<ElementId>, name: &str, label: &'static str, cx: &App) -> Press { let th = t(cx); row().id(id).control(label).justify_center().size(px(34.)).rounded_full().flex_none().cursor_pointer().feel(white().opacity(0.11), white().opacity(0.12)).child(crate::motion::live_icon(name, 17., th.text_2, th.text)).tooltip(move |_, cx| super::picker::hint(tr(label).to_string(), cx)) }
pub fn pill(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, cx: &App) -> Press { let th = t(cx); let (h, sel) = (th.hover, th.selected); let label = tr(label); row().id(id).control(label.clone()).px(px(12.)).h(px(30.)).rounded_full().flex_none().cursor_pointer().text_size(px(13.)).text_color(if on { th.text } else { th.text_2 }).when(on, |d| d.bg(sel)).when(!on, |d| d.bg(th.raised)).soft(h).child(tr(label)) }
pub fn empty(title: &str, hint: &str, cx: &App) -> Div { let th = t(cx); col().items_center().justify_center().gap(px(8.)).size_full().child(display(title.to_string(), 26., cx)).child(div().text_color(th.text_2).text_size(px(13.)).child(tr(hint.to_string()))) }
thread_local! { static PLACES: std::cell::RefCell<std::collections::HashMap<SharedString, Bounds<Pixels>>> = Default::default(); }
/// Remembers where its parent is on screen, so a list or a card can open right under it.
pub fn place(key: impl Into<SharedString>) -> impl IntoElement { let key = key.into(); canvas(move |b, _, _| PLACES.with_borrow_mut(|m| { m.insert(key, b); }), |_, _, _, _| {}).absolute().inset_0() }
pub fn placed(key: &str) -> Bounds<Pixels> { PLACES.with_borrow(|m| m.get(key).copied().unwrap_or_default()) }
/// On or off: the knob glides across.
pub fn switch(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, cx: &App) -> Press {
    let th = t(cx); let (a, b) = (if on { th.switch_on } else { th.line_strong }, th.text_3);
    div().id(id).control(label).relative().flex_none().w(px(32.)).h(px(20.)).rounded_full().bg(a).cursor_pointer().when(!on, |d| d.soft(b))
        .child(div().absolute().top(px(2.)).size(px(16.)).rounded_full().bg(white()).with_spring("knob", SpringAnimation::new(crate::motion::spring(cx)).to(if on { 14f32 } else { 2f32 }), |e, v| e.left(px(v))))
}
/// Asks the core for something and hands the answer back to the page that asked.
pub fn ask<T: 'static>(store: &Entity<crate::model::Store>, channel: &'static str, args: serde_json::Value, window: &mut Window, cx: &mut Context<T>, then: impl FnOnce(&mut T, anyhow::Result<serde_json::Value>, &mut Window, &mut Context<T>) + 'static) {
    let Some(core) = store.read(cx).core.clone() else { return }; let job = cx.background_spawn(async move { core.invoke(channel, args) });
    cx.spawn_in(window, async move |this, cx| { let r = job.await; let _ = this.update_in(cx, |s, w, cx| { then(s, r, w, cx); cx.notify(); }); }).detach();
}
/// Tests cannot press a window of the system, so they name the path beforehand.
fn chosen() -> Option<std::path::PathBuf> { if cfg!(feature = "ui-driver") { std::env::var_os("DISPATCH_NATIVE_PICK").map(Into::into) } else { None } }
/// One file or folder for the agents' side: on another computer its own list comes up instead of the window of this system.
pub async fn choose(local: impl std::future::Future<Output = Option<std::path::PathBuf>>, options: serde_json::Value, cx: &gpui_kit::AsyncApp) -> Option<std::path::PathBuf> {
    if !crate::core::away() { return local.await }
    cx.background_executor().spawn(async move { crate::core::ask("core:pick", serde_json::json!([options])).ok()?.as_str().map(Into::into) }).await
}
/// Asks for one folder.
pub async fn folder(cx: &gpui_kit::AsyncApp) -> Option<std::path::PathBuf> { let cx2 = cx.clone(); choose(async move { cx2.update(|cx| cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None })).await.ok()?.ok()??.into_iter().next() }, serde_json::json!({ "folder": true }), cx).await }
/// Asks for one file, or one folder.
pub fn pick_path<T: 'static>(files: bool, window: &mut Window, cx: &mut Context<T>, then: impl FnOnce(&mut T, std::path::PathBuf, &mut Window, &mut Context<T>) + 'static) { pick_from(crate::core::away(), files, window, cx, then) }
/// `there`: from the other computer, else always from this one (a picture that is read here).
pub fn pick_from<T: 'static>(there: bool, files: bool, window: &mut Window, cx: &mut Context<T>, then: impl FnOnce(&mut T, std::path::PathBuf, &mut Window, &mut Context<T>) + 'static) {
    if let Some(p) = chosen() { cx.defer_in(window, move |s, w, cx| { then(s, p, w, cx); cx.notify(); }); return }
    let p = (!there).then(|| cx.prompt_for_paths(PathPromptOptions { files, directories: !files, multiple: false, prompt: None }));
    cx.spawn_in(window, async move |this, cx| { let here = async move { p?.await.ok()?.ok()??.into_iter().next() }; if let Some(p) = if there { choose(here, serde_json::json!({ "folder": !files }), cx).await } else { here.await } { let _ = this.update_in(cx, |s, w, cx| { then(s, p, w, cx); cx.notify(); }); } }).detach();
}
/// Asks where a .dispatch file should go, starting in Documents.
pub fn save_path<T: 'static>(name: &str, window: &mut Window, cx: &mut Context<T>, then: impl FnOnce(&mut T, String, &mut Window, &mut Context<T>) + 'static) {
    if let Some(p) = chosen() { cx.defer_in(window, move |s, w, cx| { then(s, p.to_string_lossy().into_owned(), w, cx); cx.notify(); }); return }
    let dir = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| std::path::PathBuf::from(h).join("Documents")).filter(|p| p.exists()).unwrap_or_default(); let name = format!("{name}.dispatch"); let at = (!crate::core::away()).then(|| cx.prompt_for_new_path(&dir, Some(&name)));
    cx.spawn_in(window, async move |this, cx| { if let Some(p) = choose(async move { at?.await.ok()?.ok()? }, serde_json::json!({ "save": true, "name": name }), cx).await { let p = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dispatch")) { p } else { std::path::PathBuf::from(format!("{}.dispatch", p.to_string_lossy())) }; let _ = this.update_in(cx, |s, w, cx| { then(s, p.to_string_lossy().into_owned(), w, cx); cx.notify(); }); } }).detach();
}
/// A tick box; the thing around it is what gets clicked.
pub fn checkbox(on: bool, cx: &App) -> Div { let th = t(cx); row().size(px(16.)).flex_none().justify_center().rounded(px(5.)).border_1().border_color(if on { th.text } else { th.text_3 }).when(on, |d| d.bg(th.text).child(icon("check", 12., th.bg))) }
/// A main button (white) or a quiet one; off means it cannot be pressed yet.
pub fn button(id: &'static str, label: impl Into<SharedString>, main: bool, off: bool, cx: &App) -> Press { let l = tr(label); named(id, l.clone(), l, main, off, cx) }
/// The answer that turns someone's request down: red words, and a red button under the pointer. Cancel only closes a window, so it stays grey.
pub fn refuse(id: impl Into<ElementId>, label: impl Into<SharedString>, off: bool, cx: &App) -> Press {
    let th = t(cx); let label = tr(label); let red = th.danger;
    row().id(id).control(label.clone()).h(px(34.)).px(px(16.)).flex_none().justify_center().rounded_full().text_size(px(13.)).font_weight(FontWeight::MEDIUM).map(|d| if off { d.text_color(th.text_3) } else { d.text_color(red).cursor_pointer().hover(move |s| s.bg(red).text_color(white())) }).child(label)
}
/// Whether an answer from an agent's own menu says no. "Yes, and don't ask again" does not.
pub fn refuses(label: &str) -> bool { let l = label.trim().to_lowercase(); let word = l.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’').next().unwrap_or(""); ["no", "deny", "reject", "decline", "refuse", "don't", "don’t", "disallow", "block", "abort", "exit"].contains(&word) }
/// A button that shows a sign and is called something else.
pub fn named(id: &'static str, name: impl Into<SharedString>, label: SharedString, main: bool, off: bool, cx: &App) -> Press {
    let th = t(cx);
    let d = row().id(id).control(name).h(px(34.)).px(px(16.)).flex_none().justify_center().rounded_full().text_size(px(13.)).font_weight(FontWeight::MEDIUM);
    let d = if off { d.bg(th.raised).text_color(th.text_3) } else if main { d.bg(th.primary).text_color(th.on_primary).cursor_pointer().feel(black().opacity(0.14), black().opacity(0.16)) } else { let lit = th.text; d.text_color(th.text_2).cursor_pointer().hover(move |s| s.text_color(lit)).feel(white().opacity(0.11), white().opacity(0.12)) };
    d.child(tr(label))
}
/// The row of sections on top of a page, with one pill that glides under the chosen one.
pub fn section_tabs(id: &'static str, names: &[&'static str], at: usize, pick: impl Fn(usize, &mut Window, &mut App) + 'static, cx: &App) -> Div {
    let th = t(cx); let pick = std::rc::Rc::new(pick);
    row().flex_none().px(px(16.)).py(px(10.)).child(div().relative().p(px(3.)).rounded_full().bg(th.bg).child(crate::motion::glide_x(div().top(px(3.)).h(px(26.)).rounded_full().bg(th.selected), id, 3. + 104. * at as f32, 104., cx))
        .child(row().relative().children(names.iter().enumerate().map(|(i, n)| { let pick = pick.clone(); let hi = th.text; row().id((id, i)).control(*n).w(px(104.)).h(px(26.)).justify_center().rounded_full().cursor_pointer().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(if i == at { th.text } else { th.text_3 }).hover(move |s| s.text_color(hi)).child(tr(*n)).on_click(move |_, w, cx| pick(i, w, cx)) }))))
}

/// A text field in the look every page shares.
/// The ground of everything one can fill in: a soft fill without a line round it, a little lighter while one writes in it.
pub fn well(cx: &App) -> Div { div().rounded(px(12.)).bg(well_bg(cx)) }
pub fn well_bg(cx: &App) -> Hsla { t(cx).text.opacity(0.065) }
fn lit(d: Div, at: &FocusHandle, cx: &App) -> Div { let on = t(cx).text.opacity(0.115); d.track_focus(at).in_focus(move |s| s.bg(on)) }
pub fn input_box(e: &Entity<gpui_kit::component::input::InputState>, cx: &App) -> Div { lit(well(cx), &e.focus_handle(cx), cx).flex_1().min_w_0().px(px(4.)).text_size(px(13.)).child(gpui_kit::component::input::Input::new(e).appearance(false).bordered(false)) }
/// The same for several lines.
pub fn area_box(e: &Entity<gpui_kit::component::input::TextareaState>, cx: &App) -> Div { lit(well(cx), &e.focus_handle(cx), cx).flex_1().min_w_0().px(px(4.)).py(px(2.)).text_size(px(13.)).child(gpui_kit::component::input::Textarea::new(e).appearance(false).bordered(false)) }
/// A field with its name above it and a quiet word about it.
pub fn labeled(name: impl Into<SharedString>, hint: &str, child: impl IntoElement, cx: &App) -> Div {
    let th = t(cx); col().min_w_0().gap(px(6.)).child(div().flex().flex_wrap().gap(px(6.)).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(th.text_2).child(tr(name)).when(!hint.is_empty(), |d| d.child(div().text_color(th.text_3).font_weight(FontWeight::NORMAL).child(tr(hint.to_string()))))).child(child)
}
/// A choice between a few words, with a pill that glides under the chosen one (white when it is a main choice).
pub fn segment(id: &'static str, items: &[(&str, Option<usize>)], at: usize, white: bool, pick: impl Fn(usize, &mut Window, &mut App) + 'static, cx: &App) -> Div {
    let th = t(cx); let pick = std::rc::Rc::new(pick); let wide = |i: &(&str, Option<usize>)| 7.3 * tr(i.0.to_string()).chars().count() as f32 + 30. + i.1.map(|n| 6. + 7. * n.to_string().len() as f32).unwrap_or(0.); let mut x = 3.; for i in &items[..at.min(items.len())] { x += wide(i); }
    div().flex_none().relative().p(px(3.)).rounded_full().bg(th.bg).child(crate::motion::glide_x(div().top(px(3.)).h(px(28.)).rounded_full().bg(if white { th.primary } else { th.selected }), id, x, items.get(at).map(wide).unwrap_or(0.), cx))
        .child(row().relative().children(items.iter().enumerate().map(|(i, it)| { let pick = pick.clone(); let on = i == at; let name = tr(it.0.to_string()); row().id((id, i)).control(name.clone()).w(px(wide(it))).h(px(28.)).gap(px(6.)).justify_center().rounded_full().cursor_pointer().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(if on && white { th.on_primary } else if on { th.text } else { th.text_3 }).child(name).when_some(it.1, |d, n| d.child(mono(n.to_string(), 11., cx).text_color(th.text_3))).on_click(move |_, w, cx| pick(i, w, cx)) })))
}
thread_local! { static GROUPS: std::cell::RefCell<std::collections::HashMap<SharedString, (f32, f32)>> = Default::default(); }
/// A part of a settings page: its name stays at the top of the page while its rows go by.
pub fn section(key: SharedString, name: &'static str, rows: Vec<AnyElement>, scroll: &ScrollHandle, cx: &App) -> Div {
    let gone = -f32::from(scroll.offset().y); let (top, tall) = GROUPS.with_borrow(|g| g.get(&key).copied()).unwrap_or((f32::MAX, 0.)); let down = (gone - top).clamp(0., (tall - 56.).max(0.)); let s = scroll.clone();
    div().relative().flex().items_start().gap(px(32.)).mb(px(36.)).child(canvas(move |b, window, _| { let now = (f32::from(b.top() - s.bounds().top() - s.offset().y), f32::from(b.size.height)); GROUPS.with_borrow_mut(|g| { let old = g.insert(key, now); if old.is_none_or(|o| (o.0 - now.0).abs() > 0.5 || (o.1 - now.1).abs() > 0.5) && now.0 < gone + 1. { let v = window.current_view(); window.on_next_frame(move |_, cx| cx.notify(v)); } }); }, |_, _, _, _| {}).absolute().inset_0())
        .child(div().relative().top(px(down)).w(px(200.)).flex_none().pt(px(16.)).child(display(name, 24., cx))).child(col().flex_1().min_w_0().children(rows))
}

/// A word of a headline. It lights up softly when it is chosen, and half way under the pointer.
#[derive(IntoElement)]
struct Word { id: ElementId, label: &'static str, size: f32, on: bool }
impl RenderOnce for Word {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let th = t(cx); let hot = window.use_keyed_state((self.id.clone(), "hot"), cx, |_, _| false); let to = if self.on { 1f32 } else if *hot.read(cx) { 0.6 } else { 0. }; let (low, high) = (th.line_strong.blend(th.text_3.opacity(0.75)), th.text);
        div().id((self.id.clone(), "word")).on_hover(move |h, _, cx| { let h = *h; hot.update(cx, |v, cx| if *v != h { *v = h; cx.notify(); }); })
            .child(display(self.label, self.size, cx).whitespace_nowrap().with_spring((self.id, "lit"), SpringAnimation::new(SpringConfig::new(420., 42., 1.)).to(to), move |e, v| e.text_color(Hsla::from(crate::motion::mix(low, high, v)))))
    }
}
/// The headline of a page. Where a page has several parts, their names are the headline: the chosen one is white, the others wait beside it.
pub fn headline(id: &'static str, names: &[&'static str], at: usize, pick: impl Fn(usize, &mut Window, &mut App) + 'static, cx: &App) -> Div { words(id, names, at, 46., 26., pick, cx) }
pub fn words(id: &'static str, names: &[&'static str], at: usize, size: f32, gap: f32, pick: impl Fn(usize, &mut Window, &mut App) + 'static, _: &App) -> Div {
    let pick = std::rc::Rc::new(pick);
    // The room between two words belongs to them, so the pointer never falls between.
    row().flex_wrap().ml(px(-gap / 2.)).children(names.iter().enumerate().map(|(i, n)| { let pick = pick.clone(); div().id((id, i)).control(*n).px(px(gap / 2.)).cursor_pointer().child(Word { id: (SharedString::from(id), i).into(), label: n, size, on: i == at }).on_click(move |_, w, cx| pick(i, w, cx)) }))
}
/// How wide a page of rows may get: more on a large screen, but never so wide that a row falls apart.
pub fn measure(window: &Window) -> f32 { let room = f32::from(window.viewport_size().width) - 100.; 1104. + (room - 1340.).max(0.) * 0.36 }
/// The list at the left of a page of panes.
pub fn pane(window: &Window) -> f32 { (f32::from(window.viewport_size().width) * 0.16).clamp(264., 400.) }
/// What stands under the headline of a page of panes. The line under it parts the page from its head.
pub fn bar(cx: &App) -> Div { row().flex_none().flex_wrap().w_full().min_h(px(34.)).gap(px(10.)).px(px(16.)).pb(px(12.)).border_b_1().border_color(t(cx).line) }
/// The top of a page: its headline at the left, what one can do on it at the right. The same place on every page.
pub fn page_head(title: Div, acts: Vec<AnyElement>) -> Div { div().flex_none().w_full().max_w(px(1104.)).mx_auto().px(px(32.)).pt(px(24.)).pb(px(18.)).child(row().flex_wrap().min_h(px(49.)).gap_x(px(16.)).gap_y(px(10.)).child(title.flex_grow(1.).flex_shrink_0().max_w_full()).children(acts)) }
/// A button on the ground of the page, for things one does there.
pub fn quiet(id: &'static str, label: impl Into<SharedString>, off: bool, cx: &App) -> Press { let b = button(id, label, false, off, cx).h(px(32.)); if off { b } else { b.bg(t(cx).raised) } }

/// One thing in a list that stands on the ground of the page: its picture, its name with a word about it, how it is, and the one thing to do with it.
#[derive(Default)]
pub struct Entry { pub art: Option<AnyElement>, pub name: String, pub marks: Vec<AnyElement>, pub text: String, pub state: String, pub off: bool, pub acts: Vec<AnyElement>, /// Whether what lies under it is open; none when there is nothing under it.
    pub open: Option<bool>, /// The word about it stands in what opens under it, so it steps back there.
    pub told: bool, /// The name is not a word of the app.
    pub given: bool }
/// The plate under the pointer grows outwards, so no word leaves its line.
pub fn entry(id: impl Into<SharedString>, label: impl Into<SharedString>, e: Entry, click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, cx: &App) -> Press {
    let th = t(cx); let id = id.into(); let id2 = id.clone(); let low = if e.off { th.text_3 } else { th.text };
    let chev = e.open.map(|o| icon("chevron-down", 16., th.text_3).with_spring((id.clone(), 3usize), SpringAnimation::new(SpringConfig::new(300., 34., 1.)).to(if o { 180f32 } else { 0f32 }), |e, v| e.with_transformation(Transformation::rotate(radians(v.to_radians())))));
    let acts = (!e.acts.is_empty()).then(|| row().id("acts").flex_none().gap(px(4.)).children(e.acts).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(|_, _, cx| cx.stop_propagation()));
    row().id(id.clone()).group(id).control(label).relative().mx(px(-14.)).px(px(14.)).min_h(px(64.)).py(px(10.)).gap(px(16.)).rounded(px(16.)).cursor_pointer().soft(th.text.opacity(0.045)).children(e.art.map(|a| row().size(px(40.)).flex_none().justify_center().child(a)))
        .child(col().flex_1().min_w_0().gap(px(3.)).child(row().gap(px(8.)).child((if e.given { spelled(e.name, 19., cx) } else { display(e.name, 19., cx) }).min_w_0().truncate().text_color(low)).children(e.marks)).when(!e.text.is_empty(), |d| d.child(div().truncate().text_size(px(13.)).text_color(if e.off { th.text_3 } else { th.text_2 }).child(e.text).map(|x| if e.told { x.with_spring((id2, 4usize), SpringAnimation::new(SpringConfig::new(420., 42., 1.)).to(if e.open == Some(true) { 0f32 } else { 1f32 }), |e, v| e.opacity(v.clamp(0., 1.))).into_any_element() } else { x.into_any_element() }))))
        .when(!e.state.is_empty(), |d| d.child(div().flex_none().max_w(px(240.)).truncate().text_size(px(13.)).text_color(th.text_2).child(tr(e.state)))).children(acts).children(chev).on_click(click)
}
/// Markdown the way the app shows it everywhere: words can be selected, and every block of code has its language and a copy button in the corner.
pub fn reading(v: &Entity<gpui_kit::component::text::TextViewState>) -> gpui_kit::component::text::TextView { gpui_kit::component::text::TextView::new(v).selectable(true).code_block_actions(|b, _, _| Snippet { lang: b.lang().unwrap_or_default(), code: b.code() }) }
/// The corner of a block of code. Its first line starts right at the top: the corner takes no line of its own.
#[derive(IntoElement)] struct Snippet { lang: SharedString, code: SharedString }
impl RenderOnce for Snippet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let done = window.use_keyed_state("copied", cx, |_, _| 0usize); let ok = *done.read(cx) % 2 == 1; let th = t(cx); let code = self.code;
        row().mt(px(3.)).gap(px(4.)).pl(px(8.)).font_family(th.fonts.ui.clone()).when(!self.lang.is_empty(), |d| d.child(div().text_size(px(12.)).line_height(px(16.)).text_color(th.text_3).child(self.lang)))
            .child(row().id("copy-code").control("Copy code").justify_center().size(px(28.)).rounded(px(8.)).flex_none().cursor_pointer().soft(th.hover).child(icon(if ok { "check" } else { "copy" }, 14., if ok { th.text } else { th.text_2 })).tooltip(move |_, cx| super::picker::hint(tr(if ok { "Copied" } else { "Copy" }).to_string(), cx))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.to_string())); let at = done.update(cx, |n, cx| { *n += if *n % 2 == 1 { 2 } else { 1 }; cx.notify(); *n });
                    let done = done.downgrade(); cx.spawn(async move |cx| { cx.background_executor().timer(std::time::Duration::from_millis(1500)).await; let _ = done.update(cx, |n, cx| if *n == at { *n += 1; cx.notify(); }); }).detach();
                }))
    }
}
