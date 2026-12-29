//! The user's own tools and their pages: a web page inside the window, as in the old app. The shelf (shelf.rs) shows which run.
//! The browser is a window of the system and lies over everything we draw, so while a menu or a dialog is open its last
//! picture stands in for it.
use crate::pic::img;
use super::{extensions::picture, kit::*, overlay::Ask};
use crate::{model::{Feed, Store}, motion, theme::t};
use futures::{StreamExt as _, channel::mpsc::{UnboundedSender, unbounded}};
use gpui_kit::{prelude::FluentBuilder as _, *};
use gpui_webview::WebView;
use serde_json::{Value, json};
use std::{collections::{HashMap, HashSet}, sync::Arc, time::Duration};

fn g(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
fn stays(tool: Option<&Value>, status: Option<&Value>) -> bool { tool.is_some_and(|x| x["keepAlive"] == json!(true) || status.is_some_and(|s| s["keep"] == json!(true))) }

/// The user's order of the tools. Tools could once be put into folders; what was saved then is read as one plain list.
fn in_order(v: &Value) -> Option<Vec<String>> {
    let words = |v: &Value| v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>();
    Some(v["order"].as_array()?.iter().filter_map(Value::as_str).flat_map(|k| match k.strip_prefix("f:") { Some(f) => v["folders"].as_array().into_iter().flatten().find(|x| x["id"] == json!(f)).map(|x| words(&x["items"])).unwrap_or_default(), None => vec![k.into()] }).collect())
}
/// Without tools that are gone; new ones stand at the end.
fn tidy(order: &[String], ids: &[String]) -> Vec<String> { let mut seen = HashSet::new(); order.iter().filter(|x| ids.contains(x)).chain(ids).filter(|x| seen.insert(x.as_str())).cloned().collect() }
/// One tool takes the place of another, which moves on.
fn move_to(order: &mut Vec<String>, moved: &str, target: &str) { let (Some(a), Some(b)) = (order.iter().position(|x| x == moved), order.iter().position(|x| x == target)) else { return }; let x = order.remove(a); order.insert(b, x); }

/// The tool under the pointer while it is dragged.
#[derive(Clone)] pub(super) struct Held(String, Option<Arc<Image>>);
impl Render for Held { fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement { let th = t(cx); div().p(px(8.)).rounded(px(12.)).bg(th.overlay).border_1().border_color(th.line_strong).shadow_lg().opacity(0.9).child(match &self.1 { _ if self.0 == "bellyflop" => img("tools/bellyflop.png").size(px(22.)).rounded(px(6.)).into_any_element(), Some(i) => img(i.clone()).size(px(22.)).into_any_element(), None => icon("globe", 20., th.text_2).into_any_element() }) } }

enum News { Status(String, Value), Link(String), Still(String, Vec<u8>) }
pub enum ToolEvent { Open(String) }
pub struct Tools { want: HashMap<String, bool>, failed: HashMap<String, String>, put_away: HashSet<String>, seen: HashSet<String>, awaited: HashSet<String>, voice: Value, opening: HashSet<String>,
    store: Entity<Store>, items: Vec<Value>, order: Vec<String>, pub current: String, up: HashMap<String, bool>, views: HashMap<String, Entity<WebView>>, status: HashMap<String, Value>, marks: HashMap<String, Arc<Image>>, asked: HashSet<String>,
    own: Entity<super::bellyflop::Bellyflop>, waits: Option<std::time::Instant>, shown: bool, covered: bool, still: Option<Arc<RenderImage>>, ready: bool, turn: u64, shape: Option<(Bounds<Pixels>, f32)>, send: UnboundedSender<News>, _subs: Vec<Subscription>,
}
impl EventEmitter<Ask> for Tools {}
impl EventEmitter<ToolEvent> for Tools {}

const HOST: &str = r##"<!doctype html><html><head><meta charset="utf-8"><style>html,body,iframe{margin:0;width:100%;height:100%;border:0;display:block;overflow:hidden;background:#101011}</style></head><body>
<iframe id="f" allow="clipboard-read; clipboard-write; fullscreen; autoplay; microphone; camera; display-capture; picture-in-picture" allowfullscreen src="PAGE"></iframe>
<script>const f=document.getElementById('f');addEventListener('message',e=>{if(e.source===f.contentWindow&&e.data&&e.data.type==='dispatch:tool-status'&&typeof e.data.status==='object')window.ipc.postMessage(JSON.stringify(e.data.status))});
window.toolCommand=c=>f.contentWindow.postMessage({type:'dispatch:tool-command',command:c},'*');</script></body></html>"##;
/// The address with Dispatch's language in it, safe inside the page that holds it.
pub fn address(url: &str) -> String { let (head, hash) = url.split_once('#').map_or((url, String::new()), |(a, b)| (a, format!("#{b}"))); format!("{head}{}lang={}{hash}", if head.contains('?') { "&" } else { "?" }, crate::lang::code()).replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;") }
fn origin(url: &str) -> Option<String> { let (scheme, rest) = url.split_once("://")?; Some(format!("{scheme}://{}", rest.split(['/', '?', '#']).next()?)) }
fn answers(url: &str) -> bool { ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3))).http_status_as_error(false).tls_config(crate::back::net::tls()).build()).get(url).call().is_ok() }
/// The page's own icon, the way a browser looks for it.
fn favicon(page: &str, own: &str) -> Option<(String, Image)> {
    let o = origin(page)?; let mut urls: Vec<String> = if own.starts_with("http") { vec![own.into()] } else { vec![] }; urls.extend(["/favicon.svg", "/favicon.png", "/favicon.ico"].map(|p| format!("{o}{p}")));
    let net = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(4))).tls_config(crate::back::net::tls()).build());
    urls.into_iter().find_map(|u| { let mut r = net.get(&u).call().ok()?; let kind = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").split(';').next().unwrap_or("").to_string(); let bytes = r.body_mut().with_config().limit(2 << 20).read_to_vec().ok()?; let f = icon_format(&u, &kind, &bytes)?; Some((u, Image::from_bytes(f, bytes))) })
}
/// What an answer to an icon address really holds. A one-page app (Wolf) answers every address with its page: an HTML page at
/// /favicon.svg was taken for an SVG by its name and drawn over the good icon the tool had, so the rail showed nothing.
fn icon_format(url: &str, kind: &str, bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.is_empty() || kind.starts_with("text/html") { return None }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).trim_start_matches('\u{feff}').trim_start().to_lowercase();
    let svg = head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg"));
    match ImageFormat::from_mime_type(kind) { Some(ImageFormat::Svg) | None if svg => Some(ImageFormat::Svg), Some(ImageFormat::Svg) => None, Some(f) => Some(f), None if url.ends_with(".png") && bytes.starts_with(b"\x89PNG") => Some(ImageFormat::Png), None if url.ends_with(".ico") && bytes.starts_with(&[0, 0, 1, 0]) => Some(ImageFormat::Ico), None => None }
}
#[cfg(test)] mod left_pages {
    use super::stays; use serde_json::json;
    #[test] fn a_page_is_kept_when_it_asks_for_it() {
        let (tool, wolf) = (json!({ "id": "yard" }), json!({ "id": "wolf", "keepAlive": true }));
        assert!(stays(Some(&tool), Some(&json!({ "keep": true })))); assert!(stays(Some(&wolf), None));
        assert!(!stays(Some(&tool), None)); assert!(!stays(Some(&tool), Some(&json!({ "live": true })))); assert!(!stays(None, Some(&json!({ "keep": true }))), "the tool was removed");
    }
}
#[cfg(test)] mod icon_answers {
    use super::icon_format; use gpui_kit::ImageFormat;
    #[test] fn a_page_at_an_icon_address_is_no_icon() {
        assert!(icon_format("http://h/favicon.svg", "text/html", b"<!doctype html><html>").is_none());
        assert!(icon_format("http://h/favicon.svg", "", b"<!doctype html><html>").is_none());
        assert!(matches!(icon_format("http://h/favicon.svg", "image/svg+xml", b"<svg xmlns='x'/>"), Some(ImageFormat::Svg)));
        assert!(matches!(icon_format("http://h/favicon.svg", "", b"<?xml version='1.0'?><svg/>"), Some(ImageFormat::Svg)));
        assert!(matches!(icon_format("http://h/favicon.png", "image/png", b"\x89PNG...."), Some(ImageFormat::Png)));
        assert!(matches!(icon_format("http://h/favicon.png", "", b"\x89PNG...."), Some(ImageFormat::Png)));
    }
}
fn word_icon(x: &str) -> Option<&'static str> { Some(match x.to_lowercase().as_str() { "tool" | "wrench" => "wrench", "cube" => "cube", "code" => "code", "beaker" => "lesson", "phone" => "phone", "link" => "link", "folder" => "folder", "search" => "search", "globe" => "globe", "grid" => "box", _ => return None }) }

impl Tools {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let own = { let s = store.clone(); cx.new(|cx| super::bellyflop::Bellyflop::new(s, window, cx)) }; let (send, mut inbox) = unbounded();         cx.spawn_in(window, async move |this, cx| while let Some(n) = inbox.next().await { if this.update_in(cx, |s, w, cx| s.hear(n, w, cx)).is_err() { break } }).detach();
        let subs = vec![
            cx.subscribe(&own, |_, _, e: &Ask, cx| cx.emit(e.clone())),
            cx.observe_in(&store, window, |s: &mut Self, st, w, cx| { let on = st.read(cx).core.is_some(); if on != s.ready { s.ready = on; if on { s.load(w, cx); } } }),
            cx.subscribe_in(&store, window, |s: &mut Self, _, e: &Feed, w, cx| if let Feed::Note(c, _) = e && c == "custom-tools-changed" { s.load(w, cx); }),
        ];
        // A page that does not answer is asked again every three seconds, like the old one.
        cx.spawn_in(window, async move |this, cx| loop { cx.background_executor().timer(Duration::from_secs(3)).await; if this.update_in(cx, |s, w, cx| { s.retry_marks(cx); s.probe(w, cx) }).is_err() { break } }).detach();
        Self { want: HashMap::new(), failed: HashMap::new(), put_away: HashSet::new(), seen: HashSet::new(), awaited: HashSet::new(), voice: Value::Null, opening: HashSet::new(), store, items: vec![], order: vec![], current: String::new(), up: HashMap::new(), views: HashMap::new(), status: HashMap::new(), marks: HashMap::new(), asked: HashSet::new(), own, shown: false, covered: false, waits: None, still: None, ready: false, turn: 0, shape: None, send, _subs: subs }
    }
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ask(&self.store.clone(), "ui:get", json!([]), window, cx, |s: &mut Self, r, _, cx| if let Ok(v) = r { if let Some(l) = in_order(&v["railFolders"]) { s.order = l; } s.put_away = v["shelfAway"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect(); cx.notify(); });
        ask(&self.store.clone(), "custom-tools:list", json!([]), window, cx, |s: &mut Self, r, w, cx| if let Ok(v) = r {
            let built = s.tool("bellyflop").cloned(); s.items = v.as_array().into_iter().flatten().filter(|x| !g(x, "pageUrl").is_empty()).cloned().collect(); s.items.extend(built); let have: HashSet<String> = s.items.iter().map(|x| g(x, "id")).collect(); s.views.retain(|k, _| have.contains(k)); s.status.retain(|k, _| have.contains(k));
            for x in s.items.clone() { let id = g(&x, "id"); if x["running"] == json!(true) { s.await_page(&id, w, cx); } else if !s.want.contains_key(&id) { s.seen.remove(&id); } }
            for x in s.items.clone() { let id = g(&x, "id"); if !s.marks.contains_key(&id) && let Some(i) = picture(&g(&x, "iconData")) { s.marks.insert(id.clone(), i); } if word_icon(&g(&x, "pageIcon")).is_none() && id != "bellyflop" && s.asked.insert(format!("{id} {}", g(&x, "pageUrl"))) { s.find_mark(id, g(&x, "pageUrl"), g(&x, "pageIcon"), cx); } } s.probe(w, cx);
        });
        // Bellyflop is part of Dispatch, and sits with the tools where this build has it.
        ask(&self.store.clone(), "mcp:status", json!([]), window, cx, |s: &mut Self, r, _, _| if r.is_ok_and(|v| v["bellyflop"] == json!(true)) && s.tool("bellyflop").is_none() { s.items.push(json!({ "id": "bellyflop", "name": "Bellyflop", "pageUrl": "builtin:bellyflop" })); });
    }
    /// Every tool with a page of its own: id, name, address and icon.
    pub fn pages(&self) -> Vec<(String, String, String, Option<Arc<Image>>)> { self.items.iter().filter(|x| g(x, "pageUrl").starts_with("http")).map(|x| { let id = g(x, "id"); let m = self.marks.get(&id).cloned(); (id, g(x, "name"), g(x, "pageUrl"), m) }).collect() }
    fn tool(&self, id: &str) -> Option<&Value> { self.items.iter().find(|x| g(x, "id") == id) }
    /// A tool that was not up yet when the list came has no icon: it is asked for again until the tool answers, then kept.
    fn retry_marks(&mut self, cx: &mut Context<Self>) {
        for x in self.items.clone() { let id = g(&x, "id"); if id == "bellyflop" || self.marks.contains_key(&id) || word_icon(&g(&x, "pageIcon")).is_some() { continue } if self.asked.insert(format!("{id} {}", g(&x, "pageUrl"))) { self.find_mark(id, g(&x, "pageUrl"), g(&x, "pageIcon"), cx); } }
    }
    fn find_mark(&self, id: String, page: String, own: String, cx: &mut Context<Self>) {
        let Some(core) = self.store.read(cx).core.clone() else { return }; let key = id.clone(); let job = cx.background_spawn(async move { let r = favicon(&page, &own); if let Some((u, _)) = &r { let _ = core.invoke("custom-tools:icon-loaded", json!([key, u])); } r });
        cx.spawn(async move |this, cx| { let r = job.await; let _ = this.update(cx, |s, cx| { match r { Some((_, i)) => { s.marks.insert(id, Arc::new(i)); } None => { let k = format!("{id} "); s.asked.retain(|x| !x.starts_with(&k)); } } cx.notify(); }); }).detach();
    }
    /// Pages that must live: the open one, and those that stay loaded behind other pages (Wolf's calls).
    fn probe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for x in self.items.clone() {
            let (id, url) = (g(&x, "id"), g(&x, "pageUrl")); if id == "bellyflop" { continue } let open = self.shown && id == self.current; if !(open || x["keepAlive"] == json!(true)) || self.up.get(&id) == Some(&true) { continue } let job = cx.background_spawn(async move { answers(&url) });
            cx.spawn_in(window, async move |this, cx| { let r = job.await; let _ = this.update_in(cx, |s, w, cx| { if s.up.insert(id.clone(), r) != Some(r) { cx.notify(); } if r { s.open_view(&id, w, cx); } }); }).detach();
        }
    }
    fn open_view(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.views.contains_key(id) { return } let Some(x) = self.tool(id).cloned() else { return }; if !(x["keepAlive"] == json!(true) || (self.shown && self.current == id)) { return }
        if !self.opening.insert(id.to_string()) { return }
        let html = HOST.replace("PAGE", &address(&g(&x, "pageUrl"))); let (a, b, name) = (self.send.clone(), self.send.clone(), id.to_string()); let at = super::web::number(window); let id = id.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let made = super::web::make(at, move |w| { super::web::dark(w).with_custom_protocol("dispatch-tool".into(), move |_, _| wry::http::Response::builder().header("content-type", "text/html; charset=utf-8").body(html.clone().into_bytes().into()).unwrap_or_default())
                .with_url("dispatch-tool://localhost/").with_background_color((16, 16, 17, 255)).with_focused(false).with_permission_handler(|_| wry::PermissionResponse::Allow)
                .with_ipc_handler(move |r| if let Ok(v) = serde_json::from_str(r.body()) { let _ = a.unbounded_send(News::Status(name.clone(), v)); })
                .with_new_window_req_handler(move |url, _| if url.starts_with("http") { let _ = b.unbounded_send(News::Link(url)); wry::NewWindowResponse::Deny } else { wry::NewWindowResponse::Allow }) }).await;
            let _ = this.update_in(cx, |s, window, cx| { s.opening.remove(&id); match made {
                // The user may have left the page while it was being made.
                Ok(v) => { if !(s.tool(&id).is_some_and(|x| x["keepAlive"] == json!(true)) || (s.shown && s.current == id)) { return } let v = WebView::new(v, window, cx); let v = cx.new(|_| v); let show = s.shown && s.current == id && !s.covered; v.update(cx, |v, _| if show { v.show() } else { v.hide() }); s.views.insert(id, v); s.shape = None; cx.notify(); }
                Err(e) => s.store.update(cx, |s, cx| { s.error = Some(format!("The page could not be shown: {e}")); cx.notify(); }),
            } });
        }).detach();
    }
    fn hear(&mut self, n: News, window: &mut Window, cx: &mut Context<Self>) {
        match n {
            News::Status(id, v) => { if self.status.get(&id) != Some(&v) { self.status.insert(id, v); cx.notify();
                // My own voice in a call (Wolf) shows on the tray and taskbar icon: talking, muted or deafened.
                let me = self.status.values().find(|s| s["live"] == json!(true) && s["me"].is_object()).map(|s| json!({ "speaking": s["me"]["speaking"] == json!(true), "muted": s["me"]["muted"] == json!(true), "deafened": s["me"]["deafened"] == json!(true) })).unwrap_or_default();
                if me != self.voice { self.voice = me.clone(); if let Some(c) = self.store.read(cx).core.clone() { cx.background_spawn(async move { let _ = c.send("tray:voice", json!([me])); }).detach(); } } } }
            News::Link(u) => cx.open_url(&u),
            News::Still(id, png) => if self.covered && self.shown && id == self.current {
                let turn = self.turn; let job = cx.background_spawn(async move { super::web::drawn(&png) });
                cx.spawn_in(window, async move |this, cx| { let r = job.await; let _ = this.update_in(cx, |s, w, cx| { if s.turn != turn || !s.covered { return } s.still = r; cx.notify();
                    // The picture is on the screen before the browser leaves.
                    cx.on_next_frame(w, |_, w, cx| { cx.notify(); cx.on_next_frame(w, |s, _, cx| if s.covered && let Some(v) = s.views.get(&s.current) { v.update(cx, |v, _| v.hide()); }); }); }); }).detach();
            },
        }
    }
    /// Pages that stay as they were left: those loaded from the start (Wolf), and those that ask for it themselves with the status
    /// `{ keep: true }`, which any tool may send (see desktop/README.md). The latter live from the first visit until Dispatch closes.
    fn kept(&self, id: &str) -> bool { stays(self.tool(id), self.status.get(id)) }
    /// Which tool page is on the screen, if any.
    pub fn show(&mut self, id: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let next = id.unwrap_or("").to_string(); let on = id.is_some(); if on == self.shown && (next == self.current || !on) { return }
        if self.shown { let old = self.current.clone(); if let Some(v) = self.views.get(&old) { v.update(cx, |v, _| v.hide()); } if !self.kept(&old) { self.views.remove(&old); self.up.remove(&old); self.status.remove(&old); } }
        self.shown = on; self.waits = None; self.still = None; self.shape = None; self.turn += 1; if on { self.current = next; } if on && self.current == "bellyflop" { self.own.update(cx, |b, cx| b.load(window, cx)); } if on && !self.covered && let Some(v) = self.views.get(&self.current) { v.update(cx, |v, _| v.show()); } self.probe(window, cx); cx.notify();
    }
    /// Something of ours lies over the page now, or no longer does.
    pub fn cover(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.covered { return } self.covered = on; self.turn += 1; if !self.shown { return } let Some(v) = self.views.get(&self.current).cloned() else { return };
        if on { self.snap(&v, cx); } else { v.update(cx, |v, _| v.show()); self.shape = None; cx.on_next_frame(window, |s, w, cx| { cx.notify(); cx.on_next_frame(w, |s, _, cx| if !s.covered { s.still = None; cx.notify(); }); let _ = s; }); } cx.notify();
    }
    fn snap(&self, v: &Entity<WebView>, cx: &App) {
        let (send, id) = (self.send.clone(), self.current.clone()); super::web::snap(v.read(cx).raw(), move |b| { let _ = send.unbounded_send(News::Still(id.clone(), b)); });
    }
    /// The browser gets the round corners of the panel it lies in.
    fn round_off(&mut self, b: Bounds<Pixels>, scale: f32, radius: f32, cx: &mut Context<Self>) {
        if self.shape == Some((b, scale)) || self.covered { return } let Some(v) = self.views.get(&self.current) else { return }; self.shape = Some((b, scale)); super::web::round_off(v.read(cx).raw(), b, scale, radius, false, f32::MAX);
    }
    pub fn command(&self, id: &str, command: &str, cx: &App) { if let Some(v) = self.views.get(id) { let _ = v.read(cx).raw().evaluate_script(&format!("window.toolCommand({})", json!(command))); } }
    /// A call runs or rings in it.
    pub fn calls(&self, id: &str) -> bool { self.status.get(id).is_some_and(|s| s["live"] == json!(true) || s["ringing"].is_string()) }

    /// The page itself, or why there is none.
    pub fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let id = self.current.clone(); let Some(x) = self.tool(&id).cloned() else { return div().into_any_element() }; if id == "bellyflop" { return self.own.clone().into_any_element() }
        match self.up.get(&id) {
            Some(true) if self.views.contains_key(&id) => {
                let me = cx.entity().downgrade(); let scale = window.scale_factor(); let radius = th.shape.lg; let still = self.still.clone(); let view = self.views.get(&id).cloned();
                let meter = canvas(move |b, window, cx| { let me = me.clone(); window.defer(cx, move |_, cx| { let _ = me.update(cx, |s, cx| s.round_off(b, scale, radius, cx)); }); }, |_, _, _, _| {}).absolute().inset_0();
                div().relative().size_full().children(view.map(super::web::seat)).child(meter).children(still.map(|s| img(s).absolute().inset_0().size_full().rounded(px(radius)))).into_any_element()
            }
            // It starts, or it is off. One that runs is there in a moment, so nothing is shown before it.
            Some(false) => self.waiting(&x, window, cx),
            _ if self.waits.is_some() || (self.on(&x) && !self.lit(&x)) => self.waiting(&x, window, cx),
            _ => div().size_full().into_any_element(),
        }
    }

    /// What stands there until the page opens: the workshop, and the tool on its plate with the light that runs round it while it starts.
    fn waiting(&mut self, x: &Value, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let th = t(cx); let (id, name, url) = (g(x, "id"), g(x, "name"), g(x, "pageUrl")); let program = !g(x, "command").is_empty(); let starts = program && self.on(x); let trouble = self.trouble(x).filter(|_| !starts); let tr_on = crate::lang::turkish();
        if !starts { self.waits = None; } let long = starts && self.waits.get_or_insert_with(std::time::Instant::now).elapsed() > Duration::from_secs(30);
        let head = match (starts, trouble.is_some(), tr_on) { (true, _, true) => format!("{name} açılıyor"), (true, _, false) => format!("{name} is starting"), (_, true, true) => format!("{name} açılamadı"), (_, true, false) => format!("{name} did not start"), (_, _, true) => format!("{name} kapalı"), _ => format!("{name} is not running") };
        let text = if long { if tr_on { format!("Her zamankinden uzun sürüyor. {url} henüz yanıt vermedi.") } else { format!("This takes longer than usual. {url} has not answered yet.") } } else if starts { tr("Its page opens here by itself.").to_string() } else if let Some(why) = trouble { why } else if program { tr("Start it and its page opens here.").to_string() } else if tr_on { format!("{url} adresindeki sayfası yanıt vermiyor.") } else { format!("Its page at {url} does not answer.") };
        let tall = (f32::from(window.viewport_size().height) * 0.42).clamp(200., 440.); let ground = th.surface; let rise_id = SharedString::from(format!("tool-wait-{id}")); let still = cx.reduce_motion(); const PLATE: f32 = 92.; const ROUND: f32 = 26.;
        let art = div().relative().flex_none().w_full().h(px(tall)).child(crate::pic::img("shelf-workshop.jpg").absolute().inset_0().size_full().object_fit(ObjectFit::Cover).rounded_t(px(th.shape.lg)))
            .child(div().absolute().left_0().right_0().bottom_0().h(px(tall * 0.7)).bg(linear_gradient(180., linear_color_stop(ground.opacity(0.), 0.), linear_color_stop(ground, 0.96))));
        let plate = div().relative().flex_none().size(px(PLATE)).rounded(px(ROUND)).bg(th.raised).flex().items_center().justify_center().child(div().when(!starts, |d| d.opacity(0.45)).child(self.mark(x, 48., cx)))
            .child(div().absolute().inset_0().rounded(px(ROUND)).border_1().border_color(th.line_strong)).when(starts && !still, |d| d.child(motion::orbit("tool-orbit", ROUND, th.text)));
        let body = col().w_full().px(px(24.)).mt(px(-PLATE / 2. - 14.)).items_center().child(plate).child(div().mt(px(20.)).max_w_full().truncate().child(display(head, 34., cx))).child(div().mt(px(8.)).max_w(px(460.)).text_center().text_size(px(14.)).line_height(relative(1.5)).text_color(th.text_2).child(text))
            .when(program && !starts, |d| d.child(div().pt(px(20.)).child(named("tool-start", format!("Start {name}"), tr("Start"), true, false, cx).on_click(cx.listener(move |s, _, w, cx| s.turn_on(&id, true, w, cx))))));
        col().id("tool-waiting").size_full().bg(ground).rounded(px(th.shape.lg)).overflow_hidden().child(art).child(motion::rise(body, rise_id, 8., 0, cx)).into_any_element()
    }

    pub(super) fn mark(&self, x: &Value, size: f32, cx: &App) -> AnyElement {
        let th = t(cx); let id = g(x, "id"); let st = self.status.get(&id);
        if size > 12. && self.calls(&id) && let Some(st) = st {
            let people: Vec<Value> = st["people"].as_array().cloned().unwrap_or_default(); let yes = |p: &Value, k: &str| p[k] == json!(true); let talking: Vec<_> = people.iter().filter(|p| yes(p, "speaking")).collect(); let awake: Vec<_> = people.iter().filter(|p| !yes(p, "muted")).collect();
            let shown: Vec<&Value> = if !talking.is_empty() { talking } else if !awake.is_empty() { awake } else { people.iter().collect() }.into_iter().take(2).collect(); let two = shown.len() > 1; let ringing = st["live"] != json!(true);
            let faces = shown.into_iter().enumerate().map(|(i, p)| { let s = if i == 1 { 18. } else { 22. }; let ring = if yes(p, "speaking") { Some(rgb(0xf2763a).into()) } else if ringing { Some(th.working) } else { None }; let name = g(p, "name"); let f = div().absolute().top(px(if i == 1 { 5. } else { 0. })).left(px(if i == 1 { 15. } else if two { 0. } else { 6. })).size(px(s)).rounded_full().overflow_hidden().bg(th.raised).border_2().border_color(ring.unwrap_or(th.surface)).flex().items_center().justify_center();
                match picture(&g(p, "avatar")) { Some(a) => f.child(img(a).size_full().rounded_full()).into_any_element(), None => f.text_size(px(10.)).font_weight(FontWeight::BOLD).text_color(th.text).child(name.chars().next().unwrap_or('?').to_uppercase().to_string()).into_any_element() } });
            let box_ = div().relative().w(px(34.)).h(px(24.)).children(faces).when(people.len() > 2, |d| d.child(div().absolute().right(px(-6.)).bottom(px(-5.)).min_w(px(14.)).h(px(14.)).px(px(3.)).rounded_full().bg(th.text).text_color(th.bg).text_size(px(9.)).font_weight(FontWeight::BOLD).text_center().child(people.len().to_string())));
            return if ringing { motion::pulse(box_, SharedString::from(format!("ring-{id}")), 0.4, 1100).into_any_element() } else { box_.into_any_element() };
        }
        let art: AnyElement = if id == "bellyflop" { img("tools/bellyflop.png").size(px(size)).rounded(px(size * 0.27)).into_any_element() } else if let Some(w) = word_icon(&g(x, "pageIcon")) { icon(w, size, th.text_2).into_any_element() } else if let Some(i) = self.marks.get(&id) { img(i.clone()).size(px(size)).rounded(px(size * 0.27)).object_fit(ObjectFit::Contain).into_any_element() } else { icon("globe", size, th.text_2).into_any_element() };
        let new = st.map_or(0, |s| s["unread"].as_u64().unwrap_or(0) + s["pending"].as_u64().unwrap_or(0)).min(99);
        div().relative().child(art).when(new > 0 && size > 12., |d| d.child(div().absolute().top(px(-5.)).right(px(-10.)).min_w(px(15.)).h(px(15.)).px(px(4.)).rounded_full().bg(th.danger).text_color(th.text).text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).text_center().child(new.to_string()))).into_any_element()
    }
    /// Whether it stands in the bar at the bottom: a program that runs, or a page without a program that was not put away. What the
    /// user just asked for counts at once.
    pub(super) fn on(&self, x: &Value) -> bool { let id = g(x, "id"); if let Some(w) = self.want.get(&id) { return *w } if g(x, "command").is_empty() { !self.put_away.contains(&id) } else { x["running"] == json!(true) } }
    /// Its page answers, so it can be used. Until then it stands there faded.
    pub(super) fn lit(&self, x: &Value) -> bool { g(x, "command").is_empty() || self.seen.contains(&g(x, "id")) }
    /// Why it is not running although it should be.
    pub(super) fn trouble(&self, x: &Value) -> Option<String> { let id = g(x, "id"); self.failed.get(&id).cloned().or_else(|| (x["running"] != json!(true) && x["stopped"] != json!(true) && x["exitCode"].as_i64().is_some_and(|c| c != 0)).then(|| tr("Could not start").to_string())) }
    pub(super) fn turn_on(&mut self, id: &str, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(x) = self.tool(id).cloned() else { return }; if self.on(&x) == on { return } let id = id.to_string(); self.failed.remove(&id); cx.notify();
        if g(&x, "command").is_empty() { if on { self.put_away.remove(&id); } else { self.put_away.insert(id); } let l: Vec<String> = self.put_away.iter().cloned().collect(); self.store.update(cx, |s, cx| s.act("ui:set", json!([{ "shelfAway": l }]), cx)); return }
        self.want.insert(id.clone(), on); self.seen.remove(&id); let i = id.clone();
        ask(&self.store.clone(), if on { "custom-tools:start" } else { "custom-tools:stop" }, json!([id]), window, cx, move |s: &mut Self, r, w, cx| {
            s.want.remove(&i); match r { Ok(_) => { if let Some(x) = s.items.iter_mut().find(|x| g(x, "id") == i) { x["running"] = on.into(); x["stopped"] = (!on).into(); x["exitCode"] = Value::Null; } if on { s.await_page(&i, w, cx); } } Err(e) => { s.failed.insert(i.clone(), e.to_string()); } } s.load(w, cx); cx.notify();
        });
    }
    pub(super) fn again(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let i = id.to_string(); self.seen.remove(id); self.want.insert(i.clone(), true); cx.notify();
        ask(&self.store.clone(), "custom-tools:stop", json!([id]), window, cx, move |s: &mut Self, _, w, cx| { let i2 = i.clone(); ask(&s.store.clone(), "custom-tools:start", json!([i]), w, cx, move |s: &mut Self, r, w, cx| { s.want.remove(&i2); if let Err(e) = r { s.failed.insert(i2.clone(), e.to_string()); } s.load(w, cx); cx.notify(); }); });
    }
    /// Asks a tool that runs until its page answers, quickly at first.
    fn await_page(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.seen.contains(id) || !self.awaited.insert(id.into()) { return } let id = id.to_string();
        cx.spawn_in(window, async move |this, cx| { let mut n = 0u32; loop {
            let Ok(Some(url)) = this.update(cx, |s, _| s.tool(&id).filter(|x| x["running"] == json!(true)).map(|x| g(x, "pageUrl"))) else { break };
            if cx.background_spawn(async move { answers(&url) }).await { let _ = this.update_in(cx, |s, w, cx| { s.seen.insert(id.clone()); s.probe(w, cx); cx.notify(); }); break }
            n += 1; cx.background_executor().timer(Duration::from_millis(if n < 60 { 400 } else { 3000 })).await;
        } let _ = this.update(cx, |s, _| s.awaited.remove(&id)); }).detach();
    }
    pub(super) fn all(&self) -> &[Value] { &self.items }
    pub(super) fn known(&self, id: &str) -> Option<&Value> { self.tool(id) }
    pub(super) fn in_front(&self, id: &str) -> bool { self.shown && self.current == id }
    pub(super) fn plan(&self) -> Vec<String> { tidy(&self.order, &self.items.iter().map(|x| g(x, "id")).collect::<Vec<_>>()) }
    pub(super) fn held(&self, id: &str) -> Held { Held(id.into(), self.marks.get(id).cloned()) }
    pub(super) fn dropped(&mut self, on: &str, h: &Held, cx: &mut Context<Self>) { let mut l = self.plan(); move_to(&mut l, &h.0, on); self.order = l.clone(); self.store.update(cx, |s, cx| s.act("ui:set", json!([{ "railFolders": { "order": l, "folders": [] } }]), cx)); cx.notify(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ids(l: &[&str]) -> Vec<String> { l.iter().map(|x| x.to_string()).collect() }
    #[::core::prelude::v1::test] fn old_folders_become_one_list_and_a_drop_moves_a_tool() {
        let old = json!({ "order": ["f:x", "b"], "folders": [{ "id": "x", "name": "Folder", "items": ["a", "c"], "open": false }] }); let mut l = in_order(&old).unwrap(); assert_eq!(l, ids(&["a", "c", "b"])); assert!(in_order(&Value::Null).is_none());
        assert_eq!(tidy(&l, &ids(&["a", "b", "d"])), ids(&["a", "b", "d"])); move_to(&mut l, "b", "a"); assert_eq!(l, ids(&["b", "a", "c"])); move_to(&mut l, "b", "c"); assert_eq!(l, ids(&["a", "c", "b"]));
    }
    #[::core::prelude::v1::test] fn the_page_gets_the_language() { assert_eq!(address("http://127.0.0.1:3220"), "http://127.0.0.1:3220?lang=en"); assert_eq!(address("http://x/?a=1#b"), "http://x/?a=1&amp;lang=en#b"); assert_eq!(origin("http://127.0.0.1:3220/a?b").as_deref(), Some("http://127.0.0.1:3220")); }
}
