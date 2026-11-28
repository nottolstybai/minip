# yminip

A tiny Yandex Music player for Windows and macOS. It lives in the tray, pops up over everything on <kbd>Win</kbd>+<kbd>Y</kbd> (<kbd>⌘</kbd><kbd>Y</kbd>), plays search results and My Wave, and draws a visualizer in the cover's colors. About 9 MB of RAM, no CPU while hidden.

## Build

```sh
cargo wbuild --release -p yminip   # Windows .exe from WSL (needs mingw-w64)
scripts/install-windows.sh         # build, install, add shortcuts
cargo build --release -p yminip    # macOS (not tested yet)
```

Unofficial client. Needs a Yandex account; full tracks need Plus.
