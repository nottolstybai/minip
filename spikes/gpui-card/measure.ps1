# Замер пробной карточки: процессор (% одного ядра), память процесса и видеопамять.
#   powershell -ExecutionPolicy Bypass -File measure.ps1 -Exe <путь к exe> -Arguments '--pinned' -Label 'видно, анимация'
# Окно появится на экране и закроется само после замера.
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

[pscustomobject]@{
    Label          = $Label
    CpuCorePct     = [math]::Round($core, 2)
    WorkingSetMB   = [math]::Round($p.WorkingSet64 / 1MB, 1)
    PrivateMB      = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
    GpuDedicatedMB = [math]::Round((($mem | Measure-Object DedicatedUsage -Sum).Sum) / 1MB, 1)
    GpuSharedMB    = [math]::Round((($mem | Measure-Object SharedUsage -Sum).Sum) / 1MB, 1)
    Gpu3DPct       = ($eng | Measure-Object UtilizationPercentage -Sum).Sum
}
Stop-Process -Id $p.Id -Force
