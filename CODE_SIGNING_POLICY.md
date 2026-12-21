# Code signing policy

> **Status: not in effect yet.** The Windows installers are not code-signed today: the
> project is applying for the program below. This page describes how signing will work, and
> will say from which version on it applies.

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by
[SignPath Foundation](https://signpath.org).

## What will be signed

- **Windows installers** (`Djinio-windows-x64-setup.exe` and `Djinio-windows-x64.msi`),
  with an Authenticode certificate issued to SignPath Foundation.
- They are built from the tagged source of this repository by the GitHub Actions workflow
  [`release.yml`](.github/workflows/release.yml), on GitHub-hosted runners. SignPath checks
  that origin before signing, and every signing request is approved by hand.
- Only Djinio's own code is signed. Libraries come from public open source packages,
  listed in `Cargo.lock` and `apps/desktop/package-lock.json`.
- macOS builds are not signed, and Linux packages don't need it. Every release lists the
  SHA-256 of each file in `SHA256SUMS.txt`.
- In-app updates are also signed with the project's own update key (minisign): the app
  installs only those.

## Team roles

- Committers and reviewers: [liljoker06](https://github.com/liljoker06)
- Approvers: [liljoker06](https://github.com/liljoker06)

Changes from other contributors come through pull requests, reviewed by a committer before
they are merged. Everyone with one of these roles must use multi-factor authentication on
GitHub and on SignPath.

## Privacy

Djinio has no server of its own and collects no data. It contacts other systems only in
the cases listed in the [privacy policy](PRIVACY.md), and each of them can be avoided or
turned off.
