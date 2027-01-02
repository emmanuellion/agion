<div align="center">

<img src="public/icon.png" width="112" alt="Agion logo" />

# Agion

**The desktop AI agent that shows its evidence, with the model of your choice: on your computer, through an API, or with Claude Code, Codex and other agents.**

[![Version](https://img.shields.io/badge/version-0.11.0-orange)](https://github.com/emmanuellion/agion/releases/latest)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS-lightgrey)](#download)
[![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB)](https://tauri.app)
[![MIT license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

**[Download](https://github.com/emmanuellion/agion/releases/latest)** ·
[Features](#features) ·
[Benchmark](#benchmark) ·
[Build](#build-from-source) ·
[Français](README.md)

<br />

![A conversation on the left, the page the agent is building on the right](docs/screenshots/apercu.webp)

</div>

Agion reads and edits your files, runs commands, searches the web, creates Office documents
and hands work to other agents. You see what it does, you approve what matters, and you can
undo its changes to files.

An agent easily writes “the tests pass” without having run them. Under each answer that claims
a check, Agion therefore shows the command behind it, or says there is none.

No Agion account, no telemetry. Conversations, settings and history stay on your computer, and you can
keep your conversations on [your own server](#your-conversations-on-all-your-computers) to find them elsewhere. With
a local model, so do your messages; with an online model, they go to the provider you chose.

The app speaks French and English. The other documents of this repository are in French.

## Benchmark

[Terminal-Bench 2.1](https://github.com/harbor-framework/terminal-bench-2-1): 87 terminal tasks, 3 runs
each, judged by the benchmark's own tests. The same model for all, DeepSeek V4.1 Flash at high effort.

| Agent | Runs passed | Pass rate |
|---|---:|---:|
| Prime Agent | 216 / 261 | 82.8% |
| Oppi | 214 / 261 | 82.0% |
| **Agion** | **210 / 261** | **80.5%** |
| Claude Code | 202 / 261 | 77.4% |
| Codex | 199 / 261 | 76.2% |
| DeepSeek Harness | 193 / 261 | 73.9% |
| Pi | 191 / 261 | 73.2% |
| Oh My Pi | 178 / 261 | 68.2% |

The other scores come from the [public leaderboard](https://huggingface.co/spaces/harness-hub/harness-leaderboard), which compares 29 agents: Agion would tie
for 3rd place. Its run was done by its author, with version 0.4.1 and another service for the model,
and was not submitted to the leaderboard. Gaps of a few points, as with Claude Code, may be chance.
The leaderboard rejects passes where the agent had access to the answer; for Agion that check is our own,
and without it Agion would be 11th.
[Method and results (in French)](evals/results/2026-12-31-terminal-bench).

## Download

| System | File |
|---|---|
| Windows 10 / 11 (x64) | `Agion_<version>_x64-setup.exe` |
| macOS 14+ (Apple Silicon) | `Agion_<version>_aarch64.dmg` |

The installers do not have a publisher certificate yet, so both systems warn you:

- **Windows**: run the `.exe`. If SmartScreen appears, choose **More info → Run anyway**.
- **macOS**: drag Agion to Applications and open it once, then go to **System Settings → Privacy
  & Security → Open Anyway**.

### First launch

1. Choose a model:
   - **Claude Code, Codex, Command Code, Gemini CLI, OpenCode or Cursor**: if it is installed and
     signed in, Agion offers to use it;
   - **online**: paste a provider's key, and Agion checks it;
   - **local**: Agion downloads Qwen3.5 (2.6 or 5.3 GB depending on your memory), or takes a `.gguf`
     file: one found in `~/Models`, or one you choose. On Windows and Linux, it also looks in
     Downloads, Desktop and Documents.
2. Open a folder, or chat without one.
3. Ask: “Find out why the tests fail and fix it”, “Make a spreadsheet of these expenses”,
   “Compare these three PDFs”.

## Features

- **Answers with evidence** (on by default, shown only when in doubt). Each “tested” or “checked” is compared with what actually ran: the command
  succeeded and nothing changed since, it failed, it is older than the last change, or it does not
  exist. When the evidence is missing, the agent is asked once to check or to correct itself. It works
  with every model and agent. It shows what ran, not that the answer is true: a test can pass without
  covering the claim.
- **Any model.** Local with llama.cpp, any API in the OpenAI or Anthropic Messages format, or the
  subscription you have with Claude Code, Codex, Command Code, Gemini CLI, OpenCode or Cursor. Each
  conversation has its own, and you can change it along the way.
- **Files and code.** Read, edit, search, language servers, live preview, built-in terminal, git
  copies and pull requests. Every change is listed and can be undone on its own.
- **Documents and data.** Word, Excel, PowerPoint, PDF, images, CSV and SQLite, with Python included.
- **Web.** Search, page reading, downloads, and a real browser where the agent clicks and types.
- **Work on its own.** Subagents, plan mode, `/goal`, scheduled tasks, and limits in money, tokens or
  minutes.
- **Conversations that coordinate.** Open several on the same project: each sees what the others do and
  which files they changed, and they write to each other to share out the files. Agion warns the one that
  changes a file another has changed, and it leaves that work alone. With every model, Claude Code and
  Codex included.
- **Your conversations on all your computers**, through [your own server](#your-conversations-on-all-your-computers).
- **Extensions.** Skills, plugins, MCP servers, hooks and memory.
- **Comparison.** The same request to 2, 3 or 4 models, side by side.

## Your conversations on all your computers

Start on one computer, continue on another. Your conversations, their attachments and their images are
kept on your own server. The agent itself always works on your computer.

1. On a Debian or Ubuntu server, paste this line:

   ```bash
   curl -fsSL https://raw.githubusercontent.com/emmanuellion/agion/main/scripts/vps/installer.sh | sudo bash -s -- --en
   ```

2. The script asks for the key of your computer: copy it in Agion, **Settings, Server**. That page also
   gives the same line with the key already in it.
3. Copy the address and port shown at the end into Agion, test the connection, then turn on syncing. For
   another computer, run the line again with its key.

Only one computer writes in a conversation at a time; if two wrote while offline, both versions are
kept. A deleted conversation stays 30 days in the server's trash. The account the script creates only
reaches this folder: no terminal, no password, one key per computer. Conversations are not encrypted on
the server, so choose one of your own. What the script changes, and how to remove it, in French:
[scripts/vps](scripts/vps/README.md).

## Security

- **Three approval modes.** By default, reading and searching ask nothing, the project's tests run on
  their own when the sandbox holds them, and each request says why it is there. Reading a file
  of keys asks too, and a deletion asks every time.
- **Sandbox** for Python, the shell and hooks: Seatbelt on macOS, AppContainer on Windows (off by
  default). It limits writing and the network, not reading.
- **Keys and tokens are encrypted** in the settings, on macOS and Windows.
- MCP servers and the sites the agent starts run with your rights, outside the sandbox.
- In “No approval” mode, the agent acts alone.

Details, in French: [SECURITY.md](SECURITY.md).

## Build from source

You need Node.js 22.22.2+ or 24.15+, stable Rust ≥ 1.92, CMake 3.20+ and Git, plus
`xcode-select --install` on macOS, or Visual Studio 2022 with C++ on Windows.

macOS:

```bash
git clone https://github.com/emmanuellion/agion && cd agion
npm ci
npm run app:build
npm run app:install             # puts the build in Applications
npm run app:uninstall           # removes it and keeps your data
npm run app:uninstall -- --tout # also removes conversations, settings and models
```

What is removed goes to the Trash.

Windows:

```powershell
git clone https://github.com/OVHai-LLM/llama.cpp llama.cpp-olala
git clone https://github.com/emmanuellion/agion; cd agion
npm ci
.\scripts\build-llama.ps1 -LlamaRepo ..\llama.cpp-olala   # only once
npm run app:build
```

`npm test` runs the tests of the interface, `npm run test:rust` those of the engine.

## Scope

One person maintains Agion. To keep the rest solid, two parts are frozen: computer control and
support for new agents. They stay in the app and their bugs get fixed, but they
gain no new features.

## License

[MIT](LICENSE). Third-party components and the Olala weights keep their own licenses:
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
