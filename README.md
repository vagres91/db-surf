# Surf

A small private browser in DotBase style, for DotOS and any Linux, and for Windows.

- One bar on the left: back, forward, reload, address, bookmarks, history, downloads, tabs, settings
- Shields: blocks ads and trackers with EasyList and EasyPrivacy (Brave's `adblock` engine), with a switch per site
- Private windows that keep nothing on disk
- Reader view, find on page, zoom, full screen with the window buttons in the corner
- Dark and light themes

## Install

Download from [Releases](../../releases):

- **Linux** (Debian, Ubuntu, DotOS): `db-surf_<version>_amd64.deb`, then `sudo apt install ./db-surf_*_amd64.deb`
- **Windows 10/11**: `Surf_<version>_x64.exe`, run it. It uses Microsoft's WebView2, which Windows already has.

It is also in the DotBase Store.

## Shortcuts

| | |
|---|---|
| Ctrl+T / Ctrl+W / Ctrl+Shift+T | New tab / close tab / reopen closed tab |
| Ctrl+L | Address |
| Ctrl+F | Find on page |
| Ctrl+Tab, Ctrl+1…9 | Switch tabs |
| Alt+Left / Alt+Right | Back / forward |
| Ctrl+D | Bookmark |
| Ctrl+Shift+N | Private window |
| F11 | Full screen |

## Build

```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev   # Linux only
cargo build --release
packaging/build-deb.sh                                 # Linux: dist/db-surf_<version>_amd64.deb
```

Rust with [`tao`](https://github.com/tauri-apps/tao) and [`wry`](https://github.com/tauri-apps/wry): WebKitGTK on Linux, WebView2 on Windows.

The package is called `db-surf` because Debian already has a browser called `surf`. Licensed under the Mozilla Public License 2.0.
