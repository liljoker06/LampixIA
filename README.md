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
- A **model store**: browse open-weight models, see whether they fit your hardware,
  then download and run them.
- A **freshness layer** that keeps models aware of the present.

## Architecture

```
apps/desktop/             Tauri v2 app: React + TypeScript UI, Rust backend in src-tauri/
crates/lampix-core/       Domain: projects, threads, messages, persistence, prompt context
crates/lampix-inference/  Client for OpenAI-compatible servers: discovery, streaming
crates/lampix-git/        Repository state and worktrees, through the git CLI
mlops/  (planned)         Python + Dagster pipelines: fresh knowledge index, model catalog
```

The app talks to any server that speaks the OpenAI-compatible API. The servers it
finds on its own are Ollama on port 11434, LM Studio on 1234, llama.cpp on 8080 and
vLLM on 8000.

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

Dagster also builds the **model store catalog**. It collects models from Hugging Face
with their licenses, quantizations, sizes and hardware requirements, and publishes them
as a static index. Weights are downloaded straight from Hugging Face, so the project
hosts nothing heavy.

## Roadmap

- [x] **M1: foundation.** Desktop shell, local model discovery, streaming chat with
      reasoning display, stop, git panel, date and project context.
- [ ] **M2: web search and tool calling.**
- [ ] **M3: Dagster pipelines.** Fresh knowledge index and model catalog.
- [ ] **M4: model store in the app,** with an integrated runtime (llama.cpp).
- [ ] **M5: coding agent.** File tools, a worktree per thread, sub-agents and their lineage.

## Getting started

Prerequisites:

- Rust 1.88 or later.
- Node.js 20.19 or later.
- On Windows, WebView2 (included with Windows 11).
- A local model server, for example [Ollama](https://ollama.com) with at least one
  model pulled.

```sh
cd apps/desktop
npm install
npm run tauri dev
```

To run the checks:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
cd apps/desktop && npm run typecheck
```

The app keeps its state in a single JSON file in the OS app data folder. On Windows
that is `%APPDATA%\io.github.lampixia\state.json`. Nothing leaves your machine: the app
only talks to the model servers you run.

## Contributing

This repository is public. Never commit secrets, `.env` files, model weights, datasets
or anything that comes from a user's sessions.

## License

To be decided.
