# 输入法组合输入的出帧检查（Windows，微软拼音）。
#
# 会把 Notelet 窗口切到前台并模拟真实按键：Shift 切到中文模式，输入 nihao，截图；
# 空格上屏，截图；最后再按一次 Shift 切回原模式。运行期间不要操作键盘鼠标。
# 期望 *-compose.png 里已经能看到组合中的拼音。
#
# 用法：
#   pwsh -File scripts/m0-ime.ps1 -Exe target/release/notelet.exe -Out target/m0-ime.png
param(
    [Parameter(Mandatory)] [string]$Exe,
    [Parameter(Mandatory)] [string]$Out
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -Namespace M0 -Name Ime -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
'@

function Key([byte]$vk) {
    [M0.Ime]::keybd_event($vk, 0, 0, [UIntPtr]::Zero)
    [M0.Ime]::keybd_event($vk, 0, 2, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 80
}

function Shot([IntPtr]$hwnd, [string]$path) {
    $rect = New-Object M0.Ime+RECT
    [void][M0.Ime]::GetWindowRect($hwnd, [ref]$rect)
    $full = New-Object System.Drawing.Bitmap ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top)
    $graphics = [System.Drawing.Graphics]::FromImage($full)
    $hdc = $graphics.GetHdc()
    [void][M0.Ime]::PrintWindow($hwnd, $hdc, 2)
    $graphics.ReleaseHdc($hdc)
    $crop = $full.Clone((New-Object System.Drawing.Rectangle 0, 0, 900, 250), $full.PixelFormat)
    $crop.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose(); $full.Dispose(); $crop.Dispose()
}

[void][M0.Ime]::SetProcessDPIAware()
Remove-Item Env:NOTELET_BENCH* -ErrorAction SilentlyContinue
$p = Start-Process -FilePath (Resolve-Path $Exe) -PassThru
Start-Sleep -Seconds 3
$p.Refresh()
$hwnd = $p.MainWindowHandle

# 模拟一次 Alt 键以解除前台锁，再把窗口切到前台。
Key 0x12
[void][M0.Ime]::SetForegroundWindow($hwnd)
Start-Sleep -Milliseconds 500
if ([M0.Ime]::GetForegroundWindow() -ne $hwnd) {
    $p.Kill()
    throw 'Notelet 窗口没有拿到前台，已中止，避免把按键发给别的窗口'
}

Key 0x10
foreach ($ch in 'nihao'.ToCharArray()) { Key ([byte][char]::ToUpper($ch)) }
Start-Sleep -Milliseconds 400
Shot $hwnd ($Out.Replace('.png', '-compose.png'))
Key 0x20
Start-Sleep -Milliseconds 400
Shot $hwnd ($Out.Replace('.png', '-commit.png'))
Key 0x10

$p.Kill()
Get-Item ($Out.Replace('.png', '-*.png')) | Select-Object FullName, Length
