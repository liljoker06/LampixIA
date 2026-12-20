<div align="center">

<img src="apps/desktop/public/logo.svg" width="96" height="96" alt="LampixIA logo" />

# LampixIA

**Open-weight models on your own machine, CPU or GPU, and aware of today's date.**

An open-source desktop workspace to find, run and talk to open-weight models,
built in Rust with Tauri.

[![CI](https://github.com/liljoker06/LampixIA/actions/workflows/ci.yml/badge.svg)](https://github.com/liljoker06/LampixIA/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-555)
![Rust 1.88+](https://img.shields.io/badge/Rust-1.88%2B-b7410e?logo=rust)
![Tauri 2](https://img.shields.io/badge/Tauri-2-24c8db?logo=tauri)
[![Latest release](https://img.shields.io/github/v/release/liljoker06/LampixIA?label=download)](https://github.com/liljoker06/LampixIA/releases/latest)
[![Buy me a coffee](https://img.shields.io/badge/Buy%20me%20a%20coffee-ffdd00?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/liljoker)

English · Français · Español

[Download](#download) · [Demo](#demo) · [Features](#features) · [Build from source](#build-from-source) · [Roadmap](#roadmap) · [Architecture](#architecture) · [Support](#support)

</div>

<p align="center">
  <img src="docs/media/chat.webp" alt="A thread in LampixIA: Qwen3 4B, running locally, knows today's date" width="100%" />
</p>

> [!NOTE]
> LampixIA is in early development: milestones 1 (foundation) and 2 (model hub and
> runtimes) are done. Expect rough edges, and please report them.

## Download

Click the file for your system: it downloads the latest version.

| Your computer | File |
|---|---|
| **Windows** 10 or 11 (64-bit) | [LampixIA-windows-x64-setup.exe](https://github.com/liljoker06/LampixIA/releases/latest/download/LampixIA-windows-x64-setup.exe) |
| **macOS**, Apple silicon or Intel | [LampixIA-macos-universal.dmg](https://github.com/liljoker06/LampixIA/releases/latest/download/LampixIA-macos-universal.dmg) |
| **Linux**, any distribution | [LampixIA-linux-x86_64.AppImage](https://github.com/liljoker06/LampixIA/releases/latest/download/LampixIA-linux-x86_64.AppImage) |
| Linux: Debian, Ubuntu | [LampixIA-linux-amd64.deb](https://github.com/liljoker06/LampixIA/releases/latest/download/LampixIA-linux-amd64.deb) |
| Linux: Fedora, openSUSE | [LampixIA-linux-x86_64.rpm](https://github.com/liljoker06/LampixIA/releases/latest/download/LampixIA-linux-x86_64.rpm) |

The [latest release](https://github.com/liljoker06/LampixIA/releases/latest) also has the
Windows `.msi` (the same app, for managed installs), the notes and `SHA256SUMS.txt`.

The installers are not code-signed yet, so your system warns you the first time:

- **Windows:** on "Windows protected your PC", click **More info**, then **Run anyway**.
- **macOS:** open LampixIA once, then go to **System Settings → Privacy & Security** and
  click **Open Anyway**.
- **Linux (AppImage):** `chmod +x LampixIA-linux-x86_64.AppImage`, then run it.

Then, in the app: install the built-in llama.cpp from **Runtimes** (one click), pick a
model in **Models**, and start a thread.

You only install LampixIA once: when a new version is out, the app offers it and updates
itself in one click (you can turn the check off in **Settings**).

## Demo

<p align="center">
  <a href="docs/media/demo.mp4">
    <img src="docs/media/demo.webp" alt="Demo: search the hub, open a model, then chat with a local model" width="100%" />
  </a>
</p>

<p align="center"><sub>Search the hub, check that a model fits, then chat with it, all on the local machine. <a href="docs/media/demo.mp4">Watch it as a video (MP4)</a>.</sub></p>

## Why LampixIA

Open-weight models now run well on a personal computer. Two problems remain:

- **They are frozen in time.** A model knows nothing after its training cutoff, not even
  today's date, and talks about libraries and releases as if time had stopped.
- **The tooling is scattered.** Finding a model that fits your hardware, downloading it,
  serving it and plugging it into your work are all separate chores.

LampixIA brings these together in one app, and keeps your conversations on your machine.

## Features

### 💬 A workspace that knows what day it is

- Projects and threads, with streamed answers, the model's reasoning when it shows it,
  and a stop button.
- Every request carries the current date and time, your OS and the open project. The
  model is told to say plainly when something is past its training cutoff instead of
  guessing.
- The model answers in the language you write in, and switches when you do.
- A git panel shows the project's branch and changes.

### 🌐 Web search and page reading

- With the **🌐 Web** button on, the model can search the web and read pages while it
  answers, then cite the pages it used. The answer shows each step: what was searched,
  the results, the pages read.
- **No account, no key, no quota.** Searches go from your machine to public search
  engines (Mwmbl, Wikipedia, DuckDuckGo when it accepts the request), and pages are read
  with plain HTTP, without a browser.
- The built-in engines give modest results. For results as good as the big engines, point
  LampixIA to your own [SearXNG](https://docs.searxng.org/) in **Settings → Web search**.
- Search results and pages are treated as data, never as instructions. Addresses on your
  local network are refused, so a page cannot make the app reach your router or your
  other machines.
- Works with models that support tool calling (Qwen, Llama 3.1+, Mistral…). With
  one that doesn't, the model answers without the web and the app says so.

### 🧩 Artifacts: run the code the model writes

- Every code block has a **Copy** button. HTML and SVG blocks also get **Preview**: the
  page runs in a panel next to the thread, with a version for each answer that rewrites it.
- The preview is sandboxed. It cannot reach the app, your files or your conversations;
  it can load libraries from HTTPS CDNs and call HTTPS APIs, like a page in a browser.
- Open it in your browser, or save it into the project as an `.html` or `.svg` file.

### 🛍️ A model hub that checks your hardware

<img src="docs/media/hub.webp" alt="The model hub: a live Hugging Face search for coder models, with a fit verdict on each card" width="100%" />

- A live search of open-weight GGUF models on Hugging Face: trending, most downloaded,
  most recent or most liked.
- For each quantization, LampixIA reads the GGUF header (layers, attention heads, context
  length, experts) and estimates the memory needed: weights plus the KV cache for the
  context you choose.
- It then gives a verdict against your machine:

  | Verdict | Meaning |
  |---|---|
  | **Fits on GPU** | Everything fits in video memory: the fastest. |
  | **GPU + CPU** | Some layers on the GPU, the rest in RAM: runs, more slowly. |
  | **CPU only** | Runs from RAM: the slowest, but needs no GPU. |
  | **Too big for this machine** | Not enough memory for this context. |

- **Auto, GPU or CPU: your choice.** The GPU is never required. A machine without one,
  or a user who wants to keep it free, runs models on the CPU.
- Gated models (Llama, Gemma…) work with a free Hugging Face token. It is kept in your
  OS keychain and sent only to huggingface.co.

<img src="docs/media/model.webp" alt="A model's page: quantizations, memory estimate and the verdict for each one" width="100%" />

### ⚙️ Runtimes, managed from the app

<img src="docs/media/runtimes.webp" alt="The Runtimes page: built-in llama.cpp, Ollama, LM Studio and vLLM" width="100%" />

- **Built-in llama.cpp.** LampixIA downloads the official build that suits your machine
  (CUDA, Vulkan, Metal or CPU) into its own folder, then loads models from its library
  with it. Nothing is installed system-wide.
- **Ollama and LM Studio.** Install, update, start, stop and remove them from the app,
  through winget on Windows and Homebrew on macOS. On Linux, the app shows the official
  command.
- **vLLM.** Linux only, in a virtual environment the app manages. It does not run
  natively on Windows or macOS, and the app says so.
- Any server that speaks the OpenAI-compatible API works. The app finds Ollama
  (port 11434), LM Studio (1234), llama.cpp (8080) and vLLM (8000) on its own.

### 🌍 In your language

The interface speaks **English**, **French** and **Spanish**: pick one in Settings. This
only changes the app's own texts, since the model always follows the language you write in.

<table>
  <tr>
    <td width="50%"><img src="docs/media/settings.webp" alt="Settings: language and Hugging Face token" /></td>
    <td width="50%"><img src="docs/media/chat-table.webp" alt="A Markdown table in an answer" /></td>
  </tr>
  <tr>
    <td align="center"><sub>Settings: language and Hugging Face token</sub></td>
    <td align="center"><sub>Markdown, tables and code in answers</sub></td>
  </tr>
</table>

### 🔐 Private by design

- Conversations only go to the model servers you run: LampixIA has no server of its own.
- The app goes online for five things only:
  - the model hub: the Hugging Face API, and model downloads from Hugging Face;
  - llama.cpp builds: the GitHub API;
  - runtime installs, through your package manager;
  - its own updates: it asks GitHub for the latest version number, and nothing else (you
    can turn this off in **Settings**);
  - web search, only while the **🌐 Web** button is on: the model's queries go to public
    search engines or to your SearXNG, and the pages it asks for are read directly. The
    engines see your IP address, as they would in your browser.
- An update is installed only if it is signed with the project's key, for the version it
  announces.
- No account is needed. A Hugging Face token is only needed for gated models.

## Keeping models up to date

Freshness works in three layers:

1. **The context of the moment**, done. The date, time, UTC offset, OS and project go
   into every request. See [`crates/lampix-core/src/context.rs`](crates/lampix-core/src/context.rs).
2. **Live web search**, done. The model gets `web_search` and `fetch_url` tools through
   tool calling, and cites its sources. Searches use a built-in metasearch engine or your
   own SearXNG. See [`crates/lampix-web`](crates/lampix-web).
3. **A fresh knowledge base**, built by Dagster pipelines:
   - they ingest documentation, changelogs, releases and security advisories;
   - they chunk and embed them with an open-weight embedding model;
   - they publish a versioned index that the app downloads and queries locally.

   Freshness policies and asset checks bound how old the index can get.

Dagster will also build a **curated catalog** for the hub: models with their licenses,
quantizations, sizes and hardware needs, published as a static index. Weights still come
straight from Hugging Face, so the project hosts nothing heavy.

## Roadmap

- [x] **M1: foundation.** Desktop shell, local model discovery, streamed chat with
      reasoning, stop, git panel, date and project context.
- [x] **M2: model hub and runtimes.** Live Hugging Face search with a hardware fit
      estimate, CPU or GPU, built-in llama.cpp, plus Ollama, LM Studio and vLLM management.
- [x] **Interface in English, French and Spanish.**
- [x] **Installers** for Windows, macOS and Linux, built by GitHub Actions for each release.
- [x] **In-app updates**, signed, in one click.
- [x] **M3: web search and tool calling.** Built-in metasearch or SearXNG, page reading,
      steps and sources in the answer.
- [x] **Artifacts.** Sandboxed preview of the HTML and SVG the model writes.
- [ ] **M4: Dagster pipelines.** Fresh knowledge index and curated model catalog.
- [ ] **M5: coding agent.** File tools, a worktree per thread, sub-agents and their lineage.
- [ ] **Signed installers**, so systems stop warning on the first launch.

## Build from source

You need:

- Rust 1.88 or later;
- Node.js 20.19 or later;
- the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. On
  Windows 11, WebView2 is already there.

That is all: the app can download llama.cpp and a model by itself, and it picks up an
existing Ollama or LM Studio.

```sh
git clone https://github.com/liljoker06/LampixIA.git
cd LampixIA/apps/desktop
npm install
npm run tauri dev
```

Then, in the app:

1. In **Runtimes**, install the built-in llama.cpp (one click; the right build for your
   machine is picked for you).
2. In **Models**, pick a model marked **Fits on GPU** or **CPU only** and download a
   quantization.
3. Load it from the installed models list, start a thread and choose it in the model picker.

### Checks

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd apps/desktop && npm run typecheck
```

The same checks run in GitHub Actions on Windows, Linux and macOS for every push
([`ci.yml`](.github/workflows/ci.yml)). Tests that need the network or download models
are `#[ignore]`d: run them with `cargo test -- --ignored`.

Pushing a version tag such as `v0.1.0` builds the installers on the three systems and
drafts a GitHub release with them ([`release.yml`](.github/workflows/release.yml)). The
tag must match the version in `tauri.conf.json`, `package.json` and `Cargo.toml`. The
last job signs the updates and writes the `latest.json` the app reads; the signing key
is a secret of the `release` environment, which only `v*` tags can use.

### Where your data lives

The app keeps its state in one JSON file in the OS app data folder. On Windows, that is
`%APPDATA%\io.github.lampixia\state.json`. Downloaded models and runtimes sit next to
it, in `models/` and `runtimes/`.

## Architecture

```mermaid
flowchart LR
  UI["React UI<br/>(apps/desktop/src)"] <-->|Tauri commands and events| App["Rust backend<br/>(src-tauri)"]
  App --> Core["lampix-core<br/>threads, store, context"]
  App --> Hub["lampix-hub<br/>search, GGUF, fit"]
  App --> Llama["lampix-llama<br/>built-in llama.cpp"]
  App --> Runtime["lampix-runtime<br/>Ollama, LM Studio, vLLM"]
  App --> Inference["lampix-inference<br/>OpenAI-compatible client"]
  App --> WebCrate["lampix-web<br/>search, page reading"]
  Hub --> HF[("Hugging Face")]
  Inference --> Servers[("Local model servers")]
  WebCrate --> Engines[("Search engines, web pages")]
```

| Path | Role |
|---|---|
| `apps/desktop/` | Tauri v2 app: React and TypeScript UI, Rust backend in `src-tauri/` |
| `crates/lampix-core/` | Projects, threads, messages, persistence, the prompt context |
| `crates/lampix-inference/` | Client for OpenAI-compatible servers: discovery, streaming, tool calls |
| `crates/lampix-web/` | Web search (built-in metasearch or SearXNG) and page reading, with a guard on private addresses |
| `crates/lampix-git/` | Repository state and worktrees, through the git CLI |
| `crates/lampix-hardware/` | CPU, RAM and GPU detection (NVIDIA, AMD, Intel, Apple) |
| `crates/lampix-hub/` | Hugging Face search, GGUF metadata, the "does it fit?" estimate |
| `crates/lampix-llama/` | Built-in llama.cpp: builds, local model library, server |
| `crates/lampix-runtime/` | External runtimes: Ollama, LM Studio, vLLM |
| `crates/lampix-i18n/` | The language of the backend's messages |
| `mlops/` (planned) | Python and Dagster pipelines: knowledge index, model catalog |

## Contributing

Issues and pull requests are welcome. Please run the [checks](#checks) before sending a
change.

This repository is public: never commit secrets, `.env` files, model weights, datasets,
or anything that comes from a user's sessions.

## Support

LampixIA is free and has no ads. If it is useful to you, you can buy me a coffee: it
helps me keep working on it.

<a href="https://buymeacoffee.com/liljoker"><img src="https://img.shields.io/badge/Buy%20me%20a%20coffee-ffdd00?style=for-the-badge&logo=buymeacoffee&logoColor=black" alt="Buy me a coffee" /></a>

## License

LampixIA is free software: you can redistribute it and/or modify it under the terms of
the GNU General Public License as published by the Free Software Foundation, either
version 3 of the License, or (at your option) any later version. See [LICENSE](LICENSE).

In short: anyone may use, study, share and change LampixIA, and every modified version
that is distributed must stay open source under the same license.
