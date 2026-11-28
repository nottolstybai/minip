<p align="center"><img src="docs/icon.png" width="88" alt=""></p>

<h1 align="center">minip</h1>

<p align="center">A tiny Yandex Music player that lives in the tray and pops up over everything.</p>

<p align="center"><img src="docs/player.png" width="440" alt="minip playing Ikimonogakari, ブルーバード: cover, title, a visualizer in the cover's colors, controls"></p>

## Use

| | |
|---|---|
| Show / hide | <kbd>Win</kbd>+<kbd>Y</kbd> (<kbd>⌘</kbd><kbd>Y</kbd> on macOS) or the tray icon |
| Search | start typing, <kbd>↑</kbd> <kbd>↓</kbd> to pick, <kbd>Enter</kbd> to play |
| Play / pause | <kbd>Space</kbd> or the media keys |
| Seek | click the line under the visualizer |
| Visualizer style | click it or press <kbd>Tab</kbd>: bars, mirror, oscilloscope, sparks |
| Settings | <kbd>Ctrl</kbd>+<kbd>,</kbd> (<kbd>⌘</kbd><kbd>,</kbd>): hotkeys, account |

## Install

Download `minip.exe` from the [latest release](../../releases/latest), run it and enter the code it shows at [ya.ru/device](https://ya.ru/device). To build it yourself: `cargo build --release -p minip`.

On a Mac (Apple Silicon) download `minip-macos-arm64.zip`, unzip it and move `minip.app` to Applications. The app is not notarized, so the first launch needs System Settings → Privacy & Security → Open Anyway. To build and install it yourself: `scripts/macos-app.sh --install`.

Unofficial client. Needs a Yandex account; full tracks need Plus.
