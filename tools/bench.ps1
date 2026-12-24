# Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md)
# bench.ps1 - run the Rust-engine performance gates (docs/QA_GATES.md) on the QA fixture.
# Requires the fixture: python .\tools\make-fixture.py
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$fixture = Join-Path $root '.100x\fixture'
if (-not (Test-Path $fixture)) { throw 'Fixture missing. Run: python .\tools\make-fixture.py' }
cargo run --quiet --example bench --manifest-path (Join-Path $root 'src-tauri\Cargo.toml') -- $fixture
