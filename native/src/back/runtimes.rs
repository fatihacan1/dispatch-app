//! What the CLIs and tools need and a new computer does not have: Node, Git and Python. Windows only (a Mac brings Git and Python, and has
//! Homebrew). They go into Dispatch's own folder, checked against the checksums of their makers, and never ask for administrator rights.
use super::providers::tools_home;
use std::path::PathBuf;

fn q(s: &str) -> String { s.replace('\'', "''") }
pub fn node_dir() -> PathBuf { tools_home().join("node") }
pub fn git_dir() -> PathBuf { tools_home().join("git").join("cmd") }
/// Where Codex' own installer puts its program.
pub fn codex_dir() -> PathBuf { local().join("Programs").join("OpenAI").join("Codex").join("bin") }
fn local() -> PathBuf { std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default() }
/// Folders programs are installed to that may not be on the PATH yet.
pub fn usual_dirs() -> Vec<PathBuf> {
    let at = |k: &str, rest: &str| std::env::var_os(k).map(|d| PathBuf::from(d).join(rest));
    [Some(codex_dir()), at("LOCALAPPDATA", "agy\\bin"), at("USERPROFILE", ".local\\bin"), at("APPDATA", "npm"), Some(node_dir()), Some(git_dir())].into_iter().flatten().collect()
}

/// `now` with everything of `more` that is not in it yet, at the end.
fn joined(now: &str, more: impl IntoIterator<Item = String>) -> String {
    let same = |d: &str| d.trim().trim_end_matches('\\').to_lowercase(); let mut l: Vec<String> = now.split(';').filter(|d| !d.trim().is_empty()).map(String::from).collect();
    for d in more { if !d.trim().is_empty() && !l.iter().any(|x| same(x) == same(&d)) { l.push(d); } } l.join(";")
}
/// A program that was just installed is on the PATH of Windows, but not on ours: that one was read when Dispatch started. Agents get ours.
#[cfg(windows)]
pub fn refresh_path() {
    use windows::{Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW}, core::HSTRING};
    // RegGetValueW fills in %USERPROFILE% and the like by itself.
    let read = |root: HKEY, key: &str| -> String { let (k, v) = (HSTRING::from(key), HSTRING::from("Path")); let mut size = 0u32; let kinds = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
        unsafe { if RegGetValueW(root, &k, &v, kinds, None, None, Some(&mut size)).is_err() { return String::new() } let mut b = vec![0u16; size as usize / 2 + 1]; size = (b.len() * 2) as u32; if RegGetValueW(root, &k, &v, kinds, None, Some(b.as_mut_ptr().cast()), Some(&mut size)).is_err() { return String::new() } String::from_utf16_lossy(&b).split('\0').next().unwrap_or("").to_string() } };
    let all = [read(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"), read(HKEY_CURRENT_USER, "Environment")].join(";");
    let now = std::env::var("PATH").unwrap_or_default(); let own = usual_dirs().into_iter().filter(|d| d.is_dir()).map(|d| d.to_string_lossy().into_owned());
    let next = joined(&now, all.split(';').map(String::from).chain(own)); if next != now { unsafe { std::env::set_var("PATH", next) } }
}
#[cfg(not(windows))]
pub fn refresh_path() {}

/// The start of every script below. PowerShell 5 draws its download bar so slowly that a download takes ten times as long.
const BEGIN: &str = "$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072
function Get-Checked($url, $file, $want) { Invoke-WebRequest -UseBasicParsing $url -OutFile $file; $s = [IO.File]::OpenRead($file); try { $got = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($s)).Replace('-', '').ToLower() } finally { $s.Dispose() }; if (-not $want -or $got -ne $want.ToLower()) { Remove-Item $file -Force; throw 'The download does not match its checksum and was removed.' } }
function Expand-Into($zip, $to) { $new = \"$to.new\"; if (Test-Path $new) { Remove-Item $new -Recurse -Force }; New-Item -ItemType Directory -Force $new | Out-Null; & \"$env:SystemRoot\\System32\\tar.exe\" -xf $zip -C $new; if ($LASTEXITCODE) { throw 'Unpacking failed.' }; Remove-Item $zip -Force; if (Test-Path $to) { Remove-Item $to -Recurse -Force }; $in = @(Get-ChildItem $new -Force); if ($in.Count -eq 1 -and $in[0].PSIsContainer) { Move-Item $in[0].FullName $to; Remove-Item $new -Recurse -Force } else { Move-Item $new $to } }
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }";

/// Node with npm: the one that is there, or the newest long-term version. `$npm` is npm afterwards.
pub fn need_node() -> String {
    let dir = q(&node_dir().to_string_lossy());
    format!("{BEGIN}
$node = '{dir}'; $npm = (Get-Command npm.cmd -ErrorAction SilentlyContinue | Select-Object -First 1).Source
if (-not $npm -and (Test-Path \"$node\\npm.cmd\")) {{ $npm = \"$node\\npm.cmd\"; $env:Path = \"$node;$env:Path\" }}
if (-not $npm) {{
  $v = ((Invoke-RestMethod -UseBasicParsing https://nodejs.org/dist/index.json) | Where-Object {{ $_.lts }} | Select-Object -First 1).version
  Write-Host \"Node.js is not on this computer. Downloading $v for Dispatch, no administrator rights needed...\"
  $name = \"node-$v-win-$arch.zip\"; $sums = (Invoke-WebRequest -UseBasicParsing \"https://nodejs.org/dist/$v/SHASUMS256.txt\").Content
  $want = [regex]::Match($sums, '([0-9a-f]{{64}})\\s+' + [regex]::Escape($name)).Groups[1].Value
  New-Item -ItemType Directory -Force (Split-Path $node) | Out-Null; $zip = \"$node.zip\"; Get-Checked \"https://nodejs.org/dist/$v/$name\" $zip $want; Expand-Into $zip $node
  $npm = \"$node\\npm.cmd\"; $env:Path = \"$node;$env:Path\"; Write-Host 'Node.js is ready.'
}}")
}
/// Where npm puts programs: its own place if it may write there, else the folder of the user. Node in "Program Files" ended in EPERM.
const NPM_HOME: &str = "$own = \"$env:APPDATA\\npm\"; $to = $own; if (-not $npm.StartsWith($node, [StringComparison]::OrdinalIgnoreCase)) { $p = \"$(& $npm config get prefix)\".Trim(); try { New-Item -ItemType Directory -Force $p | Out-Null; $t = Join-Path $p ('.dispatch-' + [guid]::NewGuid().ToString('N')); [IO.File]::WriteAllText($t, ''); [IO.File]::Delete($t); $to = $p } catch { Write-Host \"npm may not write to $p. Using $own.\" } }; New-Item -ItemType Directory -Force $to | Out-Null";
/// "npm install -g x" of the table of providers, on a computer that may have no Node.
pub fn npm_script(line: &str) -> String {
    let rest = q(line.trim_start_matches("npm").trim()); let words = rest.split_whitespace().map(|w| format!("'{w}'")).collect::<Vec<_>>().join(" ");
    // npm writes its warnings to the error stream; they are no failure.
    format!("{}\n{NPM_HOME}\n$ErrorActionPreference = 'Continue'; & $npm {words} --prefix $to; exit $LASTEXITCODE", need_node())
}
/// Git, for the tools that are cloned.
pub fn need_git() -> String {
    let dir = q(&tools_home().join("git").to_string_lossy());
    format!("$gitDir = '{dir}'; if (-not (Get-Command git.exe -ErrorAction SilentlyContinue)) {{
  if (-not (Test-Path \"$gitDir\\cmd\\git.exe\")) {{
    Write-Host 'Git is not on this computer. Downloading it for Dispatch, no administrator rights needed...'
    $rel = Invoke-RestMethod -UseBasicParsing https://api.github.com/repos/git-for-windows/git/releases/latest; $end = if ($arch -eq 'arm64') {{ 'arm64' }} else {{ '64-bit' }}
    $a = $rel.assets | Where-Object {{ $_.name -match \"^MinGit-[0-9.]+-$end\\.zip$\" }} | Select-Object -First 1; New-Item -ItemType Directory -Force (Split-Path $gitDir) | Out-Null
    Get-Checked $a.browser_download_url \"$gitDir.zip\" (\"$($a.digest)\" -replace '^sha256:', ''); Expand-Into \"$gitDir.zip\" $gitDir; Write-Host 'Git is ready.'
  }}
  $env:Path = \"$gitDir\\cmd;$env:Path\"
}}")
}
/// A Python environment in `venv`: from the Python that is there, or with one that uv fetches. The "python" of a new Windows only opens the Store.
pub fn python_env(venv: &str) -> String {
    let (venv, bin) = (q(venv), q(&tools_home().join("bin").to_string_lossy()));
    format!("{BEGIN}
$venv = '{venv}'; $py = $null
foreach ($c in @(@('py', '-3'), @('python'))) {{ $x = (Get-Command $c[0] -ErrorAction SilentlyContinue | Select-Object -First 1).Source; if (-not $x) {{ continue }}; $rest = @($c | Select-Object -Skip 1); $ErrorActionPreference = 'Continue'; & $x @rest -c 'import sys, venv; sys.exit(sys.version_info < (3, 10))' 2>$null; $ok = $LASTEXITCODE -eq 0; $ErrorActionPreference = 'Stop'; if ($ok) {{ $py = $x; break }} }}
Write-Host 'Creating environment...'
if ($py) {{ & $py @rest -m venv $venv }} else {{
  Write-Host 'Python is not on this computer. Downloading one for Dispatch, no administrator rights needed...'; $uv = '{bin}\\uv.exe'
  if (-not (Test-Path $uv)) {{ $env:UV_INSTALL_DIR = '{bin}'; $env:UV_NO_MODIFY_PATH = '1'; $f = Join-Path $env:TEMP 'dispatch-uv.ps1'; Invoke-WebRequest -UseBasicParsing https://astral.sh/uv/install.ps1 -OutFile $f; $ErrorActionPreference = 'Continue'; powershell.exe -NoProfile -ExecutionPolicy Bypass -File $f; $ErrorActionPreference = 'Stop'; Remove-Item $f -Force }}
  $ErrorActionPreference = 'Continue'; & $uv venv --clear --seed --python-preference only-managed --python 3.13 $venv
}}
if ($LASTEXITCODE) {{ throw 'The Python environment could not be made.' }}; $ErrorActionPreference = 'Continue'")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn the_path_only_grows() { assert_eq!(joined(r"C:\a;C:\B\", [r"c:\b", "", r"C:\c"].map(String::from)), r"C:\a;C:\B\;C:\c"); }
    #[test] fn npm_lines_keep_their_words() { let s = npm_script("npm install -g @openai/codex@latest"); assert!(s.contains("& $npm 'install' '-g' '@openai/codex@latest' --prefix $to")); }
    /// By hand, with LOCALAPPDATA and APPDATA in an empty folder: writes the scripts there, to be run with nothing but Windows on the PATH.
    #[test] #[ignore] fn write_them_down() { let d = tools_home(); std::fs::create_dir_all(&d).unwrap(); for (n, s) in [("npm", npm_script("npm install -g opencode-ai")), ("git", format!("{}\n{}\ngit --version", need_node(), need_git())), ("python", crate::back::tools::tool_install("ddgs").unwrap().unwrap())] { std::fs::write(d.join(format!("{n}.ps1")), s).unwrap(); } }
    /// Every script is read by the PowerShell of Windows without a mistake.
    #[cfg(windows)] #[test] fn powershell_understands_them() {
        for s in [npm_script("npm install -g x"), format!("{}\n{}", need_node(), need_git()), python_env(r"C:\it's\venv")] {
            let f = std::env::temp_dir().join(format!("dispatch-parse-{}.ps1", crate::back::js::hex(6))); std::fs::write(&f, &s).unwrap();
            let o = std::process::Command::new("powershell.exe").args(["-NoProfile", "-Command", &format!("$e = $null; [void][Management.Automation.Language.Parser]::ParseFile('{}', [ref]$null, [ref]$e); $e | ForEach-Object {{ $_.Message }}", f.display())]).output().unwrap(); let _ = std::fs::remove_file(&f);
            assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "", "{s}");
        }
    }
}
