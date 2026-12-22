<div align="center">

<a href="https://www.djinio.com"><img src="docs/media/logo.svg" width="260" alt="The Djinio logo: a magic lamp, with pixels rising from its spout" /></a>

### [www.djinio.com](https://www.djinio.com)

**Open-weight models on your own machine, CPU or GPU, and aware of today's date.**

<sub>From <i>djinn</i>, the genie of Aladdin's lamp: you ask, and it answers. This one lives on your computer.<br/>
Created by <a href="https://github.com/liljoker06">liljoker06</a>.</sub>

A free, open-source app to find AI models, run them on your computer and talk to them.
No account, nothing to configure. Built in Rust with Tauri.

[![CI](https://github.com/liljoker06/djinio/actions/workflows/ci.yml/badge.svg)](https://github.com/liljoker06/djinio/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-555)
![Rust 1.92+](https://img.shields.io/badge/Rust-1.92%2B-b7410e?logo=rust)
![Tauri 2](https://img.shields.io/badge/Tauri-2-24c8db?logo=tauri)
[![Latest release](https://img.shields.io/github/v/release/liljoker06/djinio?label=download)](https://github.com/liljoker06/djinio/releases/latest)
[![Buy me a coffee](https://img.shields.io/badge/Buy%20me%20a%20coffee-ffdd00?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/liljoker)

English · Français · Español

[Website](https://www.djinio.com) · [Documentation](https://www.djinio.com/docs/) · [Download](#download) · [Features](#features) · [Build from source](#build-from-source) · [Roadmap](#roadmap) · [Architecture](#architecture) · [Support](#support) · [Privacy](PRIVACY.md) · [Code signing policy](CODE_SIGNING_POLICY.md)

</div>

<p align="center">
  <a href="docs/media/demo.mp4">
    <img src="docs/media/demo.webp" alt="Demo: a request is dictated, a model proposes a fix that the user accepts, a server starts in the background, a picture of a red bicycle is made and a cat is added to it, two agents work side by side on the map, then the model hub and the themes" width="100%" />
  </a>
</p>

<p align="center"><sub>The app is real, and Whisper really writes the dictation, here from a recorded computer voice. The chat model's answers are scripted.<br/>
Qwen Image 2.1 made the pictures on an RTX 5070 Ti, in 20 to 50 seconds each: the demo shows them faster.<br/>
Recorded with version 0.1.8: the sidebar has changed since, as the pictures below show. <a href="docs/media/demo.mp4">Watch it as a video (MP4)</a>.</sub></p>

> [!NOTE]
> Djinio is in early development, and the coding tools are its newest part. Expect rough
> edges, and please report them.

## Download

Click the file for your system: it downloads the latest version.

| Your computer | File |
|---|---|
| **Windows** 10 or 11 (64-bit) | [Djinio-windows-x64-setup.exe](https://github.com/liljoker06/djinio/releases/latest/download/Djinio-windows-x64-setup.exe) |
| **macOS**, Apple silicon or Intel | [Djinio-macos-universal.dmg](https://github.com/liljoker06/djinio/releases/latest/download/Djinio-macos-universal.dmg) |
| **Linux**, any distribution | [Djinio-linux-x86_64.AppImage](https://github.com/liljoker06/djinio/releases/latest/download/Djinio-linux-x86_64.AppImage) |
| Linux: Debian, Ubuntu | [Djinio-linux-amd64.deb](https://github.com/liljoker06/djinio/releases/latest/download/Djinio-linux-amd64.deb) |
| Linux: Fedora, openSUSE | [Djinio-linux-x86_64.rpm](https://github.com/liljoker06/djinio/releases/latest/download/Djinio-linux-x86_64.rpm) |

The [latest release](https://github.com/liljoker06/djinio/releases/latest) also has the
Windows `.msi` (the same app, for managed installs), the notes and `SHA256SUMS.txt`.

The installers are not code-signed yet (Windows signing is planned: see the
[code signing policy](CODE_SIGNING_POLICY.md)), so your system warns you the first time:

- **Windows:** on "Windows protected your PC", click **More info**, then **Run anyway**.
- **macOS:** open Djinio once, then go to **System Settings → Privacy & Security** and
  click **Open Anyway**.
- **Linux (AppImage):** `chmod +x Djinio-linux-x86_64.AppImage`, then run it.

On the first launch, a screen asks what may go online and which drive your models go to.
Then click **Get everything ready**: Djinio downloads its engine and a model that suits your
computer. Or pick another one in **Models**.

<img src="docs/media/start.webp" alt="The first conversation: a card offers to get everything ready in one click, with the model chosen for this computer and the size of the download" width="100%" />

The [documentation](https://www.djinio.com/docs/) takes you further, step by step, in English,
French and Spanish.

You only install Djinio once: when a new version is out, the app offers it and updates
itself in one click (you can turn the check off in **Settings**).

## Why Djinio

Open-weight models now run well on a personal computer. Two problems remain:

- **They are frozen in time.** A model knows nothing after its training cutoff, not even
  today's date, and talks about libraries and releases as if time had stopped.
- **The tooling is scattered.** Finding a model that fits your hardware, downloading it,
  serving it and plugging it into your work are all separate chores.

Djinio brings these together in one app, and keeps your conversations on your machine.

## Features

### 💬 A workspace that knows what day it is

- Projects and conversations, with streamed answers, the model's reasoning when it shows it,
  and a stop button.
- Every request carries the current date and time, your OS and the open project. The
  model is told to say plainly when something is past its training cutoff instead of
  guessing.
- The model answers in the language of the app. Write in another one, or ask for it, and it
  follows you.
- **Straight to the answer, or after some thought.** Reasoning models skip their long
  monologue by default. An **Effort** slider lets them think first, a little or a lot, for
  tricky problems.
- **Show it a picture.** Paste, drop or choose up to 8 pictures with your message: a
  screenshot, a photo, a chart. Models that can see read them on your machine. The extra file
  they need for that comes with them, or in one click for a model you already have. When a
  model can't read pictures, Djinio says so before you send.
- **Give it a PDF, get one back.** Join up to 5 PDFs to a message: any model can read their text.
  When one is too long for the model, it looks in it for what it needs, and says which page it
  comes from. A scan is shown as pictures to the models that can see. The other way round, any
  answer can be saved as a PDF, and in a project the model can make one from your files. All of
  it happens on your machine.

  <img src="docs/media/pdf.webp" alt="A lease joined as a PDF, with the question 'How much will I pay each month, and what is the deposit?': the model answers with the amounts it read in it" width="100%" />

- **Speak instead of typing.** Press the microphone, or `Ctrl+Shift+D` (`⌘⇧D` on a Mac): your
  words are written in the message box as you say them, and corrected as the sentence goes on. A
  Whisper model listens on your machine, so your voice never leaves it. It knows about a hundred
  languages, and **Settings → Conversations** has a place for the names it should know.

  <img src="docs/media/voice.webp" alt="The message box while someone speaks: the first sentence is written, the next words are appearing, and the microphone button is lit" width="100%" />

- **Long conversations keep going.** A gauge shows how full the model's context is. Just
  before it overflows, the model summarises the beginning of the conversation and goes on
  from there. You can do it yourself with the gauge or by typing `/compact`, and say what to
  keep: `/compact keep the SQL schema`. You still have every message; only the model reads
  the summary.
- **Your projects on the left, the work on the right.** Each project is a folder of
  conversations, and those without a project have their own list. Archive what is over, or
  delete a project with its conversations: its folder on your computer is never touched. The
  sidebar folds away with one click or `Ctrl+B`. The right panel shows the project's branch
  and changes, or the preview of what the model wrote.
- **Ready in one click.** The first screen offers a model that suits your computer, says how
  much it downloads, and tells you when you can write.
- **A map of your agents.** Send a message in one conversation, then another elsewhere: they work
  side by side. The **Agents** tab of the right panel shows them all under their project, and
  what each is doing right now, with its sub-agents under it. Click one to see its request, its
  latest steps and words, then answer what it asks, open it or stop it. The ones that need you
  come first, and the finished ones leave the list with a click.

### 🛠️ Work on your code, with the say you want

<img src="docs/media/agents.webp" alt="The menu of the five modes, with the effort slider and the sub-agents switch; on the right, the Agents tab: each project, its conversations at work, and what the selected one is doing" width="100%" />

<img src="docs/media/edit.webp" alt="A proposed change in a conversation: the diff, with Accept and Reject" width="100%" />

- In a project, with **Files** on, the model can list, search and read the project's files,
  and edit them. **By default, nothing is written before you accept it**: each change shows
  its diff, and you accept it, reject it, or accept the rest of that answer.
- **Five modes** say how much it may do alone. Switch with `Shift+Tab` in the message box, even
  while it works: the answer in progress and its sub-agents follow.

  | Mode | What the model does |
  |---|---|
  | **Manual** (the default) | Asks before every change and every command. |
  | **Accept edits** | Changes the project's files without asking. Still asks before commands. |
  | **Plan** | Reads the project and presents a plan. It changes and runs nothing until you have the plan carried out. |
  | **Auto** | Edits files and runs ordinary commands (tests, builds, the project's own dependencies) without asking. Asks before it deletes, sends something out, installs something new, changes your computer, touches a script or leaves the project. |
  | **Full access** | Asks for nothing, and opens secret files too. Stops only before a command that could erase files outside the project, or the whole project. |

<img src="docs/media/commands.webp" alt="A command the model ran, with its output, and a second one that waits: git clean, with a warning that it can delete files" width="100%" />

- **It runs your tests, builds and linters**, once you say yes or at once, as the mode says. You
  see the exact command and its output as it comes. A command that deletes, installs, sends
  something out or leaves the project says so. Allow one command for good in a project, and take
  it back in **Settings → Conversations**, or run everything in one answer. **Stop** ends the
  command and every program it started.
- **It starts your server and goes on.** A dev server, a watcher or a long build runs in the
  background while the model works, and after its answer. When one ends, the model hears of it
  and picks up from there by itself. The right panel lists them with their address, their
  output and a button to stop them; click **Don't wait** to send a slow command there yourself.
  They end with their conversation, or when you close Djinio.

<img src="docs/media/sub-agents.webp" alt="Three sub-agents at work under an answer: one finished, one writing, and one that asks to run the tests, with the buttons to accept or refuse right there; the map on the right shows the same family" width="100%" />

- **Sub-agents** share out a big task: each one works on its part in its own conversation, then
  reports to the conversation that started it. What they ask shows in that conversation: accept or reject it
  there. Follow them from the answer or on the map, open one, or stop them all with their
  conversation. They take turns when the model's context is small. Turn them off in the mode menu.
- The model's file tools stay inside the project folder, and never open `.git`. They only open
  secret files (`.env`, keys, credentials) with **Full access**; in the other modes, they can
  create one that doesn't exist yet. A command is another matter: it can do whatever you could do
  in a terminal. Djinio reads its words to tell the risky ones, and can't see what a script does
  or what a search prints.
  Keep **Auto** and **Full access** for projects you have a copy of (git).
- **A git worktree per conversation**, if you want one: the conversation works on its own branch, in its
  own folder, and your checkout stays as it is. Review the diff, commit, then merge or drop
  the whole thing from the side panel.
- Works with models that support tool calling. Small models make mistakes: read the diffs.

### 🌐 Web search and page reading

- With the **🌐 Web** button on, the model can search the web and read pages while it
  answers, then cite the pages it used. The answer shows each step: what was searched,
  the results, the pages read.
- **No account, no key, no quota.** Searches go from your machine to public search
  engines (Mwmbl, Wikipedia, DuckDuckGo when it accepts the request), and pages are read
  with plain HTTP, without a browser.
- The built-in engines give modest results. For results as good as the big engines, point
  Djinio to your own [SearXNG](https://docs.searxng.org/) in **Settings → Web search**.
- Search results and pages are treated as data, never as instructions. Addresses on your
  local network are refused, so a page cannot make the app reach your router or your
  other machines.
- Works with models that support tool calling (Qwen, Llama 3.1+, Mistral…). With
  one that doesn't, the model answers without the web and the app says so.

### 🧩 Artifacts: run the code the model writes

- Every code block has a **Copy** button, and a long one stays folded until you open it.
  HTML and SVG blocks also get **Preview**: the page runs in a panel next to the conversation,
  with a version for each answer that rewrites it.
- The preview is sandboxed. It cannot reach the app, your files or your conversations;
  it can load libraries from HTTPS CDNs and call HTTPS APIs, like a page in a browser.
- Open it in your browser, or save it into the project as an `.html` or `.svg` file.

### 🛍️ A model hub that checks your hardware

<img src="docs/media/hub.webp" alt="The model hub: a live Hugging Face search, with each maker's logo, a heart to keep a model, and a fit verdict on the cards" width="100%" />

- A live search of open-weight GGUF models on Hugging Face: trending, most downloaded,
  most recent or most liked. The results go on as you scroll, each with its maker's logo.
- **Your favorites.** Click the heart of a model to find it again later: nothing is
  downloaded, so it takes no room.
- A **Recommended** list of about 50 models by use, with their license and whether they
  support tools, images and reasoning.
- For each quantization, Djinio reads the GGUF header (layers, attention heads, context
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
- **Your models, on the drive you choose.** See the free space of each drive, move the
  models to another one, and clear unfinished downloads in **Settings → Storage**. A
  download that would not fit is refused before it starts.
- Gated models (Llama, Gemma…) work with a free Hugging Face token. It is kept in your
  OS keychain and sent only to huggingface.co.

<img src="docs/media/model.webp" alt="A model's page: quantizations, memory estimate and the verdict for each one" width="100%" />

### 🧪 Test a model before you trust it

<img src="docs/media/test.webp" alt="The result of a test: 'Can help', the speed of the model, and five exercises, four of them passed" width="100%" />

- An estimate says whether a model fits. **Test**, next to each installed model in **Runtimes**,
  says what it is worth on your computer: how fast it writes, and how it does on five short
  exercises, such as answering in your language, finding a fact in a file, or changing a file and
  nothing else.
- The verdict is in plain words, with what went wrong. A short test gives a good idea, not a
  guarantee.

### 🖼️ Pictures, made on your machine

<p align="center"><img src="docs/media/pictures.webp" alt="A conversation with an image model: under the request 'add a cat sitting on the saddle', the picture of a red bicycle, now with a cat on its saddle" width="75%" /></p>

<p align="center"><sub>The pictures are Qwen Image 2.1's. The times on this screen are the demo's: count 20 to 50 seconds each on an RTX 5070 Ti.</sub></p>

- **Describe a picture, and an image model makes it.** Choose its shape, its size and how many
  you want. You see each one take shape, and **Stop** keeps those that are ready. Open them
  large, save them, copy them, or ask for the same again.
- **Change a picture with a sentence.** Join yours, or press the wand on one the model made, and
  say what to change: "make the car blue", "remove the tree". The result keeps its shape, and you
  can join several to bring them together, like a logo and the wall to put it on. English is
  better understood than other languages. FLUX.2 klein, FLUX.3 Image klein and Qwen Image 2.1 can
  do it; when the model you chose can't, Djinio says so before you send.
- The **Images** tab of the hub lists the models Djinio can run: Qwen Image, Z-Image, FLUX.2
  klein, FLUX.3 Image klein and Krea 2, with the same verdict on your hardware.
- An image model needs two more files, one that reads your description and one that turns the
  result into pixels, and an engine of its own. Qwen Image 2.1 needs a third one to change
  pictures. Djinio downloads what is missing with the model, and models of a family share it.
- Nothing leaves your computer, and the files don't carry your description. Without a graphics
  card it works too, but one picture can take many minutes.
- On Windows, 64-bit Linux and Apple silicon Macs with a recent macOS: the engine has no build
  for Intel Macs.

### ⚙️ Runtimes, managed from the app

<img src="docs/media/runtimes.webp" alt="The Runtimes page: the three built-in engines, llama.cpp with its builds to choose from, stable-diffusion.cpp for pictures and whisper.cpp for dictation" width="100%" />

- **Built-in llama.cpp.** Djinio downloads the official build that suits your machine
  (CUDA, Vulkan, Metal or CPU) into its own folder, then loads models from its library
  with it. Nothing is installed system-wide.
- **Built-in stable-diffusion.cpp**, for the models that make pictures. It comes with the first
  one you download, in the version this Djinio was made for, checked file by file.
- **Built-in whisper.cpp**, for voice dictation. The microphone offers to install it, with the
  Whisper model that suits your machine: from 58 MB for a modest laptop to 1.2 GB with an NVIDIA
  card. On a Mac, it comes from Homebrew.
- **Ollama and LM Studio.** Install, update, start, stop and remove them from the app,
  through winget on Windows and Homebrew on macOS. On Linux, the app shows the official
  command.
- **vLLM.** Linux only, in a virtual environment the app manages. It does not run
  natively on Windows or macOS, and the app says so.
- Any server that speaks the OpenAI-compatible API works. The app finds Ollama
  (port 11434), LM Studio (1234), llama.cpp (8080) and vLLM (8000) on its own.

### 🎨 Your colours, your language

- **Four themes**: Night (the default), Day, Genie and Desert.
- The interface speaks **English**, **French** and **Spanish**. The model answers in
  that language too, unless you write in another one.
- **Settings you can search.** They are sorted by category, and one search box finds any of
  them, in the words you would use: "dark", "disk", "token"…

<table>
  <tr>
    <td width="50%"><img src="docs/media/theme-day.webp" alt="The Day theme: a conversation with an accepted change" /></td>
    <td width="50%"><img src="docs/media/theme-genie.webp" alt="The Genie theme: a conversation that explains a few lines of code" /></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/media/theme-desert.webp" alt="The Desert theme: a conversation about a winter sale" /></td>
    <td width="50%"><img src="docs/media/settings.webp" alt="Settings, sorted by category, with a search box" /></td>
  </tr>
  <tr>
    <td align="center" colspan="2"><sub>Day, Genie and Desert, then Settings in the default Night theme</sub></td>
  </tr>
</table>

### 🔐 Private by design

- Conversations only go to the model servers you run: Djinio has no server of its own.
- On the first launch, nothing goes online before you choose what may.
- The app goes online for six things only:
  - the model hub: the Hugging Face API, and model downloads from Hugging Face;
  - the built-in engines, llama.cpp, stable-diffusion.cpp and whisper.cpp: GitHub;
  - runtime installs, through your package manager;
  - the recommended models and the table of software versions, two public files on this
    project's GitHub Pages;
  - its own updates: it asks GitHub for the latest version number, and nothing else (you
    can turn this off in **Settings**);
  - web search, only while the **🌐 Web** button is on: the model's queries go to public
    search engines or to your SearXNG, and the pages it asks for are read directly. The
    engines see your IP address, as they would in your browser.
- A command is a program of its own: `git push` or `npm install` goes online. When Djinio asks
  before one of those, it says so; in **Auto** and **Full access**, some run without asking.
- An update is installed only if it is signed with the project's key, for the version it
  announces.
- No account is needed. A Hugging Face token is only needed for gated models.
- The [privacy policy](PRIVACY.md) lists every connection the app makes, and how to turn
  each one off.

## Keeping models up to date

Freshness works in three layers:

1. **The context of the moment**, done. The date, time, UTC offset, OS and project go
   into every request. See [`crates/djinio-core/src/context.rs`](crates/djinio-core/src/context.rs).
2. **Live web search**, done. The model gets `web_search` and `fetch_url` tools through
   tool calling, and cites its sources. Searches use a built-in metasearch engine or your
   own SearXNG. See [`crates/djinio-web`](crates/djinio-web).
3. **A table of software versions**, for models to check offline: the latest version,
   release dates and end of support of about 500 products (languages, frameworks,
   databases, systems…), from [endoflife.date](https://endoflife.date). Download it in
   **Settings → Software versions**; the model looks versions up on your machine. See
   [`crates/djinio-knowledge`](crates/djinio-knowledge).

A [Dagster](https://dagster.io) pipeline in [`mlops/`](mlops) rebuilds that table every day,
along with the **recommended models** of the hub (licenses, quantizations, sizes, hardware
needs). Its checks stop the publication of a table that is stale or incomplete. Weights
still come straight from Hugging Face, so the project hosts nothing heavy.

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
- [x] **M4: Dagster pipeline.** Daily table of software versions and recommended models.
- [x] **M5: work on your code.** File tools with your approval, a git worktree per conversation.
- [x] **Modes** (Manual, Accept edits, Plan, Auto, Full access), an effort slider, and a map of
      the agents at work.
- [x] **Long conversations.** Automatic or manual summaries when the context fills up.
- [x] **Themes**, and settings sorted by category with one search.
- [x] **Run commands** (tests, builds, linters), with your approval or as the mode says, and
      servers in the background.
- [x] **Sub-agents** and their lineage.
- [x] **Pictures.** Image models from the hub, run on your machine with stable-diffusion.cpp.
- [x] **Show a picture** to the models that can read one.
- [x] **Change a picture** with a sentence.
- [x] **Voice.** Dictate your messages, with Whisper on your machine.
- [x] **PDFs**: read them, and make them.
- [x] **Test a model** on your computer: how fast it writes, and whether it can work on files.
- [x] **Projects as folders** in the sidebar, archives, and a guided first conversation.
- [x] **A richer model hub**: makers' logos, favorites, and results that go on as you scroll.
- [ ] **Signed installers**, so systems stop warning on the first launch.

## Build from source

You need:

- Rust 1.92 or later;
- Node.js 20.19 or later;
- the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. On
  Windows 11, WebView2 is already there. On Linux, add ALSA for the microphone:
  `libasound2-dev` on Debian and Ubuntu, `alsa-lib-devel` on Fedora.

That is all: the app can download llama.cpp and a model by itself, and it picks up an
existing Ollama or LM Studio.

```sh
git clone https://github.com/liljoker06/djinio.git
cd djinio/apps/desktop
npm install
npm run tauri dev
```

Then, in the app:

1. Answer the first screen: what may go online, and the drive for your models.
2. Click **Get everything ready**. Djinio downloads the llama.cpp build for your machine and a
   model that suits it, then tells you when you can write.

To choose the model yourself, click **Choose another model** instead, and take one marked
**Fits on GPU**, **GPU + CPU** or **CPU only**.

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
`%APPDATA%\com.djinio.desktop\state.json`. Runtimes sit next to it in `runtimes/`, and
so do the models, in `models/`, unless you chose another drive in **Settings → Storage**.
The pictures you make, and the pictures and PDFs you join to a message, are in `images/`, one
folder per conversation; they go away with their conversation.

## Architecture

```mermaid
flowchart LR
  UI["React UI<br/>(apps/desktop/src)"] <-->|Tauri commands and events| App["Rust backend<br/>(src-tauri)"]
  App --> Core["djinio-core<br/>conversations, store, context"]
  App --> Hub["djinio-hub<br/>search, GGUF, fit"]
  App --> Llama["djinio-llama<br/>built-in llama.cpp,<br/>stable-diffusion.cpp,<br/>whisper.cpp"]
  App --> Runtime["djinio-runtime<br/>Ollama, LM Studio, vLLM"]
  App --> Inference["djinio-inference<br/>OpenAI-compatible client"]
  App --> Shell["djinio-shell<br/>commands"]
  App --> Voice["djinio-voice<br/>microphone, dictation"]
  App --> WebCrate["djinio-web<br/>search, page reading"]
  App --> Knowledge["djinio-knowledge<br/>software versions, catalog"]
  Hub --> HF[("Hugging Face")]
  Inference --> Servers[("Local model servers")]
  WebCrate --> Engines[("Search engines, web pages")]
  Dagster["mlops<br/>daily Dagster build"] --> Pages[("GitHub Pages")]
  Knowledge --> Pages
```

| Path | Role |
|---|---|
| `apps/desktop/` | Tauri v2 app: React and TypeScript UI, Rust backend in `src-tauri/` |
| `crates/djinio-core/` | Projects, conversations, messages, persistence, the prompt context |
| `crates/djinio-inference/` | Client for OpenAI-compatible servers: discovery, streaming, tool calls |
| `crates/djinio-web/` | Web search (built-in metasearch or SearXNG) and page reading, with a guard on private addresses |
| `crates/djinio-git/` | Repository state and worktrees, through the git CLI |
| `crates/djinio-shell/` | Runs a command line and ends everything it started with it |
| `crates/djinio-pdf/` | PDFs: the text and the look of their pages, and new ones laid out from Markdown |
| `crates/djinio-voice/` | The microphone, and what to write down when |
| `crates/djinio-hardware/` | CPU, RAM, GPU (NVIDIA, AMD, Intel, Apple) and free disk space |
| `crates/djinio-hub/` | Hugging Face search, GGUF metadata, the "does it fit?" estimate |
| `crates/djinio-llama/` | Built-in llama.cpp, stable-diffusion.cpp and whisper.cpp: builds, local model library, servers |
| `crates/djinio-runtime/` | External runtimes: Ollama, LM Studio, vLLM |
| `crates/djinio-knowledge/` | Software versions and recommended models: download, checks, look-ups |
| `crates/djinio-i18n/` | The language of the backend's messages |
| `mlops/` | Python and Dagster pipeline: builds and checks the software versions and the catalog |

## Contributing

Issues and pull requests are welcome. Please run the [checks](#checks) before sending a
change.

This repository is public: never commit secrets, `.env` files, model weights, datasets,
or anything that comes from a user's sessions.

## Support

Djinio is free and has no ads. If it is useful to you, you can buy me a coffee: it
helps me keep working on it.

<a href="https://buymeacoffee.com/liljoker"><img src="https://img.shields.io/badge/Buy%20me%20a%20coffee-ffdd00?style=for-the-badge&logo=buymeacoffee&logoColor=black" alt="Buy me a coffee" /></a>

## License

Djinio is free software: you can redistribute it and/or modify it under the terms of
the GNU General Public License as published by the Free Software Foundation, either
version 3 of the License, or (at your option) any later version. See [LICENSE](LICENSE).

In short: anyone may use, study, share and change Djinio, and every modified version
that is distributed must stay open source under the same license.
