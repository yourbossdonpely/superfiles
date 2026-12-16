# smoke.ps1 - launch the built Super Files app on the QA fixture, screenshot its
# window, and stop it. Proves the Windows build runs and shows the real UI.
# Usage: .\tools\smoke.ps1 [-Exe <path>] [-Shot <path>] [-WaitSeconds 8]
param(
    [string]$Exe = '',
    [string]$Shot = '',
    [int]$WaitSeconds = 8,
    [string]$ArgPath = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

if (-not $Exe) {
    $candidates = @(
        (Join-Path $root 'src-tauri\target\release\super-files.exe'),
        (Join-Path $root 'src-tauri\target\debug\super-files.exe')
    )
    $Exe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Exe) { throw 'No built super-files.exe found. Build first: cargo build --manifest-path src-tauri/Cargo.toml (or npm run build:win).' }
if (-not $Shot) { $Shot = Join-Path $root '.100x\shots\phase1-window.png' }

$fixture = Join-Path $root '.100x\fixture'
$startPath = if ($ArgPath) { $ArgPath } elseif (Test-Path $fixture) { $fixture } else { $root }

$proc = Start-Process -FilePath $Exe -ArgumentList @($startPath) -PassThru
try {
    Start-Sleep -Seconds $WaitSeconds
    $proc.Refresh()
    if (-not $proc.MainWindowHandle -or $proc.MainWindowHandle -eq 0) {
        throw 'App process has no main window after startup (did it crash? check by running the exe directly).'
    }
    Add-Type -AssemblyName System.Drawing
    if (-not ([System.Management.Automation.PSTypeName]'Win32Smoke').Type) {
        Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Win32Smoke {
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint nFlags);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
'@
    }
    [Win32Smoke]::ShowWindow($proc.MainWindowHandle, 9) | Out-Null
    [Win32Smoke]::SetForegroundWindow($proc.MainWindowHandle) | Out-Null
    Start-Sleep -Milliseconds 800
    $rect = New-Object Win32Smoke+RECT
    if (-not [Win32Smoke]::GetWindowRect($proc.MainWindowHandle, [ref]$rect)) { throw 'GetWindowRect failed.' }
    $w = $rect.Right - $rect.Left; $h = $rect.Bottom - $rect.Top
    if ($w -le 0 -or $h -le 0) { throw "Window has no area (${w}x${h})." }
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    # PrintWindow paints the app window's own contents regardless of z-order
    # (screen grabs here photographed the terminal window behind/above the app).
    $hdc = $g.GetHdc()
    $printed = [Win32Smoke]::PrintWindow($proc.MainWindowHandle, $hdc, 2)
    $g.ReleaseHdc($hdc)
    if (-not $printed) {
        Write-Host 'PrintWindow failed; falling back to CopyFromScreen.'
        $g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bmp.Size)
    }
    $dir = Split-Path -Parent $Shot
    if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
    $bmp.Save($Shot, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    $len = (Get-Item $Shot).Length
    Write-Host "Screenshot: $Shot ($w x $h, $len bytes)"
    if ($len -lt 10000) { throw 'Screenshot is suspiciously small (likely blank).' }
    Write-Host 'SMOKE PASS'
} finally {
    if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
}
