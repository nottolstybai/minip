# Собрать релиз и поставить плеер на Windows:
#   %LOCALAPPDATA%\Programs\minip\minip.exe + ярлыки на рабочем столе и в «Пуске».
# Повторный запуск обновляет установленную копию (и перезапускает её, если она работала).
#   powershell -ExecutionPolicy Bypass -File scripts\install-windows.ps1
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
cargo build --release -p minip
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$dir = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\minip'
$exe = Join-Path $dir 'minip.exe'
New-Item -ItemType Directory -Force $dir | Out-Null

# Запущенный плеер держит файл: закрываем только установленную копию, не другие.
$running = @(Get-Process minip -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe })
$running | Stop-Process
if ($running.Count -gt 0) { Start-Sleep -Milliseconds 500 }
Copy-Item target\release\minip.exe $exe -Force

$ws = New-Object -ComObject WScript.Shell
foreach ($place in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {
    $link = $ws.CreateShortcut((Join-Path $place 'minip.lnk'))
    $link.TargetPath = $exe
    $link.WorkingDirectory = $dir
    $link.Description = 'Мини-плеер Яндекс Музыки'
    $link.Save()
}
if ($running.Count -gt 0) { Start-Process $exe }
Write-Output "Установлено: $exe"
