# tools/ — every working tool for this project lives here

Rule for this repo: **all helper scripts, downloaded tools, and one-off utilities go in `tools/`.** Nothing tool-like gets scattered in the repo root, `docs/`, or `upstream/`. If a script moves, it moves here.

## Scripts

| Script | What it does |
| --- | --- |
| `check-env.ps1` | Checks the local toolchain (git, Node, npm, Rust, cargo, .NET, Python, `100x`, gh) and prints versions or what is missing. Run first on any new machine. |
| `clone-upstream.ps1` | Clones (or with `-Update`, fast-forwards) the upstream Strata Files macOS sources into `upstream/strata-files/` for porting reference. `upstream/` is git-ignored local reference material, not part of this repo's history. |
| `fetch-gpl3.ps1` | Downloads the verbatim GPL-3.0 text from gnu.org into the root `LICENSE` file and verifies it. Re-run only if LICENSE needs refreshing. |
| `verify-foundation.py` | Checks the non-negotiables: project name, GPL-3.0 LICENSE present and intact, upstream MIT attribution retained, porting plan present, tooling present. Exits non-zero on any failure. |
| `make-fixture.py` | Builds the deterministic QA demo tree (2,623 files: nested projects, photos, a 2,000-file perf folder, deep paths, unicode names) under `.100x/fixture/`. Safe: only ever deletes that folder. |
| `make-icon.py` | Regenerates `assets/icon.png` (1024×1024) — the app icon source for `tauri icon`. Needs Pillow. |
| `smoke.ps1` | Launches the built Windows app on the fixture, screenshots its window to `.100x/shots/phase1-window.png`, then stops it. The Phase 1 “it runs and looks right” proof. |
| `bench.ps1` | Runs the Rust-engine performance gates (list 2,000 files, fixture size walk, filename search) from `src-tauri/examples/bench.rs` and prints timings. |
| `icon-inventory.py` | Scans upstream Swift for every `systemSymbolName:`/symbol use and writes `docs/ICON_INVENTORY.md` — the exact icon port target (37 SF Symbols). |
| `sync-github-issues.py` | Creates GitHub issues for every unimplemented IMP ledger row (idempotent). Gate: `docs/guide/implementation.md` §5. |
| `update-ledger.py` | Flips IMP statuses in `docs/guide/implementation.md` (+ optional progress-log line). Gate helper for ledger updates. |
| `check-clean.ps1` | Commit-immediately gate: fails if the tree has uncommitted work (run before starting new work). `-AllowClaimed` acknowledges the other AI’s claimed files. |
| `progress-report.py` | Prints the full zero-to-end checklist (✔️ Done / ◐ Partial / ❌ Not started) from the ledger + parity counts. |
| `sync-docs.py` | Regenerates every count/status line in README, ledger, plan, and parity checklist from verified reality (`--tests N` after a fresh cargo run, `--log` appends a progress line). |
| `add-attribution.py` | Ensures every owned source file carries Don PELY's GPL-3.0 §7(b) attribution header (required, non-removable). |
| `view-shot.ps1` | Screenshots one named view (`icons/list/columns/gallery/disk`) of the fixture: launches the app, presses Ctrl+1..5, captures with PrintWindow. |

## Run them

```powershell
.\tools\check-env.ps1
.\tools\clone-upstream.ps1
python .\tools\verify-foundation.py
```

## Downloaded toolchains (SDKs)

Large downloaded toolchains (for example a Flutter SDK, if one is ever adopted) go under `tools\sdk\` and downloaded binaries under `tools\bin\`. Both folders are git-ignored — they are local machine state, reproducible from the scripts above and the porting plan. Small, reviewed helper scripts are tracked in git like normal source.

## Conventions

- PowerShell scripts target Windows PowerShell 5.1+ and pwsh 7; keep them dependency-free (built-in cmdlets only).
- Python helpers target Python 3.11+ standard library only.
- A new tool is added here with a row in the table above in the same commit.
