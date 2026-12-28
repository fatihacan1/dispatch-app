//! OpenCode's limits. OpenCode Go (paid) tells its 5-hour, weekly and monthly use at an address of its own. The free models never
//! tell what is left: only a refusal is known, from OpenCode's database (with the time to wait) or, while it still tries, its log.
use super::{clamp, iso, num};
use crate::back::{activity, js, net};
use serde_json::{Value, json};
use std::{io::{Read as _, Seek as _, SeekFrom}, path::Path, time::Duration};

const GO: &str = "https://opencode.ai/inference/go/v1/usage";
const REFUSED: &str = "Free usage limit reached";
/// OpenCode waits about an hour and tries again. A refusal without a known end counts this long; if the limit still holds, a new one follows.
const UNKNOWN_END: i64 = 75 * 60_000;

fn free_model(d: &Value) -> bool { d["providerID"] == "opencode" && d["modelID"].as_str().is_some_and(|m| m.ends_with("-free") || m == "big-pickle") }

/// The last refusal in the database (when, and when it ends) and the last free answer that did come.
fn from_db(file: &Path) -> (Option<(i64, Option<i64>)>, i64) {
    let (mut refused, mut fine) = (None, 0); if !file.exists() { return (refused, fine) }
    let _ = (|| -> rusqlite::Result<()> {
        let db = rusqlite::Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?; db.busy_timeout(Duration::from_millis(500))?;
        let mut q = db.prepare("select data from message order by rowid desc limit 400")?; let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        for d in rows.flatten() {
            let Ok(d) = serde_json::from_str::<Value>(&d) else { continue }; let Some(at) = d["time"]["completed"].as_i64().filter(|_| d["role"] == "assistant" && free_model(&d)) else { continue };
            let e = &d["error"]["data"];
            if d["error"].is_null() { fine = fine.max(at); }
            else if e["message"].as_str().is_some_and(|m| m.contains(REFUSED)) && refused.is_none_or(|(t, _)| at > t) {
                let wait = e["responseHeaders"]["retry-after"].as_str().and_then(|s| s.trim().parse::<i64>().ok()).filter(|s| *s > 0); refused = Some((at, wait.map(|s| at + s * 1000)));
            }
        } Ok(())
    })();
    (refused, fine)
}
/// When the log last told of a refusal. Only its end is read.
fn from_log(file: &Path) -> Option<i64> {
    let mut f = std::fs::File::open(file).ok()?; let len = f.metadata().ok()?.len(); f.seek(SeekFrom::Start(len.saturating_sub(512 * 1024))).ok()?;
    let mut b = vec![]; f.take(1024 * 1024).read_to_end(&mut b).ok()?; let t = String::from_utf8_lossy(&b);
    t.lines().rev().find(|l| l.contains("level=ERROR") && l.contains(REFUSED) && l.starts_with("timestamp=")).and_then(|l| js::from_iso(l["timestamp=".len()..].split(' ').next()?))
}
fn free(db: &Path, log: &Path, now: i64) -> Option<Value> {
    let (known, fine) = from_db(db); let logged = from_log(log);
    let (at, end) = match (known, logged) { (Some((a, _)), Some(l)) if l > a + 5000 => (l, None), (Some(k), _) => k, (None, Some(l)) => (l, None), _ => return None };
    if fine > at || now >= end.unwrap_or(at + UNKNOWN_END) { return None }
    Some(json!({ "id": "free", "label": "Free models", "usedPercent": 100, "resetsAt": end.map(js::iso), "triedAt": js::iso(at), "limited": true }))
}
fn parse_go(j: &Value) -> Vec<Value> {
    [("rolling", "Session (5h)", Some(300)), ("weekly", "Weekly", Some(10080)), ("monthly", "Monthly", None)].into_iter().filter_map(|(k, label, mins)| {
        let w = &j["usage"][k]; let used = if w["status"] == "rate-limited" { 100. } else { clamp(num(&w["percent"])?) };
        let mut o = json!({ "id": format!("go-{k}"), "label": label, "usedPercent": used, "resetsAt": iso(&w["resetsAt"]) }); if let Some(m) = mins { o["windowMinutes"] = m.into(); } Some(o)
    }).collect()
}
/// The windows of OpenCode Go; none when this key has no Go. Err: it could not be asked.
fn go(url: &str, key: &str) -> Result<Vec<Value>, String> {
    let a = net::get(url, &[("authorization", &format!("Bearer {key}")), ("accept", "application/json")], Duration::from_secs(12)).map_err(|_| "OpenCode usage request failed.".to_string())?;
    match a.status { 401 | 403 => Ok(vec![]), _ if a.ok() => a.json().map(|j| parse_go(&j)).map_err(|_| "OpenCode's usage answer could not be read.".into()), s => Err(format!("OpenCode usage endpoint returned {s}.")) }
}
fn read(dir: &Path, url: &str, now: i64) -> Value {
    let auth = js::read_json(&dir.join("auth.json")).unwrap_or(Value::Null); let mut windows = vec![]; let mut failed = None;
    for id in ["opencode-go", "opencode"] {
        let Some(key) = auth[id]["key"].as_str().filter(|k| !k.is_empty()) else { continue };
        match go(url, key) { Ok(w) if w.is_empty() => {} Ok(w) => { windows = w; failed = None; break } Err(e) => failed = Some(e) }
    }
    let paid = !windows.is_empty(); windows.extend(free(&dir.join("opencode.db"), &dir.join("log").join("opencode.log"), now));
    if windows.is_empty() { return match failed { Some(e) => json!({ "error": e, "errorCode": "unavailable" }), None => json!({ "error": "OpenCode tells the limit of its free models only once it is reached. With OpenCode Go the limits of the plan show here.", "errorCode": "clear" }) } }
    json!({ "plan": if paid { "Go" } else { "Free" }, "windows": windows, "source": if paid { "OpenCode Go usage endpoint" } else { "OpenCode's last answer" } })
}
pub(super) fn fetch() -> Value { read(activity::opencode_db().parent().unwrap_or(Path::new("")), GO, js::now()) }

#[cfg(test)]
mod tests {
    use super::*;
    fn place() -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("dispatch-oc-{}", js::hex(4))); std::fs::create_dir_all(d.join("log")).unwrap(); rusqlite::Connection::open(d.join("opencode.db")).unwrap().execute_batch("create table message (id text primary key, data text not null)").unwrap(); d }
    fn say(d: &Path, id: &str, v: Value) { rusqlite::Connection::open(d.join("opencode.db")).unwrap().execute("insert into message values (?1, ?2)", (id, v.to_string())).unwrap(); }
    fn refusal(at: i64) -> Value { json!({ "role": "assistant", "providerID": "opencode", "modelID": "flint-v1.1-free", "time": { "completed": at }, "error": { "name": "APIError", "data": { "message": "Free usage limit reached. Free models work in OpenCode", "statusCode": 429, "responseHeaders": { "retry-after": "4002" } } } }) }
    #[test] fn a_refusal_counts_until_its_end_or_the_next_answer() {
        let d = place(); let at = 1_798_401_982_000; let see = |now| read(&d, "", now); assert_eq!(see(at)["errorCode"], "clear");
        say(&d, "a", refusal(at)); let v = see(at + 1000); assert_eq!(v["plan"], "Free"); assert_eq!(v["windows"][0]["resetsAt"], js::iso(at + 4_002_000));
        assert_eq!(see(at + 4_002_000)["errorCode"], "clear");
        say(&d, "b", json!({ "role": "assistant", "providerID": "opencode", "modelID": "gemini-3.8-flash", "time": { "completed": at + 5 } })); assert!(see(at + 1000)["error"].is_null()); // a paid model's answer says nothing
        say(&d, "c", json!({ "role": "assistant", "providerID": "opencode", "modelID": "big-pickle", "time": { "completed": at + 10 } })); assert_eq!(see(at + 1000)["errorCode"], "clear");
        let _ = std::fs::remove_dir_all(d);
    }
    #[test] fn while_it_tries_again_the_log_tells() {
        let d = place(); let at = js::from_iso("2026-12-27T13:41:18.096Z").unwrap();
        std::fs::write(d.join("log/opencode.log"), "timestamp=2026-12-27T13:41:18.096Z level=ERROR run=1 message=\"stream error\" error.error=\"AI_APICallError: Free usage limit reached. Free\"\ntimestamp=2026-12-27T13:42:00.000Z level=INFO run=1 message=x\n").unwrap();
        let v = read(&d, "", at + 60_000); assert!(v["windows"][0]["resetsAt"].is_null()); assert_eq!(v["windows"][0]["triedAt"], js::iso(at)); assert_eq!(read(&d, "", at + UNKNOWN_END)["errorCode"], "clear");
        let _ = std::fs::remove_dir_all(d);
    }
    #[test] fn go_tells_three_windows() {
        use std::sync::Arc; use crate::back::httpd;
        let port = httpd::serve("127.0.0.1:0", 1024, Arc::new(|_: httpd::Request, _: &mut std::net::TcpStream| httpd::json(200, &json!({ "usage": { "rolling": { "status": "ok", "percent": 30, "resetsAt": "2026-11-21T15:00:00.000Z" }, "weekly": { "status": "rate-limited", "percent": 99.9, "resetsAt": "2026-11-23T00:00:00.000Z" }, "monthly": { "status": "ok", "percent": 60, "resetsAt": "2026-12-01T00:00:00.000Z" } } })))).unwrap();
        let d = place(); std::fs::write(d.join("auth.json"), r#"{"opencode-go":{"type":"api","key":"k"}}"#).unwrap(); let v = read(&d, &format!("http://127.0.0.1:{port}/"), 0);
        assert_eq!(v["plan"], "Go"); assert_eq!(v["windows"].as_array().unwrap().iter().map(|w| w["usedPercent"].as_f64().unwrap()).collect::<Vec<_>>(), [30., 100., 60.]); assert_eq!(v["windows"][0]["label"], "Session (5h)");
        let _ = std::fs::remove_dir_all(d);
    }
    #[test] #[ignore = "asks opencode.ai with this computer's sign-in, no model turn"] fn live_opencode_usage() { println!("{}", fetch()); }
}
