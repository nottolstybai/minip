# Замер карточки: процессор (% одного ядра), память процесса (три показателя, см. ниже)
# и видеопамять.
#   powershell -ExecutionPolicy Bypass -File scripts\measure.ps1 -Exe target\release\minip-ui.exe -Arguments '--pinned --wave' -Label 'играет'
# Программа запустится, поработает и закроется сама после замера. Мерить только
# release-сборку: отладочная компилирует шейдеры на ходу и включает слой отладки D3D.
# Ключи minip-ui для замеров — в начале crates/ui/src/main.rs.
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Arguments = '',
    [string]$Label = '',
    [int]$Warmup = 5,
    [int]$Seconds = 10
)

$start = @{ FilePath = $Exe; PassThru = $true }
if ($Arguments) { $start.ArgumentList = $Arguments }
$p = Start-Process @start
Start-Sleep -Seconds $Warmup
$p.Refresh()
$cpu0 = $p.TotalProcessorTime
$t0 = Get-Date
Start-Sleep -Seconds $Seconds
$p.Refresh()
$core = ($p.TotalProcessorTime - $cpu0).TotalSeconds / ((Get-Date) - $t0).TotalSeconds * 100

# Счётчики видеокарты — через WMI: у классов WMI имена не переводятся, в отличие
# от путей Get-Counter в русской Windows.
$mem = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory |
    Where-Object Name -like "pid_$($p.Id)_*"
$eng = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine |
    Where-Object Name -like "pid_$($p.Id)_*engtype_3D*"
$perf = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.Id)"

# Три разные «памяти», не путать:
#   RamPrivateMB — сколько физической памяти занято только этим процессом. Это число
#                  показывает диспетчер задач, и это настоящая цена программы.
#   WorkingSetMB — то же плюс страницы системных библиотек, общие с другими программами.
#   CommitMB     — зарезервировано: память, которую процесс вправе занять. У программ
#                  на видеокарте это десятки мегабайт видеодрайвера, которые в памяти
#                  почти не лежат.
[pscustomobject]@{
    Label          = $Label
    CpuCorePct     = [math]::Round($core, 2)
    RamPrivateMB   = [math]::Round($perf.WorkingSetPrivate / 1MB, 1)
    WorkingSetMB   = [math]::Round($p.WorkingSet64 / 1MB, 1)
    CommitMB       = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
    GpuDedicatedMB = [math]::Round((($mem | Measure-Object DedicatedUsage -Sum).Sum) / 1MB, 1)
    GpuSharedMB    = [math]::Round((($mem | Measure-Object SharedUsage -Sum).Sum) / 1MB, 1)
    Gpu3DPct       = ($eng | Measure-Object UtilizationPercentage -Sum).Sum
}
Stop-Process -Id $p.Id -Force
