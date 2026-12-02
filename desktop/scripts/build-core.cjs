const { spawnSync } = require('node:child_process');
const path = require('node:path');
const fs = require('node:fs');
const root = path.resolve(__dirname, '../..');
const dir = path.join(root, 'desktop/resources/bin');
fs.mkdirSync(dir, { recursive: true });
const result = spawnSync('go', ['build', '-o', path.join(dir, process.platform === 'win32' ? 'dispatch.exe' : 'dispatch'), './cmd/dispatch'], { cwd: root, stdio: 'inherit' });
if (result.status === 0) fs.copyFileSync(path.join(dir, process.platform === 'win32' ? 'dispatch.exe' : 'dispatch'), path.join(dir, process.platform === 'win32' ? 'myarmy.exe' : 'myarmy'));
if (result.status === 0) fetchAgentBrowser();
process.exit(result.status ?? 1);

// Browser automation CLI for agents (vercel-labs/agent-browser, Apache-2.0), shipped next to dispatch.exe.
// Pinned so every build ships the same binary; bump AGENT_BROWSER to update.
function fetchAgentBrowser() {
  const AGENT_BROWSER = 'v0.45.0';
  const asset = { win32: 'agent-browser-win32-x64.exe', darwin: `agent-browser-darwin-${process.arch === 'arm64' ? 'arm64' : 'x64'}`, linux: `agent-browser-linux-${process.arch === 'arm64' ? 'arm64' : 'x64'}` }[process.platform];
  const out = path.join(dir, process.platform === 'win32' ? 'agent-browser.exe' : 'agent-browser');
  const stamp = path.join(dir, 'agent-browser.version');
  if (!asset || (fs.existsSync(out) && fs.existsSync(stamp) && fs.readFileSync(stamp, 'utf8').trim() === AGENT_BROWSER)) return;
  const url = `https://github.com/vercel-labs/agent-browser/releases/download/${AGENT_BROWSER}/${asset}`;
  console.log(`Downloading agent-browser ${AGENT_BROWSER}...`);
  const dl = spawnSync('curl', ['-fsSL', '-o', out, url], { stdio: 'inherit' });
  if (dl.status !== 0) { console.warn('agent-browser download failed; the build goes on without it.'); try { fs.rmSync(out, { force: true }); } catch {} return; }
  if (process.platform !== 'win32') fs.chmodSync(out, 0o755);
  fs.writeFileSync(stamp, AGENT_BROWSER);
}
