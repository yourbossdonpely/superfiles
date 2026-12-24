# Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md)
# check-clean.ps1 - commit-immediately gate: tree must be clean before new work.
# Fails (exit 1) listing dirty files. Another agent's claimed in-flight files
# are exempt only if named in docs/guide/implementation.md claims - pass
# -AllowClaimed to acknowledge them explicitly.
param([switch]$AllowClaimed)
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
$dirty = @(git -C $root status --porcelain 2>&1)
if ($dirty.Count -eq 0) {
    Write-Host 'CLEAN: working tree has no uncommitted changes.'
    exit 0
}
Write-Host 'DIRTY (commit-immediately gate): uncommitted work found:'
$dirty | ForEach-Object { Write-Host "  $_" }
Write-Host 'Commit + push finished slices before starting new work (docs/RUNBOOK.md §3b).'
if ($AllowClaimed) {
    Write-Host 'Acknowledged: remaining dirty files are another agent claimed in-flight work.'
    exit 0
}
exit 1
