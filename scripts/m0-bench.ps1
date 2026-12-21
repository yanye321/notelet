# M0 验证门测量（Windows）。口径见 docs/roadmap.md 第 3 节。
#
# 用法：
#   pwsh -File scripts/m0-bench.ps1 -Exe target/release/notelet.exe
#   需要 PowerShell 7（pwsh）：Windows PowerShell 5.1 没有 ProcessStartInfo.ArgumentList。
#
# 测量项：
#   冷启动       NOTELET_BENCH_EXIT=1 重复启动，取首帧耗时与进程总耗时的中位数
#   空闲内存     专用工作集（WMI WorkingSetPrivate，不受系统语言影响）
#   空闲 CPU     激活 / 最小化 / 可见但失焦 三种状态，静置后采样
#   大文本       打开耗时、每帧绘制耗时、平台节奏下的滚动帧率、打开后内存（NOTELET_BENCH_SCROLL）
param(
    [Parameter(Mandatory)] [string]$Exe,
    [int]$Runs = 10,
    [int]$SettleSeconds = 30,
    [int]$SampleSeconds = 30,
    [string]$DataDir = (Join-Path $PSScriptRoot '..\target\m0-data'),
    [switch]$SkipIdle,
    [switch]$SkipLarge
)

$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSVersion.Major -lt 7) { throw '请用 PowerShell 7（pwsh）运行本脚本' }
$Exe = (Resolve-Path $Exe).Path

Add-Type -Namespace M0 -Name Win32 -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
'@

function Median([double[]]$values) {
    $sorted = $values | Sort-Object
    $sorted[[int][Math]::Floor($sorted.Count / 2)]
}

function Start-Notelet([hashtable]$Env, [string[]]$ArgList) {
    foreach ($key in 'NOTELET_BENCH', 'NOTELET_BENCH_EXIT', 'NOTELET_BENCH_SCROLL') {
        Remove-Item "Env:$key" -ErrorAction SilentlyContinue
    }
    foreach ($key in $Env.Keys) { Set-Item "Env:$key" $Env[$key] }
    # 每次启动用一个新的空数据目录：不碰用户的草稿，也不会被已打开的 Notelet 的实例锁挡住。
    # 测量时不输出框架日志，避免刷屏。
    $env:RUST_LOG = 'off'
    $env:NOTELET_DATA_DIR = Join-Path ([IO.Path]::GetTempPath()) "notelet-bench-$([guid]::NewGuid())"

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    foreach ($arg in $ArgList) { [void]$psi.ArgumentList.Add($arg) }
    [System.Diagnostics.Process]::Start($psi)
}

function Wait-Line($Process, [string]$Prefix, [int]$TimeoutMs = 120000) {
    $task = $Process.StandardOutput.ReadLineAsync()
    $deadline = [DateTime]::Now.AddMilliseconds($TimeoutMs)
    while ($true) {
        if (-not $task.Wait(1000)) {
            if ([DateTime]::Now -gt $deadline) { throw "timeout waiting for $Prefix" }
            continue
        }
        $line = $task.Result
        if ($null -eq $line) { throw "process exited before $Prefix" }
        if ($line.StartsWith($Prefix)) { return $line.Substring($Prefix.Length) }
        $task = $Process.StandardOutput.ReadLineAsync()
    }
}

function Private-MB([int]$ProcessId) {
    $row = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$ProcessId"
    [Math]::Round($row.WorkingSetPrivate / 1MB, 1)
}

function Cpu-Percent($Process, [int]$Seconds) {
    $Process.Refresh()
    $before = $Process.TotalProcessorTime
    Start-Sleep -Seconds $Seconds
    $Process.Refresh()
    $used = ($Process.TotalProcessorTime - $before).TotalMilliseconds
    [Math]::Round($used / ($Seconds * 1000) * 100 / [Environment]::ProcessorCount, 3)
}

$report = [ordered]@{}
# 边测边打印，中途失败也能保留已测数据。
function Record([string]$Key, $Value) {
    $report[$Key] = $Value
    Write-Output "$Key = $Value"
}
Record 'exe' $Exe
Record 'size_mb' ([Math]::Round((Get-Item $Exe).Length / 1MB, 2))

# 冷启动
$frames = @(); $walls = @()
for ($i = 0; $i -lt $Runs; $i++) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Notelet @{ NOTELET_BENCH_EXIT = '1' } @()
    $frames += [double](Wait-Line $p 'first-frame-ms=')
    $p.WaitForExit()
    $walls += $sw.Elapsed.TotalMilliseconds
}
Record 'cold_first_frame_ms' (Median $frames)
Record 'cold_process_total_ms' ([Math]::Round((Median $walls), 0))

# 空闲内存与 CPU
if (-not $SkipIdle) {
    $p = Start-Notelet @{ NOTELET_BENCH = '1' } @()
    [void](Wait-Line $p 'first-frame-ms=')
    Start-Sleep -Seconds $SettleSeconds
    Record 'idle_private_mb' (Private-MB $p.Id)
    Record 'idle_cpu_active_pct' (Cpu-Percent $p $SampleSeconds)

    $p.Refresh()
    [void][M0.Win32]::ShowWindow($p.MainWindowHandle, 6)   # SW_MINIMIZE
    Start-Sleep -Seconds $SettleSeconds
    Record 'idle_cpu_minimized_pct' (Cpu-Percent $p $SampleSeconds)
    Record 'minimized_private_mb' (Private-MB $p.Id)

    [void][M0.Win32]::ShowWindow($p.MainWindowHandle, 4)   # SW_SHOWNOACTIVATE：可见但不激活
    Start-Sleep -Seconds $SettleSeconds
    Record 'idle_cpu_unfocused_pct' (Cpu-Percent $p $SampleSeconds)

    $p.Kill(); $p.WaitForExit()
}

# 大文本
if (-not $SkipLarge) {
    foreach ($name in 'log-10mb.log', 'json-min-10mb.json', 'json-pretty.json') {
        $file = (Resolve-Path (Join-Path $DataDir $name)).Path
        $key = [IO.Path]::GetFileNameWithoutExtension($name).Replace('-', '_')

        $p = Start-Notelet @{ NOTELET_BENCH = '1'; NOTELET_BENCH_SCROLL = '300' } @($file)
        try {
            Record "${key}_first_frame_ms" ([double](Wait-Line $p 'first-frame-ms='))
            Record "${key}_draw_ms" ([double](Wait-Line $p 'draw-ms=' 120000))
            Record "${key}_scroll_fps" ([double](Wait-Line $p 'scroll-fps=' 30000))
        } catch {
            Record "${key}_error" $_.Exception.Message
        }
        Start-Sleep -Seconds 5
        Record "${key}_private_mb" (Private-MB $p.Id)
        $p.Kill(); $p.WaitForExit()
    }
}

