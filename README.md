# Super Files by Don PELY

**A fast, keyboard-first file manager for Windows, macOS, and Linux — with the same macOS-style design on every platform.**

Super Files by Don PELY aims to bring the experience of a native macOS file manager to all three desktop platforms: the same rounded window corners, the same traffic-light window controls, the same sidebar, views, and keyboard workflow — drawn identically on Windows, macOS, and Linux, instead of three different-looking apps.

> **Status: v0.1.0 in progress — Phase 1 core slice written** (Rust/Tauri backend + full macOS-style UI, see [docs/PORTING_PLAN.md](docs/PORTING_PLAN.md)). Windows build/smoke verification and the QA gates in [docs/QA_GATES.md](docs/QA_GATES.md) are the release blockers. There is no public download yet; the first tagged release ships Windows, macOS, and Linux installers together from CI.

- License: **GNU GPL-3.0** — © 2026 Don PELY (see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md))
- Platforms: **Windows · macOS · Linux**
- Origin: rebuilt and renamed from the free-software macOS file manager [Strata Files](https://github.com/cristipufu/strata-files) by Cristian Pufu (MIT), with attribution retained

---

## What it is

Super Files is a rebuild of a proven macOS file-manager design as a single cross-platform app. One codebase, one design, three operating systems:

| Platform | Planned download |
| --- | --- |
| Windows | `SuperFiles_0.1.0_x64-setup.exe` (NSIS) + `SuperFiles_0.1.0_x64_en-US.msi` |
| macOS | `SuperFiles_0.1.0_x64.dmg` |
| Linux | `SuperFiles_0.1.0_amd64.AppImage` / `SuperFiles_0.1.0_amd64.deb` |

v1 installers are unsigned: expect Windows SmartScreen and macOS Gatekeeper (right-click → Open) warnings until signing certificates are added.

Every release publishes all three from one tag, with `SHA256SUMS.txt` checksums. See [the porting plan](docs/PORTING_PLAN.md) for the release pipeline.

## Design goal: the same app everywhere

- Rounded window corners and traffic-light close/minimize/zoom controls, custom-drawn the same way on Windows, macOS, and Linux
- One sidebar, one toolbar/path bar, one set of views — Icons, List, Columns, Gallery, Disk Usage (parity target: `Ctrl`/`⌘1` Icons, `2` List, `3` Columns, `4` Gallery, `5` Disk Usage; shipped today: Icons and List)
- Light and dark palettes plus the original macOS theme presets (Graphite, Blue, Teal, Sand, Purple, and more), ported as data, not re-invented
- Native touches per platform where they belong underneath: Recycle Bin on Windows, Trash on macOS, freedesktop Trash on Linux; system search integration per OS

## Target features (parity = the original, rebuilt)

The rebuild targets feature-for-feature parity with the original macOS app. Status is tracked in [docs/PORTING_PLAN.md](docs/PORTING_PLAN.md).

**Implemented in the Phase 1 core slice** (Windows release `.exe`/`.msi` built and smoke-tested; Rust engine component timings on the fixture, debug build: listing 2,000 files 171 ms, size walk 225 ms, search ~225 ms — full UI gates PG-1/2/4/6 are measured via `tools/smoke.ps1` + `tools/bench.ps1`, see `docs/QA_GATES.md`): custom rounded window with traffic-light controls drawn from one UI codebase on all platforms; sidebar (Favorites, Recent, Insights placeholders, Locations/drives); List view (virtualised, expandable folders, sortable columns) and Icons view; live folder sizes computed by the Rust engine; filename search across Home plus instant filter-in-folder and quick search (`Ctrl`/`⌘K` focuses all-files search — the full command palette is Phase 2); inspector with basic previews (images; text/code/Markdown as text; PDF/media via the OS webview where supported); Quick Look overlay on `Space`; create/rename in-app; move-to-Trash/Recycle Bin with confirmation (never silent permanent delete, never overwrite); 18 upstream theme palettes (System + 17 presets, light/dark, core surface tokens).

- **Browse:** five views (Icons, List, Columns, Gallery, Disk Usage treemap), Dual Pane, tabs, sidebar favourites, path bar, recents, shelf
- **Find:** instant indexed search as you type, plain-English and filter queries, live folder sizes, disk-usage map, large-files and duplicates finders
- **Command palette:** one shortcut (`Ctrl`/`⌘K`) to jump to folders, files, and commands
- **Files safely:** copy queue with pause/resume, side-by-side conflict review, undoable history, batch rename with live preview, archives (browse and extract)
- **Look inside:** Space-key preview for text, code, Markdown, JSON, CSV, images, PDF, audio/video, archives, and more, following the original's format list
- **For developers:** Git status beside files, project inspector, open-in-terminal/editor, SSH/SFTP and cloud server browsing

## Origin and attribution

Super Files by Don PELY is a renamed, relicensed rebuild based on [Strata Files](https://github.com/cristipufu/strata-files) by **Cristian Pufu**, published under the MIT License. That attribution and the MIT notice are retained in [NOTICE.md](NOTICE.md) and must stay in any distribution. All new work in this repository is © 2026 Don PELY and is licensed under GPL-3.0. Super Files is not affiliated with or endorsed by the original project or by Apple.

## Build from source

Tooling lives in [`tools/`](tools/README.md) — every helper script for this project is kept there. Working rules — including the hardcoded sub-agent gate (heavy/cumbersome jobs spawn parallel sub-agents; light jobs run sequentially) — are in [`docs/RUNBOOK.md`](docs/RUNBOOK.md). Every implemented and unimplemented feature is tracked in the implementation ledger [`docs/guide/implementation.md`](docs/guide/implementation.md) (updated as a gate on every change; unimplemented rows become GitHub issues).

```powershell
# 1. Check the toolchain (git, Node, Rust, Python, 100x, gh) — Windows also needs the MSVC build tools or MINGW gcc for Rust linking
.\tools\check-env.ps1

# 2. Fetch the upstream macOS reference sources (for the port) into upstream/
.\tools\clone-upstream.ps1

# 3. Verify the project foundation (license, attribution, Rust/Tauri scaffold)
python .\tools\verify-foundation.py

# 4. Install the Tauri CLI helper and run the app (Rust backend + web UI)
npm install
npm run dev

# 5. Tests: Rust filesystem-engine tests + UI syntax check
npm test

# 6. Release builds (what CI runs per OS)
npm run build:win     # Windows .exe (NSIS) + .msi
npm run build:mac     # macOS .dmg (needs a Mac / macos CI runner)
npm run build:linux   # Linux AppImage + .deb (needs a Linux / CI runner)

# 7. Optional: build the QA fixture and screenshot-smoke the Windows app
python .\tools\make-fixture.py
cargo build --manifest-path src-tauri/Cargo.toml
.\tools\smoke.ps1
```

Stack: **Tauri 2 + Rust** for everything that touches files (listing, sizes, search, trash — `src-tauri/src/fs_engine.rs`, 7 unit tests), one HTML/CSS/JS UI in `ui/` drawn identically on every platform. See [docs/PORTING_PLAN.md](docs/PORTING_PLAN.md) for why Rust from the start.

## License

Super Files by Don PELY (new work) is free software under the **GNU General Public License v3.0** — see [LICENSE](LICENSE). Upstream-derived material remains under its original MIT terms — see [NOTICE.md](NOTICE.md). This program is distributed without any warranty.

## Contributing

Issues and pull requests are welcome once the first core slice is up. Until then, the fastest way to help is to review the [porting plan](docs/PORTING_PLAN.md) and the parity matrix in it.

---

Author and maintainer: **Don PELY**
