//! The symbol index agents search with `dispatch index search <name>`: tree-sitter reads the project's source files, symbols go
//! into SQLite, and a small server on this computer answers /search (definitions, then the lines that use them), /outline and /show. One index per open project, on its own threads; the
//! dispatch CLI finds it through the connection file named in DISPATCH_INDEX_INFO.
use super::{httpd, js, skip_dirs::{self, Skipper}};
use notify::{RecursiveMode, Watcher};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::{HashMap, HashSet}, fs, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}}, time::{Duration, Instant, UNIX_EPOCH}};

/// Up to this many uses are shown whole: a list cut short by a few lines only sends an agent to grep for the rest.
const ALL: usize = 20;
const MAX_FILES: usize = 60000; const MAX_WALK: usize = 400000;
fn language(ext: &str) -> Option<(&'static str, tree_sitter::Language)> {
    Some(match ext {
        ".ts" => ("typescript", tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()), ".tsx" => ("tsx", tree_sitter_typescript::LANGUAGE_TSX.into()),
        ".js" | ".jsx" | ".cjs" | ".mjs" => ("javascript", tree_sitter_javascript::LANGUAGE.into()), ".go" => ("go", tree_sitter_go::LANGUAGE.into()),
        ".py" => ("python", tree_sitter_python::LANGUAGE.into()), ".rs" => ("rust", tree_sitter_rust::LANGUAGE.into()), ".java" => ("java", tree_sitter_java::LANGUAGE.into()),
        ".c" | ".h" => ("c", tree_sitter_c::LANGUAGE.into()), ".cpp" | ".cc" | ".hpp" => ("cpp", tree_sitter_cpp::LANGUAGE.into()), ".cs" => ("c_sharp", tree_sitter_c_sharp::LANGUAGE.into()),
        _ => return None,
    })
}
fn ext_of(rel: &str) -> String { js::ext(rel).to_lowercase() }
/// Raised when the way symbols are read changes: a new file is then built, and an older Dispatch still running keeps its own.
const VERSION: u32 = 3;
fn kind_of(t: &str) -> Option<&'static str> {
    Some(match t {
        "function_declaration" | "generator_function_declaration" | "function_definition" | "function_item" | "function_signature_item" => "function",
        "method_definition" | "method_declaration" | "constructor_declaration" => "method",
        "class_declaration" | "abstract_class_declaration" | "class_definition" | "class_specifier" | "record_declaration" => "class",
        "struct_item" | "struct_specifier" | "struct_declaration" | "union_item" => "struct", "enum_item" | "enum_declaration" | "enum_specifier" => "enum",
        "type_spec" | "type_alias" | "type_alias_declaration" | "type_item" => "type", "interface_declaration" | "trait_item" => "interface",
        "const_item" | "static_item" | "const_spec" | "var_spec" | "variable_declarator" | "assignment" => "const", "macro_definition" => "macro", _ => return None,
    })
}
struct Sym { name: String, kind: &'static str, start: i64, end: i64, sig: String, parent: String }
fn text<'a>(n: tree_sitter::Node, src: &'a [u8]) -> &'a str { n.utf8_text(src).unwrap_or("") }
/// C and C++ keep a function's name inside its declarators.
fn declared(n: tree_sitter::Node) -> Option<tree_sitter::Node> { let mut at = n.child_by_field_name("declarator")?; while let Some(d) = at.child_by_field_name("declarator") { at = d; } Some(at) }
/// Constants count only at the top of a file; inside functions they are noise.
fn at_top(n: tree_sitter::Node) -> bool { let mut p = n.parent(); while let Some(x) = p { match x.kind() { "program" | "source_file" | "module" | "impl_item" | "trait_item" => return true, "lexical_declaration" | "variable_declaration" | "export_statement" | "expression_statement" | "const_declaration" | "var_declaration" | "var_spec_list" | "declaration_list" | "mod_item" => p = x.parent(), _ => return false } } false }
fn symbols(content: &str, lang: tree_sitter::Language) -> Vec<Sym> {
    let mut p = tree_sitter::Parser::new(); if p.set_language(&lang).is_err() { return vec![] } let Some(tree) = p.parse(content, None) else { return vec![] };
    let mut out = vec![]; let src = content.as_bytes(); let mut stack = vec![(tree.root_node(), std::rc::Rc::<str>::from(""))];
    // A list of its own instead of recursion: a deeply nested file must not overflow the thread.
    while let Some((n, parent)) = stack.pop() {
        let mut kind = kind_of(n.kind()); let mut name = n.child_by_field_name("name"); let mut inside = parent.clone();
        match n.kind() {
            "variable_declarator" => if n.child_by_field_name("value").is_some_and(|v| matches!(v.kind(), "arrow_function" | "function_expression" | "generator_function")) { kind = Some("function"); } else if !at_top(n) { kind = None; },
            "assignment" => { name = n.child_by_field_name("left").filter(|l| l.kind() == "identifier"); if !at_top(n) { kind = None; } }
            "const_item" | "static_item" | "const_spec" | "var_spec" => if !at_top(n) { kind = None; },
            "function_definition" if name.is_none() => name = declared(n),
            "struct_specifier" | "class_specifier" | "enum_specifier" if n.child_by_field_name("body").is_none() => kind = None,
            "impl_item" => if let Some(t) = n.child_by_field_name("type") { inside = text(t, src).split('<').next().unwrap_or("").into(); },
            _ => {}
        }
        if let (Some(k), Some(nn)) = (kind, name) { let name = text(nn, src); if !name.is_empty() && name.len() < 200 {
            let end = n.child_by_field_name("body").map(|b| b.start_byte()).unwrap_or(n.end_byte()); let mut sig = String::new();
            for w in content.get(n.start_byte()..end).unwrap_or("").split_whitespace() { if sig.len() + w.len() > 400 { break } if !sig.is_empty() { sig.push(' '); } sig.push_str(w); }
            let mut of = parent.to_string(); if let Some(r) = n.child_by_field_name("receiver") { of = text(r, src).trim_matches(['(', ')']).split_whitespace().last().unwrap_or("").trim_start_matches('*').into(); }
            if matches!(k, "class" | "struct" | "interface") { inside = name.into(); } else if matches!(k, "function" | "method") { inside = "".into(); } // a helper written inside a method is not a method
            out.push(Sym { name: name.into(), kind: if k == "function" && !of.is_empty() { "method" } else { k }, start: n.start_position().row as i64 + 1, end: n.end_position().row as i64 + 1, sig: js::cut(&sig, 240), parent: of });
        } }
        let mut c = n.walk(); let kids: Vec<_> = n.named_children(&mut c).collect(); for k in kids.into_iter().rev() { stack.push((k, inside.clone())); }
    }
    out
}

// ── What a search prints: short lines an agent can use at once ──
/// The part of a long line around a match, so one huge line does not fill an answer.
fn around(line: &str, at: usize) -> String {
    let t = line.trim_end(); if t.chars().count() <= 200 { return t.trim_start().into() }
    let mut from = at.saturating_sub(70).min(t.len()); while !t.is_char_boundary(from) { from -= 1; } let part: String = t[from..].chars().take(200).collect();
    format!("{}{}{}", if from > 0 { "…" } else { "" }, part.trim(), if from + part.len() < t.len() { "…" } else { "" })
}
/// `fn open`, `class Tabs`: agents bring their grep habits, the name is what counts.
fn bare(q: &str) -> &str { let q = q.trim(); match q.rsplit_once(' ') { Some((w, n)) if !n.is_empty() && w.split(' ').all(|w| matches!(w, "pub" | "async" | "export" | "default" | "fn" | "func" | "function" | "class" | "struct" | "enum" | "trait" | "interface" | "type" | "def" | "const" | "static" | "let" | "mod" | "impl")) => n, _ => q } }
fn is_name(q: &str) -> bool { !q.is_empty() && q.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') }
struct Def { path: String, name: String, kind: String, start: i64, end: i64, sig: String, parent: String }
impl Def { fn line(&self) -> String { let lines = if self.end > self.start { format!("{}-{}", self.start, self.end) } else { self.start.to_string() }; let of = if self.parent.is_empty() { String::new() } else { format!(" (in {})", self.parent) }; format!("{}:{lines}  {}{of}  {}", self.path, self.kind, js::cut(&self.sig, 160)) } }

struct Inner { root: PathBuf, db: Mutex<Connection>, skipper: Mutex<Skipper>, closed: AtomicBool, era: AtomicU64, revisions: Mutex<HashMap<String, u64>>, pending: Mutex<HashMap<String, Instant>>, burst: Mutex<(Instant, u32)>, left: AtomicU64, texts: Mutex<Option<(Instant, Arc<Vec<String>>)>> }
pub struct CodeIndex { inner: Arc<Inner>, pub info: PathBuf, _watch: Mutex<Option<notify::RecommendedWatcher>> }
impl Inner {
    fn ignored(&self, rel: &str) -> bool { let mut s = self.skipper.lock().unwrap(); s.skip_path(rel) || (!s.path_kept(rel) && s.gitignored(rel)) }
    fn remove(&self, rel: &str) { let db = self.db.lock().unwrap(); let _ = db.execute("DELETE FROM symbols WHERE path=?", [rel]); let _ = db.execute("DELETE FROM files WHERE path=?", [rel]); }
    fn process(&self, rel: &str, initial: bool) {
        if self.closed.load(Ordering::Relaxed) || rel.is_empty() || rel.starts_with("../") { return }
        if self.ignored(rel) { return self.remove(rel) }
        let Some((_, lang)) = language(&ext_of(rel)) else { return }; let file = self.root.join(rel);
        let Ok(info) = fs::symlink_metadata(&file) else { return self.remove(rel) }; if !info.is_file() || info.len() > 1024 * 1024 { return self.remove(rel) }
        let mtime = info.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs_f64() * 1000.).unwrap_or(0.); let size = info.len() as i64;
        let known: Option<(String, Option<f64>, Option<i64>)> = self.db.lock().unwrap().query_row("SELECT hash,mtime_ms,size FROM files WHERE path=?", [rel], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).ok();
        if initial && known.as_ref().is_some_and(|k| k.1 == Some(mtime) && k.2 == Some(size)) { return }
        let Ok(content) = fs::read_to_string(&file) else { return self.remove(rel) }; if content.contains('\0') { return self.remove(rel) }
        let hash = format!("{:x}", Sha256::digest(content.as_bytes()));
        if let Some(k) = &known && k.0 == hash { if k.1 != Some(mtime) || k.2 != Some(size) { let _ = self.db.lock().unwrap().execute("UPDATE files SET mtime_ms=?,size=? WHERE path=?", params![mtime, size, rel]); } return }
        let rev = self.revisions.lock().unwrap().get(rel).copied(); let syms = symbols(&content, lang);
        if self.closed.load(Ordering::Relaxed) || self.revisions.lock().unwrap().get(rel).copied() != rev { return }
        let mut db = self.db.lock().unwrap(); let Ok(tx) = db.transaction() else { return };
        let _ = tx.execute("DELETE FROM symbols WHERE path=?", [rel]);
        for s in &syms { let _ = tx.execute("INSERT INTO symbols(path,name,kind,start_line,end_line,signature,parent) VALUES(?,?,?,?,?,?,?)", params![rel, s.name, s.kind, s.start, s.end, s.sig, s.parent]); }
        let _ = tx.execute("INSERT OR REPLACE INTO files(path,hash,mtime_ms,size) VALUES(?,?,?,?)", params![rel, hash, mtime, size]); let _ = tx.commit();
    }
    fn walk_tree(&self) -> Vec<String> {
        let mut out = vec![]; let mut stack = vec![String::new()];
        while let Some(dir) = stack.pop() { if self.closed.load(Ordering::Relaxed) || out.len() > MAX_WALK { break }
            let Ok(r) = fs::read_dir(self.root.join(&dir)) else { continue };
            for e in r.flatten() { let n = e.file_name().to_string_lossy().into_owned(); let rel = if dir.is_empty() { n } else { format!("{dir}/{n}") }; let Ok(t) = e.file_type() else { continue };
                if t.is_dir() { let mut s = self.skipper.lock().unwrap(); if s.reason(&rel).is_none() && (s.path_kept(&rel) || !s.gitignored(&format!("{rel}/"))) { stack.push(rel); } } else if t.is_file() { out.push(rel); } }
        }
        out
    }
    fn scan(self: &Arc<Self>) {
        let era = self.era.fetch_add(1, Ordering::Relaxed) + 1; self.skipper.lock().unwrap().clear();
        let mut queue = vec![]; let mut seen = HashSet::new();
        for rel in self.walk_tree() { if language(&ext_of(&rel)).is_some() && !self.ignored(&rel) { if queue.len() >= MAX_FILES { eprintln!("Code index: {} has more than {MAX_FILES} source files; only the first {MAX_FILES} are indexed.", self.root.display()); break } seen.insert(rel.clone()); queue.push(rel); } }
        let paths: Vec<String> = { let db = self.db.lock().unwrap(); let mut st = db.prepare("SELECT path FROM files").unwrap(); st.query_map([], |r| r.get(0)).map(|m| m.flatten().collect()).unwrap_or_default() };
        for p in paths { if !seen.contains(&p) { self.remove(&p); } }
        self.left.store(queue.len() as u64, Ordering::Relaxed); let queue = Arc::new(Mutex::new(queue));
        let lanes: Vec<_> = (0..4).map(|_| { let me = self.clone(); let q = queue.clone(); std::thread::spawn(move || loop { if me.closed.load(Ordering::Relaxed) || me.era.load(Ordering::Relaxed) != era { return } let Some(rel) = q.lock().unwrap().pop() else { return }; *me.revisions.lock().unwrap().entry(rel.clone()).or_default() += 1; me.process(&rel, true); let _ = me.left.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)); }) }).collect();
        for l in lanes { let _ = l.join(); } if self.era.load(Ordering::Relaxed) == era { self.left.store(0, Ordering::Relaxed); }
    }
    fn heard(self: &Arc<Self>, full: &Path, kind: &notify::EventKind) {
        let Ok(rel) = full.strip_prefix(&self.root) else { return }; let rel = rel.to_string_lossy().replace('\\', "/"); if rel.is_empty() || self.closed.load(Ordering::Relaxed) { return }
        if self.skipper.lock().unwrap().skip_path(&rel) { return }
        { let mut b = self.burst.lock().unwrap(); if b.0.elapsed() > Duration::from_secs(2) { *b = (Instant::now(), 0); } b.1 += 1; if b.1 > 500 { drop(b); return self.rescan_soon(500) } }
        let base = rel.rsplit('/').next().unwrap_or(""); if base == ".gitignore" || skip_dirs::is_marker_file(base) { return self.rescan_soon(500) }
        if language(&ext_of(&rel)).is_some() { return self.schedule(rel) }
        if !matches!(kind, notify::EventKind::Remove(_) | notify::EventKind::Modify(notify::event::ModifyKind::Name(_)) | notify::EventKind::Create(_)) { return }
        if full.is_dir() { return self.rescan_soon(500) }
        if !full.exists() { let pat = format!("{}/%", rel.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")); let any = self.db.lock().unwrap().query_row("SELECT 1 FROM files WHERE path LIKE ? ESCAPE '\\' LIMIT 1", [pat], |_| Ok(())).is_ok(); if any { self.rescan_soon(500) } }
    }
    fn schedule(self: &Arc<Self>, rel: String) {
        *self.revisions.lock().unwrap().entry(rel.clone()).or_default() += 1; let at = Instant::now(); self.pending.lock().unwrap().insert(rel.clone(), at);
        let me = self.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); if me.pending.lock().unwrap().get(&rel) != Some(&at) { return } me.pending.lock().unwrap().remove(&rel); me.process(&rel, false); });
    }
    fn rescan_soon(self: &Arc<Self>, ms: u64) { let at = Instant::now(); self.pending.lock().unwrap().insert("\u{0}rescan".into(), at); let me = self.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(ms)); if me.pending.lock().unwrap().get("\u{0}rescan") != Some(&at) { return } me.scan(); }); }
    /// Files saved a moment ago are read now, so an answer never lags behind an edit.
    fn catch_up(&self) { let now: Vec<String> = { let mut p = self.pending.lock().unwrap(); let k: Vec<String> = p.keys().filter(|k| !k.starts_with('\u{0}')).take(200).cloned().collect(); for x in &k { p.remove(x); } k }; for rel in now { self.process(&rel, false); } }
    fn defs(&self, sql: &str, p: &[&dyn rusqlite::ToSql]) -> Vec<Def> { let db = self.db.lock().unwrap(); db.prepare(&format!("SELECT path,name,kind,start_line,end_line,signature,parent FROM symbols {sql}")).and_then(|mut st| st.query_map(p, |r| Ok(Def { path: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, start: r.get(3)?, end: r.get(4)?, sig: r.get(5)?, parent: r.get(6)? }))?.collect()).unwrap_or_default() }
    /// Definitions of a name: the same name first, then names that start with it, then names that hold it. `Engine::watch` and `Engine.watch` ask for one owner.
    fn named(&self, q: &str, exact: bool) -> Vec<Def> {
        let q = bare(q); let (owner, name) = q.rsplit_once("::").or_else(|| q.rsplit_once(':').filter(|(f, _)| f.contains('.'))).or_else(|| q.rsplit_once('.')).unwrap_or(("", q)); let owner = owner.rsplit([':', '.']).next().unwrap_or(""); if !is_name(name) { return vec![] }
        let like = name.replace('_', "\\_"); let (pre, any) = (format!("{like}%"), format!("%{like}%")); let pat = if exact { &like } else { &any };
        let found = self.defs("WHERE name LIKE ?1 ESCAPE '\\' AND (?4='' OR parent LIKE ?4) ORDER BY CASE WHEN name=?2 THEN 0 WHEN lower(name)=lower(?2) THEN 1 WHEN name LIKE ?3 ESCAPE '\\' THEN 2 ELSE 3 END, path, start_line LIMIT 200", &[pat, &name, &pre, &owner]);
        if !found.is_empty() || owner.is_empty() { return found }
        // `js::compare` or `src/js.rs:compare`: the file it is in, instead of the type it belongs to.
        let at = q[..q.len() - name.len()].trim_end_matches([':', '.']).replace("::", "/").replace('\\', "/").to_lowercase(); let at = at.trim_start_matches("crate/").trim_start_matches("super/"); if at.is_empty() { return found }
        self.defs("WHERE name=?1 ORDER BY path, start_line", &[&name]).into_iter().filter(|d| { let p = format!("/{}", d.path.to_lowercase()); let bare = p.rsplit_once('.').map_or(p.as_str(), |x| x.0); [p.as_str(), bare, bare.trim_end_matches("/mod")].iter().any(|x| x.ends_with(&format!("/{at}"))) }).collect()
    }
    /// Every file a text search may read; the walk is kept a few seconds because searches come in rows.
    fn texts(&self) -> Arc<Vec<String>> {
        if let Some((t, l)) = &*self.texts.lock().unwrap() && t.elapsed() < Duration::from_secs(5) { return l.clone() }
        let mut l: Vec<String> = self.walk_tree().into_iter().filter(|r| { let e = ext_of(r); let n = r.rsplit('/').next().unwrap_or("").to_lowercase(); !matches!(e.as_str(), ".png" | ".jpg" | ".jpeg" | ".gif" | ".webp" | ".ico" | ".mp4" | ".mp3" | ".wav" | ".ogg" | ".woff" | ".woff2" | ".ttf" | ".otf" | ".exe" | ".dll" | ".zip" | ".pdf" | ".glb" | ".fbx" | ".uasset" | ".umap" | ".lock" | ".map" | ".sqlite") && n != "package-lock.json" && n != "go.sum" && !n.ends_with(".min.js") && !self.ignored(r) }).collect();
        l.sort_by_key(|r| (language(&ext_of(r)).is_none(), r.clone())); let l = Arc::new(l); *self.texts.lock().unwrap() = Some((Instant::now(), l.clone())); l
    }
    /// Lines that match, read from the files as they are now: for each pattern (file number, line, text).
    fn lines(&self, res: &[regex::Regex], within: &str) -> (Arc<Vec<String>>, Vec<Vec<(usize, i64, String)>>) {
        let files = self.texts(); let next = std::sync::atomic::AtomicUsize::new(0); let found = Mutex::new(vec![vec![]; res.len()]); let within = within.replace('\\', "/").to_lowercase();
        std::thread::scope(|sc| for _ in 0..8 { sc.spawn(|| loop {
            let i = next.fetch_add(1, Ordering::Relaxed); let Some(rel) = files.get(i) else { return }; if !rel.to_lowercase().contains(&within) { continue } let f = self.root.join(rel);
            if fs::metadata(&f).map(|m| m.len() > 1024 * 1024).unwrap_or(true) { continue } let Ok(c) = fs::read_to_string(&f) else { continue }; if c.contains('\0') { continue }
            for (k, re) in res.iter().enumerate() {
                let (mut hits, mut line, mut seen, mut last) = (vec![], 1i64, 0usize, 0i64);
                for m in re.find_iter(&c) { line += c.as_bytes()[seen..m.start()].iter().filter(|b| **b == b'\n').count() as i64; seen = m.start(); if line == last { continue } last = line;
                    let from = c[..m.start()].rfind('\n').map_or(0, |x| x + 1); let to = c[m.start()..].find('\n').map_or(c.len(), |x| m.start() + x); hits.push((i, line, around(&c[from..to], m.start() - from))); }
                if !hits.is_empty() { found.lock().unwrap()[k].extend(hits); }
            }
        }); });
        let mut found = found.into_inner().unwrap(); for f in &mut found { f.sort_by_key(|h| (h.0, h.1)); } (files, found)
    }
    /// The answer to a search, and how many of the terms were found.
    fn search(&self, terms: &[String], within: &str) -> (String, usize) {
        self.catch_up(); let low = within.replace('\\', "/").to_lowercase(); let few = if terms.len() > 3 { 5 } else { 10 };
        let defs: Vec<Vec<Def>> = terms.iter().map(|t| self.named(t, false).into_iter().filter(|d| d.path.to_lowercase().contains(&low)).collect()).collect();
        let same = |t: &str, d: &Def| { let n = bare(t); d.name.eq_ignore_ascii_case(n.rsplit([':', '.']).next().unwrap_or(n)) };
        let res: Vec<regex::Regex> = terms.iter().zip(&defs).map(|(t, d)| {
            let known = d.iter().any(|d| same(t, d)); let q = if known { bare(t).rsplit([':', '.']).next().unwrap_or(t) } else { t.as_str() };
            let small = if q.chars().any(char::is_uppercase) { "" } else { "(?i)" }; let plain = format!("{small}{}", regex::escape(q));
            let pat = if known { format!(r"\b{}\b", regex::escape(q)) } else if q.contains(['\\', '*', '+', '[', '^', '$', '|']) { format!("(?m){small}(?:{q})|{}", regex::escape(q)) } else { plain.clone() };
            regex::Regex::new(&pat).or_else(|_| regex::Regex::new(&plain)).unwrap()
        }).collect();
        let (files, lines) = self.lines(&res, within); let mut out = String::new(); let mut ok = 0;
        for ((t, d), l) in terms.iter().zip(&defs).zip(&lines) {
            if !out.is_empty() { out.push('\n'); } let known = d.iter().any(|d| same(t, d)); let d: Vec<&Def> = d.iter().filter(|d| !known || same(t, d)).collect();
            if d.is_empty() && l.is_empty() { out.push_str(&format!("## {t}: nothing found, in names or in text\n")); continue } ok += 1;
            out.push_str(&format!("## {t}\n")); for x in d.iter().take(few) { out.push_str(&x.line()); out.push('\n'); } if d.len() > few { out.push_str(&format!("… {} more definitions; narrow it with --in <part of a path>\n", d.len() - few)); }
            let starts: HashSet<(&str, i64)> = d.iter().map(|d| (d.path.as_str(), d.start)).collect(); let mut l: Vec<_> = l.iter().filter(|h| !starts.contains(&(files[h.0].as_str(), h.1))).collect(); if l.is_empty() { continue }
            // A common word is used everywhere: the lines in the language it is defined in come first.
            if known { let of: HashSet<String> = d.iter().map(|d| ext_of(&d.path)).collect(); l.sort_by_key(|h| !of.contains(&ext_of(&files[h.0]))); }
            let most = if d.is_empty() || terms.len() <= 3 && l.len() <= ALL { few * 2 } else { few }; let total: HashSet<usize> = l.iter().map(|h| h.0).collect(); out.push_str(&format!("{} in {} lines of {} files:\n", if known { "used" } else { "text" }, l.len(), total.len()));
            let (mut shown, mut per) = (0, HashMap::<usize, usize>::new()); for h in &l { if shown == most { break } let n = per.entry(h.0).or_default(); *n += 1; if *n > 3 && total.len() > 1 && l.len() > most { continue } shown += 1; out.push_str(&format!("{}:{}: {}\n", files[h.0], h.1, h.2)); }
            if l.len() > shown { out.push_str(&format!("… {} more lines\n", l.len() - shown)); }
        }
        (out, ok)
    }
    /// The indexed file an agent means: as written, below the folder it is in, or by the end of its path.
    fn file(&self, q: &str, cwd: &str) -> Result<String, String> {
        let root = js::full(&self.root.to_string_lossy()).replace('\\', "/").to_lowercase(); let q = q.replace('\\', "/"); let abs = js::full(&if Path::new(&q).is_absolute() { q.clone() } else { format!("{cwd}/{q}") }).replace('\\', "/"); let all: Vec<String> = { let db = self.db.lock().unwrap(); db.prepare("SELECT path FROM files ORDER BY path").and_then(|mut st| st.query_map([], |r| r.get(0))?.collect()).unwrap_or_default() };
        for w in [abs.to_lowercase().strip_prefix(&format!("{root}/")).unwrap_or("").to_string(), q.trim_start_matches("./").to_lowercase()] { if let Some(p) = all.iter().find(|p| p.to_lowercase() == w) { return Ok(p.clone()) } }
        let tail = format!("/{}", q.trim_start_matches("./").to_lowercase()); let m: Vec<&String> = all.iter().filter(|p| p.to_lowercase().ends_with(&tail)).collect();
        match m.len() { 1 => Ok(m[0].clone()), 0 => Err(format!("{q} is not in the index (only source files up to 1 MB are).\n")), _ => Err(format!("Several files end with {q}:\n{}\n", m.iter().take(20).map(|s| s.as_str()).collect::<Vec<_>>().join("\n"))) }
    }
    fn outline(&self, q: &str, cwd: &str) -> (String, usize) {
        self.catch_up(); let rel = match self.file(q, cwd) { Ok(r) => r, Err(e) => return (e, 0) }; self.process(&rel, false); let d = self.defs("WHERE path=? ORDER BY start_line, rowid", &[&rel]); let mut out = format!("## {rel}: {} definitions\n", d.len());
        for (i, x) in d.iter().enumerate() { if out.len() > 24000 { out.push_str(&format!("… {} more; use dispatch index search <name> --in {rel}\n", d.len() - i)); break } out.push_str(&format!("{}{}  {}{}  {}\n", x.start, if x.end > x.start { format!("-{}", x.end) } else { String::new() }, x.kind, if x.parent.is_empty() { String::new() } else { format!(" (in {})", x.parent) }, js::cut(&x.sig, 110))); }
        (out, 1)
    }
    fn show(&self, terms: &[String], within: &str) -> (String, usize) {
        self.catch_up(); let mut out = String::new(); let mut ok = 0; let low = within.replace('\\', "/").to_lowercase();
        for t in terms { let d: Vec<Def> = self.named(t, true).into_iter().filter(|d| d.path.to_lowercase().contains(&low)).collect(); if d.is_empty() { out.push_str(&format!("## {t}: no definition with this name; try dispatch index search {t}\n")); continue } ok += 1;
            for x in d.iter().take(3) { let c = fs::read_to_string(self.root.join(&x.path)).unwrap_or_default(); let body: Vec<&str> = c.lines().skip(x.start as usize - 1).take((x.end - x.start + 1) as usize).collect(); out.push_str(&format!("## {}:{}-{}\n", x.path, x.start, x.end));
                let mut used = 0; for (i, l) in body.iter().enumerate() { if used > 10000 { out.push_str(&format!("… {} more lines, from line {}\n", body.len() - i, x.start + i as i64)); break } let l2 = js::cut(l, 4000); used += l2.len(); out.push_str(&format!("{}\t{l2}{}\n", x.start + i as i64, if l2.len() < l.len() { "…" } else { "" })); } }
            if d.len() > 3 { out.push_str("Also defined at:\n"); for x in d.iter().skip(3).take(10) { out.push_str(&x.line()); out.push('\n'); } } }
        (out, ok)
    }
    /// One line for each lookup in .dispatch/index-usage.jsonl, so it can be seen whether agents use the index and what it misses.
    fn note(&self, what: &str, agent: &str, terms: &[String], found: usize, ms: u128) {
        use std::io::Write; let dir = self.root.join(".dispatch"); if !dir.is_dir() { return } let f = dir.join("index-usage.jsonl"); if fs::metadata(&f).is_ok_and(|m| m.len() > 1024 * 1024) { let _ = fs::rename(&f, dir.join("index-usage.old.jsonl")); }
        if let Ok(mut o) = fs::OpenOptions::new().create(true).append(true).open(f) { let _ = writeln!(o, "{}", json!({ "time": js::iso(js::now()), "agent": agent, "what": what, "terms": terms, "found": found, "ms": ms as u64 })); }
    }
    fn answer(&self, req: &httpd::Request) -> httpd::Reply {
        let at = Instant::now(); let get = |k: &str| req.query.get(k).map(|v| js::trim(v).to_string()).unwrap_or_default(); let (cwd, within) = (get("cwd"), get("in"));
        let terms: Vec<String> = get("q").lines().map(|l| js::cut(js::trim(l), 200)).filter(|l| !l.is_empty()).take(12).collect(); if terms.is_empty() { return httpd::json(400, &json!({ "error": "query required" })) }
        let what = req.path.trim_start_matches('/'); let (mut out, found) = match what { "search" => self.search(&terms, &within), "outline" => { let mut o = String::new(); let mut n = 0; for t in &terms { let r = self.outline(t, &cwd); o.push_str(&r.0); n += r.1; } (o, n) } "show" => self.show(&terms, &within), _ => return httpd::json(404, &json!({})) };
        let left = self.left.load(Ordering::Relaxed); if left > 0 { out.push_str(&format!("(The index is still being built, {left} files left: definitions may be missing.)\n")); }
        let root = js::full(&self.root.to_string_lossy()); if !cwd.is_empty() && !js::full(&cwd).eq_ignore_ascii_case(&root) { out.insert_str(0, &format!("(paths are from {root})\n")); }
        self.note(what, &get("agent"), &terms, found, at.elapsed().as_millis()); httpd::Reply::Send(200, "text/plain; charset=utf-8", out.into_bytes())
    }
}
/// Removes the connection files that crashed runs left beside `mine`: nobody listens on their port any more.
fn drop_dead(mine: &Path) {
    let Some(rd) = mine.parent().and_then(|d| fs::read_dir(d).ok()) else { return };
    for f in rd.flatten().map(|e| e.path()).filter(|f| f != mine && f.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n.starts_with("connection-") && n.ends_with(".json") })) {
        let Some(port) = js::read_json(&f).and_then(|v| v["port"].as_u64()).and_then(|p| u16::try_from(p).ok()) else { continue };
        if std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(3)).is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused) { let _ = fs::remove_file(&f); }
    }
}
impl CodeIndex {
    /// Where the index of a project lives. Agents started before it is ready get this folder and find the connection in it.
    pub fn dir(root: &str) -> PathBuf { std::env::temp_dir().join("dispatch-code-index").join(format!("{:x}", Sha256::digest(js::full(root).as_bytes()))) }
    /// Starts indexing `root`; `indexing` is the user's skip/keep setting.
    pub fn start(root: &str, indexing: &Value) -> anyhow::Result<Self> {
        let dir = Self::dir(root); fs::create_dir_all(&dir)?;
        let info = dir.join(format!("connection-{}.json", js::uuid())); let db = Connection::open(dir.join(format!("symbols-v{VERSION}.sqlite")))?; for old in ["symbols.sqlite", "symbols.sqlite-wal", "symbols.sqlite-shm", "symbols-v2.sqlite", "symbols-v2.sqlite-wal", "symbols-v2.sqlite-shm"] { let _ = fs::remove_file(dir.join(old)); }
        db.execute_batch("PRAGMA busy_timeout=5000; PRAGMA journal_mode=WAL; CREATE TABLE IF NOT EXISTS files(path TEXT PRIMARY KEY, hash TEXT NOT NULL, mtime_ms REAL, size INTEGER); CREATE TABLE IF NOT EXISTS symbols(path TEXT NOT NULL, name TEXT NOT NULL, kind TEXT NOT NULL, start_line INTEGER NOT NULL, end_line INTEGER NOT NULL, signature TEXT NOT NULL, parent TEXT NOT NULL); CREATE INDEX IF NOT EXISTS symbols_name ON symbols(name); CREATE INDEX IF NOT EXISTS symbols_path ON symbols(path);")?;
        let inner = Arc::new(Inner { root: PathBuf::from(root), db: Mutex::new(db), skipper: Mutex::new(Skipper::new(Path::new(root), indexing)), closed: Default::default(), era: Default::default(), revisions: Default::default(), pending: Default::default(), burst: Mutex::new((Instant::now(), 0)), left: AtomicU64::new(1), texts: Default::default() });
        let token = js::hex(24); let (me, t2) = (Arc::downgrade(&inner), token.clone()); // weak: the server outlives a closed index and must not keep its database open
        let port = httpd::serve("127.0.0.1:0", 4096, Arc::new(move |req: httpd::Request, _s: &mut std::net::TcpStream| {
            if req.header("authorization") != format!("Bearer {t2}") { return httpd::json(401, &json!({})) }
            if req.method != "GET" { return httpd::json(404, &json!({})) }
            match me.upgrade() { Some(me) => me.answer(&req), None => httpd::json(503, &json!({ "error": "closed" })) }
        }))?;
        fs::write(&info, json!({ "port": port, "token": token }).to_string())?;
        let mine = info.clone(); std::thread::spawn(move || drop_dead(&mine));
        let me = inner.clone(); let watch = notify::recommended_watcher(move |r: notify::Result<notify::Event>| { if let Ok(ev) = r { for p in &ev.paths { me.heard(p, &ev.kind); } } }).ok();
        let watch = watch.and_then(|mut w| w.watch(Path::new(root), RecursiveMode::Recursive).ok().map(|_| w));
        let me = inner.clone(); std::thread::Builder::new().name("code-index".into()).spawn(move || me.scan())?;
        Ok(Self { inner, info, _watch: Mutex::new(watch) })
    }
    pub fn close(&self) { self.inner.closed.store(true, Ordering::Relaxed); self._watch.lock().unwrap().take(); let _ = fs::remove_file(&self.info); }
}
impl Drop for CodeIndex { fn drop(&mut self) { self.close(); } }

#[cfg(test)] mod tests {
    use super::*;
    fn names(ext: &str, code: &str) -> Vec<String> { symbols(code, language(ext).unwrap().1).into_iter().map(|s| format!("{} {}{}", s.kind, if s.parent.is_empty() { String::new() } else { format!("{}.", s.parent) }, s.name)).collect() }
    #[test] fn every_language_gives_its_names() {
        assert_eq!(names(".rs", "const A: u8 = 1; pub struct S; enum E { X } type T = u8; trait R { fn r(); } impl<T> S<T> { pub fn go(&self) { let x = 1; } } fn free() {}"), ["const A", "struct S", "enum E", "type T", "interface R", "method R.r", "method S.go", "function free"]);
        assert_eq!(names(".go", "package a\nconst C = 1\nvar V = 2\ntype S struct{}\nfunc (s *S) Go() { var x = 1; _ = x }\nfunc F() {}"), ["const C", "const V", "type S", "method S.Go", "function F"]);
        assert_eq!(names(".tsx", "export const NAV = [1]; export const Row = () => { const inner = 2; return <a/> }; class K { m() {} } enum E { A } type T = 1; function f() {}"), ["const NAV", "function Row", "class K", "method K.m", "enum E", "type T", "function f"]);
        assert_eq!(names(".py", "LIMIT = 3\nclass K:\n  def m(self):\n    x = 1\ndef f(): pass"), ["const LIMIT", "class K", "method K.m", "function f"]);
        assert_eq!(names(".c", "struct P { int x; }; struct P *make(int a) { return 0; }"), ["struct P", "function make"]);
        assert_eq!(names(".java", "class K { K() {} void m() {} enum E { A } }"), ["class K", "method K.K", "method K.m", "enum K.E"]);
    }
    #[test] fn a_search_finds_names_uses_text_and_fresh_edits() {
        let d = std::env::temp_dir().join(format!("dispatch-index-test-{}", js::uuid())); fs::create_dir_all(d.join("src")).unwrap();
        fs::write(d.join("src/a.rs"), "pub fn open_door() {}\nstruct Door;\nimpl Door { fn knock(&self) { open_door(); } }\n").unwrap(); fs::write(d.join("notes.md"), format!("{}ğüş the blue key{}\n", "ş".repeat(500), "x".repeat(500))).unwrap();
        let ix = CodeIndex::start(&d.to_string_lossy(), &json!({})).unwrap(); let me = &ix.inner; for _ in 0..200 { if me.left.load(Ordering::Relaxed) == 0 { break } std::thread::sleep(Duration::from_millis(25)); }
        let ask = |t: &[&str]| me.search(&t.iter().map(|s| s.to_string()).collect::<Vec<_>>(), "").0;
        let r = ask(&["fn open_door", "Door::knock", "blue key", "no_such_thing"]); assert!(r.contains("src/a.rs:1  function") && r.contains("used in 1 lines of 1 files") && r.contains("src/a.rs:3  method (in Door)"), "{r}");
        assert!(r.contains("notes.md:1: …") && r.contains("no_such_thing: nothing found") && r.len() < 1500, "{r}");
        fs::write(d.join("src/a.rs"), "pub fn close_door() {\n  1;\n}\n").unwrap(); me.process("src/a.rs", false); assert!(ask(&["open_door"]).contains("nothing found"));
        assert!(me.show(&["close_door".into()], "").0.contains("2\t  1;")); assert!(me.outline("a.rs", "").0.contains("1-3  function"));
        drop(ix); let _ = fs::remove_dir_all(&d); let _ = fs::remove_dir_all(CodeIndex::dir(&d.to_string_lossy()));
    }

    // ── A project of its own for each test ──
    struct Project { dir: PathBuf, ix: Option<CodeIndex> }
    impl Project {
        fn new(files: &[(&str, &str)]) -> Self { let dir = std::env::temp_dir().join(format!("dispatch-index-test-{}", js::uuid())); fs::create_dir_all(&dir).unwrap(); let mut p = Self { dir, ix: None }; for (f, t) in files { p.write(f, t); } p.start(json!({})); p }
        fn write(&self, f: &str, t: &str) { let f = self.dir.join(f); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, t).unwrap(); }
        fn start(&mut self, set: Value) { self.ix = None; self.ix = Some(CodeIndex::start(&self.dir.to_string_lossy(), &set).unwrap()); assert!(self.until(|p| p.me().left.load(Ordering::Relaxed) == 0), "the first scan never ended"); }
        fn me(&self) -> &Arc<Inner> { &self.ix.as_ref().unwrap().inner }
        fn until(&self, ok: impl Fn(&Self) -> bool) -> bool { for _ in 0..400 { if ok(self) { return true } std::thread::sleep(Duration::from_millis(25)); } false }
        fn ask(&self, t: &[&str]) -> String { self.ask_in(t, "") }
        fn ask_in(&self, t: &[&str], within: &str) -> String { *self.me().texts.lock().unwrap() = None; self.me().search(&t.iter().map(|s| s.to_string()).collect::<Vec<_>>(), within).0 }
        fn has(&self, n: &str) -> bool { !self.me().named(n, true).is_empty() }
        fn get(&self, token: Option<&str>, path: &str) -> String {
            use std::io::{Read, Write}; let c: Value = serde_json::from_str(&fs::read_to_string(&self.ix.as_ref().unwrap().info).unwrap()).unwrap(); let mut s = std::net::TcpStream::connect(("127.0.0.1", c["port"].as_u64().unwrap() as u16)).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n", token.unwrap_or(c["token"].as_str().unwrap())).unwrap(); let mut b = vec![]; let _ = s.read_to_end(&mut b); String::from_utf8_lossy(&b).into_owned()
        }
    }
    impl Drop for Project { fn drop(&mut self) { self.ix = None; let _ = fs::remove_dir_all(CodeIndex::dir(&self.dir.to_string_lossy())); let _ = fs::remove_dir_all(&self.dir); } }

    #[test] fn the_other_languages_too() {
        assert_eq!(names(".cpp", "class K { public: void m() { } int x; }; int K::out(int a) { return a; } enum class E { A };"), ["class K", "method K.m", "function K::out", "enum E"]);
        assert_eq!(names(".cs", "class K { K() {} void M() {} } struct P {} interface I {} enum E { A } record R(int X);"), ["class K", "method K.K", "method K.M", "struct P", "interface I", "enum E", "class R"]);
        assert_eq!(names(".js", "function* gen() {} const a = function() {}; var top = 1; module.exports = { b() {} };"), ["function gen", "function a", "const top", "method b"]);
        assert_eq!(names(".rs", "macro_rules! mac { () => {} } static S: u8 = 0; union U { a: u8 } mod m { pub async fn deep() {} } impl std::fmt::Display for Kit { fn fmt(&self) {} } #[cfg(test)] mod tests { #[test] fn checks() {} }"), ["macro mac", "const S", "struct U", "function deep", "method Kit.fmt", "function checks"]);
    }
    #[test] fn a_very_deep_file_does_not_overflow() {
        let deep = format!("fn before() {{}} fn a() {{ {}1{}; }} fn after() {{}}", "(".repeat(20000), ")".repeat(20000));
        // The same small stack the scan threads would run out of first.
        let n = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || names(".rs", &deep)).unwrap().join().unwrap(); assert!(n.contains(&"function before".to_string()), "{n:?}");
    }
    #[test] fn a_start_clears_dead_connections_and_leaves_living_ones() {
        let mut p = Project::new(&[("a.rs", "fn one() {}")]); let d = CodeIndex::dir(&p.dir.to_string_lossy()); let port = |l: &std::net::TcpListener| l.local_addr().unwrap().port();
        let alive = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let gone = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); port(&l) };
        for (n, t) in [("connection-dead.json", json!({ "port": gone, "token": "x" }).to_string()), ("connection-alive.json", json!({ "port": port(&alive), "token": "x" }).to_string()), ("connection-half.json", "{\"po".into())] { fs::write(d.join(n), t).unwrap(); }
        p.start(json!({})); assert!(p.until(|_| !d.join("connection-dead.json").exists())); assert!(d.join("connection-alive.json").exists() && d.join("connection-half.json").exists() && p.has("one"));
    }
    #[test] fn a_name_can_be_given_with_its_file() {
        let p = Project::new(&[("src/js.rs", "pub fn cut() {}\n"), ("src/ui/mod.rs", "pub fn cut() {}\n")]); let at = |q: &str| p.me().named(q, true).into_iter().map(|d| d.path).collect::<Vec<_>>();
        for q in ["js::cut", "crate::js::cut", "src/js.rs:cut", "js.rs::cut", "src\\js.rs:cut"] { assert_eq!(at(q), ["src/js.rs"], "{q}"); } assert_eq!(at("ui::cut"), ["src/ui/mod.rs"]); assert!(at("s::cut").is_empty()); assert_eq!(at("cut").len(), 2);
    }
    #[test] fn a_helper_inside_a_method_is_a_function() { assert_eq!(names(".rs", "impl K { fn all(&self) { fn go() {} go() } fn b() {} }"), ["method K.all", "function go", "method K.b"]); assert_eq!(names(".ts", "class K { m() { function h() {} } n() {} }"), ["class K", "method K.m", "function h", "method K.n"]); }
    #[test] fn broken_code_still_gives_names() { let n = names(".rs", "fn good() {} fn bad( { let = ; fn later() {}"); assert!(n.contains(&"function good".to_string()), "{n:?}"); assert!(names(".ts", "").is_empty()); }
    #[test] fn exact_names_come_first_and_uses_are_whole_words() {
        let p = Project::new(&[("a.rs", "fn run_all() {}\nfn rerun() {}\n"), ("z.rs", "fn run() {}\nfn x() { run(); }\nfn y() { rerun(); }\n")]); let r = p.ask(&["run"]);
        assert!(r.contains("z.rs:1  function  fn run()") && r.contains("used in 1 lines of 1 files") && !r.contains("run_all") && !r.contains("rerun"), "{r}");
        let r = p.ask(&["run_"]); assert!(r.contains("run_all") && !r.contains("rerun"), "an underscore is a letter, not a wildcard: {r}");
    }
    #[test] fn uses_in_the_same_language_come_first() { let p = Project::new(&[("a.ts", "const x = 1; watch(x);\n"), ("z.rs", "fn watch() {}\nfn y() { watch(); }\n")]); let r = p.ask(&["watch"]); assert!(r.find("z.rs:2:").unwrap() < r.find("a.ts:1:").unwrap(), "{r}"); }
    #[test] fn a_closed_index_lets_go_of_its_database() { let mut p = Project::new(&[("a.rs", "fn one() {}")]); let w = Arc::downgrade(p.me()); p.ix = None; assert!(p.until(|_| w.upgrade().is_none())); assert!(p.until(|p| { let d = CodeIndex::dir(&p.dir.to_string_lossy()); let _ = fs::remove_dir_all(&d); !d.exists() }), "the database is still open"); }
    #[test] fn a_short_list_of_uses_is_whole() {
        let uses = |n: usize| (0..n).map(|i| format!("fn u{i}() {{ target(); }}\n")).collect::<String>(); let p = Project::new(&[("a.rs", "struct K;\nimpl K { fn target() {} }\n"), ("b.rs", &uses(17)), ("c.rs", "fn c() { target(); }\n")]);
        let r = p.ask(&["target"]); assert!(r.contains("used in 18 lines of 2 files") && r.contains("b.rs:17:") && r.contains("c.rs:1:") && !r.contains("more lines"), "{r}");
        p.write("b.rs", &uses(40)); assert!(p.until(|p| p.has("u39"))); let r = p.ask(&["target"]); assert!(r.contains("more lines") && r.lines().count() < 16, "{r}");
    }
    #[test] fn grep_habits_work() {
        let p = Project::new(&[("a.ts", "export function openTab(id: string) {}\nconst label = 'save (all) files?';\nlet x1 = 5, x22 = 6;\n")]);
        assert!(p.ask(&["export function openTab"]).contains("a.ts:1")); assert!(p.ask(&["OPENTAB"]).contains("a.ts:1")); assert!(p.ask(&["(all) files?"]).contains("a.ts:2"), "taken as plain text");
        assert!(p.ask(&["x\\d+ = 6"]).contains("a.ts:3"), "a pattern"); assert!(p.ask(&["[unclosed"]).contains("nothing found"), "a broken pattern is no crash"); assert!(p.ask(&["%", "_", "''; DROP TABLE symbols"]).contains("nothing found")); assert!(p.has("openTab"));
    }
    #[test] fn answers_stay_short_however_big_the_project_is() {
        let many: String = (0..3000).map(|i| format!("fn f{i}() {{ target(); }}\n")).collect(); let wide = format!("const W: &str = \"{} target {}\";\n", "ğ".repeat(90000), "ş".repeat(90000)); let p = Project::new(&[("many.rs", &many), ("wide.rs", &wide), ("def.rs", "fn target() {}\n")]);
        let r = p.ask(&["target"]); assert!(r.len() < 3000 && r.contains("def.rs:1") && r.contains("more lines") && r.contains("wide.rs:1: …"), "{} {r}", r.len()); let o = p.me().outline("many.rs", "").0; assert!(o.len() < 26000 && o.contains("more; use dispatch index search"), "{}", o.len());
        let s = p.me().show(&["W".into()], "").0; assert!(s.len() < 12000, "{}", s.len());
    }
    #[test] fn left_out_folders_and_files_never_show() {
        let p = Project::new(&[(".gitignore", "secret/\n*.gen.ts\n"), ("secret/k.ts", "function hiddenOne() {}"), ("a.gen.ts", "function hiddenOne() {}"), ("node_modules/x/i.js", "function hiddenOne() {}"), (".git/x.js", "function hiddenOne() {}"), (".dispatch/n.md", "hiddenOne"), ("src/a.ts", "function seen() {}")]);
        assert!(p.ask(&["hiddenOne"]).contains("nothing found"), "{}", p.ask(&["hiddenOne"])); assert!(p.has("seen")); p.write("big.ts", &format!("function tooBig() {{}}\n//{}", "x".repeat(1100000))); p.write("bin.ts", "function bin\0ary() {}"); assert!(p.ask(&["tooBig", "bin"]).matches("nothing found").count() == 2);
    }
    #[test] fn edits_new_files_renames_and_deletes_are_followed() {
        let p = Project::new(&[("a.rs", "fn one() {}\n")]);
        p.write("a.rs", "fn two() {}\n"); assert!(p.until(|p| p.has("two") && !p.has("one")), "an edit"); p.write("deep/er/b.rs", "fn three() {}\n"); assert!(p.until(|p| p.has("three")), "a new folder");
        fs::rename(p.dir.join("deep"), p.dir.join("moved")).unwrap(); assert!(p.until(|p| p.ask(&["three"]).contains("moved/er/b.rs:1  function") && !p.ask(&["three"]).contains("deep/")), "a folder moved: {}", p.ask(&["three"]));
        fs::remove_dir_all(p.dir.join("moved")).unwrap(); assert!(p.until(|p| !p.has("three")), "a folder deleted"); p.write(".gitignore", "a.rs\n"); assert!(p.until(|p| !p.has("two")), "ignored later on");
    }
    #[test] fn changes_made_while_closed_are_seen_at_the_next_start() {
        let mut p = Project::new(&[("a.rs", "fn one() {}\n"), ("b.rs", "fn gone() {}\n"), ("c.rs", "fn stays() {}\n")]); let first = p.ix.as_ref().unwrap().info.clone(); p.ix = None; assert!(!first.exists(), "no connection file is left behind");
        p.write("a.rs", "fn other() {}\n"); fs::remove_file(p.dir.join("b.rs")).unwrap(); p.start(json!({})); assert!(p.has("other") && !p.has("one") && !p.has("gone") && p.has("stays")); p.start(json!({ "skip": ["c.rs"], "keep": [] })); assert!(p.has("other"));
    }
    #[test] fn a_file_is_found_the_way_an_agent_names_it() {
        let p = Project::new(&[("src/ui/tab.rs", "struct T;\nimpl T {\n  fn a() {}\n}\n"), ("src/x/mod.rs", "fn m() {}"), ("src/y/mod.rs", "fn n() {}")]); let root = p.dir.to_string_lossy().into_owned(); let o = |q: &str, cwd: &str| p.me().outline(q, cwd).0;
        for (q, cwd) in [("src/ui/tab.rs", ""), ("src\\ui\\tab.rs", ""), ("./tab.rs", ""), ("tab.rs", "/nowhere"), ("../ui/tab.rs", &format!("{root}/src/x")), (&format!("{root}/src/ui/tab.rs"), "")] { let r = o(q, cwd); assert!(r.starts_with("## src/ui/tab.rs: 2 definitions") && r.contains("3  method (in T)"), "{q} {cwd}: {r}"); }
        assert!(o("mod.rs", "").contains("Several files")); assert!(o("mod.rs", &format!("{root}/src/y")).starts_with("## src/y/mod.rs")); assert!(o("../../Windows/win.ini", &root).contains("not in the index"));
        let s = p.me().show(&["T::a".into(), "nope".into()], "").0; assert!(s.contains("3\t  fn a() {}") && s.contains("nope: no definition"), "{s}"); assert!(p.ask_in(&["m", "n"], "src\\y").contains("src/y/mod.rs:1") && !p.ask_in(&["m"], "src/y").contains("src/x"));
    }
    #[test] fn the_server_asks_for_its_key_and_writes_down_what_was_asked() {
        let p = Project::new(&[("a.rs", "fn one() {}\n")]); fs::create_dir_all(p.dir.join(".dispatch")).unwrap();
        assert!(p.get(Some("wrong"), "/search?q=one").starts_with("HTTP/1.1 401")); assert!(p.get(None, "/search?q=").starts_with("HTTP/1.1 400")); assert!(p.get(None, "/other?q=one").starts_with("HTTP/1.1 404"));
        let r = p.get(None, "/search?q=one%0Atwo+words&agent=scout&cwd=C%3A%2Felsewhere"); assert!(r.contains("a.rs:1  function  fn one()") && r.contains("## two words: nothing found") && r.contains("(paths are from "), "{r}");
        let log = fs::read_to_string(p.dir.join(".dispatch/index-usage.jsonl")).unwrap(); let l: Value = serde_json::from_str(log.trim()).unwrap(); assert_eq!((l["agent"].as_str(), l["what"].as_str(), l["found"].as_i64(), l["terms"].as_array().unwrap().len()), (Some("scout"), Some("search"), Some(1), 2));
    }
    #[test] fn many_agents_can_ask_while_files_change() {
        let files: Vec<(String, String)> = (0..150).map(|i| (format!("s/f{i}.rs"), format!("fn name_{i}() {{ shared(); }}\n"))).collect(); let p = Project::new(&files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect::<Vec<_>>());
        std::thread::scope(|s| { for t in 0..8 { let p = &p; s.spawn(move || for i in 0..15 { let r = p.get(None, &format!("/search?q=name_{}%0Ashared", t * 15 + i)); assert!(r.starts_with("HTTP/1.1 200") && r.contains("used in") || r.contains("text in"), "{r}"); }); } let p = &p; s.spawn(move || for i in 0..60 { p.write(&format!("s/new{i}.rs"), &format!("fn fresh_{i}() {{}}\n")); }); });
        assert!(p.until(|p| p.has("fresh_0") && p.has("fresh_59")));
    }
    /// The real thing: INDEX_ROOT=<project> cargo test real_project -- --ignored --nocapture. INDEX_SERVE=<seconds> keeps it open for the CLI.
    #[test] #[ignore = "reads a real project"] fn real_project() {
        let root = std::env::var("INDEX_ROOT").unwrap(); let at = Instant::now(); let ix = CodeIndex::start(&root, &json!({})).unwrap(); while ix.inner.left.load(Ordering::Relaxed) > 0 { std::thread::sleep(Duration::from_millis(20)); } println!("first scan {:?}", at.elapsed());
        // Every `fn name` at the start of a line has to be known at that very line.
        let re = regex::Regex::new(r"(?m)^[ \t]*(?:pub(?:\([a-z]+\))? )?(?:async )?fn (\w+)").unwrap(); let (mut all, mut lost) = (0, vec![]);
        for f in ix.inner.walk_tree().iter().filter(|f| f.ends_with(".rs") && !ix.inner.ignored(f)) { let Ok(c) = fs::read_to_string(ix.inner.root.join(f)) else { continue }; if c.len() > 1024 * 1024 { continue } for m in re.captures_iter(&c) { all += 1; let line = c[..m.get(1).unwrap().start()].matches('\n').count() as i64 + 1; if !ix.inner.named(&m[1], true).iter().any(|d| d.path == *f && d.start <= line && line <= d.end) { lost.push(format!("{f}:{line} {}", &m[1])); } } }
        println!("rust functions {all}, not found {}: {:?}", lost.len(), &lost[..lost.len().min(15)]); println!("connection {}", ix.info.display());
        if let Some(n) = std::env::var("INDEX_SERVE").ok().and_then(|n| n.parse().ok()) { std::thread::sleep(Duration::from_secs(n)); } assert!(all == 0 || lost.len() * 100 < all, "more than 1% missing");
    }
}
