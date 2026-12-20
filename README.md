# LampixIA

An open-source desktop app for working with coding agents on **open-weight models**:
it runs locally and keeps the models up to date.

> Status: early development. Milestone 1 (foundation) is done; see the roadmap.

## Goals

- 💡 Make AI accessible to everyone.
- 🔓 100% open source: free to use, modify and share.
- 🔐 Full control over **your personal data**: models run on your machine.
- 🖥️ Easy to install and configure on **your own machine**, CPU or GPU.

> The goal is to democratize access to AI while protecting privacy and promoting self-hosting.

## Why

Open-weight models now run well on a personal machine through Ollama, LM Studio,
llama.cpp or vLLM. Two problems remain:

- **They are frozen in time.** A model knows nothing after its training cutoff, not
  even today's date, and it answers about libraries and releases as if time had stopped.
- **The tooling is scattered.** Finding a model that fits your hardware, downloading
  it, serving it and plugging it into an agent are all separate chores.

LampixIA brings these together in one app:

- An **agent workspace**: projects, threads, git, worktrees and sub-agents.
- A **model hub**: search open-weight models live, see whether they fit your hardware,
  then download and run them, on the GPU or on the CPU. The GPU is never required.
- A **runtimes manager**: install, update, start and remove Ollama, LM Studio, vLLM and
  a built-in llama.cpp from the app.
- A **freshness layer** that keeps models aware of the present.

## Architecture

```
apps/desktop/             Tauri v2 app: React + TypeScript UI, Rust backend in src-tauri/
crates/lampix-core/       Domain: projects, threads, messages, persistence, prompt context
crates/lampix-inference/  Client for OpenAI-compatible servers: discovery, streaming
crates/lampix-git/        Repository state and worktrees, through the git CLI
crates/lampix-hardware/   CPU, RAM and GPU detection (NVIDIA, AMD, Intel, Apple)
crates/lampix-hub/        Hugging Face search, GGUF metadata, "does it fit?" estimate
crates/lampix-llama/      Built-in llama.cpp: builds, local model library, server
crates/lampix-runtime/    External runtimes: Ollama, LM Studio, vLLM
mlops/  (planned)         Python + Dagster pipelines: fresh knowledge index, model catalog
```

The app talks to any server that speaks the OpenAI-compatible API. The servers it
finds on its own are Ollama on port 11434, LM Studio on 1234, llama.cpp on 8080 and
vLLM on 8000.

## Model hub and runtimes

The **Modèles** page searches Hugging Face live for GGUF models (trending, most
downloaded, most recent or most liked). For each quantization it reads the GGUF header
(layers, attention heads, context length, experts) and estimates the memory it needs:
weights plus KV cache for the chosen context. Then it compares that with the machine:

| Verdict | Meaning |
|---|---|
| GPU | Everything fits in video memory: fastest. |
| GPU + CPU | Some layers on the GPU, the rest in RAM: runs, slower. |
| CPU | Runs from RAM only: slowest, but needs no GPU. |
| Too big | Not enough memory for this context. |

The device is a choice, **Auto**, **GPU** or **CPU**: a machine without a GPU, or a user
who wants to keep the GPU free, runs models on the CPU.

Gated models (Llama, Gemma…) need a free Hugging Face token with the "read" right,
added in **Paramètres**. The token is stored in the OS keychain (Windows Credential
Manager, macOS Keychain, Secret Service on Linux) and only ever sent to huggingface.co.

The **Moteurs** page manages the runtimes:

- **llama.cpp (built in):** LampixIA downloads the official build that suits the
  machine (CUDA, Vulkan, Metal or CPU) into its own folder, and runs the models of its
  library with it. Nothing is installed system-wide.
- **Ollama** and **LM Studio:** installed, updated and removed through winget on
  Windows and Homebrew on macOS; on Linux the app shows the official command.
- **vLLM:** Linux only, in a virtual environment managed by the app. It does not run
  natively on Windows or macOS (WSL2 is needed), and the app says so.

## Keeping models up to date

Freshness works in three layers:

1. **Context of the moment** (done). The current date and time, UTC offset, OS and
   project are injected into every request. The model is also told to say plainly when
   something is past its cutoff instead of guessing. See
   [`crates/lampix-core/src/context.rs`](crates/lampix-core/src/context.rs).
2. **Live web search** (next). The model gets `web_search` and `fetch_url` tools through
   tool calling and cites its sources. The search backend is pluggable: a local SearXNG
   by default, or an API key.
3. **Fresh knowledge base** (Dagster). Scheduled pipelines:
   - ingest documentation, changelogs, releases and security advisories;
   - chunk them and embed them with an open-weight embedding model;
   - publish a versioned index that the app downloads and queries locally.

   Freshness policies and asset checks guarantee how old the index can be.

Dagster will also build a **curated catalog** for the hub. It collects models from Hugging Face
with their licenses, quantizations, sizes and hardware requirements, and publishes them
as a static index. Weights are downloaded straight from Hugging Face, so the project
hosts nothing heavy.

## Roadmap

- [x] **M1: foundation.** Desktop shell, local model discovery, streaming chat with
      reasoning display, stop, git panel, date and project context.
- [x] **M2: model hub and runtimes.** Live Hugging Face search with a hardware fit
      estimate, CPU or GPU, built-in llama.cpp, Ollama, LM Studio and vLLM management.
- [ ] **M3: web search and tool calling.**
- [ ] **M4: Dagster pipelines.** Fresh knowledge index and curated model catalog.
- [ ] **M5: coding agent.** File tools, a worktree per thread, sub-agents and their lineage.

## Getting started

Prerequisites:

- Rust 1.88 or later.
- Node.js 20.19 or later.
- On Windows, WebView2 (included with Windows 11).
- Nothing else: the app can download llama.cpp and a model by itself. An existing
  Ollama or LM Studio is picked up too.

```sh
cd apps/desktop
npm install
npm run tauri dev
```

To run the checks:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd apps/desktop && npm run typecheck
```

The same checks run in GitHub Actions on Windows, Linux and macOS for every push to
this repository ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)). Tests that
need the network or download models are `#[ignore]`d; run them with
`cargo test -- --ignored`.

The app keeps its state in a single JSON file in the OS app data folder. On Windows
that is `%APPDATA%\io.github.lampixia\state.json`; downloaded models and runtimes sit
next to it, in `models/` and `runtimes/`.

Your conversations never leave your machine: they only go to the model servers you
run. The app goes online for the model hub (the Hugging Face API, and file downloads
from Hugging Face) and for llama.cpp builds (the GitHub API). No account is needed,
except a Hugging Face token for gated models.

## Contributing

This repository is public. Never commit secrets, `.env` files, model weights, datasets
or anything that comes from a user's sessions.

## License

LampixIA is free software: you can redistribute it and/or modify it under the terms
of the GNU General Public License as published by the Free Software Foundation, either
version 3 of the License, or (at your option) any later version. See [LICENSE](LICENSE).

In short: anyone may use, study, share and change LampixIA, and every modified version
that is distributed must stay open source under the same license.
