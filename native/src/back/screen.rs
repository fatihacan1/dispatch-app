//! What an agent's terminal really shows. The output of a TUI is cursor moves and partial redraws, so a menu, an idle prompt or a running
//! turn is read from the screen the user would see: a headless terminal turns the stream back into lines, and these functions read them.
use super::{js::{self, trim}, small::WS};
use alacritty_terminal::{Term, event::{Event, EventListener}, grid::Dimensions, index::{Column, Line}, term::{Config, TermMode, cell::{Cell, Flags}}, vte::ansi::{Color, Processor}};
use regex::Regex;
use std::sync::LazyLock;

/// `<s>` is JS's `\s`, `<S>` its `\S`, `<w>` the inside of a class: Rust's `\s` also takes U+0085 and JS's does not take a few Rust does.
/// `<.>` is JS's `.`: no line ends. `<d>` is `\d`: JS reads only 0-9.
fn rx(p: &str) -> Regex { let any = r"[^\n\r\x{2028}\x{2029}]"; Regex::new(&p.replace("<s>", &format!("[{WS}]")).replace("<S>", &format!("[^{WS}]")).replace("<w>", WS).replace("<.>", any).replace("<d>", "[0-9]")).unwrap() }
macro_rules! re { ($p:expr) => {{ static R: LazyLock<Regex> = LazyLock::new(|| rx($p)); &*R }}; }
macro_rules! rule { () => { re!(r"^<s>*[─━═]{10,}<s>*$") }; }
macro_rules! hint { () => { re!(r"(?i)↑/?↓|navigate|esc(?:ape)? to|enter (?:to )?(?:confirm|select|submit)|press enter|tab to|ctrl\+") }; }
/// A selector mark; its text ends before the first letter, as in the old pattern with its lookahead.
macro_rules! select { () => { re!(r"^(<s>*[>❯›▶●]<s>+)<S>") }; }
macro_rules! option { () => { re!(r"^<s>*(?:[>❯›▶●]<s>+)?(<d>{1,2})[.)]<s>+(<S><.>*)$") }; }

/// A choice menu that waits for a key at the bottom of the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu { pub title: String, pub body: String, pub question: String, pub options: Vec<String>, pub selected: usize, pub numbered: bool,
    /// A command or an edit the menu is about, as Claude draws it between two thin rules: what it is, the text itself, and the remarks under it.
    pub about: String, pub code: String, pub note: String,
    /// The menu is taller than the terminal, which says so with a count ("↑ 17 more lines"): only its end is on the screen.
    pub clipped: bool }

fn trim_end(s: &str) -> &str { s.trim_end_matches(js::space) }
fn unbox(l: &str) -> String {
    let a = re!(r"^<s>*[│┃|╭╰]<s>?").replace(l, |c: &regex::Captures| " ".repeat(c[0].chars().count())).into_owned();
    trim_end(&re!(r"<s>*[│┃|╮╯]<s>*$").replace(&a, "")).to_string()
}
fn at(lines: &[String], i: isize) -> &str { usize::try_from(i).ok().and_then(|i| lines.get(i as usize)).map_or("", String::as_str) }
fn pad(s: &str) -> usize { s.chars().take_while(|c| js::space(*c)).count() }

/// A menu with numbers ("> 1. Yes, allow access  2. ...") or agy's trust list ("> Yes, I trust this folder / No, exit"). A list in an agent's
/// prose is not one: it has no selector mark, or the CLI's prompt box (two rules) is drawn under it.
pub fn parse_menu(raw: &[String]) -> Option<Menu> {
    // That count is not a part of the last choice, and it changes while the menu stands.
    let more = |l: &str| re!(r"(?i)^<s>*[↑↓]<s>*<d>+ more lines?(?-u:\b)").is_match(l); let clipped = raw.iter().rev().skip_while(|l| trim(l).is_empty()).take(40).any(|l| more(l));
    let lines: Vec<String> = raw.iter().map(|l| { let t = trim_end(l); if more(t) { String::new() } else if re!(r"^<s>*[╭╰┌└][─━]+<.>*[╮╯┐┘]$").is_match(t) { String::new() } else if rule!().is_match(t) { t.to_string() } else { unbox(t) } }).collect();
    let mut end = lines.len() as isize - 1; while end >= 0 && trim(at(&lines, end)).is_empty() { end -= 1 } if end < 1 { return None }
    let mut sel = -1; let mut i = end; while i >= 0 && end - i < 24 { if rule!().is_match(at(&lines, i)) { break } if select!().is_match(at(&lines, i)) { sel = i; break } i -= 1 } if sel < 0 { return None }
    let numbered = option!().is_match(at(&lines, sel)); let (first, last, options, selected): (isize, isize, Vec<String>, usize);
    let num = |i: isize| option!().captures(at(&lines, i)).and_then(|c| c[1].parse::<usize>().ok()).unwrap_or(0);
    if numbered {
        let mut f = sel; let mut want = num(sel) as isize - 1; let mut i = sel - 1;
        while i >= 0 && want > 0 { if rule!().is_match(at(&lines, i)) { return None } if num(i) as isize == want { want -= 1; f = i; } i -= 1 }
        if num(f) != 1 { return None }
        let mut rows: Vec<(isize, String)> = vec![]; let mut last_row = f;
        for i in f..=end {
            let line = at(&lines, i);
            if num(i) == rows.len() + 1 { rows.push((i, trim(&option!().captures(line).unwrap()[2]).to_string())); last_row = i; continue }
            if trim(line).is_empty() { if i > last_row + 1 { break } continue }
            // The rest of a wrapped label: directly under it. agy wraps at the margin, without any indent.
            if i == last_row + 1 && !hint!().is_match(line) && !rule!().is_match(line) && num(i) == 0 { let r = rows.last_mut().unwrap(); r.1 = format!("{} {}", r.1, trim(line)); last_row = i; continue }
            break
        }
        if rows.len() < 2 { return None }
        options = rows.iter().map(|r| r.1.clone()).collect(); selected = rows.iter().filter(|r| r.0 <= sel).count().saturating_sub(1); first = f; last = last_row;
    } else {
        let indent = select!().captures(at(&lines, sel)).unwrap()[1].chars().count();
        let row = |i: isize| { let l = at(&lines, i); !trim(l).is_empty() && !rule!().is_match(l) && !hint!().is_match(l) && (i == sel || (pad(l) == indent && !select!().is_match(l))) };
        let (mut f, mut l) = (sel, sel); while f > 0 && row(f - 1) { f -= 1 } while l < end && row(l + 1) { l += 1 } first = f; last = l;
        if last == first { return None }
        let mut opts = vec![]; for i in first..=last { opts.push(if i == sel { trim(&select!().replace(at(&lines, i), |c: &regex::Captures| c[0][c[1].len()..].to_string())).to_string() } else { trim(at(&lines, i)).to_string() }); } options = opts;
        selected = (sel - first) as usize;
    }
    // Below the options only the key hints; the prompt box under them means the list is old output.
    let mut below = 0; for i in last + 1..=end { if rule!().is_match(at(&lines, i)) || re!(r"^ *[>❯›] *$").is_match(at(&lines, i)) { return None } if !trim(at(&lines, i)).is_empty() { below += 1 } } if below > 5 { return None }
    // Codex shows a long command over its approval menu, pushing the question out of reach, and draws no key hints under it: its options carry their own keys.
    let hinted = (last + 1..=end).any(|i| hint!().is_match(at(&lines, i))) || (numbered && options.iter().any(|o| re!(r"(?i)\((?:esc|y|n|a|p)\)$").is_match(o)));
    // Without key hints only Claude's account questions count (decided at the end, by their words): "Copy this session to ...? Continue / Go Back" has none.
    let bare = !numbered && !hinted;
    // Above: the question right over the options, the details before it, up to a rule or the top of the block.
    let mut q = first - 1; while q >= 0 && trim(at(&lines, q)).is_empty() { q -= 1 } if q < 0 { return None }
    let (mut question, mut top) = (String::new(), q); let mut i = q;
    while i >= 0 && q - i < 8 { if rule!().is_match(at(&lines, i)) { break } if re!(r"\?<s>*$").is_match(at(&lines, i)) { question = trim(at(&lines, i)).to_string(); top = i - 1; break } i -= 1 }
    if question.is_empty() && !hinted && !bare { return None }
    let (mut body, mut between): (Vec<String>, Vec<String>) = (vec![], vec![]);
    if !question.is_empty() { let mut i = q; while i > top + 1 { if !trim(at(&lines, i)).is_empty() { between.insert(0, trim(at(&lines, i)).to_string()) } i -= 1 } }
    let (mut title, mut blanks) = (String::new(), 0); let mut i = top; let mut thin: Vec<isize> = vec![];
    while i >= 0 && body.len() < if thin.is_empty() { 18 } else { 300 } {
        let l = at(&lines, i); if re!(r"^<s>*▔{10,}<s>*$").is_match(l) { break } // the edge of Claude's own panel: above it is the chat
        if rule!().is_match(l) { if !thin.is_empty() { break } let mut t = i - 1; while t >= 0 && trim(at(&lines, t)).is_empty() { t -= 1 } if t >= 0 && !rule!().is_match(at(&lines, t)) && js::len(trim(at(&lines, t))) < 60 && !re!(r"^[●○•>❯⎿]").is_match(trim(at(&lines, t))) && !live(at(&lines, t)) { title = trim(at(&lines, t)).to_string(); } break }
        if trim(l).is_empty() { blanks += 1; if blanks > 2 && thin.len() != 1 { break } i -= 1; continue }
        if re!(r"^<s>*[╌┄-]{10,}<s>*$").is_match(l) { thin.push(i); i -= 1; continue } // Claude's thin rules around a command
        if re!(r"^<s>*[╌┄]+<s>*$").is_match(l) { i -= 1; continue } // the end of such a rule that broke in a narrower window
        blanks = 0; body.insert(0, trim(l).to_string()); i -= 1;
    }
    let (mut about, mut code, mut note) = (String::new(), String::new(), String::new());
    if let [low, .., high] = thin[..] {
        let said = |a: isize, b: isize| (a..b).map(|i| trim(at(&lines, i))).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
        about = said(i + 1, high); note = said(low + 1, top + 1); let width = lines.iter().map(|l| js::len(l)).max().unwrap_or(0);
        code = inner(&lines[(high + 1) as usize..low as usize], if about.lines().next().is_some_and(|l| l.ends_with("command")) { width } else { 0 });
    }
    body.extend(between); let menu = Menu { title, body: still_clock(&body.join("\n")), question, options, selected, numbered, about, code, note: still_clock(&note), clipped };
    if bare && !is_account_menu(Some(&menu)) { return None } Some(menu)
}
/// Claude counts down to its own no inside the question ("will automatically block this request in 1:59, ..."), over as many lines as it takes.
/// The words would be others every second, and the question another one with them.
fn still_clock(t: &str) -> String {
    // A narrower window breaks the line in the middle of a word too, so between any two letters there may be a new line.
    static SAID: LazyLock<Regex> = LazyLock::new(|| { let loose = |w: &str| w.chars().filter(|c| *c != ' ').map(|c| c.to_string()).collect::<Vec<_>>().join(r"\s*"); Regex::new(&format!(r"(?s)\s*⚠\s*{}.*?(?:{}|$)", loose("Claude Code will automatically block this request in"), loose("unattended session"))).unwrap() });
    if t.contains('⚠') { SAID.replace_all(t, "").into_owned() } else { t.into() }
}
/// A line that changes by itself while the menu stands: a spinner, a clock, "Running…".
pub fn live(l: &str) -> bool { re!(r"…|\(<d>+<s>?[hms]|<d>+s(?-u:\b)|^<s>*[·✢✳✱✶✻✽*⠁-⣿]<s>").is_match(l) }
/// The text between the rules without its margin. The terminal broke long lines at its width (0: leave the lines alone): those become one again.
fn inner(rows: &[String], width: usize) -> String {
    let margin = rows.iter().filter(|l| !trim(l).is_empty()).map(|l| pad(l)).min().unwrap_or(0); let mut out: Vec<String> = vec![]; let mut full = false;
    for (i, l) in rows.iter().enumerate() {
        let x: String = l.chars().skip(margin).collect();
        if full { let o = out.last_mut().unwrap(); o.push(' '); o.push_str(trim(&x)); } else { out.push(x) }
        let next = rows.get(i + 1).map_or("", |n| trim(n)).split(' ').next().unwrap_or(""); full = width > 0 && !next.is_empty() && !trim(l).is_empty() && js::len(l) + 1 + js::len(next) >= width;
    }
    trim_end(&out.join("\n")).trim_start_matches('\n').to_string()
}
#[cfg(test)] mod asked {
    fn menu(above: &str) -> super::Menu { let (bar, thin) = ("─".repeat(60), "╌".repeat(60)); super::parse_menu(&format!("● Running 3 shell commands…\n{above}\n\n{bar}\n PowerShell command\n List the files\n\n{thin}\n foreach ($f in ls) {{ $f }}; Set-Content -Path yeni.txt\n \"merhaba 42\"\n   echo b\n{thin}\n\n Rule PowerShell says to ask.\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n esc to cancel").lines().map(String::from).collect::<Vec<_>>()).unwrap() }
    #[test] fn a_command_comes_in_parts_and_a_clock_above_it_is_not_one() {
        let m = menu("  ⎿  Sleeping (12s)"); assert_eq!((m.about.as_str(), m.note.as_str(), m.title.as_str()), ("PowerShell command\nList the files", "Rule PowerShell says to ask.", ""));
        assert_eq!(m.code, "foreach ($f in ls) { $f }; Set-Content -Path yeni.txt \"merhaba 42\"\n  echo b"); assert_eq!(m, menu("  42 files so far"));
    }
}

#[cfg(test)] mod taller_than_the_window {
    #[test] fn the_count_is_no_part_of_a_choice() {
        let menu = |n: u32| super::parse_menu(&format!("   cp a b\n   plutil -replace x\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n ↑ {n} more lines\n\n esc to cancel").lines().map(String::from).collect::<Vec<_>>()).unwrap();
        let m = menu(17); assert_eq!(m.options, ["Yes", "No"]); assert!(m.clipped); assert_eq!(m, menu(4));
    }
}

/// Claude's "Switch model?", with the mark on yes.
pub fn asks_model_switch(menu: Option<&Menu>) -> bool { menu.is_some_and(|m| m.selected == 0 && m.options.len() == 2 && m.options[0].starts_with("Yes, switch to ")) }
#[cfg(test)] mod model_lists {
    fn menu(t: &str) -> Option<super::Menu> { super::parse_menu(&t.split('\n').map(String::from).collect::<Vec<_>>()) }
    #[test] fn the_model_list_and_its_question_are_seen() {
        let bar = "─".repeat(60);
        let list = menu(&format!("❯ /model\n\n{bar}\n  Select model\n  Your pick is the default for new sessions. For other models, use --model.\n\n    1.  Default (recommended)  Opus 5.6 · For complex work\n    2.  Opus 5.6               For complex work\n  ❯ 3.  Sonnet 5.6 ✔           Most efficient for simpler tasks\n    ▸   More models\n\n  ◐ Medium effort (default) ←/→ to adjust\n\n  ↑/↓ to navigate · s to use this session only · enter to save · esc to cancel"));
        assert!(list.is_some()); assert!(!super::asks_model_switch(list.as_ref()));
        let ask = |a: &str, b: &str| menu(&format!("{bar}\n  Switch model?\n  Your next response will be slower and use more tokens\n\n  This conversation is cached for the current model.\n\n  {a} 1. Yes, switch to Sonnet 5.6\n  {b} 2. No, go back\n\n  enter to confirm · esc to cancel"));
        assert!(super::asks_model_switch(ask("❯", " ").as_ref())); assert!(!super::asks_model_switch(ask(" ", "❯").as_ref()));
    }
}

/// What a menu is about: "Trust folder", "Approve command" (a yes / no choice), "Account", "Resume" or "Question" (any other choice).
pub fn menu_kind(menu: Option<&Menu>) -> Option<&'static str> {
    let m = menu?; let all = [m.question.as_str(), &m.body].into_iter().chain(m.options.iter().map(String::as_str)).collect::<Vec<_>>().join(" ").to_lowercase(); let o: Vec<String> = m.options.iter().map(|x| x.to_lowercase()).collect();
    if re!(r"trust (?:the (?:files in|contents of) )?this (?:folder|workspace|directory|project)").is_match(&all) && o.iter().any(|x| re!(r"trust|yes").is_match(x)) && o.iter().any(|x| re!(r"(?-u:\b)no(?-u:\b)|exit|don<.>t|quit").is_match(x)) { return Some("Trust folder") }
    let yes = o.iter().any(|x| re!(r"^(?:yes|allow|approve|accept|proceed|run)(?-u:\b)").is_match(x)); let no = o.iter().any(|x| re!(r"^(?:no|deny|reject|decline|don<.>t|cancel|skip)(?-u:\b)").is_match(x));
    if yes && no { return Some("Approve command") } if is_account_menu(Some(m)) { return Some("Account") } if is_resume_menu(Some(m)) { return Some("Resume") }
    if m.numbered && !m.question.is_empty() { Some("Question") } else { None }
}
/// Claude signed in to another account than the one the conversation began on ("Exit Claude Code / Change login / Copy to x@y.z and continue"), or its
/// second question ("Copy this session to x@y.z? ... Continue / Go Back"). Enter takes the first row, so a message pasted into it closed the agent.
pub fn is_account_menu(menu: Option<&Menu>) -> bool {
    let Some(m) = menu else { return false };
    // Newer Claude Code words it "Copy for this account / this user and continue"; every wording that copies counts.
    (m.options.iter().any(|o| re!(r"(?i)^exit claude code").is_match(o)) && m.options.iter().any(|o| re!(r"(?i)^(?:change login|copy(?-u:\b)|continue(?-u:\b))").is_match(o)))
        || (m.options.iter().any(|o| re!(r"(?i)^go back$").is_match(o)) && re!(r"(?i)copy (?:this|the) (?:session|conversation)(?-u:\b)|(?:another|new|this|other) (?:account|user)(?-u:\b)").is_match(&format!("{} {} {}", m.title, m.question, m.body)))
}
/// Claude's second question about the account, right behind "Copy to x@y.z and continue": the row that goes on.
pub fn copy_confirm(menu: Option<&Menu>) -> Option<usize> { let m = menu.filter(|m| is_account_menu(Some(m)) && m.options.len() == 2 && m.options.iter().any(|o| re!(r"(?i)^go back$").is_match(o)))?; m.options.iter().position(|o| re!(r"(?i)^continue$").is_match(o)) }
/// Claude before it goes on with a long, old conversation: "Resume this conversation? ... will use about 3% of your 5-hour usage limit.
/// 1. Resume  2. Start a new conversation", or its other wording, "Resume from summary / Resume full session as-is".
pub fn is_resume_menu(menu: Option<&Menu>) -> bool {
    menu.is_some_and(|m| m.numbered && m.options.iter().any(|o| re!(r"(?i)^resume(?-u:\b)").is_match(o)) && (re!(r"(?i)resume this conversation|resuming (?:it|the full session|from a summary)").is_match(&format!("{} {}", m.question, m.body)) || m.options.iter().any(|o| re!(r"(?i)^resume full session").is_match(o))))
}
/// Claude out of quota: "What do you want to do?  1. Stop and wait for limit to reset  2. Upgrade your plan".
pub fn is_limit_menu(menu: Option<&Menu>) -> bool { menu.is_some_and(|m| m.options.iter().any(|o| re!(r"(?i)wait for (?:the |your )?(?:limit|usage|quota)|wait (?:until|for) <.>*reset").is_match(o))) }

/// Antigravity's screen: its prompt box is two rules with ">" between, its state stands in the footer under them.
/// "loading" (no prompt box yet), "menu", "busy" (esc to cancel), "typing" (text in the box) or "idle".
pub fn agy_state(raw: &[String]) -> &'static str {
    if parse_menu(raw).is_some() { return "menu" }
    let l: Vec<String> = raw.iter().map(|x| trim_end(x).to_string()).collect();
    let above = |i: isize| { let mut r = i - 1; while r >= 0 && !rule!().is_match(at(&l, r)) { r -= 1 } r };
    let mut b = above(l.len() as isize); let mut a = above(b); let foot = b;
    let boxed = |a: isize| re!(r"^<s>*>").is_match(at(&l, a + 1));
    // With commands running in the background agy lists them under the box, closed by a rule of its own.
    if a >= 0 && !boxed(a) && b - a < 14 { b = a; a = above(b); }
    if a < 0 || !boxed(a) { return "loading" }
    let footer = l[(foot + 1) as usize..].join(" ").to_lowercase();
    if re!(r"esc to (?:cancel|interrupt)").is_match(&footer) { return "busy" } if re!(r"\? for shortcuts").is_match(&footer) { return "idle" }
    if (((a - 3).max(0))..a).any(|i| re!(r"^<s>*[⠁-⣿]<s>").is_match(at(&l, i))) { return "busy" }
    let inside = l[(a + 1) as usize..b.max(a + 1) as usize].join(" "); if trim(&re!(r"^<s>*>").replace(&inside, "")).is_empty() { "idle" } else { "typing" }
}
/// The permission mode a CLI shows under its prompt, or "" when it shows none (agy: "auto · Gemini ...", Claude: "plan mode on").
pub fn shown_mode(provider: &str, lines: &[String]) -> String {
    let kept: Vec<&str> = lines.iter().map(String::as_str).filter(|x| !trim(x).is_empty()).collect(); let tail = kept[kept.len().saturating_sub(4)..].join("\n").to_lowercase();
    match provider { "antigravity" => re!(r"(accept-edits|auto|plan)<s>+·").captures(&tail).map(|c| c[1].to_string()).unwrap_or_default(),
        "claude" => (if tail.contains("bypass permissions on") { "bypassPermissions" } else if tail.contains("accept edits on") { "acceptEdits" } else if tail.contains("plan mode on") { "plan" } else if tail.contains("auto mode on") { "auto" } else { "" }).into(), _ => String::new() }
}
/// Keys that pick option `to` in an open menu.
pub fn menu_keys(menu: &Menu, to: usize) -> String { format!("{}\r", (if to > menu.selected { "\x1b[B" } else { "\x1b[A" }).repeat(to.abs_diff(menu.selected))) }

struct Quiet; impl EventListener for Quiet { fn send_event(&self, _: Event) {} }
struct Size(usize, usize); impl Dimensions for Size { fn total_lines(&self) -> usize { self.1 } fn screen_lines(&self) -> usize { self.1 } fn columns(&self) -> usize { self.0 } }
/// What Claude Code says it is doing right now, from its own line: "· Thundering… (10s · ↓ 703 tokens)" is ("Thundering", "↓ 703 tokens").
pub fn claude_status(lines: &[String]) -> Option<(String, String)> {
    lines.iter().rev().take(40).find_map(|l| {
        let c = re!(r"^<s>*[·✢✳✱✶✻✽*]<s>+(<S><.>{0,100}?)(?:…|\.\.\.)(?:<s>*\((<.>*)\)?)?<s>*$").captures(l)?; let rest = c.get(2).map_or("", |m| m.as_str());
        Some((c[1].to_string(), re!(r"[↑↓]<s>*[0-9.,]+k?<s>tokens").find(rest).map_or(String::new(), |m| m.as_str().to_string())))
    })
}
#[cfg(test)] mod claude_words {
    #[test] fn its_own_word_is_read() {
        let l = |t: &str| super::claude_status(&t.lines().map(String::from).collect::<Vec<_>>()); let is = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(l("● Checking net\n  ⎿  $ cd x\n\n· Thundering… (10s · ↓ 703 tokens)\n  ⎿  Tip: Run /doctor\n\n──────────\n❯ "), is("Thundering", "↓ 703 tokens")); assert_eq!(l("✻ Fixing the tools page… (esc to interrupt · 1m 2s · ↑ 1.2k tokens)"), is("Fixing the tools page", "↑ 1.2k tokens"));
        assert_eq!(l("✢ Brewing…"), is("Brewing", "")); assert_eq!(l("● Done.\n✻ Worked for 12s\n❯ "), None);
    }
}
/// How a picture of the whole screen begins: everything before it is forgotten. A window that opens on a running program gets one.
pub const PICTURE: &str = "\x1bc\x1b[0;0m";
/// Colours and faces of a cell, as a program would write them.
fn look(c: &Cell) -> String {
    let mut s = String::from("\x1b[0"); let f = c.flags;
    for (flag, n) in [(Flags::BOLD, "1"), (Flags::DIM, "2"), (Flags::ITALIC, "3"), (Flags::UNDERLINE, "4"), (Flags::DOUBLE_UNDERLINE, "4:2"), (Flags::UNDERCURL, "4:3"), (Flags::DOTTED_UNDERLINE, "4:4"), (Flags::DASHED_UNDERLINE, "4:5"), (Flags::INVERSE, "7"), (Flags::HIDDEN, "8"), (Flags::STRIKEOUT, "9")] { if f.contains(flag) { s.push(';'); s.push_str(n); } }
    for (c, base) in [(c.fg, 30u16), (c.bg, 40)] { match c {
        Color::Named(n) => match n as usize { n @ 0..=7 => s.push_str(&format!(";{}", base + n as u16)), n @ 8..=15 => s.push_str(&format!(";{}", base + 52 + n as u16)), _ => {} },
        Color::Indexed(i) => s.push_str(&format!(";{};5;{i}", base + 8)), Color::Spec(c) => s.push_str(&format!(";{};2;{};{};{}", base + 8, c.r, c.g, c.b)),
    } }
    s.push('m'); s
}
/// A headless terminal: it takes what a program writes and gives back the rows of the screen.
pub struct Screen { term: Term<Quiet>, parser: Processor, eol: bool }
impl Screen {
    pub fn new(cols: usize, rows: usize, convert_eol: bool) -> Self { Self { term: Term::new(Config { scrolling_history: 0, ..Default::default() }, &Size(cols, rows), Quiet), parser: Processor::new(), eol: convert_eol } }
    pub fn write(&mut self, data: &[u8]) { if self.eol { let mut d = Vec::with_capacity(data.len() + 8); for &b in data { if b == b'\n' { d.push(b'\r'); } d.push(b); } self.parser.advance(&mut self.term, &d) } else { self.parser.advance(&mut self.term, data) } }
    /// A size under 2 is ignored.
    pub fn resize(&mut self, cols: usize, rows: usize) { if cols > 1 && rows > 1 { self.term.resize(Size(cols, rows)); } }
    pub fn size(&self) -> (usize, usize) { (self.term.columns(), self.term.screen_lines()) }
    /// The program has a screen of its own, without lines that scrolled away (an editor, Claude in full screen).
    pub fn whole(&self) -> bool { self.term.mode().contains(TermMode::ALT_SCREEN) }
    /// The screen as a program would draw it at once: its modes, every row, the cursor and the colours it goes on with. Drawn over
    /// whatever is there. Programs draw only what changed, so a window that comes later cannot work it out from the last of the output.
    pub fn picture(&self) -> String {
        let (g, m) = (self.term.grid(), self.term.mode()); let mut o = String::from(if self.whole() { "\x1b[?1049h" } else { "\x1b[?1049l" }); o.push_str("\x1b[r\x1b[?6l\x1b[4l\x1b[?7l");
        for r in 0..self.term.screen_lines() {
            let row = &g[Line(r as i32)]; o.push_str(&format!("\x1b[{};1H\x1b[0m\x1b[2K", r + 1)); let plain = look(&Cell::default()); let mut was = plain.clone();
            let end = (0..self.term.columns()).rev().find(|&c| { let x = &row[Column(c)]; !matches!(x.c, ' ' | '\0') || look(x) != plain }).map_or(0, |c| c + 1);
            for c in 0..end { let x = &row[Column(c)]; if x.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) { if x.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) { o.push(' '); } continue } let l = look(x); if l != was { o.push_str(&l); was = l; } o.push(if x.c < ' ' { ' ' } else { x.c }); o.extend(x.zerowidth().into_iter().flatten()); }
        }
        for (f, n) in [(TermMode::APP_CURSOR, "?1"), (TermMode::MOUSE_REPORT_CLICK, "?1000"), (TermMode::MOUSE_DRAG, "?1002"), (TermMode::MOUSE_MOTION, "?1003"), (TermMode::FOCUS_IN_OUT, "?1004"), (TermMode::UTF8_MOUSE, "?1005"), (TermMode::SGR_MOUSE, "?1006"), (TermMode::BRACKETED_PASTE, "?2004"), (TermMode::LINE_WRAP, "?7"), (TermMode::INSERT, "4")] { if m.contains(f) { o.push_str(&format!("\x1b[{n}h")); } }
        if m.contains(TermMode::APP_KEYPAD) { o.push_str("\x1b="); } let p = g.cursor.point; o.push_str(&format!("{}\x1b[{};{}H\x1b[?25{}", look(&g.cursor.template), p.line.0 + 1, p.column.0 + 1, if m.contains(TermMode::SHOW_CURSOR) { 'h' } else { 'l' })); o
    }
    /// Every row of the screen as text, without the empty end.
    pub fn lines(&self) -> Vec<String> {
        let g = self.term.grid(); (0..self.term.screen_lines()).map(|r| { let s: String = (0..self.term.columns()).filter(|&c| !g[Line(r as i32)][Column(c)].flags.contains(Flags::WIDE_CHAR_SPACER)).map(|c| g[Line(r as i32)][Column(c)].c).collect(); s.trim_end_matches(' ').to_string() }).collect()
    }
}

#[cfg(test)] mod account_words {
    fn menu(text: &str) -> Option<super::Menu> { let bar = "▔".repeat(60); super::parse_menu(&format!("● Done.\n\n{bar}\n{text}\n\n  enter to confirm").lines().map(String::from).collect::<Vec<_>>()) }
    #[test] fn every_wording_of_the_account_question_is_seen() {
        for t in ["  This session belongs to another account\n\n  > Exit Claude Code\n    Change login\n    Copy to a@b.co and continue",
                  "  This conversation belongs to another account\n\n  > Exit Claude Code\n    Copy for this account and continue\n    Copy for this user",
                  "  Copy this conversation to the new account?\n\n    Continue\n  ❯ Go back"] {
            let m = menu(t); assert!(m.is_some(), "{t}"); assert_eq!(super::menu_kind(m.as_ref()), Some("Account"), "{t}");
        }
    }
    #[test] fn only_the_second_account_question_goes_on_by_itself() {
        let of = |t: &str| super::copy_confirm(menu(t).as_ref());
        assert_eq!(of("  Copy this session to a@b.co?\n\n    Continue\n  ❯ Go Back"), Some(0));
        assert_eq!(of("  This session belongs to another account\n\n  ❯ Exit Claude Code\n    Change login\n    Copy to a@b.co and continue"), None);
    }
    /// The screens of Claude Code 2.1.358, as it drew them.
    #[test] fn the_question_before_a_long_chat_goes_on_is_seen() {
        let bar = "─".repeat(120); let of = |t: &str| super::parse_menu(&format!("✻ Sautéed for 17s · done 16 Ara Çarşamba 13:14\n\n{bar}\n{t}").lines().map(String::from).collect::<Vec<_>>());
        let m = of("  Resume this conversation?\n  This conversation has been inactive for 8d 21h 55m and is 360.1k tokens long. Resuming it will use about 3% of your\n  5-hour usage limit.\n\n  ❯ 1. Resume\n    2. Start a new conversation  Claude can look this one up if you refer to it later\n\n  enter to confirm · esc to resume").expect("no menu");
        assert_eq!(super::menu_kind(Some(&m)), Some("Resume")); assert_eq!((m.question.as_str(), m.selected, m.options.len()), ("Resume this conversation?", 0, 2)); assert!(m.body.contains("about 3%"), "{}", m.body);
        let m = of("  Resuming the full session uses a lot of your usage limits. Resuming from a summary uses less.\n\n  ❯ 1. Resume from summary (instant, recommended)\n    2. Resume full session as-is\n\n  enter to confirm · esc to cancel").expect("no menu"); assert_eq!(super::menu_kind(Some(&m)), Some("Resume"));
        let m = of("  Which file?\n\n  ❯ 1. resume.pdf\n    2. letter.pdf\n\n  enter to confirm").expect("no menu"); assert_eq!(super::menu_kind(Some(&m)), Some("Question"));
    }
    #[test] fn the_trust_question_is_seen() {
        let m = bare(&format!("{}\n Trust this folder?\n\n C:\\x\\work\n\n Files here can run code without asking. Learn more: https://code.claude.com/docs/en/permissions\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm · esc to cancel", "─".repeat(120))).expect("no menu");
        assert_eq!(super::menu_kind(Some(&m)), Some("Trust folder")); assert_eq!((m.selected, m.options.len()), (0, 2));
    }
    fn bare(text: &str) -> Option<super::Menu> { super::parse_menu(&text.lines().map(String::from).collect::<Vec<_>>()) }
    #[test] fn the_copy_question_is_seen_without_key_hints() {
        let t = "Copy this session to someone@example.com?\n\n  Continuing this conversation in a new account shares its history, including the files that Claude read, with that account.\n\n    Continue\n  > Go Back";
        let m = bare(t).expect("no menu"); assert_eq!(super::menu_kind(Some(&m)), Some("Account")); assert_eq!(m.question, "Copy this session to someone@example.com?"); assert_eq!((m.options.clone(), m.selected), (vec!["Continue".to_string(), "Go Back".into()], 1)); assert_eq!(super::menu_keys(&m, 0), "\x1b[A\r");
        let m = bare(&format!("Said before.\n{}\n  {t}", "▔".repeat(60))).expect("no menu"); assert!(m.body.starts_with("Continuing"), "{}", m.body);
        // Quoted in a chat it has the prompt box under it, and any other list without hints is still no menu.
        assert!(bare(&format!("{t}\n\n{b}\n> \n{b}", b = "─".repeat(60))).is_none()); assert!(bare("Which one?\n\n    Tea\n  > Coffee").is_none());
    }
}
#[cfg(test)] mod pictures {
    use super::*;
    fn same(a: &Screen, b: &Screen) {
        assert_eq!(a.lines(), b.lines()); let (g, h) = (a.term.grid(), b.term.grid()); assert_eq!(g.cursor.point, h.cursor.point); assert_eq!(a.term.mode(), b.term.mode()); assert_eq!(look(&g.cursor.template), look(&h.cursor.template));
        for r in 0..a.term.screen_lines() { for c in 0..a.term.columns() { let (x, y) = (&g[Line(r as i32)][Column(c)], &h[Line(r as i32)][Column(c)]); assert_eq!(look(x), look(y), "{r},{c}"); assert_eq!(x.zerowidth(), y.zerowidth(), "{r},{c}"); } }
    }
    /// What a window sees that opens later: whatever stood there before, it has the same screen, and goes on the same.
    #[test] fn a_window_that_opens_later_has_the_same_screen() {
        let later = "\x1b[4;3H\x1b[KChanged ✻\x1b[1B\x1b[2Dx\x1b[1;1Hö\n\ny";
        for start in ["\x1b[?1049h\x1b[?1003h\x1b[?1006h\x1b[?2004h\x1b[?25l", "\x1b[?1h\x1b[?7l", ""] {
            let mut a = Screen::new(40, 12, true); a.write(start.as_bytes()); for i in 0..30 { a.write(format!("line {i} \x1b[1;38;2;10;200;30mgreen\x1b[0m\n").as_bytes()); }
            a.write("\x1b[2;5H\x1b[48;5;24;91m Türkçe ❤\u{fe0f} 日本 🎉 ok \x1b[0m\x1b[5;1H\x1b[4:3;2;9mwavy\x1b[0m e\u{301}\x1b[7;30H\x1b[7mto the very edge\x1b[0m\x1b[12;1H\x1b[44mbar\x1b[K\x1b[3;8H\x1b[35;1m".as_bytes());
            let mut b = Screen::new(40, 12, true); b.write("\x1b[?1049h\x1b[?1000h\x1b[7mold \x1b[3;5r rubbish\n\n\n".as_bytes()); b.write(format!("{PICTURE}{}", a.picture()).as_bytes()); same(&a, &b);
            a.write(later.as_bytes()); b.write(later.as_bytes()); same(&a, &b);
        }
    }
}
