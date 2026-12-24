# Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md)
# clone-upstream.ps1 - fetch the upstream Strata Files (macOS) reference sources
# into upstream/strata-files/ for the Super Files port. upstream/ is local,
# git-ignored reference material; this project's own history stays clean.
param([switch]$Update)
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root 'upstream\strata-files'
$repo = 'https://github.com/cristipufu/strata-files.git'

if (Test-Path (Join-Path $dest '.git')) {
    if ($Update) {
        Write-Host "Updating existing clone in $dest ..."
        git -C $dest pull --ff-only
    } else {
        Write-Host "Already cloned at $dest (pass -Update to fast-forward)."
    }
} else {
    Write-Host "Cloning $repo into $dest ..."
    git clone --depth 1 $repo $dest
    if ($LASTEXITCODE -ne 0) { throw "git clone failed with exit code $LASTEXITCODE" }
}
Write-Host 'Done.'
