# Launches superzip.exe, waits, and saves a PNG of its client area.
# Used to refresh the screenshots in docs/img.
#
#   .\tools\capture-screenshot.ps1 -Arg sample.zip -Out docs\img\main-dark.png

param(
    [string]$Exe = (Join-Path $PSScriptRoot "..\target\release\superzip.exe"),
    [string]$Arg = "",
    [string]$Out = (Join-Path $PSScriptRoot "..\_shots\shot.png"),
    [int]$WaitMs = 3500,
    [int]$Width = 0,
    [int]$Height = 0
)

Add-Type -AssemblyName System.Drawing

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Win32Cap {
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hWnd, ref POINT lpPoint);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern void SwitchToThisWindow(IntPtr hWnd, bool fAltTab);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int X, int Y, int nWidth, int nHeight, bool bRepaint);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
}
"@

[void][Win32Cap]::SetProcessDPIAware()

$startArgs = @()
if ($Arg -ne "") { $startArgs += $Arg }
if ($startArgs.Count -gt 0) {
    $proc = Start-Process -FilePath $Exe -ArgumentList $startArgs -PassThru
} else {
    $proc = Start-Process -FilePath $Exe -PassThru
}

Start-Sleep -Milliseconds $WaitMs
$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 40; $i++) {
    $proc.Refresh()
    if ($proc.MainWindowHandle -ne [IntPtr]::Zero) { $hwnd = $proc.MainWindowHandle; break }
    Start-Sleep -Milliseconds 250
}
if ($hwnd -eq [IntPtr]::Zero) {
    Write-Output "NO_WINDOW"
    if (!$proc.HasExited) { $proc.Kill() }
    exit 1
}

[void][Win32Cap]::ShowWindow($hwnd, 9)
if ($Width -gt 0 -and $Height -gt 0) {
    [void][Win32Cap]::MoveWindow($hwnd, 20, 20, $Width, $Height, $true)
    Start-Sleep -Milliseconds 900
}

# Bring our window forward and make sure it really owns the pixels we capture,
# so nothing from another application ends up in the screenshot.
for ($i = 0; $i -lt 6; $i++) {
    [void][Win32Cap]::SwitchToThisWindow($hwnd, $true)
    [void][Win32Cap]::SetForegroundWindow($hwnd)
    Start-Sleep -Milliseconds 300
    if ([Win32Cap]::GetForegroundWindow() -eq $hwnd) { break }
}
Start-Sleep -Milliseconds 700

$cr = New-Object Win32Cap+RECT
if (-not [Win32Cap]::GetClientRect($hwnd, [ref]$cr)) { Write-Output "NO_CLIENT"; exit 1 }
$origin = New-Object Win32Cap+POINT
$origin.X = 0; $origin.Y = 0
[void][Win32Cap]::ClientToScreen($hwnd, [ref]$origin)

$w = $cr.Right - $cr.Left
$h = $cr.Bottom - $cr.Top
Write-Output "CLIENT $($origin.X),$($origin.Y) ${w}x${h}"

$dir = Split-Path -Parent $Out
if (!(Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }

# Preferred: ask the window to paint itself into a bitmap. This never includes
# any other application's pixels, even when the window is not on top.
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
$ok = [Win32Cap]::PrintWindow($hwnd, $hdc, 2)   # PW_RENDERFULLCONTENT
$g.ReleaseHdc($hdc)
$g.Dispose()

$distinct = 0
if ($ok) {
    $seen = @{}
    for ($y = 4; $y -lt $h; $y += 17) {
        for ($x = 4; $x -lt $w; $x += 17) {
            $seen[$bmp.GetPixel($x, $y).ToArgb()] = 1
            if ($seen.Count -gt 24) { break }
        }
        if ($seen.Count -gt 24) { break }
    }
    $distinct = $seen.Count
}

if ($distinct -gt 24) {
    Write-Output "MODE printwindow distinct=$distinct"
} else {
    # Fallback: only capture from the screen when our window is really on top.
    if ([Win32Cap]::GetForegroundWindow() -ne $hwnd) {
        Write-Output "FOREGROUND_FAIL"
        $bmp.Dispose()
        if (!$proc.HasExited) { $proc.Kill() }
        exit 2
    }
    $bmp.Dispose()
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($origin.X, $origin.Y, 0, 0, (New-Object System.Drawing.Size $w, $h))
    $g.Dispose()
    Write-Output "MODE screen"
}

$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output "SAVED $Out"

if (!$proc.HasExited) { $proc.Kill() }
