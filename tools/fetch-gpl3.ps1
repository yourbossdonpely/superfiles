# Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md)
# fetch-gpl3.ps1 - download the verbatim GPL-3.0 text into the root LICENSE file.
# Source: https://www.gnu.org/licenses/gpl-3.0.txt (verbatim copies are allowed).
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root 'LICENSE'
$url = 'https://www.gnu.org/licenses/gpl-3.0.txt'

Invoke-WebRequest -Uri $url -OutFile $dest
$text = Get-Content $dest -Raw
if ($text -notmatch 'GNU GENERAL PUBLIC LICENSE' -or $text -notmatch 'Version 3, 29 June 2007') {
    throw 'Downloaded file does not look like GPL-3.0; refusing to keep it as LICENSE.'
}
if ($text -notmatch 'END OF TERMS AND CONDITIONS') {
    throw 'Downloaded GPL-3.0 text looks truncated; refusing to keep it as LICENSE.'
}
Write-Host "LICENSE written to $dest ($($text.Length) chars, GPL-3.0 verified)."
