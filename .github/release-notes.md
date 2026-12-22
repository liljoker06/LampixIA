Djinio runs open-weight AI models on your own computer, on the GPU or simply the CPU,
and keeps them aware of today's date. Free and open source (GPL-3.0).

## New in 0.1.9

- **Give it a PDF, or ask for one.** Join a lease, an invoice or a manual to your message and ask
  about it. Scanned pages work too, with a model that reads pictures. Any answer can be saved as
  a PDF, and in a project the model can write one from your files. All of it happens on your
  computer.
- **Ready in one click.** The first time, **Get everything ready** picks a free model for your
  computer and downloads it with what it needs to run. Then you chat, even offline.
- **Test a model on your computer.** In a minute or two, Djinio measures how fast it writes and
  whether it can really work on files, then tells you in plain words what to expect.
- **A folder for each project.** Your conversations are arranged by project on the left. Archive
  those you are done with, or remove a project: your files stay where they are. On the right,
  finished agents leave the list in one click.
- **A better place to find models.** Each one shows the logo of who made it, more of them load as
  you scroll, and a click on the heart keeps one in **My favorites** without downloading it.
- **Small models get more done.** They answer in your language more often, find your files more
  easily, and Djinio sends back a PDF they left with holes in it.
- **Clearer messages.** Notifications say what happened and offer the button to act on it.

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
models go to: nothing connects before you answer. After that, click **Get everything
ready**, or choose a model yourself in **Models**, and start a conversation.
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
