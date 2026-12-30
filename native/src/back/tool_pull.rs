//! Tools the user added from a folder of their own get their newest version too, before they start: when that folder is a git repository
//! that follows a branch elsewhere. Nothing of the user's is ever touched: with changes or commits of their own in it, or with none
//! to get, the folder stays as it is. The switch in Extensions turns it off, together with the updates of the Market's tools.
use super::js::{self, Quiet as _};
use std::{fs::{self, File}, io::Write as _, path::{Path, PathBuf}, process::{Command, Stdio}, time::{Duration, Instant}};

/// In the .git folder while the packages install: when that fails, the next start tries again.
const HALF: &str = "dispatch-unfinished";
#[derive(Debug, PartialEq)] pub enum Pulled { Same, Kept(&'static str), New, Failed(&'static str) }

/// Runs without a window and without a question. The user's saved sign-in is used, so a private repository works as in their terminal.
fn run(mut c: Command, dir: &Path, limit: u64, log: &mut File) -> Option<String> {
    let out = std::env::temp_dir().join(format!("dispatch-pull-{}-{:?}", std::process::id(), std::thread::current().id())); let file = File::create(&out).ok()?;
    let mut p = c.current_dir(dir).envs([("GIT_TERMINAL_PROMPT", "0"), ("GCM_INTERACTIVE", "never"), ("GIT_ASKPASS", ""), ("SSH_ASKPASS", "")]).stdin(Stdio::null()).stdout(file).stderr(log.try_clone().ok()?).creation_flags(0x0800_0000).spawn().ok()?;
    let end = Instant::now() + Duration::from_secs(limit);
    let ok = loop { match p.try_wait() { Ok(Some(s)) => break s.success(), Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(15)), _ => { js::kill_tree(p.id()); let _ = p.wait(); let _ = writeln!(log, "It took too long and was ended."); break false } } };
    let said = fs::read(&out).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default(); let _ = fs::remove_file(&out); let _ = writeln!(log, "{said}"); ok.then_some(said)
}
fn git(dir: &Path, limit: u64, log: &mut File, args: &[&str]) -> Option<String> { let mut c = Command::new("git"); c.args(args); run(c, dir, limit, log) }
/// How the packages of this folder are installed. The lock file is left as it came, or it would count as a change of the user's next time.
fn installer(dir: &Path) -> Option<&'static str> {
    let has = |f: &str| dir.join(f).exists(); if !has("package.json") { return None }
    Some(if has("pnpm-lock.yaml") { "pnpm install --frozen-lockfile" } else if has("yarn.lock") { "yarn install --frozen-lockfile" } else if has("bun.lock") || has("bun.lockb") { "bun install --frozen-lockfile" } else { "npm install --no-save" })
}
/// npm writes the lock file anew when it installs, even when nobody changed a package. That is no work of the user's: with nothing else
/// changed the lock file goes back to how it came. A changed package.json (their own new package) keeps everything as it is.
fn only_lock(changes: &str) -> bool { !changes.is_empty() && changes.lines().all(|l| l.trim_start().split_once(' ').is_some_and(|(how, f)| how == "M" && f.trim() == "package-lock.json")) }
fn shell(line: &str) -> Command { let mut c; if cfg!(windows) { c = Command::new("cmd.exe"); c.args(["/d", "/c", line]); } else { c = Command::new("/bin/zsh"); c.args(["-lc", line]); } c }

/// Only a folder that is the repository itself: a tool deep inside a project must not pull that whole project.
pub fn is_repo(dir: &Path) -> bool { dir.is_absolute() && dir.join(".git").exists() }
pub fn pull(dir: &Path, log: &Path) -> Pulled {
    if let Some(d) = log.parent() { let _ = fs::create_dir_all(d); } let Ok(mut log) = File::create(log) else { return Pulled::Failed("no log") }; let l = &mut log;
    if !is_repo(dir) { return Pulled::Same } let Some(half) = git(dir, 8, l, &["rev-parse", "--git-path", HALF]).map(|p| dir.join(PathBuf::from(p))) else { return Pulled::Failed("git") };
    // Without a branch to follow (a repository that is only here, or a single commit looked at) there is nothing to get.
    if git(dir, 8, l, &["rev-parse", "--abbrev-ref", "@{upstream}"]).is_none() { return Pulled::Same }
    if git(dir, 30, l, &["fetch", "--quiet"]).is_none() { return Pulled::Failed("fetch") }
    let count = |l: &mut File, r: &str| git(dir, 8, l, &["rev-list", "--count", r]).and_then(|n| n.parse::<u32>().ok()); let (Some(new), Some(own)) = (count(l, "HEAD..@{upstream}"), count(l, "@{upstream}..HEAD")) else { return Pulled::Failed("git") };
    if new > 0 {
        if own > 0 { return Pulled::Kept("it has commits of its own") }
        match git(dir, 20, l, &["status", "--porcelain", "--untracked-files=no"]) { Some(s) if s.is_empty() => {} Some(s) if only_lock(&s) && git(dir, 8, l, &["checkout", "--quiet", "HEAD", "--", "package-lock.json"]).is_some() => {} Some(_) => return Pulled::Kept("it has changes that are not committed"), None => return Pulled::Failed("git") }
        let Some(before) = git(dir, 8, l, &["rev-parse", "HEAD"]) else { return Pulled::Failed("git") };
        // Git itself refuses when a new file would lie over one of the user's that it does not know.
        if git(dir, 60, l, &["merge", "--ff-only", "--quiet", "@{upstream}"]).is_none() { return Pulled::Kept("a file of its own is in the way") }
        let packages = ["package.json", "package-lock.json", "pnpm-lock.yaml", "yarn.lock", "bun.lock", "bun.lockb"]; let mut ask = vec!["diff", "--name-only", &before, "HEAD", "--"]; ask.extend(packages);
        if git(dir, 20, l, &ask).is_none_or(|s| !s.is_empty()) { let _ = File::create(&half); }
    }
    if half.exists() { if let Some(line) = installer(dir) && run(shell(line), dir, 300, l).is_none() { return Pulled::Failed("install") } let _ = fs::remove_file(&half); return Pulled::New }
    if new > 0 { Pulled::New } else { Pulled::Same }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_tool_in_a_folder_of_the_user_gets_what_is_new_and_loses_nothing() {
        let base = std::env::temp_dir().join(format!("dispatch pull's {}", std::process::id())); let _ = fs::remove_dir_all(&base); let hub = base.join("hub"); fs::create_dir_all(&hub).unwrap(); let log = base.join("log"); let said = || fs::read_to_string(base.join("log")).unwrap_or_default();
        let g = |d: &Path, a: &[&str]| assert!(super::super::git::run(d, &[&["-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.autocrlf=false"], a].concat(), None, 1 << 20, Duration::from_secs(20)).is_some(), "git {a:?}");
        let put = |f: &str, v: &str| { fs::write(hub.join(f), v).unwrap(); g(&hub, &["add", "-A"]); g(&hub, &["commit", "-qm", v]); }; let pack = |script: &str| put("package.json", &serde_json::json!({ "name": "demo", "version": "1.0.0", "scripts": { "postinstall": script } }).to_string());
        g(&hub, &["init", "-q", "-b", "main"]); put("v", "1"); let dir = base.join("my tool"); assert_eq!(pull(&hub, &log), Pulled::Same, "a repository that is only here"); g(&base, &["clone", "-q", "hub", "my tool"]); let v = || fs::read_to_string(dir.join("v")).unwrap(); let go = || pull(&dir, &log);
        assert_eq!(go(), Pulled::Same); put("v", "2"); assert_eq!(go(), Pulled::New, "{}", said()); assert_eq!(v(), "2");
        // Work that is not committed stays, and so does the version.
        fs::write(dir.join("v"), "mine").unwrap(); put("v", "3"); assert!(matches!(go(), Pulled::Kept(_))); assert_eq!(v(), "mine"); g(&dir, &["checkout", "-q", "--", "v"]); assert_eq!(go(), Pulled::New); assert_eq!(v(), "3");
        // A file git does not know is no reason to stay behind, but is never written over.
        fs::write(dir.join("notes"), "mine").unwrap(); put("v", "4"); assert_eq!(go(), Pulled::New); put("notes", "theirs"); assert!(matches!(go(), Pulled::Kept(_))); assert_eq!(fs::read_to_string(dir.join("notes")).unwrap(), "mine"); fs::remove_file(dir.join("notes")).unwrap(); assert_eq!(go(), Pulled::New);
        // Packages are installed when they changed; a failed one is tried again.
        pack("node -e process.exit(1)"); assert_eq!(go(), Pulled::Failed("install")); assert_eq!(go(), Pulled::Failed("install"), "tried again"); pack(r#"node -e "require('fs').writeFileSync('done','1')""#); assert_eq!(go(), Pulled::New, "{}", said()); assert!(dir.join("done").exists(), "{}", said()); assert!(!dir.join("package-lock.json").exists()); assert_eq!(go(), Pulled::Same);
        // A lock file npm wrote anew does not hold the tool back; with a package.json of the user's it does.
        put("package-lock.json", "{}"); assert_eq!(go(), Pulled::New, "{}", said()); fs::write(dir.join("package-lock.json"), "npm").unwrap(); put("v", "4b"); assert_eq!(go(), Pulled::New, "{}", said()); assert_eq!(v(), "4b");
        let pack_before = fs::read(dir.join("package.json")).unwrap(); fs::write(dir.join("package-lock.json"), "npm").unwrap(); fs::write(dir.join("package.json"), "{}").unwrap(); put("v", "4c"); assert!(matches!(go(), Pulled::Kept(_))); assert_eq!(fs::read_to_string(dir.join("package-lock.json")).unwrap(), "npm");
        fs::write(dir.join("package.json"), pack_before).unwrap(); assert_eq!(go(), Pulled::New, "{}", said());
        // Commits of the user's own are never merged with others.
        fs::write(dir.join("v"), "own").unwrap(); g(&dir, &["commit", "-qam", "own"]); assert_eq!(go(), Pulled::Same); put("v", "5"); assert!(matches!(go(), Pulled::Kept(_))); assert_eq!(v(), "own");
        let inner = hub.join("tools"); fs::create_dir_all(&inner).unwrap(); assert!(!is_repo(&inner) && !is_repo(Path::new(""))); let _ = fs::remove_dir_all(&base);
    }
    /// By hand, for a real folder: DISPATCH_PULL=<folder> cargo test pull_by_hand -- --ignored --nocapture
    #[test] #[ignore]
    fn pull_by_hand() { let Ok(d) = std::env::var("DISPATCH_PULL") else { return }; let log = std::env::temp_dir().join("dispatch-pull-by-hand.log"); let at = Instant::now(); let r = pull(Path::new(&d), &log); println!("{r:?} in {:?}\n{}", at.elapsed(), fs::read_to_string(log).unwrap_or_default()); }
}
