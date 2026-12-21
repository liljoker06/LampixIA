Djinio runs open-weight AI models on your own computer, on the GPU or simply the CPU,
and keeps them aware of today's date. Free and open source (GPL-3.0).

## New in 0.1.8

- **Auto is really automatic.** It now runs ordinary commands (tests, builds, the project's own
  dependencies) without asking, and no longer asks about every settings file. It still asks
  before it deletes, sends something out, installs something new or leaves the project.
- **Full access, a new mode.** The model asks for nothing and can open `.env` and other secret
  files. Djinio only stops it before a command that could erase files outside the project, or
  the whole project. It explains this and asks you once.
- **Change the mode while it works.** The answer in progress and its sub-agents follow at once,
  and what was waiting goes on.
- **Answer sub-agents from the main thread.** What they ask shows right there, with its buttons.
  **Run everything in this answer** covers them too.
- **Servers and long commands go on in the background.** The model starts your dev server, uses
  it and keeps working. When a long build ends, it hears of it and continues by itself. The
  right panel shows what is running, its address and its output, with a button to stop it.
- **Show it a picture.** Paste, drop or choose pictures with your message, and ask about them.
  Many models can read them: new ones come with the file they need for that, and Djinio offers to
  download it for those you already have.
- **Change a picture with a sentence.** Join yours, or take one the model just made, and say what
  to change, in English if you can: these models understand it better. It works with FLUX.2 klein,
  FLUX.3 Image klein and Qwen Image 2.1. If you already have Qwen Image 2.1, Djinio offers to
  download the one file it lacks for that.
- **Dictate your messages.** Press the microphone, or `Ctrl+Shift+D`, and speak: your words are
  written in the message box as you go. A Whisper model listens on your computer, and your voice
  never leaves it. Choose the model that suits your machine, from 58 MB. On a Mac, it needs
  [Homebrew](https://brew.sh).
- **No model left behind (Windows).** If Djinio crashes or is killed, the engine that runs the
  model now stops with it, and gives the graphics memory back.

Coming from LampixIA (0.1.4 or older)? The app is now called **Djinio**. The update replaces the
old one and keeps your conversations, models and settings.

## Which file do I download?

| Your computer | File |
|---|---|
| **Windows** 10 or 11 (64-bit) | `Djinio-windows-x64-setup.exe` |
| **macOS**, Apple silicon or Intel | `Djinio-macos-universal.dmg` |
| **Linux**, any distribution | `Djinio-linux-x86_64.AppImage` |
| Linux: Debian, Ubuntu | `Djinio-linux-amd64.deb` |
| Linux: Fedora, openSUSE | `Djinio-linux-x86_64.rpm` |

`Djinio-windows-x64.msi` is the same Windows app, for managed installs. You can ignore
`latest.json` and `Djinio-macos-universal.app.tar.gz`: the app uses them to update itself.

## The first launch

These early builds are not code-signed yet, so your system warns you once before it
opens an app from an unknown publisher:

- **Windows:** on "Windows protected your PC", click **More info**, then **Run anyway**.
- **macOS:** open Djinio once. When macOS refuses, go to **System Settings → Privacy &
  Security** and click **Open Anyway**.
- **Linux (AppImage):** make the file executable
  (`chmod +x Djinio-linux-x86_64.AppImage`), then run it.

Then a screen asks what may go online (update checks, web search) and which drive your
models go to: nothing connects before you answer. After that, install the built-in
llama.cpp from **Runtimes** (one click), pick a model in **Models**, and start a thread.
The interface speaks English, French and Spanish (**Settings**).

## Updates

You only install Djinio once. When a new version is out, the app offers it: click
**Update and restart**, and it downloads, checks and installs it by itself. The app only
accepts an update signed with the project's key. You can turn the check off in
**Settings**.

## Privacy and code signing

Djinio has no server of its own and collects nothing: the [privacy policy](https://github.com/liljoker06/djinio/blob/main/PRIVACY.md)
lists every connection it makes. How the installers will be signed: [code signing policy](https://github.com/liljoker06/djinio/blob/main/CODE_SIGNING_POLICY.md).

## Check your download

`SHA256SUMS.txt` lists the SHA-256 of every file. For example, on Windows:
`Get-FileHash Djinio-windows-x64-setup.exe`; on macOS and Linux: `shasum -a 256 <file>`.
