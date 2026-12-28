//! What the buttons of the window do: menus, questions first, settings of an agent, projects, shortcuts.
use super::{Mode, Shell, enlist, home::HomeEvent, overlay::{self, Ask, Item}, windows};
use gpui_kit::*;
use serde_json::{Value, json};
use std::rc::Rc;

/// How a setting reads on its pill and in its menu.
pub fn setting(field: &str, v: &str) -> String {
    let nice = match v { "" => "default", "acceptEdits" | "accept-edits" => "Accept edits", "bypassPermissions" | "bypass" => "Bypass permissions", "plan" => "Plan only", v => v };
    match field { "model" => nice.into(), "effort" => format!("Effort: {nice}"), _ => format!("Permission: {nice}") }
}
/// A setting can change while the agent runs; the others need a restart, which the user confirms first.
pub fn applies_live(provider: &str, field: &str, value: &str) -> bool { match field { "permission" => !value.is_empty() && (provider == "claude" || (provider == "antigravity" && value != "bypass")), _ => provider == "claude" } }

impl Shell {
    pub fn ask_first(&mut self, title: &str, text: String, button: &'static str, danger: bool, act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static, cx: &mut Context<Self>) { self.confirm = Some(overlay::Confirm { title: title.into(), text, button, danger, act: Rc::new(act) }); cx.notify(); }
    pub fn open_menu(&mut self, at: Point<Pixels>, items: Vec<Item>, cx: &mut Context<Self>) { self.menus += 1; self.card = None; self.card_over = false; self.tab_menu = false; self.menu = Some(overlay::Menu { at, items, id: self.menus, under: None, scroll: ScrollHandle::new() }); cx.notify(); }
    /// A list that belongs to a field: right under it, with the chosen line in sight.
    pub fn open_list(&mut self, under: Bounds<Pixels>, items: Vec<Item>, cx: &mut Context<Self>) { let now = items.iter().position(|i| i.on); self.open_menu(under.origin, items, cx); if let Some(m) = &mut self.menu { m.under = Some(under); if let Some(i) = now { m.scroll.scroll_to_item(i); } } }

    pub fn change(&mut self, field: &'static str, value: String, cx: &mut Context<Self>) {
        let store = self.store.read(cx); let Some(a) = store.agents.iter().find(|a| a.name == store.selected).cloned() else { return }; let busy = store.working(&a.name); let name = a.name.clone();
        if value == *match field { "model" => &a.model, "effort" => &a.effort, _ => &a.permission } { return }
        if a.stopped || applies_live(&a.provider, field, &value) { self.store.update(cx, |s, cx| s.set(name, field, value, cx)); return }
        self.setup = false; let me = cx.entity().downgrade();
        self.store.update(cx, |s, cx| s.call("agent:keeps-chat", json!([a.name]), cx, move |_, keeps, cx| { cx.defer(move |cx| { let _ = me.update(cx, |s, cx| {
            let text = format!("{}{}", if busy { "Agent is working; switching now interrupts the current task. " } else { "" }, if keeps == json!(true) { "The agent restarts and continues the conversation." } else { "This provider cannot resume, so the conversation starts fresh." });
            let title = if busy { "Agent is working; switch now?" } else { match field { "model" => "Switch model?", "effort" => "Change effort?", _ => "Change permission mode?" } };
            s.ask_first(title, text, "Change", false, move |s, _, cx| { let (n, v) = (name.clone(), value.clone()); s.store.update(cx, |s, cx| s.set(n, field, v, cx)); }, cx);
        }); }); }));
    }
    /// One of the small windows about the team.
    pub fn open_sheet(&mut self, kind: windows::Kind, now: String, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.clone(); let v = cx.new(|cx| windows::Sheet::new(store, kind, now, window, cx)); cx.subscribe_in(&v, window, |s: &mut Self, _, e: &Ask, w, cx| s.from_page(e, w, cx)).detach();
        cx.subscribe_in(&v, window, |s: &mut Self, _, e: &windows::Done, w, cx| { s.sheet = None; match e { windows::Done::Model(m) => s.change("model", m.clone(), cx), windows::Done::Boss => { s.terms.remove("boss"); s.mode = Mode::Chat; s.select("boss".into(), w, cx); } windows::Done::Closed => s.focus_body(w, cx) } cx.notify(); }).detach(); self.sheet = Some(v); cx.notify();
    }
    pub fn routing_menu(&mut self, under: Bounds<Pixels>, cx: &mut Context<Self>) {
        let store=self.store.read(cx);
        let cfg=store.pages.get("routing:get").and_then(|r|r.as_ref().ok()).cloned().unwrap_or_default();
        let mut items=vec![];
        if store.prefs["usageTracking"]!=true {
            items.push(Item::new("Enable live usage tracking", |s,_,cx| s.store.update(cx,|st,cx|
                st.call("ui:set",json!([{"usageTracking":true}]),cx,|st,_,cx|{ st.prefer(json!({"usageTracking":true}),cx);st.act("usage:refresh",json!([]),cx);st.load_page("ui:get",cx);cx.notify(); })
            )).under(crate::lang::literal("Required for quota-aware choices").into()));
        }
        let option=|name:&'static str,on:bool,patch:Value| Item::new(name,move|s,_,cx| s.store.update(cx,|st,cx| st.call("routing:set",json!([patch]),cx,|st,v,cx|{st.pages.insert("routing:get".into(),Ok(v));cx.notify();}))).on(on);
        let auto = cfg["auto"] == true;
        let hints = cfg["hints"] == true;
        for (label,desc,a,h) in [
            ("Manual","Use the requested worker model",false,false),
            ("Suggest only","Suggest a worker model without changing it",false,true),
            ("Automatic","Choose a worker model using task level and live limits",true,false),
        ] {
            items.push(option(label,auto == a && hints == h,json!({"auto":a,"hints":h})).under(crate::lang::literal(desc).into()));
        }
        for (mode,label) in [("balanced","Balanced"),("economy","Save quota"),("maximum","Prioritize quality")] {
            items.push(option(label,cfg["mode"].as_str().unwrap_or("balanced")==mode,json!({"mode":mode})).line(mode=="balanced"));
        }
        for (k,label) in [("claude","Claude"),("codex","Codex"),("antigravity","Antigravity")] {
            let on=cfg[k]!=false;
            let item=option(label,on,json!({(k):!on})).line(k=="claude");
            items.push(if k=="antigravity"{item.under(crate::lang::literal("Refresh manually. Each reading lasts until the quota resets.").into())}else{item});
        }
        self.open_list(under,items,cx);
    }
    pub fn new_chat(&mut self, cx: &mut Context<Self>) {
        let n = self.store.read(cx).agents.len(); if n == 0 { return }
        let what = if n > 1 { format!("All {n} agents stay on the team, with empty chats and no tasks. Whatever they are working on stops.") } else { "The boss starts over with an empty chat. Whatever it is working on stops.".into() };
        self.ask_first("Start a new chat?", format!("{what} This conversation is kept under Home, Recent operations."), "New chat", false, |s, w, cx| { s.store.update(cx, |s, cx| s.new_chat(cx)); s.mode = Mode::Chat; s.go("chat", w, cx); }, cx);
    }
    pub fn recipients(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let st = self.store.read(cx); let items = st.agents.iter().map(|a| { let n = a.name.clone(); Item::new(a.name.clone(), move |s, w, cx| s.select(n.clone(), w, cx)).provider(&a.provider).on(a.name == st.selected) }).collect(); self.open_menu(at, items, cx);
    }
    pub fn agent_menu(&mut self, name: String, at: Point<Pixels>, cx: &mut Context<Self>) {
        let stopped = self.store.read(cx).agents.iter().any(|a| a.name == name && a.stopped);
        let act = |label: &str, what: &'static str| { let n = name.clone(); Item::new(label, move |s, _, cx| { let n = n.clone(); s.store.update(cx, |s, cx| s.act("agent:action", json!([n, what]), cx)) }) };
        let (a, b, c) = (name.clone(), name.clone(), name.clone());
        let mut items = vec![
            Item::new("Message", move |s, w, cx| { s.mode = Mode::Chat; s.select(a.clone(), w, cx) }), Item::new("Terminal", move |s, w, cx| { s.mode = Mode::Terminal; s.select(b.clone(), w, cx) }),
            act(if stopped { "Start" } else { "Restart" }, "restart"),
        ];
        if !stopped { items.push(act("Stop", "stop")); }
        if name == "boss" { items.push(Item::new("Switch account or provider…", |s, w, cx| s.open_sheet(windows::Kind::Switch, String::new(), w, cx))); items.push(Item::new("Change boss…", |s, w, cx| s.open_sheet(windows::Kind::Boss, String::new(), w, cx))); }
        if name != "boss" { items.push(Item::new("Dismiss", move |s, _, cx| { let n = c.clone(); s.ask_first(&format!("Dismiss {n}?"), "The agent leaves the team and its terminal closes.".into(), "Dismiss", true, move |s, _, cx| { let n = n.clone(); s.store.update(cx, |s, cx| { if s.selected == n { s.selected = "boss".into(); } s.act("agent:action", json!([n, "dismiss"]), cx) }); }, cx) }).danger()); }
        self.open_menu(at, items, cx);
    }
    /// The + on the team: the "New agent" window.
    pub fn open_enlist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.clone(); let e = cx.new(|cx| enlist::Enlist::new(store, window, cx));
        cx.subscribe_in(&e, window, |s: &mut Self, _, e, w, cx| { s.enlist = None; match e { enlist::EnlistEvent::Close => s.focus_body(w, cx), enlist::EnlistEvent::Done => { s.mode = Mode::Chat; s.go("chat", w, cx); } enlist::EnlistEvent::Providers => s.go("providers", w, cx) } cx.notify(); }).detach(); self.enlist = Some(e); cx.notify();
    }
    pub fn from_page(&mut self, e: &Ask, window: &mut Window, cx: &mut Context<Self>) {
        match e { Ask::Menu(at, items) => self.open_menu(*at, items.clone(), cx), Ask::Drop(b, items) => self.open_list(*b, items.clone(), cx), Ask::Confirm(c) => { self.confirm = Some(c.clone()); cx.notify(); } Ask::Go(p) => self.go(p, window, cx), Ask::Project(p) => self.tab("tabs:open", json!(p), cx), Ask::Moved(f) => { self.go("settings", window, cx); let f = f.clone(); self.settings.update(cx, |s, cx| s.take_file(f, window, cx)); } }
    }
    /// Another folder in this same tab.
    pub fn change_workspace(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| if let Some(p) = super::kit::folder(cx).await { let _ = this.update(cx, |s, cx| s.tab("workspace", json!(p.to_string_lossy()), cx)); }).detach();
    }
    pub fn from_home(&mut self, e: &HomeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            HomeEvent::Menu(b, items) => self.open_list(*b, items.clone(), cx),
            HomeEvent::Started => { self.terms.clear(); self.mode = Mode::Chat; self.go("chat", window, cx); }
            HomeEvent::Resume(id) => { let id = id.clone(); self.terms.clear(); self.mode = Mode::Chat; self.store.update(cx, |s, cx| s.resume(id, cx)); self.go("chat", window, cx); }
            HomeEvent::Delete(id) => { let id = id.clone(); self.ask_first("Delete this operation?", "Its saved chats are removed.".into(), "Delete", true, move |s, _, cx| { let id = id.clone(); s.store.update(cx, |s, cx| s.call("operations:delete", json!([id]), cx, |s, v, _| { s.pages.insert("operations:list".into(), Ok(v)); })); }, cx); }
            HomeEvent::Project(Some(p)) => self.tab("tabs:open", json!(p), cx), HomeEvent::Project(None) => self.open_project(cx),
        }
    }
    /// A file an agent made, in the program Windows has for it. From another computer it comes over first.
    pub fn open_output(&mut self, file: &str, cx: &mut Context<Self>) {
        let f = std::path::PathBuf::from(file); if !crate::core::away() { return cx.open_with_system(&f) } let store = self.store.clone(); let job = cx.background_spawn(async move { crate::core::fetch("chat", &f) });
        cx.spawn(async move |_, cx| { let r = job.await; let _ = cx.update(|cx| match r { Ok(p) => cx.open_with_system(&p), Err(e) => store.update(cx, |s, cx| { s.error = Some(e.to_string()); cx.notify(); }) }); }).detach();
    }
    pub fn output_menu(&mut self, at: Point<Pixels>, file: String, cx: &mut Context<Self>) { if file.is_empty() { return }
        let name = file.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").to_string(); let here = !crate::core::away(); let (a, b, c, d, e) = (file.clone(), file.clone(), file.clone(), file.clone(), name.clone());
        let mut l = vec![Item::new("Open", move |s, _, cx| s.open_output(&a, cx))];
        if here { l.push(Item::new("Reveal in File Explorer", move |_, _, cx| cx.reveal_path(std::path::Path::new(&b)))); l.push(Item::new("Add to message", move |s, w, cx| { if s.page != "chat" { s.go("chat", w, cx); } s.mode = Mode::Chat; s.chat.update(cx, |x, cx| x.add_files(vec![std::path::PathBuf::from(&c)], w, cx)); cx.notify(); })); }
        l.push(Item::new("Copy path", move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(d.clone()))).line(true)); l.push(Item::new("Copy name", move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(e.clone()))));
        l.push(Item::new("Delete", move |s, _, cx| { let f = file.clone(); s.ask_first("Delete this item?", format!("{}\n\n{name}", crate::lang::tr("It moves to the Recycle Bin and leaves this list.")), "Delete", true, move |s, _, cx| { let f = f.clone(); s.store.update(cx, |s, cx| s.call("outputs:delete", json!([f]), cx, |s, v, _| s.outputs = v.as_array().cloned().unwrap_or_default())); }, cx); }).line(true).danger());
        self.open_menu(at, l, cx);
    }
    pub fn toggle_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.aside_open = !self.aside_open;
        if self.aside.is_none() {
            let store = self.store.clone(); let a = cx.new(|cx| overlay::Aside::new(store, window, cx));
            cx.subscribe_in(&a, window, |s: &mut Self, _, e, w, cx| match e { overlay::AsideEvent::Close => s.toggle_aside(w, cx) }).detach(); self.aside = Some(a);
        }
        if self.aside_open { if let Some(a) = self.aside.clone() { a.update(cx, |a, cx| a.focus(window, cx)); } } else { self.focus_body(window, cx); }
        cx.notify();
    }
    pub fn open_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.clone(); let a = cx.new(|cx| super::automations::Automations::new(store, window, cx)); cx.subscribe(&a, |s: &mut Self, _, _: &super::automations::Closed, cx| { s.auto = None; cx.notify(); }).detach(); cx.subscribe_in(&a, window, |s: &mut Self, _, e: &overlay::Ask, w, cx| s.from_page(e, w, cx)).detach(); self.auto = Some(a); cx.notify();
    }
    pub fn open_project(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| if let Some(p) = super::kit::folder(cx).await { let _ = this.update(cx, |s, cx| s.tab("tabs:open", json!(p.to_string_lossy()), cx)); }).detach();
    }
    /// Under the plus: a tab without a folder, a folder to choose, and the projects used last.
    pub fn project_menu(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| s.load_recent(cx)); let s = self.store.read(cx); let open: Vec<String> = s.tabs["tabs"].as_array().into_iter().flatten().filter_map(|t| t["path"].as_str().map(|p| p.to_lowercase())).collect();
        let mut l = vec![]; if s.tabs["single"] != json!(true) { l.push(Item::new("New tab without a folder", |s, _, cx| s.tab_call("tabs:open-blank", json!([]), cx)).icon("chat")); } l.extend([Item::new("Open folder…", |s, _, cx| s.open_project(cx)).icon("folder")]);
        for (i, w) in s.recent.iter().filter(|w| !open.contains(&w.to_lowercase())).take(8).enumerate() { let p = w.clone(); let name = w.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(w).to_string(); l.push(Item::new(name, move |s, _, cx| s.tab("tabs:open", json!(p), cx)).under(w.clone()).line(i == 0)); }
        let at = super::kit::placed("tab-new"); self.open_menu(point(at.left(), at.bottom() + px(6.)), l, cx); self.tab_menu = true;
    }
    /// Closing a project stops its agents, so that is asked first.
    pub fn close_tab(&mut self, id: Value, name: &str, running: u64, cx: &mut Context<Self>) {
        if running == 0 { self.tab("tabs:close", id, cx); return }
        self.ask_first(&format!("Close {name}?"), format!("Its {running} {}. Chats stay; open the folder again to continue where it left off.", if running == 1 { "agent stops" } else { "agents stop" }), "Close tab", true, move |s, _, cx| s.tab("tabs:close", id.clone(), cx), cx);
    }
    /// Opens, switches to or closes a project tab, then reads the project that is in front now.
    pub fn tab(&mut self, channel: &'static str, arg: Value, cx: &mut Context<Self>) { self.tab_call(channel, json!([arg]), cx) }
    pub fn tab_call(&mut self, channel: &'static str, args: Value, cx: &mut Context<Self>) { let channel = if channel == "tabs:open" && self.store.read(cx).tabs["single"] == json!(true) { "workspace" } else { channel }; /* another computer with a Dispatch before 0.2.11 */ if matches!(channel, "tabs:open" | "workspace" | "tabs:open-blank") { self.store.update(cx, |s, cx| { s.opening = Some("Opening workspace"); cx.spawn(async move |this, cx| { cx.background_executor().timer(std::time::Duration::from_secs(15)).await; let _ = this.update(cx, |s: &mut crate::model::Store, cx| { s.opening = None; cx.notify(); }); }).detach(); }); } self.store.update(cx, |s, cx| s.call(channel, args, cx, move |s, _, cx| if !channel.starts_with("tabs:") { s.reopen(cx) } else {
            // The core says by itself that another tab is in front; the folder may also be the one that already was.
            cx.spawn(async move |this, cx| { cx.background_executor().timer(std::time::Duration::from_millis(400)).await; let _ = this.update(cx, |s: &mut crate::model::Store, cx| if s.opening == Some("Opening workspace") { s.opening = None; cx.notify(); }); }).detach();
        })); }

    /// Keys that belong to the window, as in the old app.
    pub fn keys(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke; let m = super::kit::app_keys(k.modifiers);
        if k.key == "enter" && m.alt && self.film.is_none() && self.page == "chat" && self.chat.update(cx, |c, cx| c.enlarge_film(window, cx)) { cx.stop_propagation(); return }
        if k.key == "escape" && self.player.is_some() && self.menu.is_none() { self.player = None; self.focus_body(window, cx); cx.stop_propagation(); cx.notify(); return }
        if k.key == "escape" && self.shelf.read(cx).open && self.menu.is_none() && self.confirm.is_none() { self.shelf.update(cx, |s, cx| s.show(false, window, cx)); cx.stop_propagation(); cx.notify(); return }
        if k.key == "escape" && self.setup && self.menu.is_none() && self.confirm.is_none() { self.setup = false; cx.stop_propagation(); cx.notify(); return }
        if k.key == "escape" && (self.menu.is_some() || self.confirm.is_some() || self.enlist.is_some() || self.auto.is_some()) { if self.menu.take().is_none() && self.confirm.take().is_none() { match self.enlist.clone() { Some(e) => if !e.update(cx, |e, cx| e.escape(cx)) { self.enlist = None; self.focus_body(window, cx); }, None => self.auto = None } } cx.stop_propagation(); cx.notify(); return }
        if m.control && k.key == "tab" { self.tab("tabs:step", json!(if m.shift { -1 } else { 1 }), cx); cx.stop_propagation(); return }
        if m.control && !m.alt { let files = self.files.clone(); let open = self.page == "chat" && files.read(cx).open; match k.key.as_str() {
            "e" if !m.shift => { let on = self.page != "chat" || !open; if self.page != "chat" { self.go("chat", window, cx); } self.show_files(on, window, cx); cx.stop_propagation(); return }
            "p" if open && !m.shift => { files.update(cx, |f, cx| f.open_quick(window, cx)); cx.stop_propagation(); return } "f" if open && m.shift => { files.update(cx, |f, cx| f.open_search(window, cx)); cx.stop_propagation(); return } _ => {}
        } }
        if m.control && !m.alt { let dir = match k.key.as_str() { "+" | "=" | "*" => Some(1), "-" | "_" => Some(-1), "0" if !m.shift => Some(0), _ => None }; if let Some(d) = dir { self.store.update(cx, |s, cx| s.zoom(d, cx)); cx.stop_propagation(); return } }
        if !m.control || m.alt || m.shift { return }
        match k.key.as_str() {
            "s" if self.page == "agents" => self.roster.update(cx, |r, cx| r.save(false, window, cx)),
            "n" => self.new_chat(cx), "o" => self.go("overview", window, cx), "j" => { if self.page != "chat" { self.go("chat", window, cx); } self.office.update(cx, |o, cx| o.toggle(window, cx)); } "`" => self.toggle_shell(window, cx),
            d if d.len() == 1 && ("1"..="9").contains(&d) => { let Some(a) = self.store.read(cx).agents.get(d.parse::<usize>().unwrap_or(1) - 1).map(|a| a.name.clone()) else { return }; self.select(a, window, cx) }
            _ => return,
        }
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::{applies_live, setting};
    #[::core::prelude::v1::test] fn only_some_settings_change_without_a_restart() { assert!(applies_live("claude", "model", "x")); assert!(!applies_live("codex", "model", "x")); assert!(applies_live("antigravity", "permission", "plan")); assert!(!applies_live("antigravity", "permission", "bypass")); assert!(!applies_live("claude", "permission", "")); }
    #[::core::prelude::v1::test] fn settings_read_like_the_old_app() { assert_eq!(setting("effort", ""), "Effort: default"); assert_eq!(setting("permission", "acceptEdits"), "Permission: Accept edits"); assert_eq!(setting("model", "gpt-5"), "gpt-5"); }
}
