<div align="center">

<img src="docs/images/logo.png" width="96" alt="LTF Folder Sync logo">

# LTF Folder Sync

**Keeps folders in sync between this PC, network shares, Nextcloud, WebDAV, OneDrive, and MEGA.**

[![Release](https://img.shields.io/github/v/release/LatinoF/LTF-Folder-Sync?style=flat-square)](https://github.com/LatinoF/LTF-Folder-Sync/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=flat-square&logo=windows)
![Rust](https://img.shields.io/badge/Rust-WinUI%203-B7410E?style=flat-square&logo=rust)
![AI-assisted](https://img.shields.io/badge/AI-assisted-8A2BE2?style=flat-square)

</div>

> [!NOTE]
> **AI-assisted project.** The code was written largely with AI tools, under the author's direction.

![Folders](docs/images/folders.png)

## Features

- **Three kinds of sync**: two-way, mirror (the second folder becomes an exact copy), and backup (copies, never deletes).
- **Many places**: folders on this PC, network drives, shared folders on a NAS or another PC, Nextcloud, any WebDAV server, OneDrive (personal, work, or school), and MEGA.
- **Easy accounts**: pick a service, sign in, and add a sync right away. It lists the shares of a server, and spots a Nextcloud server entered as WebDAV.
- **When you want**: on every change, every few minutes to once a day, or only by hand. Each sync can be turned off with its switch. It goes on in the tray, where the sync arrows turn while a sync runs.
- **Your view**: show the syncs as a table, tiles, or rows, with the buttons at the top of the page.
- **Nothing lost by mistake**: a change wins over a deletion, a file changed on both sides is kept twice, a folder that is not there is never taken as "everything was deleted", and unusually many deletions wait for you to agree. Files deleted or replaced on this PC or on a share are kept for 30 days.
- **Activity**: what was copied, deleted, or could not be synced, with a separate list of problems, and a notification when a sync fails or waits for you.
- **Tunable**: files and syncs at once, how long to wait after a change, and how often servers are checked.
- **Leave out** files and folders by name or pattern, such as `*.tmp; cache`.
- **Safe sign-in**: Nextcloud and OneDrive sign in in your browser; passwords and tokens are kept encrypted for your Windows user only.
- **Fluent design**: light and dark themes, accent colors, icon libraries, and fonts. **Updates** from GitHub releases.

![Edit a sync](docs/images/editor.png)

![Add an account](docs/images/add-account.png)

![Activity](docs/images/activity.png)

## Accounts

- **OneDrive**: click *Sign in with Microsoft* and approve in your browser; personal, work, and school accounts work. Some companies only allow apps from a verified publisher, so a work account may need its admin's approval. Under *Use my own app registration* you can sign in through an app of your own in [Microsoft Entra](https://entra.microsoft.com) instead: platform *Mobile and desktop applications* with the redirect address `http://localhost`, and the delegated Microsoft Graph permissions `Files.ReadWrite`, `User.Read`, and `offline_access`.
- **Nextcloud** creates an app password when you sign in in the browser. It can be revoked in Nextcloud under *Security*.
- **MEGA** keeps a session, not your password. The first sign-in can take a minute, as MEGA asks for a small proof of work.

## Limits

- It syncs files and folders, not permissions or attributes.
- Servers do not tell about changes: they are checked at the chosen interval, and every 10 minutes for "On every change".
- Files open in another program are tried again at the next sync.

This project is not affiliated with Microsoft, Nextcloud, or MEGA.

## Install

1. Download `LTF-Folder-Sync.exe` from the [latest release](https://github.com/LatinoF/LTF-Folder-Sync/releases/latest). It is a single file, with nothing to install.
2. It needs the [Windows App Runtime](https://learn.microsoft.com/windows/apps/windows-app-sdk/downloads) and the [Visual C++ Redistributable](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist).

New versions can be installed from **Settings > General**, or automatically.

## Build

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

This needs Rust with the `x86_64-pc-windows-msvc` target, Visual C++ Build Tools, and the Windows SDK. `uv run tests/servers.py cargo test server -- --ignored` tests the WebDAV, Nextcloud, OneDrive, and MEGA code against local stand-ins.

## License

[MIT](LICENSE). Bundled fonts, icons, and service logos keep their own licenses, listed in [`assets/licenses`](assets/licenses). The vendored `windows-reactor` crate is under MIT or Apache 2.0, and the vendored `mega` crate is under MIT or Apache 2.0, with the changes listed in [`vendor/mega/LTF-CHANGES.md`](vendor/mega/LTF-CHANGES.md).