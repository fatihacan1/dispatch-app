//! What floats above the window: menus, questions, and the side chat.
use super::{Shell, kit::*, picker::{Changed, Choice, Picker}};
use crate::{model::Store, motion::{self, Soft as _}, theme::t};
use gpui_kit::{component::{input::{InputEvent, Textarea, TextareaState}, text::{TextView, TextViewState}}, prelude::FluentBuilder as _, *};
use serde_json::{Value, json};
use std::{collections::HashMap, rc::Rc};

pub type Act = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;
#[derive(Clone)]
pub struct Item { pub label: String, pub on: bool, pub danger: bool, pub provider: Option<String>, pub icon: &'static str, pub hint: String, pub under: String, pub line: bool, pub act: Act }
impl Item {
    pub fn new(label: impl Into<String>, act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) -> Self { Self { label: label.into(), on: false, danger: false, provider: None, icon: "", hint: String::new(), under: String::new(), line: false, act: Rc::new(act) } }
    pub fn icon(mut self, name: &'static str) -> Self { self.icon = name; self }
    /// Small words at the end of the line, such as its keys.
    pub fn hint(mut self, text: &str) -> Self { self.hint = text.into(); self }
    /// A small second line.
    pub fn under(mut self, text: String) -> Self { self.under = text; self }
    /// A thin line above it, where another group starts.
    pub fn line(mut self, on: bool) -> Self { self.line = on; self }
    pub fn on(mut self, on: bool) -> Self { self.on = on; self }
    pub fn danger(mut self) -> Self { self.danger = true; self }
    pub fn provider(mut self, p: &str) -> Self { self.provider = Some(p.into()); self }
}
#[derive(Clone)]
pub struct Menu { pub at: Point<Pixels>, pub items: Vec<Item>, pub id: u64, /// The field it belongs to: the list is as wide and opens right under it.
    pub under: Option<Bounds<Pixels>>, pub scroll: ScrollHandle }
#[derive(Clone)]
pub struct Confirm { pub title: String, pub text: String, pub button: &'static str, pub danger: bool, pub act: Act }

/// What a page asks of the window around it.
#[derive(Clone)]
pub enum Ask { Menu(Point<Pixels>, Vec<Item>), Drop(Bounds<Pixels>, Vec<Item>), Confirm(Confirm), Go(&'static str), Project(String), Moved(String) }

/// A drop-down field. Its list opens right under it, as wide as the field.
pub fn select<T: EventEmitter<Ask>>(id: impl Into<ElementId>, label: impl Into<SharedString>, now: String, options: Vec<(String, String)>, width: Option<f32>, put: impl Fn(&mut T, String, &mut Window, &mut Context<T>) + 'static, cx: &mut Context<T>) -> AnyElement { choose(false, id, label, now, options, width, put, cx) }
/// The same without a ground of its own, for the end of a line that already says what it is.
pub fn value<T: EventEmitter<Ask>>(id: impl Into<ElementId>, label: impl Into<SharedString>, now: String, options: Vec<(String, String)>, width: Option<f32>, put: impl Fn(&mut T, String, &mut Window, &mut Context<T>) + 'static, cx: &mut Context<T>) -> AnyElement { choose(true, id, label, now, options, width, put, cx) }
#[allow(clippy::too_many_arguments)]
fn choose<T: EventEmitter<Ask>>(bare: bool, id: impl Into<ElementId>, label: impl Into<SharedString>, now: String, options: Vec<(String, String)>, width: Option<f32>, put: impl Fn(&mut T, String, &mut Window, &mut Context<T>) + 'static, cx: &mut Context<T>) -> AnyElement {
    let th = t(cx); let name = options.iter().find(|o| o.0 == now).map(|o| o.1.clone()).unwrap_or_else(|| now.clone()); let me = cx.entity().downgrade(); let put = Rc::new(put); let id: ElementId = id.into(); let key: SharedString = format!("{}-{id}", cx.entity_id()).into(); let key2 = key.clone();
    row().relative().id(id).control(label).map(|d| match width { Some(w) => d.w(px(w)).flex_none(), None if bare => d.max_w_full(), None => d.w_full() }).h(px(if bare { 30. } else { 34. })).px(px(if bare { 10. } else { 12. })).gap(px(8.)).rounded(px(12.)).when(!bare, |d| d.bg(well_bg(cx))).cursor_pointer().soft(th.hover).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD)
        .child(place(key2)).child(div().map(|d| if bare && width.is_none() { d } else { d.flex_1() }).min_w_0().truncate().child(tr(name))).child(icon("chevron-down", 12., th.text_3))
        .on_click(cx.listener(move |_, _, _, cx| {
            let items = options.iter().map(|(v, n)| { let (me, put, v2) = (me.clone(), put.clone(), v.clone()); Item::new(n.clone(), move |_, w, cx| { let _ = me.update(cx, |s, cx| put(s, v2.clone(), w, cx)); }).on(*v == now) }).collect();
            cx.emit(Ask::Drop(placed(&key), items));
        })).into_any_element()
}

/// A small window over everything, opened by a page. Escape or a click beside it closes it.
pub fn modal<T: 'static>(id: &'static str, title: String, width: f32, body: AnyElement, foot: AnyElement, close: Rc<dyn Fn(&mut Window, &mut App)>, window: &Window, cx: &mut Context<T>) -> AnyElement {
    let th = t(cx); let size = window.viewport_size(); let (c1, c2, c3) = (close.clone(), close.clone(), close);
    // Three questions carry a piece of the courier print that says what they are about; it runs out into the window. A low window goes without.
    let scene = match id { "account-question" => Some(("scene-handover.jpg", 210.)), "trust" => Some(("scene-gate.jpg", 200.)), "server-question" => Some(("scene-kura.jpg", 200.)), _ => None }.filter(|_| size.height > px(560.)).map(|(file, h)| { let bg = th.surface;
        div().relative().flex_none().w_full().h(px(h)).child(crate::pic::img(file).absolute().inset_0().size_full().object_fit(ObjectFit::Cover).rounded_t(px(24.)))
            .child(div().absolute().left_0().right_0().bottom_0().h(px(h * 0.5)).bg(linear_gradient(180., linear_color_stop(bg.opacity(0.), 0.), linear_color_stop(bg, 0.96)))) });
    // A form of its own: the picture stands beside it, from edge to edge, and gives way in a narrow window.
    let beside = match id { "server-form" => Some("scene-lantern.jpg"), "vpn-form" => Some("scene-gate.jpg"), _ => None };
    if let Some(file) = beside { let wide = size.width > px(width + 40.); let w = if wide { width } else { width - 280. };
        let form = col().flex_1().min_w_0().child(row().flex_none().pl(px(32.)).pr(px(18.)).pt(px(22.)).pb(px(14.)).child(display(title, 32., cx).flex_1().min_w_0().truncate()).child(round("modal-x", "x", "Close", cx).on_click(move |_, w, cx| c1(w, cx))))
            .child(div().id("modal-body").flex_1().min_h_0().overflow_y_scroll().px(px(32.)).pb(px(20.)).child(body)).child(div().flex_none().px(px(32.)).pt(px(14.)).pb(px(24.)).child(foot));
        let card = div().flex().w(px(w)).max_h(size.height - px(48.)).rounded(px(24.)).bg(th.surface).shadow_lg().overflow_hidden().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(wide, |d| d.child(div().relative().w(px(280.)).flex_none().child(crate::pic::img(file).absolute().inset_0().size_full().object_fit(ObjectFit::Cover).rounded_l(px(24.))))).child(form);
        return deferred(anchored().position(point(px(0.), px(0.))).child(div().id(id).w(size.width).h(size.height).occlude().bg(black().opacity(0.66)).flex().items_center().justify_center()
            .on_mouse_down(MouseButton::Left, move |_, w, cx| c2(w, cx)).on_key_down(move |e, w, cx| if e.keystroke.key == "escape" { c3(w, cx); cx.stop_propagation(); }).child(motion::rise(card, (id, 1usize), 10., 0, cx)))).with_priority(1).into_any_element();
    }
    let card = col().w(px(width)).max_h(size.height * 0.88).rounded(px(24.)).bg(th.surface).shadow_lg().overflow_hidden().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).map(|d| match scene { Some(s) => d.child(s), None => d })
        .child(row().flex_none().pl(px(20.)).pr(px(14.)).pt(px(14.)).pb(px(10.)).child(display(title, 24., cx).flex_1()).when(!["trust", "server-question"].contains(&id), |d| d.child(round("modal-x", "x", "Close", cx).on_click(move |_, w, cx| c1(w, cx)))))
        .child(div().id("modal-body").flex_1().min_h_0().overflow_y_scroll().px(px(20.)).py(px(8.)).child(body)).child(div().flex_none().px(px(20.)).map(|d| if id == "account-question" { d.pb(px(12.)) } else { d.pt(px(12.)).pb(px(16.)) }).child(foot));
    deferred(anchored().position(point(px(0.), px(0.))).child(div().id(id).w(size.width).h(size.height).occlude().bg(black().opacity(0.66)).flex().items_center().justify_center()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| c2(w, cx)).on_key_down(move |e, w, cx| if e.keystroke.key == "escape" { c3(w, cx); cx.stop_propagation(); }).child(motion::rise(card, (id, 1usize), 16., 0, cx)))).with_priority(1).into_any_element()
}
/// A terminal that rises from the bottom of a page while something installs, signs in or runs.
pub fn drawer<T: 'static>(words: String, hint: &str, close: AnyElement, view: Entity<crate::term::TerminalView>, cx: &mut Context<T>) -> AnyElement { drawer_in(false, words, hint, close, view, cx) }
/// `fills`: the place it is put in sets its height, so a page can fold it away.
pub fn drawer_in<T: 'static>(fills: bool, words: String, hint: &str, close: AnyElement, view: Entity<crate::term::TerminalView>, cx: &mut Context<T>) -> AnyElement {
    let th = t(cx);
    motion::rise(col().when(!fills, |d| d.h(relative(0.42)).min_h(px(220.)).flex_none()).when(fills, |d| d.size_full()).border_t_1().border_color(th.line).bg(th.term_bg)
        .child(row().flex_none().gap(px(12.)).pl(px(20.)).pr(px(12.)).py(px(8.)).bg(th.surface).child(div().flex_none().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(words)).child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(th.text_3).child(hint.to_string())).child(close))
        .child(div().flex_1().min_h_0().child(view)), "drawer-in", 16., 0, cx).into_any_element()
}

pub fn scrim(id: &'static str, dark: f32) -> Stateful<Div> { div().id(id).absolute().inset_0().occlude().bg(black().opacity(dark)) }

pub fn menu(m: &Menu, window: &Window, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let th = t(cx); let hover = th.hover;
    let rows = m.items.iter().enumerate().map(|(i, it)| {
        let act = it.act.clone();
        let d = row().id(("menu", i)).control(it.label.clone()).map(|d| if it.under.is_empty() { d.h(px(34.)) } else { d.py(px(6.)) }).px(px(12.)).gap(px(10.)).rounded(px(10.)).cursor_pointer().text_size(px(13.)).text_color(if it.danger { th.danger } else { th.text }).soft(hover)
            .when_some(it.provider.clone(), |d, p| d.child(provider(&p, 15.))).when(!it.icon.is_empty(), |d| d.child(icon(it.icon, 15., th.text_2))).child(col().flex_1().min_w_0().child(div().truncate().child(tr(it.label.clone()))).when(!it.under.is_empty(), |d| d.child(div().truncate().text_size(px(11.5)).text_color(th.text_3).child(tr(it.under.clone()))))).when(!it.hint.is_empty(), |d| d.child(div().flex_none().pl(px(14.)).text_size(px(11.5)).text_color(th.text_3).child(it.hint.clone()))).when(it.on, |d| d.child(icon("check", 13., th.text)))
            .on_click(cx.listener(move |s, _, w, cx| { s.menu = None; act(s, w, cx); cx.notify(); }));
        col().flex_none().when(it.line, |c| c.child(div().h(px(1.)).mx(px(6.)).my(px(5.)).bg(th.line))).child(d)
    }).collect::<Vec<_>>();
    // Under its field, or above it when there is more room there; a list never covers the field it belongs to.
    let tall = (m.items.iter().map(|i| (if i.under.is_empty() { 34. } else { 52. }) + if i.line { 11. } else { 0. }).sum::<f32>() + 14.).min(420.); let view = window.viewport_size(); let (below, above) = m.under.map(|b| (f32::from(view.height - b.bottom()) - 14., f32::from(b.top()) - 14.)).unwrap_or((420., 0.));
    let up = below < tall && above > below; let high = if m.under.is_some() { tall.min(if up { above } else { below }).max(90.) } else { 420. };
    let card = col().id("menu-card").track_scroll(&m.scroll).min_w(m.under.map(|b| b.size.width).unwrap_or_default().max(px(200.))).max_w(m.under.map(|b| b.size.width).unwrap_or_default().max(px(460.))).max_h(px(high)).overflow_y_scroll().p(px(6.)).rounded(px(16.)).bg(th.overlay).border_1().border_color(th.line_strong).shadow_lg().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(rows);
    scrim("menu-scrim", 0.).on_mouse_down(MouseButton::Left, cx.listener(|s, _, _, cx| { s.menu = None; cx.notify(); }))
        .child(match m.under { Some(b) => anchored().position(if up { point(b.left(), b.top() - px(6.)) } else { point(b.left(), b.bottom() + px(6.)) }).anchor(if up { Anchor::BottomLeft } else { Anchor::TopLeft }), None => anchored().position(m.at) }.snap_to_window_with_margin(px(8.)).child(motion::rise(card, ("menu-in", m.id), if up { 8. } else { -8. }, 0, cx)))
}

pub fn confirm(c: &Confirm, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let th = t(cx); let act = c.act.clone(); let (bg, fg) = if c.danger { (th.danger, white()) } else { (th.primary, th.on_primary) };
    let buttons = row().pt(px(10.)).gap(px(8.)).justify_end()
        .child(pill("confirm-no", "Cancel", false, cx).on_click(cx.listener(|s, _, _, cx| { s.confirm = None; cx.notify(); })))
        .child(row().id("confirm-yes").control(c.button).h(px(30.)).px(px(16.)).rounded_full().bg(bg).text_color(fg).text_size(px(13.)).font_weight(FontWeight::MEDIUM).cursor_pointer().hover(|s| s.opacity(0.88)).child(tr(c.button))
            .on_click(cx.listener(move |s, _, w, cx| { s.confirm = None; act(s, w, cx); cx.notify(); })));
    let card = col().w(px(420.)).p(px(24.)).gap(px(10.)).rounded(px(th.shape.lg)).bg(th.overlay).border_1().border_color(th.line_strong).shadow_lg().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(display(c.title.clone(), 22., cx)).child(div().text_size(px(13.)).line_height(relative(1.5)).text_color(th.text_2).child(tr(c.text.clone()))).child(buttons);
    scrim("confirm-scrim", 0.55).flex().items_center().justify_center().on_mouse_down(MouseButton::Left, cx.listener(|s, _, _, cx| { s.confirm = None; cx.notify(); })).child(motion::rise(card, "confirm-in", 14., 0, cx))
}

/// "Ask": a quick question beside the team, answered by a model that changes nothing.
pub struct Aside { store: Entity<Store>, input: Entity<TextareaState>, texts: HashMap<String, (String, Entity<TextViewState>)>, scroll: ScrollHandle, picker: Entity<Picker>, copied: String, picking: bool, /* when it began to think, and when that ended */ think: Option<std::time::Instant>, rest: Option<std::time::Instant>, /* no room beside the page: it lies over it */ pub floats: bool, _subs: Vec<Subscription> }
pub enum AsideEvent { Close }
impl EventEmitter<AsideEvent> for Aside {}
impl Aside {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        store.update(cx, |s, cx| s.load_side(cx));
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true).placeholder(crate::lang::literal("Ask a quick question…")));
        let s2 = store.clone(); let picker = cx.new(|cx| Picker::new(s2, Choice::default(), window, cx).chip());
        let subs = vec![
            // The list of models is shut: writing goes on.
            cx.observe_in(&picker, window, |s: &mut Self, p, w, cx| { let open = p.read(cx).is_open(); if std::mem::replace(&mut s.picking, open) && !open { s.focus(w, cx); } }),
            cx.subscribe(&picker, |s: &mut Self, p, _: &Changed, cx| { let c = p.read(cx).value.clone(); s.store.update(cx, |s, cx| s.call("side:choose", json!([{ "provider": c.provider, "model": c.model, "effort": c.effort }]), cx, |s, v, _| s.side = v)) }),
            cx.observe(&store, |s: &mut Self, _, cx| { s.sync(cx); cx.notify(); }),
            cx.subscribe_in(&input, window, |s: &mut Self, _, e: &InputEvent, w, cx| match e { InputEvent::PressEnter { shift: false, .. } => s.ask(w, cx), InputEvent::Change => cx.notify(), _ => {} }),
        ];
        let mut s = Self { store, input, texts: HashMap::new(), scroll: ScrollHandle::new(), picker, copied: String::new(), picking: false, think: None, rest: None, floats: false, _subs: subs };
        s.sync(cx); s
    }
    pub fn focus(&self, w: &mut Window, cx: &mut App) { self.input.update(cx, |i, cx| i.focus(w, cx)); }
    /// Answers grow in place: only the new letters are added, so the text does not jump.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let side = &self.store.read(cx).side; if side.is_object() { let w = |k: &str| side[k].as_str().unwrap_or("").to_string(); let (p, m, e) = (w("provider"), w("model"), w("effort")); self.picker.update(cx, |x, cx| x.follow(&p, &m, &e, cx)); }
        let busy = self.store.read(cx).side["messages"].as_array().into_iter().flatten().any(|m| m["pending"] == json!(true));
        if busy && (self.think.is_none() || self.rest.is_some()) { self.think = Some(std::time::Instant::now()); self.rest = None; }
        if !busy && self.think.is_some() && self.rest.is_none() { self.rest = Some(std::time::Instant::now()); cx.spawn(async move |this, cx| { cx.background_executor().timer(std::time::Duration::from_millis(650)).await; let _ = this.update(cx, |s, cx| if s.rest.is_some() { s.think = None; s.rest = None; cx.notify(); }); }).detach(); }
        let list: Vec<(String, String)> = self.store.read(cx).side["messages"].as_array().into_iter().flatten().filter(|m| m["role"] == json!("ai")).map(|m| (m["id"].as_str().unwrap_or("").into(), m["text"].as_str().unwrap_or("").into())).collect();
        for (id, text) in list {
            if let Some((old, view)) = self.texts.get_mut(&id) {
                if *old == text { continue }
                match text.strip_prefix(old.as_str()).map(String::from) { Some(more) => view.update(cx, |v, cx| { v.push_str(&more, cx); }), None => view.update(cx, |v, cx| { v.set_text(&text, cx); }) }
                *old = text;
            } else { let view = cx.new(|cx| TextViewState::markdown(&text, cx)); self.texts.insert(id, (text, view)); }
            self.scroll.scroll_to_bottom();
        }
    }
    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let q = self.input.read(cx).value().trim().to_string(); if q.is_empty() { return }
        self.input.update(cx, |i, cx| i.set_value("", window, cx));
        self.store.update(cx, |s, cx| s.call("side:ask", json!([q]), cx, |s, _, cx| s.load_side(cx))); self.scroll.scroll_to_bottom();
    }
    /// The question stands in a bubble as in the chat; the answer is plain text over the whole width, with a copy button when it is done.
    fn message(&self, i: usize, m: &Value, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let id = m["id"].as_str().unwrap_or("").to_string(); let text = m["text"].as_str().unwrap_or("").to_string(); let pending = m["pending"] == json!(true); let error = m["error"].as_str().filter(|e| !e.is_empty()).map(String::from);
        let body = if m["role"] == json!("you") {
            let (big, small) = (px(18.), px(6.)); row().justify_end().when(i > 0, |d| d.pt(px(16.))).child(div().max_w(relative(0.88)).px(px(14.)).py(px(9.)).rounded_tl(big).rounded_tr(small).rounded_bl(big).rounded_br(big).bg(th.bg).line_height(relative(1.5)).child(text))
        } else {
            let done = !pending && !text.is_empty(); let copied = self.copied == id; let (id2, words) = (id.clone(), text.clone());
            col().group("answer").items_start().gap(px(4.)).line_height(relative(1.55))
                .when_some(self.texts.get(&id).filter(|_| !text.is_empty()), |d, v| d.child(div().w_full().min_w_0().child(TextView::new(&v.1).selectable(true).stream_fade(pending))))
                .when_some(error, |d, e| d.child(div().text_color(th.danger).child(e)))
                .when(done, |d| d.child(row().id(("aside-copy", i)).control("Copy answer").ml(px(-7.)).size(px(26.)).justify_center().rounded(px(th.shape.sm)).cursor_pointer().soft(th.hover).opacity(if copied { 1. } else { 0. }).group_hover("answer", |s| s.opacity(1.)).child(icon(if copied { "check" } else { "copy" }, 13., if copied { th.working } else { th.text_3 }))
                    .on_click(cx.listener(move |s, _, _, cx| { cx.write_to_clipboard(ClipboardItem::new_string(words.clone())); s.copied = id2.clone(); cx.notify(); let id = id2.clone(); cx.spawn(async move |this, cx| { cx.background_executor().timer(std::time::Duration::from_millis(1400)).await; let _ = this.update(cx, |s, cx| if s.copied == id { s.copied.clear(); cx.notify(); }); }).detach(); }))))
        };
        motion::rise(body, ("aside", i), 8., 0, cx).into_any_element()
    }
}
impl Render for Aside {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let th = t(cx); let side = self.store.read(cx).side.clone(); let msgs = side["messages"].as_array().cloned().unwrap_or_default(); let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let busy = msgs.iter().any(|m| m["pending"] == json!(true)); let has = !self.input.read(cx).value().trim().is_empty(); let blank = msgs.is_empty();
        let list: AnyElement = if blank {
            // One quiet line right over the message box, no more.
            col().flex_1().min_h_0().justify_end().px(px(20.)).pb(px(14.)).child(div().text_size(px(13.)).text_color(th.text_3).child(tr("It only reads, it changes nothing."))).into_any_element()
        } else {
            div().id("aside-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll).child(col().px(px(18.)).pt(px(6.)).pb(px(14.)).gap(px(12.)).children(msgs.iter().enumerate().map(|(i, m)| self.message(i, m, cx)).collect::<Vec<_>>())).into_any_element()
        };
        let send = row().id("aside-send").control(if busy { "Stop answer" } else { "Send question" }).size(px(36.)).flex_none().justify_center().rounded_full().cursor_pointer().when(has || busy, |d| d.bg(th.primary)).when(!has && !busy, |d| d.soft(th.hover)).child(if busy { icon("stop", 14., th.on_primary) } else { icon("send", 16., if has { th.on_primary } else { th.text_2 }) })
            .on_click(cx.listener(move |s, _, w, cx| if busy { s.store.update(cx, |s, cx| s.act("side:stop", json!([]), cx)) } else { s.ask(w, cx) }));
        let head = row().h(px(52.)).flex_none().pl(px(18.)).pr(px(10.)).gap(px(2.)).child(display("Ask", 17., cx).flex_1())
            .when(!blank, |d| d.child(round("aside-new", "plus", "New conversation", cx).on_click(cx.listener(|s, _, w, cx| { s.texts.clear(); s.store.update(cx, |s, cx| s.call("side:reset", json!([]), cx, |s, v, _| s.side = v)); s.focus(w, cx); }))))
            .child(round("aside-close", "x", "Close side chat", cx).on_click(cx.listener(|_, _, _, cx| cx.emit(AsideEvent::Close))));
        // Darker than the panels of the project, with a little of the link blue: that sets it apart.
        let (ground, field): (Hsla, Hsla) = (motion::mix(motion::mix(th.bg, th.surface, 0.45).into(), th.link, 0.03).into(), motion::mix(th.surface, th.link, 0.045).into()); let embers = self.think.map(|at| div().absolute().left(px(10.)).right(px(10.)).bottom_0().h(px(64.)).child(motion::embers(at, self.rest, th.text)));
        col().size_full().rounded(px(th.shape.lg)).bg(ground).when(self.floats, |d| d.border_1().border_color(th.line_strong).shadow_lg()).overflow_hidden().occlude()
            .child(head).child(col().relative().flex_1().min_h_0().children(embers).child(list))
            .child(col().flex_none().mx(px(10.)).mb(px(10.)).pt(px(10.)).pb(px(8.)).pl(px(14.)).pr(px(8.)).gap(px(6.)).rounded(px(th.shape.lg)).bg(field).border_1().border_color(if focused { th.line_strong } else { field })
                .child(div().ml(px(-10.)).child(Textarea::new(&self.input).appearance(false).bordered(false)))
                .child(row().ml(px(-6.)).gap(px(8.)).child(div().flex_1().min_w_0().flex().child(self.picker.clone())).child(send)))
    }
}