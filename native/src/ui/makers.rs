//! Connected apps in the chat: each call with the app's own logo and name, and for the two that make things, Higgsfield and
//! ElevenLabs, a card that shows what is being made: pixels that develop into a picture, or a voice that speaks.
use super::kit::*;
use crate::{model::Step, motion, pic::img, theme::t};
use gpui_kit::{prelude::FluentBuilder as _, *};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Debug)] pub enum Makes { Picture, Sound }
/// The logo of a connected app, when there is one.
pub fn logo(id: &str) -> Option<String> { ["svg", "png"].iter().map(|e| format!("connectors/{id}.{e}")).find(|p| crate::assets::Files::get(p).is_some()) }
fn name(id: &str) -> Option<&'static str> { crate::back::connectors::items().iter().find(|x| x["id"] == id || x["icon"] == id).and_then(|x| x["name"].as_str()) }
/// The app a step went to, by its id, and what it was asked to do: straight ("mcp__higgsfield__generate_image") or through Dispatch's gateway.
pub fn app(s: &Step) -> Option<(String, String)> {
    if s.act != "other" { return None } let plain = |x: &str| x.replace(['_', '-'], " ").trim().to_string();
    let (id, does) = if s.tool.ends_with("app_call") { let (a, b) = s.target.split_once(" · ")?; (a.to_string(), plain(b)) } else { let (a, b) = s.tool.strip_prefix("mcp__")?.split_once("__")?; (a.strip_prefix("mcp_").unwrap_or(a).to_string(), plain(b)) };
    // A second account of the same app is called "notion__2".
    let id = id.split("__").next()?.trim().to_lowercase().replace([' ', '_'], "-"); (name(&id).is_some() && logo(&id).is_some()).then_some((id, does))
}
pub fn title(id: &str) -> &'static str { name(id).unwrap_or("") }
/// What a call makes, when it makes something. Looking up voices or models is no making.
pub fn makes(id: &str, does: &str) -> Option<Makes> {
    let w = does.to_lowercase(); let has = |l: &[&str]| l.iter().any(|x| w.contains(x)); if !["higgsfield", "elevenlabs"].contains(&id) || ["list", "get", "search", "show", "check", "find", "read", "delete", "update"].iter().any(|x| w.split(' ').next() == Some(x)) { return None }
    if has(&["speech", "voice", "audio", "sound", "music", "song", "tts"]) { Some(Makes::Sound) } else if has(&["image", "video", "picture", "photo", "generate", "animate", "soul"]) { Some(Makes::Picture) } else { None }
}
/// Which app made the sound or the picture in an answer: the last one of its kind in that turn.
pub fn maker(steps: &[Step], kind: Makes) -> Option<String> { steps.iter().rev().filter(|s| s.ok != Some(false)).find_map(|s| { let (id, does) = app(s)?; (makes(&id, &does) == Some(kind)).then_some(id) }) }
/// Who made a sound, from what, and whether those words are what is heard.
#[derive(Clone, PartialEq, Debug)] pub struct Made { pub id: String, pub words: Option<String>, pub spoken: bool, pub voice: Option<String> }
/// The call that made the sound number `i` of the `many` in an answer. When the numbers do not fit, only the app is known for sure.
pub fn made(steps: &[Step], i: usize, many: usize) -> Option<Made> {
    let l: Vec<(&Step, String, String)> = steps.iter().filter(|s| s.ok != Some(false)).filter_map(|s| { let (id, does) = app(s)?; (makes(&id, &does) == Some(Makes::Sound)).then_some((s, id, does)) }).collect(); let (s, id, does) = if l.len() == many { l.get(i) } else { l.last() }?; let sure = l.len() == many;
    let v: Value = s.detail["text"].as_str().and_then(|x| serde_json::from_str(x).ok()).unwrap_or_default(); let said = given(&v, &["text"]); let spoken = said.is_some() && ["speech", "tts", "voice", "dialogue"].iter().any(|w| does.to_lowercase().contains(w));
    // Marks for the voice such as "[whispers]" are not read out.
    let bare = |x: String| { let mut deep = 0; let x: String = x.chars().filter(|c| { if *c == '[' { deep += 1; } let keep = deep == 0; if *c == ']' && deep > 0 { deep -= 1; } keep }).collect(); x.split_whitespace().collect::<Vec<_>>().join(" ") };
    Some(Made { id: id.clone(), words: if !sure { None } else if spoken { said.map(bare) } else { said.or_else(|| given(&v, &["prompt", "description"])) }, spoken, voice: given(&v, &["voice_name", "voice"]).filter(|x| sure && x.len() < 32) })
}
/// The first of these words anywhere in what the tool was given.
fn given(v: &Value, keys: &[&str]) -> Option<String> { for k in keys { let mut l = vec![v]; while let Some(x) = l.pop() { match x { Value::Object(o) => { match o.get(*k) { Some(Value::String(s)) if !s.trim().is_empty() => return Some(s.trim().into()), Some(Value::Number(n)) => return Some(n.to_string()), _ => {} } l.extend(o.values()); } Value::Array(a) => l.extend(a), _ => {} } } } None }

/// The logo of the app and its name, small: who made what stands above it.
pub fn by(id: &str, cx: &App) -> Div { let th = t(cx); row().gap(px(6.)).text_size(px(12.)).text_color(th.text_3).when_some(logo(id), |d, l| d.child(img(SharedString::from(l)).size(px(14.)).flex_none())).child(title(id)) }
/// The card of a call that makes something. While it runs, its lower part moves; then the words are left.
pub fn card(k: u64, s: &Step, id: &str, does: &str, kind: Makes, running: bool, cx: &App) -> AnyElement {
    let th = t(cx); let v: Value = s.detail["text"].as_str().and_then(|x| serde_json::from_str(x).ok()).unwrap_or_default();
    let words = given(&v, &["prompt", "text", "description"]); let facts: Vec<String> = [("voice_name", ""), ("voice", ""), ("model", ""), ("model_id", ""), ("aspect_ratio", ""), ("duration", " s")].iter().filter_map(|(k, after)| given(&v, &[k]).map(|x| format!("{x}{after}"))).filter(|x| x.len() < 32).take(3).collect();
    let mut verb = does.chars(); let verb = verb.next().map(|f| f.to_uppercase().collect::<String>() + verb.as_str()).unwrap_or_default(); let failed = s.ok == Some(false);
    let top = row().items_start().gap(px(12.)).p(px(12.)).when_some(logo(id), |d, l| d.child(img(SharedString::from(l)).size(px(36.)).flex_none()))
        .child(col().flex_1().min_w_0().gap(px(2.)).child(row().gap(px(8.)).text_size(px(13.)).child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(th.text).child(title(id))).child(div().min_w_0().truncate().text_color(th.text_3).child(verb)).when(failed, |d| d.child(div().text_color(th.danger).child(crate::lang::literal("Failed")))))
            .when_some(words, |d, x| d.child(div().text_size(px(13.)).line_height(relative(1.45)).text_color(th.text_2).line_clamp(2).child(x)))
            .when(!facts.is_empty(), |d| d.child(row().flex_wrap().gap_x(px(14.)).pt(px(3.)).children(facts.into_iter().map(|x| mono(x, 11.5, cx).text_color(th.text_3))))));
    let art = running.then(|| div().relative().flex_none().w_full().h(px(if kind == Makes::Sound { 36. } else { 96. })).child(match kind { Makes::Sound => motion::voice(k, th.text), Makes::Picture => motion::develop(k, if id == "higgsfield" { rgb(0xdafd55).into() } else { th.text }) }));
    col().my(px(4.)).w_full().max_w(px(if kind == Makes::Sound { 400. } else { 460. })).rounded(px(th.shape.md)).overflow_hidden().bg(th.raised).child(top).children(art).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn step(tool: &str, target: &str) -> Step { Step { kind: "tool".into(), act: "other".into(), tool: tool.into(), target: target.into(), ..Step::default() } }
    #[::core::prelude::v1::test] fn a_call_knows_its_app_and_what_it_makes() {
        assert_eq!(app(&step("mcp__dispatch_apps__app_call", "higgsfield · generate image")), Some(("higgsfield".into(), "generate image".into()))); assert_eq!(app(&step("mcp__elevenlabs__text_to_speech", "")), Some(("elevenlabs".into(), "text to speech".into())));
        assert_eq!(app(&step("mcp__some_thing__do", "")), None); assert_eq!(makes("elevenlabs", "text to speech"), Some(Makes::Sound)); assert_eq!(makes("elevenlabs", "list voices"), None); assert_eq!(makes("higgsfield", "generate video"), Some(Makes::Picture)); assert_eq!(makes("vercel", "generate image"), None);
        let l = [step("mcp__higgsfield__generate_image", ""), step("mcp__elevenlabs__text_to_speech", "")]; assert_eq!(maker(&l, Makes::Picture).as_deref(), Some("higgsfield")); assert_eq!(maker(&l, Makes::Sound).as_deref(), Some("elevenlabs"));
        let mut s = step("mcp__elevenlabs__text_to_speech", ""); s.detail = serde_json::json!({ "text": "{\"text\":\"[whispers] Selam  dünya\",\"voice_name\":\"George\"}" }); let m = made(&[s.clone()], 0, 1).unwrap(); assert_eq!((m.words.as_deref(), m.spoken, m.voice.as_deref()), (Some("Selam dünya"), true, Some("George"))); assert_eq!(made(&[s.clone(), s], 0, 1).unwrap().words, None); assert_eq!(made(&[], 0, 1), None);
        assert_eq!(given(&serde_json::json!({ "a": [{ "params": { "prompt": " kedi " } }] }), &["prompt", "text"]).as_deref(), Some("kedi"));
    }
}
