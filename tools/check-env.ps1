# Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md)
# check-env.ps1 - report the local toolchain for Super Files by Don PELY.
# Prints PASS/MISSING per tool plus its version. Missing optional tools are
# reported, not fatal; git is the only hard requirement.
$ErrorActionPreference = 'Continue'

$tools = @(
    @{ Name = 'git';    Cmd = 'git';    Required = $true;  Hint = 'https://git-scm.com/downloads' }
    @{ Name = 'Node.js'; Cmd = 'node';  Required = $false; Hint = 'https://nodejs.org (needed for the Electron path)' }
    @{ Name = 'npm';    Cmd = 'npm';    Required = $false; Hint = 'ships with Node.js' }
    @{ Name = 'Rust';   Cmd = 'rustc';  Required = $false; Hint = 'https://rustup.rs (needed for the Tauri path)' }
    @{ Name = 'cargo';  Cmd = 'cargo';  Required = $false; Hint = 'ships with Rust' }
    @{ Name = '.NET';   Cmd = 'dotnet'; Required = $false; Hint = 'https://dotnet.microsoft.com/download' }
    @{ Name = 'Python'; Cmd = 'python'; Required = $false; Hint = 'https://www.python.org/downloads/' }
    @{ Name = '100x';   Cmd = '100x';   Required = $false; Hint = 'the 100x pipeline CLI (see docs/PORTING_PLAN.md)' }
    @{ Name = 'gh';     Cmd = 'gh';     Required = $false; Hint = 'https://cli.github.com' }
)

$missingRequired = 0
foreach ($t in $tools) {
    $cmd = Get-Command $t.Cmd -ErrorAction SilentlyContinue
    if ($null -eq $cmd) {
        $tag = if ($t.Required) { 'MISSING (required)' } else { 'missing (optional)' }
        Write-Host ("{0,-10} {1}" -f $t.Name, $tag)
        Write-Host ("{0,-10} install: {1}" -f '', $t.Hint)
        if ($t.Required) { $missingRequired++ }
        continue
    }
    $ver = ''
    try { $ver = (& $t.Cmd --version 2>&1 | Select-Object -First 1).ToString().Trim() } catch { $ver = '(version check failed)' }
    Write-Host ("{0,-10} PASS  {1}" -f $t.Name, $ver)
}

if ($missingRequired -gt 0) { exit 1 } else { exit 0 }
