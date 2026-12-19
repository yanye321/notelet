# 空闲唤醒测量（Windows）：静置后统计每个线程每秒的上下文切换次数与进程 CPU。
# 用来确认 VSyncProvider 线程在空闲时是否还在按刷新率空转。
#
# 用法：
#   pwsh -File scripts/idle-wakeups.ps1 -Exe target/release/notelet.exe
param(
    [Parameter(Mandatory)] [string]$Exe,
    [int]$SettleSeconds = 10,
    [int]$SampleSeconds = 20,
    # 最小化、恢复窗口后等多久再采样。光标闪烁在无操作 10 秒后才停，想排除它就设得比 10 大。
    [int]$StateSettleSeconds = 3,
    # 可选：从这个目录复制一份数据（会话、草稿、设置）再启动，用来测带内容的状态，例如打开了 Markdown 预览。
    [string]$SeedDataDir = ''
)

$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path

Add-Type -Namespace Idle -Name Win32 -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
[DllImport("kernel32.dll")] public static extern IntPtr OpenThread(uint access, bool inherit, uint id);
[DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
[DllImport("kernel32.dll")] public static extern int GetThreadDescription(IntPtr h, out IntPtr desc);
[DllImport("kernel32.dll")] public static extern IntPtr LocalFree(IntPtr p);
public static string ThreadName(uint id) {
    IntPtr h = OpenThread(0x0800, false, id); // THREAD_QUERY_LIMITED_INFORMATION
    if (h == IntPtr.Zero) return "";
    try {
        IntPtr p;
        if (GetThreadDescription(h, out p) < 0) return "";
        string s = System.Runtime.InteropServices.Marshal.PtrToStringUni(p);
        LocalFree(p);
        return s;
    } finally { CloseHandle(h); }
}
'@

function Thread-Switches([int]$ProcessId) {
    $rows = Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter "IDProcess=$ProcessId"
    $map = @{}
    foreach ($row in $rows) { $map[[int]$row.IDThread] = [long]$row.ContextSwitchesPersec }
    $map
}

function Sample($Process, [string]$Label) {
    $Process.Refresh()
    $cpuBefore = $Process.TotalProcessorTime
    $before = Thread-Switches $Process.Id
    Start-Sleep -Seconds $SampleSeconds
    $after = Thread-Switches $Process.Id
    $Process.Refresh()
    $cpu = ($Process.TotalProcessorTime - $cpuBefore).TotalMilliseconds

    $total = 0
    $rows = foreach ($id in $after.Keys) {
        if (-not $before.ContainsKey($id)) { continue }
        $rate = ($after[$id] - $before[$id]) / $SampleSeconds
        $total += $rate
        [pscustomobject]@{ Thread = $id; PerSec = [Math]::Round($rate, 1) }
    }
    Write-Output "[$Label] cpu_pct=$([Math]::Round($cpu / ($SampleSeconds * 1000) * 100 / [Environment]::ProcessorCount, 4)) switches_per_sec=$([Math]::Round($total, 1))"
    $rows | Where-Object PerSec -gt 0.5 | Sort-Object PerSec -Descending | Select-Object -First 5 |
        ForEach-Object { Write-Output "    thread $($_.Thread) [$([Idle.Win32]::ThreadName([uint32]$_.Thread))]: $($_.PerSec)/s" }
}

$env:RUST_LOG = 'off'
$env:NOTELET_DATA_DIR = Join-Path ([IO.Path]::GetTempPath()) "notelet-idle-$([guid]::NewGuid())"
if ($SeedDataDir) { Copy-Item (Resolve-Path $SeedDataDir) $env:NOTELET_DATA_DIR -Recurse }
$p = Start-Process -FilePath $Exe -PassThru
try {
    Start-Sleep -Seconds $SettleSeconds
    Sample $p 'active'

    $p.Refresh()
    [void][Idle.Win32]::ShowWindow($p.MainWindowHandle, 6)   # SW_MINIMIZE
    Start-Sleep -Seconds $StateSettleSeconds
    Sample $p 'minimized'

    [void][Idle.Win32]::ShowWindow($p.MainWindowHandle, 4)   # SW_SHOWNOACTIVATE
    Start-Sleep -Seconds $StateSettleSeconds
    Sample $p 'unfocused'
} finally {
    $p.Kill(); $p.WaitForExit()
    Remove-Item -Recurse -Force $env:NOTELET_DATA_DIR -ErrorAction SilentlyContinue
}
