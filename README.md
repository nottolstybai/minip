<p align="center"><img src="docs/icon.png" width="88" alt=""></p>

<h1 align="center">minip</h1>

<p align="center">A tiny Yandex Music player that lives in the tray and pops up over everything.</p>

<p align="center"><img src="docs/player.png" width="440" alt="minip playing Ikimonogakari, ブルーバード: cover, title, the dot equalizer in the cover's colors, the search line"></p>

## Use

| | |
|---|---|
| Show / hide | <kbd>Win</kbd>+<kbd>Y</kbd> or the tray (menu bar) icon |
| Search | start typing, <kbd>↑</kbd> <kbd>↓</kbd> to pick, <kbd>Enter</kbd> to play |
| Your music | <kbd>↓</kbd> in the empty line: My Wave, liked tracks, playlists |
| Play / pause | <kbd>Space</kbd> or the media keys |
| Next / previous | <kbd>Alt</kbd>+<kbd>→</kbd> / <kbd>Alt</kbd>+<kbd>←</kbd> |
| Seek | click the line under the visualizer or <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>→</kbd> / <kbd>←</kbd> |
| Volume | <kbd>Alt</kbd>+<kbd>↑</kbd> / <kbd>Alt</kbd>+<kbd>↓</kbd> |
| Like / dislike | <kbd>Ctrl</kbd>+<kbd>L</kbd> / <kbd>Ctrl</kbd>+<kbd>D</kbd> or the heart |
| Lyrics | <kbd>Ctrl</kbd>+<kbd>T</kbd> |
| Visualizer style | click it or press <kbd>Tab</kbd>: equalizer, silhouette, oscilloscope |
| All commands | <kbd>Ctrl</kbd>+<kbd>K</kbd>; pick one to set your own shortcut |
| Global hotkeys | <kbd>Ctrl</kbd>+<kbd>,</kbd> |

On a Mac press <kbd>⌘</kbd> wherever the table says Win, Ctrl or Alt: <kbd>⌘</kbd><kbd>Y</kbd>, <kbd>⌘</kbd><kbd>→</kbd>, <kbd>⌘</kbd><kbd>L</kbd>, <kbd>⌘</kbd><kbd>K</kbd>. <kbd>⌘</kbd><kbd>Q</kbd> quits.

## Install

Download `minip.exe` from the [latest release](../../releases/latest), run it and enter the code it shows at [ya.ru/device](https://ya.ru/device). To build and install it yourself: `scripts\install-windows.ps1`.

On a Mac (Apple Silicon) download `minip-macos-arm64.zip`, unzip it and move `minip.app` to Applications. The app is not notarized, so the first launch needs System Settings → Privacy & Security → Open Anyway. To build and install it yourself: `scripts/macos-app.sh --install`.

Unofficial client. Needs a Yandex account; full tracks need Plus.
