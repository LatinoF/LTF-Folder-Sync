<div align="center">

<img src="docs/images/logo.png" width="96" alt="LTF Folder Sync logo">

# LTF Folder Sync

**Keeps folders in sync between this PC, network shares, Nextcloud, WebDAV, OneDrive, Google Drive, and MEGA, and shows the clouds as drives.**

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
- **Many places**: folders on this PC, network drives, shared folders on a NAS or another PC, Nextcloud, any WebDAV server, OneDrive (personal, work, or school), Google Drive (personal and Workspace, with shared drives), and MEGA.
- **Easy accounts**: pick a service, sign in, and add a sync right away. It lists the shares of a server, and spots a Nextcloud server entered as WebDAV.
- **Clouds as drives**: give OneDrive, Google Drive, MEGA, Nextcloud, or WebDAV a drive letter, with the real size of the account and all of its files. Open, add, change, rename, and delete them in Explorer and any program.
- **Status in Explorer**: synced folders and everything in them can have a badge: a green check when in sync, blue arrows while syncing or waiting for it, a red mark when something needs you, and a gray pause when the sync is off.
- **When you want**: on every change, every few minutes to once a day, or only by hand. Each sync can be turned off with its switch. It goes on in the tray, where the sync arrows turn while a sync runs.
- **Your view**: show the syncs as a table, tiles, or rows, with the buttons at the top of the page.
- **Nothing lost by mistake**: a change wins over a deletion, a file changed on both sides is kept twice, a folder that is not there is never taken as "everything was deleted", and unusually many deletions wait for you to agree. Files deleted or replaced on this PC or on a share are kept for 30 days.
- **Activity**: what was copied, deleted, or could not be synced, with a separate list of problems, and a notification when a sync fails or waits for you.
- **Tunable**: files and syncs at once, how long to wait after a change, and how often servers are checked.
- **Leave out** files and folders by name or pattern, such as `*.tmp; cache`.
- **Safe sign-in**: Nextcloud, OneDrive, and Google Drive sign in in your browser; passwords and tokens are kept encrypted for your Windows user only.
- **Fluent design**: light and dark themes, accent colors, icon libraries, and fonts. **Updates** from GitHub releases.

![Edit a sync](docs/images/editor.png)

![Drives](docs/images/drives.png)

![Accounts](docs/images/accounts.png)

![Add an account](docs/images/add-account.png)

![Activity](docs/images/activity.png)

## Accounts

- **OneDrive**: click *Sign in with Microsoft* and approve in your browser; personal, work, and school accounts work. Some companies only allow apps from a verified publisher, so a work account may need its admin's approval. Under *Use my own app registration* you can sign in through an app of your own in [Microsoft Entra](https://entra.microsoft.com) instead: platform *Mobile and desktop applications* with the redirect address `http://localhost`, and the delegated Microsoft Graph permissions `Files.ReadWrite`, `User.Read`, and `offline_access`.
- **Google Drive**: click *Sign in with Google*. Google has not verified this app, so it shows a warning first: choose *Advanced* and go on. Leave the box for access to your files checked. In Google Workspace, the administrator may have to allow the app. Shared drives are under *Shared drives* when you choose a folder. Google Docs, Sheets, Slides, and shortcuts have no content of their own and are left out; a folder with one of them in it is not deleted.
- **Nextcloud** creates an app password when you sign in in the browser. It can be revoked in Nextcloud under *Security*.
- **MEGA** keeps a session, not your password. The first sign-in can take a minute, as MEGA asks for a small proof of work.

## Drives

Add a drive on the **Drives** page: choose the account, a folder in it or all of it, and a letter. One account can have several drives. This needs [WinFsp](https://winfsp.dev/rel/), a free driver that is installed once.

- Opening a folder only gets the list of what is in it. Files are downloaded when a program reads them, and only the parts that are read; Explorer itself reads some for thumbnails. A program that reads from front to back, such as a video player or a copy, gets what comes next ahead of time, over several connections. So do small files that are opened one after the other.
- What was read is kept in `%LOCALAPPDATA%\LTF\LTF Folder Sync\Drives`, up to 4 GB, and deleted when the app ends.
- Changes are kept on this PC first and uploaded a moment after the file is closed. What was not uploaded yet waits, also through a restart. The Drives page shows how many files wait.
- When somebody else changed the same file in the meantime, both versions are kept.
- Changes made elsewhere show up within about 30 seconds, or after a refresh.
- Deleted files go to the recycle bin of the service and not to the one of Windows. A plain WebDAV server may have none.
- The drive is there while the app runs. An account that does not tell its size shows 1 TB, and one with more in it than its plan allows is shown as full.
- Shared folders of others and notebooks in OneDrive are not shown.

Drives use WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos, https://github.com/winfsp/winfsp.

## Badges in Explorer

Switch them on under **Settings > Sync > Sync status in Explorer**. Windows asks for an administrator once, and Explorer has to restart.

- They are on folders of this PC, network drives, and shares, while the app runs. A file on this PC that was changed after the last sync loses its check at once; on a network drive or share, with the next sync.
- Files that are left out, links, and extra files on the right side of a backup have none.
- On the drives of accounts, files that still have to be uploaded have blue arrows until they are there, and a red mark if the upload failed. It is tried again by itself.
- They are at the bottom left of the icon. If an update brings new ones, the setting says so: switch it off and on, and restart Explorer.
- Windows shows only the first 15 kinds of badges of all programs together, and this app adds four. Others may disappear, such as those for symbolic links.
- Switch them off before you delete the app, so that nothing stays in Windows.

## Limits

- It syncs files and folders, not permissions or attributes.
- Servers do not tell about changes: they are checked at the chosen interval, and every 10 minutes for "On every change".
- Files open in another program are tried again at the next sync.

This project is not affiliated with Microsoft, Google, Nextcloud, or MEGA.

## Install

1. Download `LTF-Folder-Sync.exe` from the [latest release](https://github.com/LatinoF/LTF-Folder-Sync/releases/latest). It is a single file, with nothing to install.
2. It needs the [Windows App Runtime](https://learn.microsoft.com/windows/apps/windows-app-sdk/downloads) and the [Visual C++ Redistributable](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist).

New versions can be installed from **Settings > General**, or automatically.

## Build

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

This needs Rust with the `x86_64-pc-windows-msvc` target, Visual C++ Build Tools, and the Windows SDK. `uv run tests/servers.py cargo test server -- --ignored` tests the WebDAV, Nextcloud, OneDrive, Google Drive, and MEGA code against local stand-ins, and `uv run tests/servers.py uv run tests/drives.py` a whole drive.

Google Drive needs a registration of your own: create a client for a *Desktop app* in the [Google Cloud console](https://console.cloud.google.com/auth/clients), enable the Google Drive API, and save the downloaded file as `google-client.json` here before building. Without it, the app is built without Google Drive.

## Privacy

The app has no server, no analytics, and no ads: files go only between your PC and the places you choose. See the [privacy policy](PRIVACY.md).

## License

[MIT](LICENSE). Bundled fonts, icons, and service logos keep their own licenses, listed in [`assets/licenses`](assets/licenses). The vendored `windows-reactor` crate is under MIT or Apache 2.0, and the vendored `mega` crate is under MIT or Apache 2.0, with the changes listed in [`vendor/mega/LTF-CHANGES.md`](vendor/mega/LTF-CHANGES.md).