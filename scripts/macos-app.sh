#!/usr/bin/env bash
# Собрать minip.app (target/release/minip.app) на macOS:
#   scripts/macos-app.sh            — только собрать;
#   scripts/macos-app.sh --install  — ещё и поставить в /Applications (и перезапустить,
#                                     если плеер работал).
# Голый бинарь Finder открывает в Терминале, а .app — как программу, без значка в Dock.
# Подпись ad-hoc: без неё macOS на Apple Silicon не запустит программу вовсе.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release -p minip

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
app=target/release/minip.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/minip "$app/Contents/MacOS/minip"
cp crates/app/assets/icon.icns "$app/Contents/Resources/minip.icns"
sed "s/@VERSION@/$version/g" crates/app/assets/Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app"
echo "Собрано: $app"

if [ "${1:-}" = "--install" ]; then
    was_running=0
    if pgrep -xq minip; then
        was_running=1
        pkill -x minip
        sleep 0.5
    fi
    rm -rf /Applications/minip.app
    cp -R "$app" /Applications/
    echo "Установлено: /Applications/minip.app"
    if [ "$was_running" = 1 ]; then open /Applications/minip.app; fi
fi
