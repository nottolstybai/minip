# Куда уходит процессор по потокам: % одного ядра у каждого потока за интервал,
# с именем потока (у кого оно есть) — главный поток gpui, звук, декодер, сеть…
#   powershell -ExecutionPolicy Bypass -File scripts\threads.ps1 -Exe target\release\minip.exe -Arguments '--pinned --liked'
# Программа запустится и закроется сама после замера. Ключи — в начале
# crates/ui/src/main.rs.
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Arguments = '',
    [int]$Warmup = 6,
    [int]$Seconds = 10
)

Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Th {
  [DllImport("kernel32.dll")] public static extern IntPtr OpenThread(int access, bool inherit, int id);
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] public static extern int GetThreadDescription(IntPtr h, out IntPtr name);
  [DllImport("kernel32.dll")] public static extern IntPtr LocalFree(IntPtr p);
  [DllImport("ntdll.dll")] public static extern int NtQueryInformationThread(IntPtr h, int cls, out IntPtr info, int len, IntPtr ret);
  // Адрес, с которого поток начал работу (ThreadQuerySetWin32StartAddress).
  public static long Start(int id) {
    IntPtr h = OpenThread(0x0040, false, id); // THREAD_QUERY_INFORMATION
    if (h == IntPtr.Zero) return 0;
    try {
      IntPtr a;
      return NtQueryInformationThread(h, 9, out a, IntPtr.Size, IntPtr.Zero) < 0 ? 0 : a.ToInt64();
    } finally { CloseHandle(h); }
  }
  public static string Name(int id) {
    // Без THREAD_QUERY_INFORMATION GetThreadDescription отвечает «доступ запрещён».
    IntPtr h = OpenThread(0x0040 | 0x1000, false, id);
    if (h == IntPtr.Zero) return "";
    try {
      IntPtr p;
      if (GetThreadDescription(h, out p) < 0 || p == IntPtr.Zero) return "";
      string s = Marshal.PtrToStringUni(p);
      LocalFree(p);
      return s;
    } finally { CloseHandle(h); }
  }
}
"@

$start = @{ FilePath = $Exe; PassThru = $true }
if ($Arguments) { $start.ArgumentList = $Arguments }
$p = Start-Process @start
Start-Sleep -Seconds $Warmup
$p.Refresh()
$before = @{}
foreach ($t in $p.Threads) { try { $before[$t.Id] = $t.TotalProcessorTime } catch {} }
$cpu0 = $p.TotalProcessorTime
$t0 = Get-Date
Start-Sleep -Seconds $Seconds
$p.Refresh()
$span = ((Get-Date) - $t0).TotalSeconds
$total = ($p.TotalProcessorTime - $cpu0).TotalSeconds / $span * 100
$main = ($p.Threads | Sort-Object StartTime | Select-Object -First 1).Id
# Модуль, в котором начинается поток: свой код (minip.exe), звук Windows, пул потоков…
$modules = @($p.Modules | ForEach-Object {
    [pscustomobject]@{ Name = $_.ModuleName; Base = $_.BaseAddress.ToInt64(); Size = $_.ModuleMemorySize }
})
function Find-Module([long]$addr) {
    foreach ($m in $modules) {
        if ($addr -ge $m.Base -and $addr -lt $m.Base + $m.Size) {
            return '{0}+0x{1:x}' -f $m.Name, ($addr - $m.Base)
        }
    }
    return ''
}
$rows = foreach ($t in $p.Threads) {
    try {
        $was = if ($before.ContainsKey($t.Id)) { $before[$t.Id] } else { [TimeSpan]::Zero }
        $pct = ($t.TotalProcessorTime - $was).TotalSeconds / $span * 100
        $name = [Th]::Name($t.Id)
        if ($t.Id -eq $main -and -not $name) { $name = "главный" }
        $from = Find-Module ([Th]::Start($t.Id))
        [pscustomobject]@{ Id = $t.Id; Name = $name; Start = $from; CorePct = [math]::Round($pct, 2) }
    } catch {}
}
Stop-Process -Id $p.Id -Force
"всего: {0:N2} % ядра, потоков {1}" -f $total, @($rows).Count
$rows | Where-Object CorePct -gt 0.02 | Sort-Object CorePct -Descending | Format-Table -AutoSize
