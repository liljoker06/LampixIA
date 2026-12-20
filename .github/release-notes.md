LampixIA runs open-weight AI models on your own computer, on the GPU or simply the CPU,
and keeps them aware of today's date. Free and open source (GPL-3.0).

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

## The first launch

These early builds are not code-signed yet, so your system warns you once before it
opens an app from an unknown publisher:

- **Windows:** on "Windows protected your PC", click **More info**, then **Run anyway**.
- **macOS:** open LampixIA once. When macOS refuses, go to **System Settings → Privacy &
  Security** and click **Open Anyway**.
- **Linux (AppImage):** make the file executable
  (`chmod +x LampixIA-linux-x86_64.AppImage`), then run it.

Then, in the app: install the built-in llama.cpp from **Runtimes** (one click), pick a
model in **Models**, and start a thread. The interface speaks English, French and Spanish
(**Settings**).

## Updates

You only install LampixIA once. When a new version is out, the app offers it: click
**Update and restart**, and it downloads, checks and installs it by itself. The app only
accepts an update signed with the project's key. You can turn the check off in
**Settings**.

## Check your download

`SHA256SUMS.txt` lists the SHA-256 of every file. For example, on Windows:
`Get-FileHash LampixIA-windows-x64-setup.exe`; on macOS and Linux: `shasum -a 256 <file>`.
