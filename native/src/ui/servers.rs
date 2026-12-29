//! Servers: the saved servers with their SSH terminals, the VPNs they go through, and what agents did on them.
use crate::pic::img;
use super::{extensions::picture, kit::*, overlay::{Ask, Confirm, Item, modal, select, value}};
use crate::{model::{Feed, Store}, motion::{self, Soft as _}, term::TerminalView, theme::t};
use base64::Engine as _;
use gpui_kit::{component::input::{InputState, TextareaState}, prelude::FluentBuilder as _, *};
use serde_json::{Value, json};
use std::{collections::HashMap, rc::Rc, sync::Arc};

pub const ACCESS: [(&str, &str, &str); 3] = [("off", "Off", "Agents do not see this server."), ("ask", "Ask me", "Agents can use it; every command waits for your OK."), ("on", "Allowed", "Agents run commands without asking.")];
const VPNS: [(&str, &str, &str); 3] = [("wireguard", "WireGuard", "A .conf from your router or provider."), ("proxy", "SOCKS5 / HTTP", "A proxy in between."), ("jump", "SSH jump host", "Another server you hop through.")];
/// Every one-line field of both forms: key, hint, hidden text.
const FIELDS: [(&str, &str, bool); 14] = [("name", "Production", false), ("host", "192.168.1.10 or example.com", false), ("port", "22", false), ("user", "root", false), ("password", "Optional: stored encrypted by your system", true), ("key", "Optional: uses ssh-agent and ~/.ssh by default", false), ("passphrase", "Optional: only if your key has one", true),
    ("v-name", "Office WireGuard", false), ("v-host", "", false), ("v-port", "1080", false), ("v-user", "Optional", false), ("v-password", "Optional: stored encrypted by your system", true), ("t-host", "e.g. 10.0.0.5", false), ("t-port", "22", false)];
#[derive(Clone)] pub struct Drag(pub String, pub SharedString);
impl Render for Drag { fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement { let th = t(cx); row().px(px(12.)).h(px(32.)).rounded_full().bg(th.overlay).border_1().border_color(th.line_strong).text_size(px(13.)).text_color(th.text).child(self.1.clone()) } }
#[derive(Clone, Copy, PartialEq)] enum Form { Server, Vpn }
pub struct Servers {
    store: Entity<Store>, pub list: Vec<Value>, vpns: Vec<Value>, calls: Vec<Value>, icons: HashMap<String, Arc<Image>>, ready: bool, selected: Option<String>, active: Option<String>, terms: HashMap<String, Entity<TerminalView>>, error: String,
    form: Option<(Form, Value)>, fields: HashMap<&'static str, Entity<InputState>>, note: Entity<TextareaState>, conf: Entity<TextareaState>, password: bool, busy: bool, testing: bool, test: Option<(bool, String)>, form_error: String, waiting: Vec<Value>, project: std::path::PathBuf, _subs: Vec<Subscription>,
}
impl EventEmitter<Ask> for Servers {}
fn g(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
fn yes(v: &Value, k: &str) -> bool { v[k] == json!(true) }
/// user@host:port, without the parts that go without saying.
pub fn address(v: &Value) -> String { let port = v["port"].as_i64().unwrap_or(22); format!("{}{}{}", if g(v, "user").is_empty() { String::new() } else { g(v, "user") + "@" }, g(v, "host"), if port != 22 && port != 0 { format!(":{port}") } else { String::new() }) }
fn through(v: &Value) -> String { match v["type"].as_str() { Some("proxy") => format!("{}, {}:{}", if g(v, "protocol").is_empty() { "SOCKS5".into() } else { g(v, "protocol").to_uppercase() }, g(v, "host"), v["port"]), Some("jump") => format!("Jump, {}", address(v)), _ => "WireGuard".into() } }
/// A field of a form: its name, and right under it the place to fill in.
fn field(name: &'static str, child: impl IntoElement, _: &App) -> Div { col().min_w_0().gap(px(8.)).child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(tr(name))).child(child) }
fn ago(ms: i64, now: i64) -> String { let s = (now - ms) / 1000; if s < 60 { "now".into() } else if s < 3600 { format!("{} min", (s + 30) / 60) } else { format!("{} h", (s + 1800) / 3600) } }
/// Puts the dragged one where the other one is.
pub fn reorder(list: &mut Vec<Value>, from: &str, to: &str) -> bool { let at = |l: &Vec<Value>, id: &str| l.iter().position(|x| x["id"] == json!(id)); let (Some(a), Some(b)) = (at(list, from), at(list, to)) else { return false }; if a == b { return false } let x = list.remove(a); list.insert(b, x); true }
/// A chosen picture as a small data address, the way the app has always saved it.
fn shrink(file: &std::path::Path) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?; let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) { return if bytes.len() > 200_000 { Err("That SVG is too large".into()) } else { Ok(format!("data:image/svg+xml;base64,{}", b64(&bytes))) } }
    let small = image::load_from_memory(&bytes).map_err(|_| "Could not read that image".to_string())?.resize_exact(96, 96, image::imageops::FilterType::Lanczos3); let mut out = std::io::Cursor::new(vec![]); small.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?; Ok(format!("data:image/png;base64,{}", b64(out.get_ref())))
}

impl Servers {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields: HashMap<_, _> = FIELDS.iter().map(|(k, hint, hide)| (*k, cx.new(|cx| InputState::new(window, cx).placeholder(*hint).masked(*hide)))).collect();
        let note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6).placeholder(crate::lang::literal("Agents read this. e.g. Ubuntu 24, runs the shop API in /srv/shop with docker compose"))); let conf = cx.new(|cx| TextareaState::new(window, cx).auto_grow(7, 12).placeholder("[Interface]\nPrivateKey = ...\nAddress = 10.0.0.2/32\n\n[Peer]\nPublicKey = ...\nEndpoint = vpn.example.com:51820"));
        let mut subs = vec![cx.observe_in(&store, window, |s: &mut Self, st, w, cx| { if !s.ready && st.read(cx).core.is_some() { s.ready = true; s.load(w, cx); }
            // Every project has questions of its own: those of the one before cannot be answered from here.
            let now = st.read(cx).project.clone(); if s.ready && now != s.project { s.project = now; s.waiting.clear(); s.ask_pending(w, cx); } cx.notify(); }), cx.subscribe_in(&store, window, |s: &mut Self, _, e: &Feed, w, cx| if let Feed::Note(c, v) = e { match c.as_str() { "servers-changed" | "vpns-changed" => s.load(w, cx), "servers-log" => { let same = |x: &Value| x["id"] == v["id"]; s.waiting.retain(|x| !same(x)); if g(v, "status") == "waiting" { s.waiting.push(v.clone()); } s.calls.retain(|x| !same(x)); s.calls.push(v.clone()); let n = s.calls.len().saturating_sub(100); s.calls.drain(..n); cx.notify(); } _ => {} } })];
        for e in fields.values() { subs.push(cx.observe(e, |_, _, cx| cx.notify())); } subs.push(cx.observe(&conf, |_, _, cx| cx.notify()));
        Self { store, list: vec![], vpns: vec![], calls: vec![], icons: HashMap::new(), ready: false, selected: None, active: None, terms: HashMap::new(), error: String::new(), form: None, fields, note, conf, password: false, busy: false, testing: false, test: None, form_error: String::new(), waiting: vec![], project: Default::default(), _subs: subs }
    }
    fn ask_pending(&self, window: &mut Window, cx: &mut Context<Self>) { ask(&self.store, "servers:pending", json!([]), window, cx, |s: &mut Self, r, _, cx| if let Ok(Value::Array(l)) = r { s.waiting = l; cx.notify(); }); }
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ask(&self.store, "servers:list", json!([]), window, cx, |s: &mut Self, r, _, _| if let Ok(Value::Array(l)) = r { for x in &l { let (id, src) = (g(x, "id"), g(x, "icon")); match picture(&src) { Some(p) => { s.icons.insert(id, p); } None => { s.icons.remove(&id); } } } s.list = l; });
        ask(&self.store, "vpns:list", json!([]), window, cx, |s: &mut Self, r, _, _| if let Ok(Value::Array(l)) = r { s.vpns = l; });
        ask(&self.store, "servers:log", json!([]), window, cx, |s: &mut Self, r, _, _| if let Ok(Value::Array(l)) = r { s.calls = l; });
    }
    fn shells(&self, id: &str, cx: &App) -> Vec<Value> { self.store.read(cx).shells.as_array().into_iter().flatten().filter(|x| x["server"] == json!(id)).cloned().collect() }
    fn live(&self, id: &str, cx: &App) -> bool { self.shells(id, cx).iter().any(|x| !yes(x, "exited")) }
    fn current(&self) -> Option<Value> { self.list.iter().find(|x| x["id"].as_str() == self.selected.as_deref()).or(self.list.first()).cloned() }
    fn vpn(&self, s: &Value) -> Option<&Value> { let id = g(s, "vpnId"); (!id.is_empty()).then(|| self.vpns.iter().find(|v| g(v, "id") == id)).flatten() }
    /// From the bar at the bottom: shows the open terminal, or connects.
    pub fn open(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) { let there = self.shells(&id, cx).into_iter().find(|x| !yes(x, "exited")); self.selected = Some(id.clone()); match there { Some(x) => { self.active = Some(g(&x, "name")); cx.notify(); } None => self.connect(id, window, cx) } }
    fn connect(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.error.clear(); self.selected = Some(id.clone()); cx.notify();
        ask(&self.store, "servers:connect", json!([id]), window, cx, |s: &mut Self, r, w, cx| match r { Ok(v) => { let n = v.as_str().unwrap_or("").to_string(); let view = s.term(&n, cx); view.update(cx, |v, cx| v.focus(w, cx)); s.active = Some(n); } Err(e) => s.error = e.to_string() });
    }
    fn term(&mut self, name: &str, cx: &mut Context<Self>) -> Entity<TerminalView> { let store = self.store.clone(); self.terms.entry(name.into()).or_insert_with(|| cx.new(|cx| TerminalView::server(name.into(), store, cx))).clone() }
    pub fn pass(&mut self, from: &str, to: &str, window: &mut Window, cx: &mut Context<Self>) { if reorder(&mut self.list, from, to) { let ids: Vec<Value> = self.list.iter().map(|x| x["id"].clone()).collect(); ask(&self.store, "servers:order", json!([ids]), window, cx, |_: &mut Self, _, _, _| {}); cx.notify(); } }
    fn remove(&self, x: &Value, vpn: bool, cx: &mut Context<Self>) {
        let (id, name) = (g(x, "id"), g(x, "name")); let used: Vec<String> = self.list.iter().filter(|s| vpn && g(s, "vpnId") == id).map(|s| g(s, "name")).collect(); let me = cx.entity().downgrade();
        let text = if !vpn { "Only the saved entry is removed. Nothing changes on the server.".into() } else if used.is_empty() { "Only the saved VPN is removed.".into() } else { format!("Used by {} server{} ({}). Removing it will clear their VPN setting.", used.len(), if used.len() > 1 { "s" } else { "" }, used.join(", ")) };
        cx.emit(Ask::Confirm(Confirm { title: format!("Delete {name}?"), text, button: "Delete", danger: true, act: Rc::new(move |_, w, cx| { let id = id.clone(); let _ = me.update(cx, |s, cx| { if s.selected.as_deref() == Some(&id) { s.selected = None; } ask(&s.store, if vpn { "vpns:remove" } else { "servers:remove" }, json!([id]), w, cx, |s: &mut Self, r, _, _| if let Err(e) = r { s.error = e.to_string(); }); }); }) }));
    }

    // ── Forms ──────────────────────────────────────────────────────────────────────────────────────────────────
    fn val(&self, k: &'static str, cx: &App) -> String { self.fields[k].read(cx).value().trim().to_string() }
    fn put(&self, k: &'static str, v: String, window: &mut Window, cx: &mut Context<Self>) { self.fields[k].update(cx, |i, cx| i.set_value(v, window, cx)); }
    fn hint(&self, k: &'static str, v: &'static str, window: &mut Window, cx: &mut Context<Self>) { self.fields[k].update(cx, |i, cx| i.set_placeholder(v, window, cx)); }
    fn edit(&mut self, form: Form, mut x: Value, window: &mut Window, cx: &mut Context<Self>) {
        let port = |d: i64| x["port"].as_i64().unwrap_or(d).to_string(); let saved = |k: &str, d: &'static str| if yes(&x, k) { "Saved (type to change)" } else { d };
        match form {
            Form::Server => {
                for k in ["name", "host", "user", "key"] { self.put(k, g(&x, k), window, cx); } self.put("port", port(22), window, cx); self.put("password", String::new(), window, cx); self.put("passphrase", String::new(), window, cx);
                self.hint("password", saved("hasPassword", "Optional: stored encrypted by your system"), window, cx); self.hint("passphrase", saved("hasPassphrase", "Optional: only if your key has one"), window, cx); let n = g(&x, "note"); self.note.update(cx, |i, cx| i.set_value(n, window, cx)); self.password = yes(&x, "hasPassword"); if g(&x, "access").is_empty() { x["access"] = json!("off"); }
            }
            Form::Vpn => {
                for (f, k) in [("v-name", "name"), ("v-host", "host"), ("v-user", "user")] { self.put(f, g(&x, k), window, cx); } self.put("v-port", port(1080), window, cx); self.put("v-password", String::new(), window, cx); self.put("t-host", String::new(), window, cx); self.put("t-port", "22".into(), window, cx);
                self.hint("v-password", saved("hasPassword", "Optional: stored encrypted by your system"), window, cx); let c = g(&x, "config"); self.conf.update(cx, |i, cx| i.set_value(c, window, cx)); if g(&x, "type").is_empty() { x["type"] = json!("wireguard"); } if g(&x, "protocol").is_empty() { x["protocol"] = json!("socks5"); }
            }
        }
        self.fields[if form == Form::Server { "name" } else { "v-name" }].update(cx, |i, cx| i.focus(window, cx)); self.form = Some((form, x)); self.test = None; self.form_error.clear(); self.busy = false; self.testing = false; cx.notify();
    }
    fn set(&mut self, k: &'static str, v: Value, cx: &mut Context<Self>) { if let Some((_, x)) = &mut self.form { x[k] = v; } self.test = None; cx.notify(); }
    /// What the form says now. A hidden field that was not touched is left out, so the saved one stays.
    fn written(&self, cx: &App) -> Option<(Form, Value)> {
        let (form, mut x) = self.form.clone()?; let secret = |x: &mut Value, k: &'static str, f: &'static str, has: &'static str| { let v = self.fields[f].read(cx).value().to_string(); if !v.is_empty() { x[k] = json!(v); } else if x[has] == json!(false) && x["cleared"] == json!(true) { x[k] = json!(""); } }; let port = |f, d: i64| self.val(f, cx).parse::<i64>().unwrap_or(d);
        if form == Form::Server { for k in ["name", "host", "user", "key"] { x[k] = json!(self.val(k, cx)); } x["port"] = json!(port("port", 22)); x["note"] = json!(self.note.read(cx).value().to_string()); secret(&mut x, "password", "password", "hasPassword"); secret(&mut x, "passphrase", "passphrase", "hasPassphrase"); }
        else { for (f, k) in [("v-name", "name"), ("v-host", "host"), ("v-user", "user")] { x[k] = json!(self.val(f, cx)); } x["port"] = json!(port("v-port", 22)); x["config"] = json!(self.conf.read(cx).value().to_string()); secret(&mut x, "password", "v-password", "hasPassword"); }
        if let Some(o) = x.as_object_mut() { o.remove("cleared"); } Some((form, x))
    }
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((form, x)) = self.written(cx) else { return }; self.busy = true; self.form_error.clear(); cx.notify();
        ask(&self.store, if form == Form::Server { "servers:save" } else { "vpns:save" }, json!([x]), window, cx, move |s: &mut Self, r, w, cx| { s.busy = false; match r { Ok(v) => { s.form = None; if form == Form::Server { s.selected = v["id"].as_str().map(String::from); } s.load(w, cx); } Err(e) => s.form_error = e.to_string() } });
    }
    fn try_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((form, x)) = self.written(cx) else { return }; self.busy = true; self.testing = true; self.test = None; self.form_error.clear(); cx.notify(); let args = if form == Form::Server { json!([x]) } else { json!([x, self.val("t-host", cx), self.val("t-port", cx).parse::<i64>().unwrap_or(22)]) };
        ask(&self.store, if form == Form::Server { "servers:test" } else { "vpns:test" }, args, window, cx, |s: &mut Self, r, _, _| { s.busy = false; s.testing = false; s.test = Some(match r { Ok(v) => (yes(&v, "ok"), g(&v, "output")), Err(e) => (false, e.to_string()) }); });
    }
    fn pick(&mut self, what: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        // The key stays where the agents run; a picture or a text file is read here.
        let there = what == "key" && crate::core::away(); let p = (!there).then(|| cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None }));
        cx.spawn_in(window, async move |this, cx| { let here = async move { p?.await.ok()?.ok()??.into_iter().next() }; if let Some(f) = if there { super::kit::choose(here, json!({}), cx).await } else { here.await } { let _ = this.update_in(cx, |s, w, cx| { match what {
            "key" => s.put("key", f.to_string_lossy().into_owned(), w, cx),
            "icon" => match shrink(&f) { Ok(v) => s.set("icon", json!(v), cx), Err(e) => s.form_error = e },
            _ => match std::fs::read_to_string(&f) { Ok(v) => { s.conf.update(cx, |i, cx| i.set_value(v, w, cx)); if s.val("v-name", cx).is_empty() { let n = f.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(); s.put("v-name", n, w, cx); } } Err(e) => s.form_error = e.to_string() },
        } cx.notify(); }); } }).detach();
    }
    fn badge(&self, name: &str, pic: Option<Arc<Image>>, size: f32, cx: &App) -> AnyElement { let th = t(cx); match pic { Some(p) => img(p).size(px(size)).flex_none().rounded(px(8.)).into_any_element(), None => row().size(px(size)).flex_none().justify_center().rounded(px(8.)).bg(th.selected).text_size(px(size * 0.45)).font_weight(FontWeight::SEMIBOLD).text_color(th.text).child(name.chars().next().unwrap_or('?').to_uppercase().to_string()).into_any_element() } }
    fn secret(&self, k: &'static str, has: &'static str, x: &Value, cx: &mut Context<Self>) -> Div { let some = yes(x, has) || !self.fields[k].read(cx).value().is_empty(); row().gap(px(8.)).child(input_box(&self.fields[k], cx)).when(some, |d| d.child(button(if k == "passphrase" { "clear-phrase" } else { "clear-pass" }, "Clear", false, false, cx).on_click(cx.listener(move |s, _, w, cx| { s.put(k, String::new(), w, cx); s.hint(k, "Optional", w, cx); s.set(has, json!(false), cx); s.set("cleared", json!(true), cx); })))) }
    /// The picture of a server on the page: its own, or its first letter in the type of the headlines, without a ground.
    fn face_big(&self, name: &str, pic: Option<Arc<Image>>, size: f32, cx: &App) -> AnyElement { match pic { Some(p) => img(p).size(px(size)).flex_none().rounded(px(8.)).into_any_element(), None => row().size(px(size)).flex_none().justify_center().child(display(name.chars().next().unwrap_or('?').to_string(), size * 0.72, cx).text_color(t(cx).text_2)).into_any_element() } }
    fn said(&self, ok: bool, text: String, cx: &App) -> AnyElement { let th = t(cx); motion::rise(div().flex_1().min_w_0().line_clamp(2).text_size(px(13.)).line_height(relative(1.4)).text_color(if ok { th.text } else { th.text_2 }).child(text), ("srv-test", ok as usize), 4., 0, cx).into_any_element() }
    fn server_form(&self, x: &Value, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let me = cx.entity().downgrade(); let name = self.val("name", cx); let soft = |x: &'static str| div().text_size(px(12.5)).line_height(relative(1.45)).text_color(th.text_3).child(tr(x)); let access = g(x, "access"); let pic = picture(&g(x, "icon")); let has = pic.is_some(); let hover = th.text.opacity(0.07);
        let face = row().gap(px(6.)).child(row().id("srv-icon").control("Choose an image").size(px(54.)).justify_center().rounded(px(14.)).cursor_pointer().when(!has, |d| d.bg(well_bg(cx))).soft(hover).child(match pic { Some(p) => img(p).size(px(54.)).rounded(px(14.)).into_any_element(), None => self.face_big(&name, None, 40., cx) }).tooltip(|_, cx| super::picker::hint(tr("Choose an image").to_string(), cx)).on_click(cx.listener(|s, _, w, cx| s.pick("icon", w, cx))))
            .when(has, |d| d.child(round("srv-noicon", "x", "Remove image", cx).size(px(28.)).on_click(cx.listener(|s, _, _, cx| s.set("icon", json!(""), cx)))));
        let m2 = me.clone(); let at = ACCESS.iter().position(|a| a.0 == access).unwrap_or(0);
        let vpn_pick = select("srv-vpn", "VPN", self.vpn(x).map(|v| g(v, "id")).unwrap_or_default(), self.ways(), None, |s: &mut Self, v, _, cx| s.set("vpnId", json!(v), cx), cx);
        let sign = if self.password { col().gap(px(8.)).child(field("Password", self.secret("password", "hasPassword", x, cx), cx)).child(soft("Dispatch types it for you. Agents use it too.")) }
            else { col().gap(px(20.)).child(field("Key file", row().gap(px(8.)).child(input_box(&self.fields["key"], cx)).child(quiet("srv-key", "Choose", false, cx).h(px(34.)).on_click(cx.listener(|s, _, w, cx| s.pick("key", w, cx)))), cx)).child(field("Key passphrase", self.secret("passphrase", "hasPassphrase", x, cx), cx)) };
        let auth = segment("srv-auth", &[("SSH key", None), ("Password", None)], self.password as usize, true, move |i, _, cx| { let _ = me.update(cx, |s, cx| { s.password = i == 1; cx.notify(); }); }, cx);
        let agents = segment("srv-access", &[("Off", None), ("Ask me", None), ("Allowed", None)], at, false, move |i, _, cx| { let _ = m2.update(cx, |s, cx| s.set("access", json!(ACCESS[i].0), cx)); }, cx);
        let two = |a: Div, b: Div| div().flex().gap(px(12.)).child(a.flex_1()).child(b.w(px(96.)).flex_none());
        col().gap(px(20.)).child(div().flex().items_end().gap(px(12.)).child(face).child(field("Name", input_box(&self.fields["name"], cx), cx).flex_1())).child(div().flex().gap(px(12.)).child(field("User", input_box(&self.fields["user"], cx), cx).w(px(130.)).flex_none()).child(two(field("Host", input_box(&self.fields["host"], cx), cx), field("Port", input_box(&self.fields["port"], cx), cx)).flex_1().min_w_0()))
            .child(field("Sign in with", div().flex().child(auth), cx)).child(motion::rise(sign, ("srv-swap", self.password as usize), -4., 0, cx))
            .child(field("What is on it", area_box(&self.note, cx), cx)).child(field("VPN", vpn_pick, cx)).child(col().gap(px(8.)).child(field("Agents", div().flex().child(agents), cx)).child(soft(ACCESS[at].2)))
            .when(!self.form_error.is_empty(), |d| d.child(div().text_size(px(13.)).text_color(th.text).child(self.form_error.clone()))).into_any_element()
    }
    /// Every way to a server: straight, or through one of the VPNs.
    fn ways(&self) -> Vec<(String, String)> { let mut l = vec![(String::new(), "Direct".to_string())]; l.extend(self.vpns.iter().map(|v| (g(v, "id"), g(v, "name")))); l }
    fn vpn_form(&self, x: &Value, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let kind = g(x, "type"); let (me, m2) = (cx.entity().downgrade(), cx.entity().downgrade()); let soft = |x: &'static str| div().text_size(px(12.5)).line_height(relative(1.45)).text_color(th.text_3).child(tr(x)); let secret = self.secret("v-password", "hasPassword", x, cx); let at = VPNS.iter().position(|v| v.0 == kind).unwrap_or(0);
        let types = segment("vpn-type", &VPNS.map(|v| (v.1, None)), at, false, move |i, w, cx| { let id = VPNS[i].0; let _ = m2.update(cx, |s, cx| { let http = s.form.as_ref().is_some_and(|f| g(&f.1, "protocol") == "http"); if id == "proxy" { s.put("v-port", if http { "8080" } else { "1080" }.into(), w, cx); } if id == "jump" { s.put("v-port", "22".into(), w, cx); } s.hint("v-host", if id == "jump" { "bastion.example.com" } else { "127.0.0.1 or proxy.example.com" }, w, cx); s.set("type", json!(id), cx); }); }, cx);
        let import = quiet("vpn-import", "Import .conf", false, cx).on_click(cx.listener(|s, _, w, cx| s.pick("conf", w, cx)));
        let cx: &App = cx; let f = |k: &'static str| input_box(&self.fields[k], cx); let two = |a: Div, b: Div| div().flex().gap(px(12.)).child(a.flex_1()).child(b.w(px(96.)).flex_none());
        let host = |name: &'static str| two(field(name, f("v-host"), cx), field("Port", f("v-port"), cx));
        let swap = match kind.as_str() {
            "proxy" => { let http = g(x, "protocol") == "http"; col().child(field("Protocol", div().flex().child(segment("vpn-proto", &[("SOCKS5", None), ("HTTP CONNECT", None)], http as usize, false, move |i, w, cx| { let _ = me.update(cx, |s, cx| { let p = s.val("v-port", cx); if i == 1 && p == "1080" { s.put("v-port", "8080".into(), w, cx); } if i == 0 && p == "8080" { s.put("v-port", "1080".into(), w, cx); } s.set("protocol", json!(["socks5", "http"][i]), cx); }); }, cx)), cx)).child(host("Proxy host")).child(field("User (optional)", f("v-user"), cx)).child(field("Password (optional)", secret, cx)) }
            "jump" => col().child(host("Jump host")).child(field("Jump user (optional)", f("v-user"), cx)).child(soft("Uses ssh -J with your local SSH keys / ssh-agent.")),
            _ => col().child(col().gap(px(8.)).child(row().justify_between().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(tr("WireGuard config (.conf)")).child(import)).child(area_box(&self.conf, cx).font_family(th.fonts.mono.clone())).when(yes(x, "hasKey"), |d| d.child(soft("Private key is saved encrypted. Paste or import a new config to replace it.")))),
        };
        col().gap(px(20.)).child(field("Name", f("v-name"), cx)).child(col().gap(px(8.)).child(field("Type", div().flex().child(types), cx)).child(soft(VPNS[at].2)))
            .child(motion::rise(swap.gap(px(20.)), SharedString::from(format!("vpn-{kind}")), -4., 0, cx)).when(kind != "jump", |d| d.child(two(field("Test target host (optional)", f("t-host"), cx), field("Port", f("t-port"), cx))))
            .when(!self.form_error.is_empty(), |d| d.child(div().text_size(px(13.)).text_color(th.text).child(self.form_error.clone()))).into_any_element()
    }
    fn form_view(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (form, x) = self.form.clone()?; let server = form == Form::Server; let editing = x["id"].is_string(); let name = g(&x, "name"); let (has_name, has_host, conf) = (!self.val(if server { "name" } else { "v-name" }, cx).is_empty(), !self.val(if server { "host" } else { "v-host" }, cx).is_empty(), !self.conf.read(cx).value().trim().is_empty());
        let can = if server || g(&x, "type") != "wireguard" { has_host } else { conf || yes(&x, "hasKey") };
        let body = if server { self.server_form(&x, cx) } else { self.vpn_form(&x, cx) }; let what = if server { "server" } else { "VPN" }; let me = cx.entity().downgrade(); let shut = Rc::new(move |_: &mut Window, cx: &mut App| { let _ = me.update(cx, |s, cx| { s.form = None; cx.notify(); }); }); let s2 = shut.clone(); let (no, off) = (self.busy || !can, self.busy || !can || !has_name);
        let foot = row().gap(px(8.)).child(button("srv-try", if self.testing { "Testing…" } else { "Test connection" }, false, no, cx).when(!no, |b| b.bg(t(cx).raised)).when(!no, |b| b.on_click(cx.listener(|s, _, w, cx| s.try_it(w, cx))))).children(self.test.clone().map(|(ok, out)| self.said(ok, if ok { tr("Connected.").to_string() } else { format!("{} {}", tr("Could not connect:"), out.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("no answer")) }, cx))).when(self.test.is_none(), |d| d.child(div().flex_1())).child(button("srv-no", "Cancel", false, false, cx).on_click(move |_, w, cx| s2(w, cx))).child(button("srv-yes", if editing { "Save".into() } else { format!("Add {what}") }, true, off, cx).when(!off, |b| b.on_click(cx.listener(|s, _, w, cx| s.save(w, cx)))));
        Some(modal(if server { "server-form" } else { "vpn-form" }, if editing { localized!("Edit {name}", "{name} düzenle") } else { format!("Add {what}") }, 860., body, foot.into_any_element(), shut, window, cx))
    }

    // ── The page ───────────────────────────────────────────────────────────────────────────────────────────────
    fn menu(&self, x: &Value, at: Point<Pixels>, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade(); let x = x.clone(); let open = self.live(&g(&x, "id"), cx); let item = |name: &str, f: fn(&mut Self, Value, &mut Window, &mut Context<Self>)| { let (me, x) = (me.clone(), x.clone()); Item::new(name, move |_, w, cx| { let _ = me.update(cx, |s, cx| f(s, x.clone(), w, cx)); }) };
        cx.emit(Ask::Menu(at, vec![item(if open { "New terminal" } else { "Connect" }, |s, x, w, cx| s.connect(g(&x, "id"), w, cx)), item("Edit", |s, x, w, cx| s.edit(Form::Server, x, w, cx)), item("Duplicate", |s, mut x, w, cx| { x["name"] = json!(format!("{} copy", g(&x, "name"))); if let Some(o) = x.as_object_mut() { for k in ["id", "hasPassword", "password", "hasPassphrase", "passphrase"] { o.remove(k); } } s.edit(Form::Server, x, w, cx) }), item("Delete", |s, x, _, cx| s.remove(&x, false, cx)).danger()]));
    }
    fn side(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let now = self.current().map(|x| g(&x, "id")); let (hover, sel) = (th.text.opacity(0.045), th.raised);
        let rows = self.list.iter().enumerate().map(|(i, x)| { let id = g(x, "id"); let on = now.as_deref() == Some(&id); let live = self.live(&id, cx); let (i1, i2, x2) = (id.clone(), id.clone(), x.clone());
            row().id(("srv", i)).control(g(x, "name")).gap(px(10.)).px(px(10.)).py(px(8.)).rounded(px(14.)).cursor_pointer().when(on, |d| d.bg(sel)).when(!on, |d| d.soft(hover)).child(self.face_big(&g(x, "name"), self.icons.get(&id).cloned(), 30., cx))
                .child(col().flex_1().min_w_0().gap(px(1.)).child(div().truncate().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(g(x, "name"))).child(div().truncate().text_size(px(12.5)).text_color(th.text_3).child(address(x)))).when(live, |d| d.child(div().flex_none().text_size(px(12.5)).text_color(th.text_2).child(tr("Open"))))
                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| if e.click_count() == 2 { s.connect(i1.clone(), w, cx) } else { s.selected = Some(i1.clone()); cx.notify(); })).on_mouse_down(MouseButton::Right, cx.listener(move |s, e: &MouseDownEvent, _, cx| { s.selected = Some(g(&x2, "id")); s.menu(&x2, e.position, cx); cx.notify(); }))
                .on_drag(Drag(id.clone(), g(x, "name").into()), |d, _, _, cx| { let d = d.clone(); cx.new(|_| d) }).on_drag_move(cx.listener(move |s, e: &DragMoveEvent<Drag>, w, cx| if e.bounds.contains(&e.event.position) { let from = e.drag(cx).0.clone(); s.pass(&from, &i2, w, cx); })) }).collect::<Vec<_>>();
        let vpns = self.vpns.iter().enumerate().map(|(i, v)| { let (v1, v2, v3) = (v.clone(), v.clone(), v.clone()); let grp = SharedString::from(format!("vpn-row-{i}"));
            row().id(("vpn", i)).control(g(v, "name")).group(grp.clone()).gap(px(10.)).px(px(10.)).py(px(7.)).rounded(px(12.)).cursor_pointer().soft(hover).child(col().flex_1().min_w_0().child(div().truncate().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(g(v, "name"))).child(div().truncate().text_size(px(12.5)).text_color(th.text_3).child(through(v))))
                .child(row().opacity(0.).group_hover(grp, |s| s.opacity(1.)).child(round("vpn-edit", "pencil", "Edit VPN", cx).size(px(28.)).on_click(cx.listener(move |s, _, w, cx| { cx.stop_propagation(); s.edit(Form::Vpn, v1.clone(), w, cx) }))).child(round("vpn-delete", "trash", "Delete VPN", cx).size(px(28.)).on_click(cx.listener(move |s, _, _, cx| { cx.stop_propagation(); s.remove(&v2, true, cx) })))).on_click(cx.listener(move |s, _, w, cx| s.edit(Form::Vpn, v3.clone(), w, cx))) }).collect::<Vec<_>>();
        let add = |id: &'static str, label: &'static str, form: Form, cx: &mut Context<Self>| round(id, "plus", label, cx).mr(px(-4.)).on_click(cx.listener(move |s, _, w, cx| s.edit(form, json!({}), w, cx)));
        col().id("server-list").w(px(pane(window) + 24.)).flex_none().h_full().border_r_1().border_color(th.line).pl(px(32.)).pr(px(22.)).pt(px(24.)).pb(px(24.)).overflow_y_scroll().child(row().min_h(px(49.)).mb(px(18.)).justify_between().child(display("Servers", 46., cx)).child(add("srv-add", "Add server to the list", Form::Server, cx)))
            .child(col().ml(px(-10.)).gap(px(2.)).children(rows))
            .child(row().mt(px(32.)).mb(px(6.)).justify_between().child(display("VPNs", 22., cx)).child(add("vpn-add", "Add VPN to the list", Form::Vpn, cx))).map(|d| if vpns.is_empty() { d.child(div().text_size(px(13.)).line_height(relative(1.5)).text_color(th.text_3).child(tr("A way to servers you cannot reach directly."))) } else { d.child(col().ml(px(-10.)).gap(px(2.)).children(vpns)) }).into_any_element()
    }
    /// Changes one thing of a saved server where it is read, without its form. What is hidden stays as it was.
    fn change(&mut self, id: &str, k: &'static str, v: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(x) = self.list.iter_mut().find(|x| x["id"] == json!(id)) else { return }; x[k] = json!(v); let x = x.clone(); self.error.clear(); cx.notify();
        ask(&self.store, "servers:save", json!([x]), window, cx, |s: &mut Self, r, w, cx| { if let Err(e) = r { s.error = e.to_string(); } s.load(w, cx); });
    }
    fn log(&self, id: &str, cx: &App) -> Vec<AnyElement> {
        let th = t(cx); let clock = jiff::Timestamp::now().as_millisecond();
        self.calls.iter().rev().filter(|c| g(c, "serverId") == id).take(30).map(|c| { let st = g(c, "status"); let bad = matches!(st.as_str(), "failed" | "denied" | "error" | "waiting"); let word = match st.as_str() { "waiting" => "Waits for you", "running" => "Running", "failed" | "error" => "Failed", "denied" => "Denied", _ => "" };
            row().gap(px(14.)).py(px(5.)).text_size(px(13.)).child(div().w(px(110.)).flex_none().truncate().text_color(th.text_2).child(g(c, "agent"))).child(mono(g(c, "action").replace('\n', " "), 12.5, cx).flex_1().min_w_0().truncate()).when(bad || st == "running", |d| d.child(div().flex_none().text_color(if st == "waiting" { th.waiting } else { th.text_2 }).child(tr(word)))).child(div().flex_none().text_color(th.text_3).child(ago(c["time"].as_i64().unwrap_or(clock), clock))).into_any_element() }).collect()
    }
    fn main(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let ground = th.surface;
        // The storehouse at night. It runs to the edges of the page and goes over into its ground without a line.
        let ease = move |deg: f32, d: Div| d.bg(linear_gradient(deg, linear_color_stop(ground, 0.), linear_color_stop(ground.opacity(0.), 1.)));
        let scene = |h: f32, file: &'static str| div().absolute().top_0().left_0().right_0().h(px(h)).child(crate::pic::img(file).absolute().inset_0().size_full().object_fit(ObjectFit::Cover).rounded_tr(px(22.)))
            .child(ease(90., div().absolute().left_0().top_0().bottom_0().w(px(220.)))).child(ease(0., div().absolute().left_0().right_0().bottom_0().h(px(h * 0.72)))).child(ease(0., div().absolute().left_0().right_0().bottom_0().h(px(h * 0.4))));
        let tall = (f32::from(window.viewport_size().height) * 0.44).clamp(260., 460.);
        let Some(x) = self.current() else { return div().relative().flex_1().min_w_0().h_full().child(scene(tall, "scene-gate.jpg")).child(col().relative().pt(px(tall - 60.)).px(px(36.)).items_start().child(display("No servers yet", 46., cx)).child(div().mt(px(8.)).mb(px(22.)).max_w(px(420.)).text_size(px(14.)).line_height(relative(1.5)).text_color(th.text_2).child(tr("Add one with its host and user. It opens here as a terminal, and agents can work on it if you let them."))).child(button("srv-first", "Add server", true, false, cx).on_click(cx.listener(|s, _, w, cx| s.edit(Form::Server, json!({}), w, cx))))).into_any_element() };
        let (id, name) = (g(&x, "id"), g(&x, "name")); let mine = self.shells(&id, cx); let shown = mine.iter().find(|s| s["name"].as_str() == self.active.as_deref()).or(mine.last()).map(|s| g(s, "name")); let live = mine.iter().any(|s| !yes(s, "exited")); let (x1, x2, i1) = (x.clone(), x.clone(), id.clone());
        let acts = row().flex_none().gap(px(4.)).child(round("srv-edit", "pencil", "Edit server", cx).on_click(cx.listener(move |s, _, w, cx| s.edit(Form::Server, x1.clone(), w, cx)))).child(round("srv-delete", "trash", "Delete server", cx).on_click(cx.listener(move |s, _, _, cx| s.remove(&x2, false, cx))));
        let go = button("srv-connect", if live { "New terminal" } else { "Connect" }, !live, false, cx).when(live, |b| b.bg(th.raised)).on_click(cx.listener(move |s, _, w, cx| s.connect(i1.clone(), w, cx))); let error = (!self.error.is_empty()).then(|| div().text_size(px(13.)).text_color(th.text).child(self.error.clone()));
        if let Some(now) = shown {
            let view = self.term(&now, cx); let many = mine.len() > 1 || mine.iter().any(|s| yes(s, "exited"));
            // Several terminals: their names as plain words over the screen, the one shown in white.
            let tabs = many.then(|| row().flex_none().pl(px(36.)).pt(px(8.)).gap(px(10.)).children(mine.iter().enumerate().map(|(i, s)| { let n = g(s, "name"); let on = n == now; let dead = yes(s, "exited"); let (n1, n2) = (n.clone(), n.clone()); let hi = th.text; let grp = SharedString::from(format!("srv-tab-{i}"));
                row().id(("srv-tab", i)).group(grp.clone()).control(g(s, "title")).h(px(28.)).gap(px(2.)).cursor_pointer().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(if on { th.text } else { th.text_3 }).hover(move |s| s.text_color(hi)).child(format!("{}{}", g(s, "title"), if dead { " (closed)" } else { "" }))
                    .child(div().opacity(0.).group_hover(grp, |s| s.opacity(1.)).child(round("srv-tab-x", "x", "Close terminal", cx).size(px(24.)).on_click(cx.listener(move |s, _, w, cx| { cx.stop_propagation(); s.terms.remove(&n2); ask(&s.store, "shell:close", json!([n2]), w, cx, |_: &mut Self, _, _, _| {}); })))).on_click(cx.listener(move |s, _, w, cx| { let v = s.term(&n1, cx); v.update(cx, |v, cx| { v.claim(cx); v.focus(w, cx) }); s.active = Some(n1.clone()); cx.notify(); })) }).collect::<Vec<_>>()));
            let head = row().flex_none().min_h(px(49.)).gap(px(14.)).child(col().flex_1().min_w_0().gap(px(2.)).child(spelled(name, 28., cx).truncate()).child(div().truncate().text_size(px(13.)).text_color(th.text_2).child(address(&x)))).child(acts).child(go); let log = self.log(&id, cx);
            return col().flex_1().min_w_0().h_full().pt(px(24.)).child(head.pl(px(36.)).pr(px(28.)).mb(px(18.))).children(error).child(motion::rise(col().flex_1().min_h(px(200.)).border_t_1().border_color(th.line).rounded_br(px(22.)).bg(th.term_bg).children(tabs).child(div().flex_1().min_h_0().pl(px(22.)).pt(px(4.)).pb(px(12.)).child(view)), SharedString::from(format!("srv-term-{now}")), 8., 0, cx))
                .when(!log.is_empty(), |d| d.child(div().id("srv-log").flex_none().max_h(relative(0.22)).overflow_y_scroll().pl(px(36.)).pr(px(28.)).py(px(12.)).children(log))).into_any_element()
        }
        let access = g(&x, "access"); let at = ACCESS.iter().position(|a| a.0 == access).unwrap_or(0); let (me, i3, i4) = (cx.entity().downgrade(), id.clone(), id.clone());
        let agents = segment("srv-may", &[("Off", None), ("Ask me", None), ("Allowed", None)], at, false, move |i, w, cx| { let _ = me.update(cx, |s, cx| s.change(&i3, "access", ACCESS[i].0.into(), w, cx)); }, cx); let way = value("srv-way", "VPN", self.vpn(&x).map(|v| g(v, "id")).unwrap_or_default(), self.ways(), None, move |s: &mut Self, v, w, cx| s.change(&i4, "vpnId", v, w, cx), cx);
        let part = |title: &'static str, c: AnyElement| div().flex().items_start().gap(px(24.)).child(div().w(px(110.)).flex_none().pt(px(8.)).child(display(title, 18., cx))).child(div().flex_1().min_w_0().child(c)); let words = |x: SharedString| div().max_w(px(560.)).text_size(px(13.5)).line_height(relative(1.55)).text_color(th.text_2).child(x);
        let log = self.log(&id, cx); let note = g(&x, "note");
        div().id("srv-page").relative().flex_1().min_w_0().h_full().overflow_y_scroll().child(motion::rise(div().relative().w_full()
            .child(scene(tall, "scene-kura.jpg"))
            .child(col().relative().pt(px(tall - 92.)).pl(px(36.)).pr(px(36.)).pb(px(28.)).child(spelled(name, 58., cx).line_height(relative(1.))).child(div().mt(px(6.)).text_size(px(14.)).text_color(th.text_2).child(address(&x)))
                .child(row().mt(px(20.)).gap(px(16.)).child(go).child(div().text_size(px(13.)).text_color(th.text_2).child(tr(if yes(&x, "hasPassword") { "Dispatch types the saved password for you." } else { "Opens a terminal here." }))).child(div().flex_1()).child(acts)).children(error.map(|e| e.mt(px(12.))))
                .child(if window.viewport_size().width >= px(1500.) {
                    // With room the three things about a server stand side by side, parted by fine lines.
                    let cell = |i: usize, title: &'static str, c: AnyElement| col().flex_1().min_w_0().gap(px(12.)).when(i > 0, |d| d.border_l_1().border_color(th.line).pl(px(28.))).pr(px(28.)).child(display(title, 20., cx)).child(c);
                    col().mt(px(40.)).border_t_1().border_color(th.line).child(div().flex().py(px(26.)).child(cell(0, "Notes", words(if note.is_empty() { tr("Nothing written about it yet. Agents read what you write here before they work on it.") } else { note.into() }).into_any_element())).child(cell(1, "Agents", col().gap(px(10.)).child(div().flex().child(agents)).child(words(tr(ACCESS[at].2))).into_any_element())).child(cell(2, "VPN", col().gap(px(10.)).child(div().flex().ml(px(-10.)).child(way)).into_any_element())))
                        .when(!log.is_empty(), |d| d.child(col().pt(px(24.)).gap(px(10.)).border_t_1().border_color(th.line).child(display("Activity", 20., cx)).children(log)))
                } else { col().mt(px(36.)).gap(px(22.)).when(!note.is_empty(), |d| d.child(part("Notes", words(note.into()).pt(px(7.)).into_any_element())))
                    .child(part("Agents", col().gap(px(8.)).child(div().flex().child(agents)).child(words(tr(ACCESS[at].2))).into_any_element())).child(part("VPN", div().flex().ml(px(-10.)).pt(px(2.)).child(way).into_any_element()))
                    .when(!log.is_empty(), |d| d.child(part("Activity", col().pt(px(3.)).children(log).into_any_element()))) })), SharedString::from(format!("srv-none-{id}")), 10., 0, cx)).into_any_element()
    }
    /// The picture of a server, for the shelf.
    pub fn face(&self, id: &str, size: f32, cx: &App) -> AnyElement { self.badge(&self.list.iter().find(|x| x["id"] == json!(id)).map(|x| g(x, "name")).unwrap_or_default(), self.icons.get(id).cloned(), size, cx) }
    pub fn asking(&self) -> bool { !self.waiting.is_empty() }
    /// An agent wants to run something on a server that is set to "Ask me". Shown over any page; only a button answers, so a click beside it denies nothing.
    pub fn approval(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.waiting.first()?; let th = t(cx); let id = c["id"].clone(); let me = cx.entity().downgrade(); let more = self.waiting.len() - 1; let run = g(c, "tool") == "server_run";
        let answer = |ok: bool, always: bool| { let (me, id) = (me.clone(), id.clone()); move |_: &ClickEvent, w: &mut Window, cx: &mut App| { let _ = me.update(cx, |s, cx| { s.waiting.retain(|x| x["id"] != id); ask(&s.store, "servers:approve", json!([id, ok, always]), w, cx, |_: &mut Self, _, _, _| {}); cx.notify(); }); } };
        let sv = self.list.iter().find(|x| x["id"] == c["serverId"]); let at = sv.map(|x| { let u = g(x, "user"); if u.is_empty() { g(x, "host") } else { format!("{u}@{}", g(x, "host")) } }).unwrap_or_default(); let name = g(c, "server");
        let body = col().w_full().gap(px(14.))
            .child(row().gap(px(10.)).child(self.badge(&name, self.icons.get(&g(c, "serverId")).cloned(), 28., cx)).child(div().flex_none().max_w(px(220.)).truncate().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).text_color(th.text).child(name)).child(mono(at, 12.5, cx).min_w_0().truncate().text_color(th.text_3)))
            .child(div().id("approve-cmd").max_h(px(190.)).overflow_y_scroll().px(px(14.)).py(px(12.)).rounded(px(12.)).bg(th.bg).child(mono(g(c, "action"), 13., cx).line_height(relative(1.55)).text_color(th.text)));
        let agent = g(c, "agent"); let tr = crate::lang::turkish(); let who = if tr { format!("{agent} bekliyor") } else { format!("{agent} is waiting") }; let who = if more > 0 { format!("{who} (+{more})") } else { who };
        let foot = row().gap(px(4.)).child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).text_color(th.text_3).child(who)).child(button("approve-no", "Deny", false, false, cx).on_click(answer(false, false))).child(button("approve-always", "Always on this server", false, false, cx).on_click(answer(true, true))).child(button("approve-yes", "Allow", true, false, cx).ml(px(4.)).on_click(answer(true, false)));
        Some(modal("server-question", if run { "Allow this command?" } else { "Allow this file copy?" }.into(), 540., body.into_any_element(), foot.into_any_element(), Rc::new(|_, _| {}), window, cx))
    }
}
impl Render for Servers {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement { let main = self.main(window, cx); div().flex().size_full().child(self.side(window, cx)).child(main).children(self.form_view(window, cx)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn an_address_leaves_out_the_usual_port() { assert_eq!(address(&json!({ "user": "root", "host": "a.b", "port": 22 })), "root@a.b"); assert_eq!(address(&json!({ "host": "a.b", "port": 2200 })), "a.b:2200"); }
    #[::core::prelude::v1::test]
    fn dragging_changes_the_order() { let mut l = vec![json!({ "id": "a" }), json!({ "id": "b" }), json!({ "id": "c" })]; assert!(reorder(&mut l, "a", "c")); assert_eq!(l, vec![json!({ "id": "b" }), json!({ "id": "c" }), json!({ "id": "a" })]); assert!(!reorder(&mut l, "a", "a")); }
    #[::core::prelude::v1::test]
    fn vpns_say_how_they_connect() { assert_eq!(through(&json!({ "type": "proxy", "protocol": "http", "host": "p", "port": 8080 })), "HTTP, p:8080"); assert_eq!(through(&json!({ "type": "jump", "user": "u", "host": "h", "port": 22 })), "Jump, u@h"); }
}
