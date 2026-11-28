#!/usr/bin/env bash
# Собрать релиз и поставить плеер на Windows (из WSL):
#   %LOCALAPPDATA%\Programs\minip\minip.exe + ярлыки на рабочем столе и в «Пуске».
# Повторный запуск обновляет установленную копию (и перезапускает её, если она работала).
set -euo pipefail
cd "$(dirname "$0")/.."
. ~/.cargo/env
cargo wbuild --release -p minip

ps() { powershell.exe -NoProfile -Command "$1" | tr -d '\r'; }
dir_win="$(ps '[Environment]::GetFolderPath("LocalApplicationData")')\\Programs\\minip"
exe_win="$dir_win\\minip.exe"
mkdir -p "$(wslpath "$dir_win")"

# Запущенный плеер держит файл: закрываем только установленную копию, не другие.
was_running="$(ps "@(Get-Process minip -ErrorAction SilentlyContinue | Where-Object { \$_.Path -eq '$exe_win' }).Count")"
ps "Get-Process minip -ErrorAction SilentlyContinue | Where-Object { \$_.Path -eq '$exe_win' } | Stop-Process; Start-Sleep -Milliseconds 500"
cp target/x86_64-pc-windows-gnu/release/minip.exe "$(wslpath "$exe_win")"

# Раньше программа называлась yminip: убрать старую установку и её ярлыки
# (а если она работала — запустить новую вместо неё).
old_running="$(ps "@(Get-Process yminip -ErrorAction SilentlyContinue | Where-Object { \$_.Path -like '*\\Programs\\yminip\\*' }).Count")"
[ "${old_running:-0}" != "0" ] && was_running=1
ps "
Get-Process yminip -ErrorAction SilentlyContinue | Where-Object { \$_.Path -like '*\\Programs\\yminip\\*' } | Stop-Process
Start-Sleep -Milliseconds 500
Remove-Item (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\\yminip') -Recurse -Force -ErrorAction SilentlyContinue
foreach (\$dir in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {
  Remove-Item (Join-Path \$dir 'yminip.lnk') -ErrorAction SilentlyContinue
}"

ps "
\$ws = New-Object -ComObject WScript.Shell
foreach (\$dir in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {
  \$l = \$ws.CreateShortcut((Join-Path \$dir 'minip.lnk'))
  \$l.TargetPath = '$exe_win'
  \$l.WorkingDirectory = '$dir_win'
  \$l.Description = 'Мини-плеер Яндекс Музыки'
  \$l.Save()
}"
if [ "${was_running:-0}" != "0" ]; then ps "Start-Process '$exe_win'"; fi
echo "Установлено: $exe_win"
