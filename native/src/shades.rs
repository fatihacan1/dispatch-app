//! Colours for the terminal of a server. Many servers print a plain prompt and plain logs; here they are coloured while they are
//! drawn. Nothing is sent to the server, and what a program coloured by itself stays as it is.
use regex::Regex;
use std::sync::LazyLock;

/// Numbers of the theme's sixteen terminal colours.
const RED: u8 = 9; const GREEN: u8 = 10; const YELLOW: u8 = 11; const BLUE: u8 = 12; const PINK: u8 = 13; const CYAN: u8 = 14; const GREY: u8 = 8;
/// "root@host:~# ls" and "[root@host ~]$ ls": who and where, the folder, the sign, the first word of the command.
static PROMPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\([^()\s]+\) ?)?(?:([\w.-]+@[\w.-]+):([~/][^#$]*?)([#$])(?: +|$)|\[([\w.-]+@[\w.-]+) ([^\]]+)\]([#$])(?: +|$))([^\s|;&<>]+)?").unwrap());
/// Later rules leave alone what an earlier one took.
static RULES: LazyLock<Vec<(Regex, u8)>> = LazyLock::new(|| [
    (r#"\b(?:https?|wss?|ssh|postgres(?:ql)?|redis)://[^\s"'<>|]+"#, CYAN),
    (r"\b\d{4}-\d\d-\d\d(?:[T ]\d\d:\d\d(?::\d\d(?:[.,]\d+)?)?(?:Z|[+-]\d\d:?\d\d)?)?", GREY),
    (r"\b(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) [ \d]\d \d\d:\d\d:\d\d\b", GREY),
    (r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)(?:/\d{1,2}|:\d{1,5})?\b", PINK),
    (r"(?i)\b(?:errors?|err|fail(?:ed|ure|ures)?|fatal|panic(?:ked)?|critical|denied|refused|unreachable|unhealthy|crashloopbackoff|imagepullbackoff|errimagepull|oomkilled|evicted|segfault|not found|no such file or directory)\b", RED),
    (r"(?i)\b(?:warn(?:ing|ings)?|deprecated|pending|containercreating|terminating|restarting|degraded|timed out|timeout|inactive|disabled)\b", YELLOW),
    (r"(?i)\b(?:ok|success(?:ful|fully)?|succeeded|active|running|healthy|ready|completed|enabled|passed)\b", GREEN),
    (r"\bUp (?:\d+|About|Less)\b", GREEN),
].map(|(r, c)| (Regex::new(r).unwrap(), c)).into());

/// The colour of each letter of a line, by its place in it. None: as the server sent it.
pub fn of(line: &str) -> Vec<Option<u8>> {
    let mut by = vec![None; line.len()]; if line.trim().is_empty() { return vec![None; line.chars().count()] }
    let mut from = 0;
    if let Some(m) = PROMPT.captures(line) { for (i, c) in [(1, GREEN), (4, GREEN), (2, BLUE), (5, BLUE), (3, PINK), (6, PINK), (7, CYAN)] { if let Some(x) = m.get(i) { by[x.range()].fill(Some(c)); } } from = m.get(0).unwrap().end(); }
    for (r, c) in RULES.iter() { for m in r.find_iter(line).filter(|m| m.start() >= from) { if by[m.range()].iter().all(Option::is_none) { by[m.range()].fill(Some(*c)); } } }
    line.char_indices().map(|(i, _)| by[i]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The pieces of a line that got a colour.
    fn cut(l: &str) -> Vec<(String, u8)> { let mut o: Vec<(String, u8)> = vec![]; let mut last = None; for (c, s) in l.chars().zip(of(l)) { if let Some(s) = s { if last == Some(s) { o.last_mut().unwrap().0.push(c) } else { o.push((c.into(), s)) } } last = s; } o }
    fn is(l: &str, want: &[(&str, u8)]) { assert_eq!(cut(l), want.iter().map(|(t, c)| (t.to_string(), *c)).collect::<Vec<_>>(), "{l}"); }
    #[test] fn a_prompt_shows_who_where_and_what() {
        is("root@albedo:~# docker ps -a", &[("root@albedo", GREEN), ("~", BLUE), ("#", PINK), ("docker", CYAN)]); is("root@albedo:~#", &[("root@albedo", GREEN), ("~", BLUE), ("#", PINK)]);
        is("[me@web-1 log]$ tail x", &[("me@web-1", GREEN), ("log", BLUE), ("$", PINK), ("tail", CYAN)]); is("(venv) me@web:/srv/a b$ ls", &[("me@web", GREEN), ("/srv/a b", BLUE), ("$", PINK), ("ls", CYAN)]);
        is("mail to me@web.de: hello", &[]);
    }
    #[test] fn logs_and_lists_speak_in_colours() {
        is("api-1   0/1  CrashLoopBackOff  10.42.0.7", &[("CrashLoopBackOff", RED), ("10.42.0.7", PINK)]); is("db  Up 3 days (healthy)  0.0.0.0:5432", &[("Up 3", GREEN), ("healthy", GREEN), ("0.0.0.0:5432", PINK)]);
        is("2026-12-29T10:00:00Z WARN slow", &[("2026-12-29T10:00:00Z", GREY), ("WARN", YELLOW)]); is("see https://a.b/error?x=1 now", &[("https://a.b/error?x=1", CYAN)]);
        is("terror broken tokens unready 1.2.3", &[]); is("Loaded: inactive", &[("inactive", YELLOW)]);
    }
    #[test] fn every_letter_has_its_place() { for l in ["", "   ", "ş ğ error ü", "日本 failed", "root@a:~/ışık# çalış"] { assert_eq!(of(l).len(), l.chars().count(), "{l}"); } is("ş ğ error ü", &[("error", RED)]); }
}
