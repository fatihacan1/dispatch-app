<p align="center"><img src="desktop/public/icon-256.png" width="96" alt="" /></p>

<h1 align="center">Dispatch</h1>

<p align="center"><b>A team of coding agents, in one window.</b><br>
You write one sentence. A boss agent plans the work, picks a team across Claude Code, Codex, Antigravity,<br>
OpenCode, Gemini, Copilot and local models, and checks what they hand in.</p>

<p align="center">
<a href="https://github.com/fatihacan1/dispatch-app/releases/latest"><b>Download for Windows</b></a> &nbsp;·&nbsp;
<a href="https://github.com/fatihacan1/dispatch-app/releases/tag/mac-latest"><b>Download for Mac</b></a> &nbsp;·&nbsp;
<a href="https://cdn.jsdelivr.net/gh/fatihacan1/dispatch-app@main/docs/dispatch.mp4">Watch the film (53 s, sound)</a> &nbsp;·&nbsp;
<a href="https://dispatch.mehmetfatihacan.com">Website</a>
</p>

<a href="https://cdn.jsdelivr.net/gh/fatihacan1/dispatch-app@main/docs/dispatch.mp4"><img src="docs/images/dispatch.webp" width="100%" alt="One sentence is typed, the boss picks four agents, their terminals fill, a bug is fixed with a visible diff, a server command is approved, and the finished game runs" /></a>

<p align="center"><sub>The real app, recorded with a sample project and stand-in agents.</sub></p>

- **Your own subscriptions.** Every agent is the real CLI, signed in with your account. Dispatch sells no tokens and has no account of its own.
- **Your own computer.** Chats, memory and templates are files in `~/.dispatch` and in the project's `.dispatch` folder.
- **A native program.** Written in Rust, with no Electron.

If this is how you want to work with agents, a star helps others find it.

## One boss, many CLIs

![Five agents at work, each in its own terminal](docs/images/overview.png)

- **Mix providers in one team.** Claude can plan, Codex can write and Gemini can review. Any OpenAI-compatible server works too: llama.cpp, LM Studio, Ollama, OpenRouter.
- **Teams of teams.** A team lead can enlist its own members. Save an agent as a Markdown template, or a whole team as a setup you use again.
- **Several accounts.** Keep more than one Claude Code, Codex or Qoder account and switch between them. The limits of each plan are in the title bar.
- **Model choice by quota.** Off by default: Dispatch can suggest or pick the model for a new worker, from how hard the task is and how much of each plan is left. [How it chooses](docs/model-routing.md)

## You stay in charge

![Dispatch asks before an agent runs a command on a server](docs/images/server.png)

- **Servers with a question first.** Agents work on your servers over SSH. Each server is off, on, or asks you before every command. WireGuard, proxies and jump hosts work without admin rights.
- **Every edit is visible.** Diffs open in the chat, and changed files are listed beside it. A file editor with language servers is built in.
- **Change course in the middle.** Switch the model, effort or access of an agent without starting over.
- **Answer from anywhere.** Questions and approvals come up as windows, and reach your phone through your own Telegram bot.

![An edit opened in the chat](docs/images/diff.png)

## It remembers, and it works while you are away

| | |
|---|---|
| ![Boss memory](docs/images/memory.png) | ![Automations](docs/images/auto.png) |
| **Memory you can read.** Project and global memory for the boss, with an editor to see and correct every fact. | **Automations.** "Every morning at 9, check the servers." See what ran, what broke off and what comes next. |

- **Second brain.** Optional: a vault of plain Markdown notes, with a map of how they connect and sync between computers through your own git remote. A filter keeps secrets out of it.
- **Code index.** Tree-sitter indexes your project, so agents look up a symbol instead of reading whole files.

## What agents can use

- **A real browser.** Every agent can drive Chrome, each in its own tab. Sign in to a site once and all of them can use it.
- **Your Windows apps**, through [Bellyflop](https://github.com/fatihacan1/bellyflop), which reads windows as text instead of screenshots.
- **More than 100 connected apps** over MCP, such as GitHub, Linear, Notion, Sentry and Supabase. You sign in once, and agents never see the token.
- **Creative tools:** ComfyUI, Blender, Unreal Engine and VoiceStudio. What they make shows up under Outputs.
- **Skills** from a GitHub link, for the agents you choose, and **your own tools**: a command Dispatch keeps running and a note that tells agents how to use it.

There is also voice typing that runs on your computer, `.dispatch` packs to share an agent or a whole workspace, and a 3D office where you can watch the team walk over to each other.

![Agents at work in the 3D office](docs/images/office.webp)

## Install

1. Download Dispatch for [Windows](https://github.com/fatihacan1/dispatch-app/releases/latest) or for [Macs with Apple Silicon](https://github.com/fatihacan1/dispatch-app/releases/tag/mac-latest) (macOS 13 or later). It updates itself from there.
2. Have at least one agent CLI, for example [Claude Code](https://code.claude.com/docs/en/overview) or [Codex](https://github.com/openai/codex). The Providers page can install it and sign you in.
3. Open a project folder and tell the boss what you want.

The Mac app is not signed with an Apple developer ID yet, so macOS asks before it opens the first time.

## How agents talk

Every agent gets the `dispatch` CLI on its PATH. Messages are plain JSON files in `<workspace>/.dispatch`, so any CLI that can run a command can join:

```
dispatch send --to writer "Draft the script for tomorrow"
dispatch spawn --template coder --name c1 --task "Fix the failing test"
dispatch schedule add --title "Daily video" --why "One short every morning" --task "Make today's video" --every 1d --at 09:00
dispatch telegram send --text "Today's video is uploaded" --file out/thumb.png
```

## Tools made for Dispatch

Each has its own repository. Bellyflop ships with Dispatch for Windows; the others install with one click from **Tools > Market**.

| | Tool | What it does |
|---|---|---|
| <a href="https://github.com/fatihacan1/bellyflop"><img src="https://raw.githubusercontent.com/fatihacan1/bellyflop/main/assets/icon.png" width="48" height="48" alt="Bellyflop"></a> | **[Bellyflop](https://github.com/fatihacan1/bellyflop)** | Fast computer use for any model, without paying for screenshots. Windows, OCR and [goggles](https://github.com/fatihacan1/goggles), a small model we trained ourselves, read the screen on your computer, with a graphics card in about 0.2 seconds, even in apps like Blender that hide their buttons. Say what you want and it does it. |
| <a href="https://github.com/fatihacan1/dispatch-grab"><img src="https://raw.githubusercontent.com/fatihacan1/dispatch-grab/master/public/favicon.svg" width="48" height="48" alt="Grab"></a> | **[Grab](https://github.com/fatihacan1/dispatch-grab)** | Paste a link, get the video, pictures or audio: Instagram, X, YouTube, TikTok, Reddit and about 1,800 more sites (yt-dlp + gallery-dl). |
| <a href="https://github.com/fatihacan1/dispatch-wolf"><img src="https://raw.githubusercontent.com/fatihacan1/dispatch-wolf/main/web/public/icon-192.png" width="48" height="48" alt="Wolf"></a> | **[Wolf](https://github.com/fatihacan1/dispatch-wolf)** | Chat, calls and screen share with your friends, peer to peer: no server, no accounts, end-to-end encrypted. |
| <a href="https://github.com/fatihacan1/dispatch-warden"><img src="https://raw.githubusercontent.com/fatihacan1/dispatch-warden/main/public/favicon.svg" width="48" height="48" alt="Warden"></a> | **[Warden](https://github.com/fatihacan1/dispatch-warden)** | The admin panels of your self-hosted [Warden](https://github.com/fatihacan1/Warden) sign-in servers, over SSH tunnels and already signed in. |
| <a href="https://github.com/fatihacan1/dispatch-yard"><img src="https://raw.githubusercontent.com/fatihacan1/dispatch-yard/main/web/favicon.svg" width="48" height="48" alt="Yard"></a> | **[Yard](https://github.com/fatihacan1/dispatch-yard)** | Your Kubernetes clusters on one page: every app from its web address to its disk, what is broken and why, logs, shells and YAML. Clusters stay read-only until you unlock them. |
| <a href="https://github.com/fatihacan1/dispatch-kiln"><img src="https://raw.githubusercontent.com/fatihacan1/dispatch-kiln/main/public/favicon.svg" width="48" height="48" alt="Kiln"></a> | **[Kiln](https://github.com/fatihacan1/dispatch-kiln)** | 3D models that take shape beside the chat, part by part, while an agent builds them. Change any part by hand, watch an open Blender live, export GLB, STL or OBJ. |
| <a href="https://github.com/fatihacan1/dispatch-sim"><img src="https://raw.githubusercontent.com/fatihacan1/dispatch-sim/main/public/favicon.svg" width="48" height="48" alt="Simulator"></a> | **[Simulator](https://github.com/fatihacan1/dispatch-sim)** | A phone beside the chat: Android on Windows and Mac, the iOS Simulator on a Mac. Touch your app with the mouse and keyboard while agents tap, type, read the screen and film its animations. |

**Bellyflop** listens, fills in a form, then works in Blender, where our own model finds the buttons ([watch it with sound](https://cdn.jsdelivr.net/gh/fatihacan1/bellyflop@899c42ca2261/assets/demo.mp4)):

[![Bellyflop fills in an order form and adds a monkey in Blender, from two spoken wishes](https://raw.githubusercontent.com/fatihacan1/bellyflop/main/assets/demo.gif)](https://cdn.jsdelivr.net/gh/fatihacan1/bellyflop@899c42ca2261/assets/demo.mp4)

**Kiln** builds a steam locomotive beside the chat:

![An agent builds a steam locomotive in Kiln, beside the chat](https://raw.githubusercontent.com/fatihacan1/dispatch-kiln/main/docs/kiln.gif)

## Build from source

Needs Node.js 22+ and Go 1.27+.

```
git clone https://github.com/fatihacan1/dispatch-app
cd dispatch-app/desktop
npm install
npm run build:core
npm run build:office
cd ../native
cargo run
```

Dispatch is a Windows program written in Rust, in [native/](native) (it needs [Rust](https://rustup.rs) and Go). `npm run dist:native` (on a Mac: `npm run dist:mac`, which also needs CMake)
in `desktop/` builds the installer. More in [desktop/README.md](desktop/README.md) and [native/](native).

## Contributing

Dispatch is young, and bug reports, provider support, new tools, translations and design help are all welcome.

- Found a bug or have an idea? [Open an issue](https://github.com/fatihacan1/dispatch-app/issues).
- Want to fix something? Fork, make a branch and open a pull request. Small, focused ones are easiest to review.
- Run `cargo test` in `native/` before sending it.

## License

Source-available under the [PolyForm Noncommercial License 1.0.0](LICENSE): free to use, study, change and share for any noncommercial purpose (personal use, research, education, hobby projects, nonprofits). Commercial use is not permitted; for a commercial license, open an issue or contact the author.

**Why noncommercial?** Dispatch is built for the community, not as a product to be resold. Anyone can use it, read the code, change it and share it for free. The only thing the license stops is a company taking it and selling it as their own.

Third-party assets and code are listed in [desktop/THIRD_PARTY_LICENSES.md](desktop/THIRD_PARTY_LICENSES.md).
