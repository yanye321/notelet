# 打开一个文件并截取 Notelet 窗口，用于人工检查字形回退与渲染效果（Windows）。
#
# 用法：
#   pwsh -File scripts/m0-shot.ps1 -Exe target/release/notelet.exe -File target/m0-data/cjk.md -Out target/m0-cjk.png
param(
    [Parameter(Mandatory)] [string]$Exe,
    [Parameter(Mandatory)] [string]$File,
    [Parameter(Mandatory)] [string]$Out,
    [int]$WaitSeconds = 3
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -Namespace M0 -Name Shot -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
'@

[void][M0.Shot]::SetProcessDPIAware()
$env:NOTELET_DATA_DIR = Join-Path ([IO.Path]::GetTempPath()) "notelet-shot-$([guid]::NewGuid())"
$p = Start-Process -FilePath (Resolve-Path $Exe) -ArgumentList "`"$((Resolve-Path $File).Path)`"" -PassThru
Start-Sleep -Seconds $WaitSeconds
$p.Refresh()

$rect = New-Object M0.Shot+RECT
[void][M0.Shot]::GetWindowRect($p.MainWindowHandle, [ref]$rect)
$width = $rect.Right - $rect.Left
$height = $rect.Bottom - $rect.Top
$bitmap = New-Object System.Drawing.Bitmap $width, $height
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$hdc = $graphics.GetHdc()
# PW_RENDERFULLCONTENT = 2，DirectComposition 绘制的窗口需要它才能截到内容。
[void][M0.Shot]::PrintWindow($p.MainWindowHandle, $hdc, 2)
$graphics.ReleaseHdc($hdc)
$bitmap.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$graphics.Dispose(); $bitmap.Dispose()

$p.Kill()
Get-Item $Out | Select-Object FullName, Length
