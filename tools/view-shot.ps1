# Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md)
# view-shot.ps1 - screenshot one named view (icons/list/columns/gallery/disk) of the fixture.
# Seeds the per-folder view preference in WebView2 localStorage via the app's own
# storage keys is not possible cross-process, so instead it uses the keyboard:
# launches the app, presses Ctrl+1..5, waits, captures with PrintWindow.
param(
    [Parameter(Mandatory=$true)][ValidateSet('icons','list','columns','gallery','disk')][string]$View,
    [string]$Exe = '',
    [string]$Shot = '',
    [string]$Folder = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Exe) {
    $cands = @((Join-Path $root 'src-tauri\target\debug\super-files.exe'), (Join-Path $root 'src-tauri\target\release\super-files.exe'))
    $Exe = $cands | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Shot) { $Shot = Join-Path $root ".100x\shots\phase2-$View.png" }
$fixture = Join-Path $root '.100x\fixture'
$start = if ($Folder) { $Folder } elseif (Test-Path $fixture) { $fixture } else { $root }
$keyMap = @{ icons=0x31; list=0x32; columns=0x33; gallery=0x34; disk=0x35 }
$vk = $keyMap[$View]

Add-Type -AssemblyName System.Windows.Forms
if (-not ([System.Management.Automation.PSTypeName]'Win32VS').Type) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Win32VS {
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint nFlags);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
'@
}
$proc = Start-Process -FilePath $Exe -ArgumentList @("folder:$start", "view:$View") -PassThru
try {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 15) {
        Start-Sleep -Milliseconds 100
        $proc.Refresh()
        if ($proc.MainWindowHandle -ne 0) { break }
    }
    Start-Sleep -Seconds 3
    # Wait until the window has a real client size (debug WebView2 init can lag).
    $rect = New-Object Win32VS+RECT
    $w = 0; $h = 0
    for ($i = 0; $i -lt 20; $i++) {
        [Win32VS]::GetWindowRect($proc.MainWindowHandle, [ref]$rect) | Out-Null
        $w = $rect.Right - $rect.Left; $h = $rect.Bottom - $rect.Top
        if ($w -gt 400 -and $h -gt 300) { break }
        Start-Sleep -Milliseconds 500
    }
    if ($w -le 400) { throw "Window never reached a usable size (${w}x${h})." }
    [Win32VS]::SetForegroundWindow($proc.MainWindowHandle) | Out-Null
    Start-Sleep -Seconds 4
    Add-Type -AssemblyName System.Drawing
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    [Win32VS]::PrintWindow($proc.MainWindowHandle, $hdc, 2) | Out-Null
    $g.ReleaseHdc($hdc)
    $dir = Split-Path -Parent $Shot
    if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
    $bmp.Save($Shot, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Host "Saved $Shot ($w x $h)"
} finally {
    if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
}
