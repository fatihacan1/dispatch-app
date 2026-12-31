//! The smallest pieces of the old core: restarting the team in a new chat, moving the old data folder, reading a message of the bus.
use super::js::{self, lit, put, truthy};
use anyhow::{Result, bail};
use serde_json::{Map, Value};
use std::{fs, path::Path};

/// What JavaScript's `\s` is, to put inside a regex class (Rust's own `\s` knows U+0085 and not U+FEFF).
pub const WS: &str = r"\t\n\x0B\x0C\r \x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}";

/// New chat starts the old team again. A stopped agent stays stopped; one that cannot start is parked, so one missing CLI
/// never aborts the whole reset. Gives { name, text } for each that failed.
pub fn restart_roster(roster: &[Value], mut start: impl FnMut(&Value) -> Result<()>, mut park: impl FnMut(&Value)) -> Vec<Value> {
    let mut failed = vec![];
    for m in roster {
        if truthy(&m["stopped"]) { park(m); continue }
        if let Err(e) = start(m) { park(m); let mut o = Map::new(); put(&mut o, "name", m.get("name").cloned()); o.insert("text".into(), format!("{} could not start: {e}", lit(m.get("name"))).into()); failed.push(o.into()); }
    } failed
}

/// "claude-opus-5-5" and "claude-opus-5-6" are one family.
fn family(m: &str) -> &str { m.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '-' | '.')) }
fn own_template<'a>(t: &Value, list: &'a [Value]) -> Option<&'a Value> { list.iter().find(|x| ["name", "scope", "provider"].iter().all(|k| x[*k] == t[*k])) }
/// A model other than the template's own was chosen by the user: a new chat keeps it.
pub fn mark_picked(t: &mut Value, list: &[Value]) { if own_template(t, list).is_some_and(|x| x["model"] != t["model"]) { t["modelPicked"] = true.into(); } }
/// The model a new chat starts the boss with when the old chat still ran an earlier version of the one its template names now.
/// A model the user chose, or one of another family, stays.
pub fn newer_model(t: &Value, list: &[Value]) -> Option<Value> {
    if truthy(&t["modelPicked"]) { return None } let x = own_template(t, list)?; let (old, new) = (t["model"].as_str()?, x["model"].as_str()?);
    (old != new && !new.is_empty() && family(old) == family(new)).then(|| new.into())
}

/// ~/.myarmy becomes ~/.dispatch; both at once is for the user to settle. Gives the new folder.
pub fn migrate(base: &str) -> Result<String> {
    let (old, new) = (js::join(base, ".myarmy"), js::join(base, ".dispatch")); let (o, n) = (Path::new(&old).exists(), Path::new(&new).exists());
    if o && n { bail!("Both {old} and {new} exist; resolve them before starting Dispatch.") }
    if o { fs::rename(&old, &new)?; } Ok(new)
}

/// A bus message must have an id, a sender, a receiver and a text, all of them text.
/// NO_REPLY tells Dispatch that a turn has nothing for the user. Agents also put it under or over a sentence: (was it there, the text without it).
pub fn no_reply(text: &str) -> (bool, String) {
    use std::sync::LazyLock; static MARK: LazyLock<[regex::Regex; 2]> = LazyLock::new(|| [r"(^|\n|[.!?…:)]\s)\s*[`*]*NO_REPLY[`*]*\.?\s*$", r"^\s*[`*]*NO_REPLY[`*]*\.?[ \t]*(?:\r?\n|$)"].map(|r| regex::Regex::new(r).unwrap()));
    if !text.contains("NO_REPLY") { return (false, text.into()) }
    let t = MARK[0].replace(text, "$1"); let t = MARK[1].replace(&t, ""); if t == text { (false, text.into()) } else { (true, t.trim().into()) }
}
#[test]
fn the_silent_mark_is_never_part_of_a_text() {
    let is = |t: &str, m: bool, r: &str| assert_eq!(no_reply(t), (m, r.to_string()), "{t}");
    for t in ["NO_REPLY", " NO_REPLY.\n", "`NO_REPLY`", "**NO_REPLY**"] { is(t, true, ""); }
    is("Tests go on.\n\nNO_REPLY", true, "Tests go on."); is("Tests go on. NO_REPLY", true, "Tests go on."); is("NO_REPLY\n\nTests go on.", true, "Tests go on.");
    for t in ["", "Hello", "Agents end with NO_REPLY", "NO_REPLY is a mark.", "The mark NO_REPLY was shown."] { is(t, false, t); }
}
pub fn parse_message(text: &str) -> Option<Value> { let m: Value = serde_json::from_str(text).ok()?; ["id", "from", "to", "text"].iter().all(|k| m[*k].is_string()).then_some(m) }

/// What JavaScript's `Number(v)` makes of a JSON value (NaN when it is not a number).
pub fn number(v: &Value) -> f64 {
    use std::sync::LazyLock; static DEC: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$").unwrap());
    match v {
        Value::Null | Value::Bool(false) => 0., Value::Bool(true) => 1., Value::Number(n) => n.as_f64().unwrap_or(f64::NAN), Value::Object(_) => f64::NAN,
        Value::Array(_) | Value::String(_) => { let s = js::lit(Some(v)); let t = js::trim(&s); let radix = |p: &str, r: u32| t.strip_prefix(p).or_else(|| t.strip_prefix(&p.to_uppercase())).filter(|d| !d.is_empty()).map(|d| u64::from_str_radix(d, r).map_or(f64::NAN, |n| n as f64));
            if t.is_empty() { 0. } else if let Some(n) = radix("0x", 16).or_else(|| radix("0o", 8)).or_else(|| radix("0b", 2)) { n } else if DEC.is_match(t) { t.parse().unwrap_or(f64::NAN) } else { match t { "Infinity" | "+Infinity" => f64::INFINITY, "-Infinity" => f64::NEG_INFINITY, _ => f64::NAN } } }
    }
}

#[cfg(test)]
mod tests {
    use super::*; use serde_json::json;
    #[test]
    fn a_new_chat_takes_the_newer_model_of_the_template() {
        let list = [json!({ "name": "boss", "scope": "built-in", "provider": "claude", "model": "claude-opus-5-6" })]; let t = |m: &str| json!({ "name": "boss", "scope": "built-in", "provider": "claude", "model": m });
        assert_eq!(newer_model(&t("claude-opus-5-5"), &list), Some("claude-opus-5-6".into())); assert_eq!(newer_model(&t("claude-opus-5-6"), &list), None);
        assert_eq!(newer_model(&t("claude-sonnet-5-5"), &list), None, "another family was somebody's choice"); let mut p = t("claude-opus-5-5"); mark_picked(&mut p, &list); assert_eq!(newer_model(&p, &list), None, "a chosen older model stays");
        let mut same = t("claude-opus-5-6"); mark_picked(&mut same, &list); assert!(same["modelPicked"].is_null()); let mut other = t("claude-opus-5-5"); other["provider"] = "codex".into(); assert_eq!(newer_model(&other, &list), None);
    }
}
