Djinio runs open-weight AI models on your own computer, on the GPU or simply the CPU,
and keeps them aware of today's date. Free and open source (GPL-3.0).

## New in 0.1.5

- **A new name and a new lamp.** LampixIA becomes **Djinio**, with an opening screen to match.
- **It works on your code.** The model reads the project's files and edits them, in four modes:
  Manual (asks before every change), Accept edits, Plan and Auto. `Shift+Tab` switches. A
  thread can have its own git worktree, so your checkout stays as it is.
- **An effort slider** says how long a reasoning model thinks before it answers.
- **A map of your agents.** Several threads work side by side; the right panel shows what each
  one is doing right now.
- **Long conversations keep going**: the beginning is summarised when the model's context fills
  up, automatically or with `/compact`.
- **Your colours**: four themes, one of them light.
- **Tidier**: a sidebar that folds away, settings by category with one search, long code folded
  until you open it.
- **Your models on the drive you choose**, and a first-launch screen that asks before anything
  goes online.

## Which file do I download?

| Your computer | File |
|---|---|
| **Windows** 10 or 11 (64-bit) | `LampixIA-windows-x64-setup.exe` |
| **macOS**, Apple silicon or Intel | `LampixIA-macos-universal.dmg` |
| **Linux**, any distribution | `LampixIA-linux-x86_64.AppImage` |
| Linux: Debian, Ubuntu | `LampixIA-linux-amd64.deb` |
| Linux: Fedora, openSUSE | `LampixIA-linux-x86_64.rpm` |

`LampixIA-windows-x64.msi` is the same Windows app, for managed installs. You can ignore
`latest.json` and `LampixIA-macos-universal.app.tar.gz`: the app uses them to update itself.

The app is called **Djinio**; its files, and its entry in your system's list of apps, keep the
project's first name, LampixIA.

## The first launch

These early builds are not code-signed yet, so your system warns you once before it
opens an app from an unknown publisher:

- **Windows:** on "Windows protected your PC", click **More info**, then **Run anyway**.
- **macOS:** open Djinio once. When macOS refuses, go to **System Settings → Privacy &
  Security** and click **Open Anyway**.
- **Linux (AppImage):** make the file executable
  (`chmod +x LampixIA-linux-x86_64.AppImage`), then run it.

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

Djinio has no server of its own and collects nothing: the [privacy policy](https://github.com/liljoker06/LampixIA/blob/main/PRIVACY.md)
lists every connection it makes. How the installers will be signed: [code signing policy](https://github.com/liljoker06/LampixIA/blob/main/CODE_SIGNING_POLICY.md).

## Check your download

`SHA256SUMS.txt` lists the SHA-256 of every file. For example, on Windows:
`Get-FileHash LampixIA-windows-x64-setup.exe`; on macOS and Linux: `shasum -a 256 <file>`.
