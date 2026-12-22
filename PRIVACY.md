# Privacy policy

Djinio runs on your computer. It has **no server of its own, no account, no analytics
and no telemetry**. Your conversations, projects and files stay on your computer: they only
go to the model servers you run (Ollama, LM Studio, vLLM or the built-in engines, usually
on this same computer).

## When Djinio goes online

On the first launch, before anything goes online, a screen asks whether Djinio may check
for updates and whether the model may search the web, and where the models go. Until you
answer it, the app makes no connection of its own.

The app connects to other systems only in the cases below. Each service sees your IP
address and the app's name and version (its user agent), as a website sees your browser;
their own privacy policies apply.

| What | Who it contacts | When | What is sent | How to turn it off |
|---|---|---|---|---|
| Update check | GitHub ([privacy](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)) | Once allowed on the first-launch screen: shortly after the app starts, then every 6 hours | A request for the latest version number | **Settings → Updates** |
| Model hub and downloads | Hugging Face ([privacy](https://huggingface.co/privacy)) | When you open **Models**, search, open a model or download one (it comes with the files it needs to make, change or read pictures). Also when you join a picture to a message for a built-in model that can't read it yet, to look for the file it lacks. The hub also shows the logo of each model's maker, checked once a day | Your search words, and the names of the models and of their makers. Your Hugging Face token, if you set one, goes to huggingface.co only | Don't use the hub |
| Hugging Face token | Hugging Face | Only if you set a token: when you save it, then once each time the app starts, to show whose account it is | The token | Remove the token in **Settings** |
| Built-in llama.cpp | GitHub | When you open **Runtimes**, and when you install or update it | A request for the list of builds, then the download | Don't open **Runtimes** |
| Built-in stable-diffusion.cpp, for image models | GitHub | When you install or update it in **Runtimes**, and with the first image model you download | The download only | Don't download image models |
| Built-in whisper.cpp, for voice dictation | GitHub, and Hugging Face for the Whisper model. On a Mac, Homebrew instead of GitHub | When you install voice dictation, and when you install or update the engine in **Runtimes** | The download only. **Never your voice** | Don't install voice dictation |
| Ollama, LM Studio | Your package manager (winget, Homebrew) | When you install, update or remove them in **Runtimes**. **Models**, **Runtimes** and the start screen also ask winget or Homebrew whether they are installed; winget may then refresh its own list of packages | What your package manager sends | Don't use these buttons. The question itself has no switch |
| Web search and page reading | Search engines: Mwmbl, [Wikipedia](https://foundation.wikimedia.org/wiki/Policy:Privacy_policy), [DuckDuckGo](https://duckduckgo.com/privacy), or your own SearXNG; the websites the model reads | Only while the **🌐 Web** button is on, when the model decides to search or to read a page | The model's search words, the addresses of the pages it reads | The **🌐 Web** button, for each message |
| Software versions table | The project's GitHub Pages site ([privacy](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)) | When you click **Download** or **Check for update** in **Settings**. While **Update automatically** is on: a small index when you open that page of Settings and the table is not downloaded, to show its size; once it is, a check when the app starts and every 12 hours | A request for the files | **Settings → Software versions → Update automatically** |
| Recommended models | The same site | When you open **Models**, at most every 6 hours (every 5 minutes after a failure) | A request for the files | The same setting |
| Commands the model runs | Whatever the command contacts (`git push`, `npm install`…) | When you accept a command, or when it runs without asking: one you always allow in that project, an ordinary one in **Auto** mode, any with **Full access** | What that program sends. With **Full access**, the model can also read the project's secret files (`.env`, keys) | The **Manual** and **Accept edits** modes ask before each command. **Settings → Conversations** lists the ones you always allow |
| Artifact previews | Whatever the previewed page loads (libraries from HTTPS sites, for example) | When you open the preview of a page written by the model | What that page requests, like any web page | Don't open previews |

Addresses on your local network are refused when the model reads pages, so a web page
cannot make the app reach your other devices.

## What stays on your computer

- The app's state (projects, conversations, settings) is one JSON file in the app data folder
  (on Windows, `%APPDATA%\com.djinio.desktop`). Runtimes sit next to it, and so do the
  models unless you chose another folder or drive for them (**Settings → Storage**).
- The pictures you make are PNG files in the same folder, under `images`, one folder per
  conversation. Deleting a conversation deletes its pictures; the ones you saved elsewhere stay. The files
  don't contain the description you wrote.
- The pictures you join to a message are kept in the same place, and go away with their conversation
  too. Djinio keeps a copy it makes smaller, without what the original file says of the place, the
  date or the camera. It goes to the model you chose, on your computer, with each message of that
  conversation; the original stays as it is.
- The PDFs you join to a message are kept there too, with the text Djinio read in them, and go away
  with their conversation. They are read on your computer, and nothing in them is run. Their text, or the
  pictures of their pages for a scan, goes to the model you chose.
- **Your voice**, when you dictate. The microphone is only open while its button is lit, and closes
  by itself after two minutes of silence. A Whisper model writes your words on your computer; the
  sound stays in memory for that time and is never saved.
- Your Hugging Face token, if you set one, is kept in your system's keychain (Windows
  Credential Manager, macOS Keychain, Secret Service on Linux).
- To remove everything, uninstall the app and delete that folder; also the models folder if
  you chose another one, and the Hugging Face token if you set one (**Settings**, before you
  uninstall, or your system's keychain).

## Changes

This policy lives in the [repository](https://github.com/liljoker06/djinio/blob/main/PRIVACY.md);
its history shows every change.
