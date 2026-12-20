LampixIA runs open-weight AI models on your own computer, on the GPU or simply the CPU,
and keeps them aware of today's date. Free and open source (GPL-3.0).

## Which file do I download?

| Your computer | File |
|---|---|
| **Windows** 10 or 11 (64-bit) | `LampixIA_…_x64-setup.exe` |
| **macOS**, Apple silicon or Intel | `LampixIA_…_universal.dmg` |
| **Linux**, any distribution | `LampixIA_…_amd64.AppImage` |
| Linux: Debian, Ubuntu | `LampixIA_…_amd64.deb` |
| Linux: Fedora, openSUSE | `LampixIA-…x86_64.rpm` |

The `.msi` is the same Windows app, for managed installs.

## The first launch

These early builds are not code-signed yet, so your system warns you once before it
opens an app from an unknown publisher:

- **Windows:** on "Windows protected your PC", click **More info**, then **Run anyway**.
- **macOS:** open LampixIA once. When macOS refuses, go to **System Settings → Privacy &
  Security** and click **Open Anyway**.
- **Linux (AppImage):** make the file executable (`chmod +x LampixIA_*.AppImage`), then
  run it.

Then, in the app: install the built-in llama.cpp from **Runtimes** (one click), pick a
model in **Models**, and start a thread. The interface speaks English, French and Spanish
(**Settings**).

## Check your download

`SHA256SUMS.txt` lists the SHA-256 of every file. For example, on Windows:
`Get-FileHash LampixIA_…_x64-setup.exe`; on macOS and Linux: `shasum -a 256 <file>`.
