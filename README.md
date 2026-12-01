<p align="center"><img src="docs/icon.png" width="88" alt=""></p>

<h1 align="center">minip</h1>

<p align="center">A fast, keyboard-first Yandex Music mini player built with Rust and gpui.</p>

<p align="center"><img src="docs/player.png" width="440" alt="minip playing Ikimonogakari, ブルーバード: cover, title, the dot equalizer in the cover's colors, the search line"></p>

## The idea

minip is a mini player for Yandex Music written in Rust on [gpui](https://github.com/zed-industries/zed/tree/main/crates/gpui), the GPU-accelerated UI framework behind the Zed editor, and [gpui-kit](https://crates.io/crates/gpui-kit). It is built for the keyboard: call it up with <kbd>Win</kbd>+<kbd>Y</kbd> (<kbd>⌘</kbd><kbd>Y</kbd> on a Mac), type a song, press <kbd>Enter</kbd>, and it hides again. Every action is a command in the palette, with a shortcut you can change.

## Use

| | Windows | macOS |
|---|---|---|
| Show / hide | <kbd>Win</kbd>+<kbd>Y</kbd> or the tray icon | <kbd>⌘</kbd><kbd>Y</kbd> or the menu bar icon |
| Search | type, <kbd>↑</kbd> <kbd>↓</kbd>, <kbd>Enter</kbd> | same |
| Your music | <kbd>↓</kbd> in the empty line: My Wave, liked tracks, playlists | same |
| Play / pause | <kbd>Space</kbd> (starts My Wave if nothing is playing) or the media keys | same |
| Back / hide | <kbd>Esc</kbd> | same |
| All commands | <kbd>Ctrl</kbd>+<kbd>K</kbd> | <kbd>⌘</kbd><kbd>K</kbd> |
| Global hotkeys | <kbd>Ctrl</kbd>+<kbd>,</kbd> | <kbd>⌘</kbd><kbd>,</kbd> |

Everything else — next and previous, volume, like, lyrics, visualizer style, pin — is in the palette next to its shortcut.

## Install

**Windows.** Download `minip.exe` from the [latest release](../../releases/latest) and run it. To build and install it yourself: `scripts\install-windows.ps1`.

**macOS (Apple Silicon).** Download `minip-macos-arm64.zip`, unzip it and move `minip.app` to Applications. The app is not notarized, so the first launch needs System Settings → Privacy & Security → Open Anyway. To build and install it yourself: `scripts/macos-app.sh --install`.

On the first launch minip shows a code and copies it to the clipboard: paste it at [ya.ru/device](https://ya.ru/device).

Unofficial client. Needs a Yandex account; full tracks need Plus.
