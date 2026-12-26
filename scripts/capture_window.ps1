param(
    [string]$ProcessName = "kinolux-player",
    [string]$OutPath = ""
)
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($OutPath)) {
    $OutPath = Join-Path $root "test_media\shot.png"
}

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WinCap {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint nFlags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr dpiContext);

    public static void EnableDpiAwareness() {
        try {
            // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = -4
            if (SetProcessDpiAwarenessContext(new IntPtr(-4))) return;
        } catch { }
        try {
            SetProcessDPIAware();
        } catch { }
    }
}
"@

[WinCap]::EnableDpiAwareness()

$proc = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue |
    Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero } |
    Select-Object -First 1
if (-not $proc) {
    Write-Error "未找到进程窗口：$ProcessName"
    exit 1
}

$hwnd = $proc.MainWindowHandle
# Only restore when minimized; never un-maximize a maximized window.
if ([WinCap]::IsIconic($hwnd)) {
    [WinCap]::ShowWindow($hwnd, 9) | Out-Null
}
[WinCap]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 350

$rect = New-Object WinCap+RECT
if (-not [WinCap]::GetWindowRect($hwnd, [ref]$rect)) {
    Write-Error "GetWindowRect 失败"
    exit 1
}
$w = [Math]::Max(1, $rect.Right - $rect.Left)
$h = [Math]::Max(1, $rect.Bottom - $rect.Top)

$bmp = New-Object System.Drawing.Bitmap($w, $h)
$gfx = [System.Drawing.Graphics]::FromImage($bmp)
try {
    # Try CopyFromScreen first (works reliably for OpenGL/D3D hardware surfaces), fall back to PrintWindow.
    $captured = $false
    try {
        $gfx.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size($w, $h)))
        $captured = $true
    } catch {
        $hdc = [IntPtr]::Zero
        try {
            $hdc = $gfx.GetHdc()
            $captured = [WinCap]::PrintWindow($hwnd, $hdc, 2)
            if (-not $captured) {
                $captured = [WinCap]::PrintWindow($hwnd, $hdc, 0)
            }
        } finally {
            if ($hdc -ne [IntPtr]::Zero) {
                $gfx.ReleaseHdc($hdc)
            }
        }
    }
    if (-not $captured) {
        throw "截图失败：CopyFromScreen 与 PrintWindow 均未成功"
    }

    $dir = Split-Path -Parent $OutPath
    if (-not [string]::IsNullOrWhiteSpace($dir)) {
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
    }
    $bmp.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)
} finally {
    $gfx.Dispose()
    $bmp.Dispose()
}

Write-Host "Saved ${w}x${h} screenshot to $OutPath"
