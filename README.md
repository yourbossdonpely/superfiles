<p align="center">
  <img src="assets/icon.png" width="160" alt="Super Files by Don PELY app icon" />
</p>

<h1 align="center">Super Files by Don PELY</h1>

<p align="center"><strong>A fast, keyboard-first file manager for Windows, macOS, and Linux — with the same macOS-style design on every platform.</strong></p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue" alt="License: GPL-3.0" /></a>
  <a href="https://github.com/yourbossdonpely/superfiles/releases"><img src="https://img.shields.io/github/v/release/yourbossdonpely/superfiles?label=Latest%20release" alt="Latest release" /></a>
  <a href="https://github.com/yourbossdonpely/superfiles/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/yourbossdonpely/superfiles/ci.yml?label=CI" alt="CI workflow status" /></a>
  <img src="https://img.shields.io/badge/Platforms-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey" alt="Platforms: Windows, macOS, Linux" />
  <img src="https://img.shields.io/badge/Stack-Tauri%202%20%2B%20Rust-orange" alt="Built with Tauri 2 and Rust" />
</p>

Super Files by Don PELY aims to bring the experience of a native macOS file manager to all three desktop platforms: the same rounded window corners, the same traffic-light window controls, the same sidebar, views, and keyboard workflow — drawn identically on Windows, macOS, and Linux, instead of three different-looking apps.

> **Status: v0.1.0 in progress — Phase 1 core plus large Phase 2/3 slices** (all five views, search index, dual pane/tabs, transfers+undo, archives, broad previews, FTP/SFTP servers; see [docs/guide/implementation.md](docs/guide/implementation.md)). Live status: Rust suite 151/151 green (verified 2026-12-24), parity 2 done / 99 partial / 57 not started of 158 rows (recounted from [docs/PARITY_CHECKLIST.md](docs/PARITY_CHECKLIST.md)). Windows build/smoke verification and the QA gates in [docs/QA_GATES.md](docs/QA_GATES.md) are the release blockers. There is no public download yet; the first tagged release ships Windows, macOS, and Linux installers together from CI.

- License: **GNU GPL-3.0** — © 2026 Don PELY (see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md))
- Platforms: **Windows · macOS · Linux**
- Origin: rebuilt and renamed from the free-software macOS file manager [Strata Files](https://github.com/cristipufu/strata-files) by Cristian Pufu (MIT), with attribution retained

---

## Table of contents

- [Features](#features)
- [Screenshots](#screenshots)
- [Download](#download)
- [Design goal: the same app everywhere](#design-goal-the-same-app-everywhere)
- [Build from source](#build-from-source)
- [Project structure](#project-structure)
- [Roadmap](#roadmap)
- [Origin and attribution](#origin-and-attribution)
- [Where work is tracked](#where-work-is-tracked-for-contributors-and-agents)
- [Contributing](#contributing)
- [License](#license)
- [Author](#author)

## Features

Status is deliberately honest: most of the parity surface exists today as working **partial** builds, not finished features. Per-feature truth lives in [the implementation ledger](docs/guide/implementation.md) and the [158-row parity checklist](docs/PARITY_CHECKLIST.md) (**2 Done / 99 Partial / 57 Not started**).

| Area | Implemented today | Still on the roadmap |
| --- | --- | --- |
| Window & browsing | Custom rounded window with traffic-light controls drawn from one UI codebase on all platforms; sidebar (Favorites with drag-in/reorder, Recent, Frequent, Tags, Locations/drives, saved servers); tabs and Dual Pane; path bar / Go to Folder; customizable toolbar | Visual pass on macOS/Linux (CI pending); independent per-pane view hosts, Folders tree sidebar mode |
| Views & panes | All five views — Icons, List (virtualised, Tags column), Columns, Gallery with filmstrip and full-screen slideshow, Disk Usage treemap with lazy Calculate-Size — plus Dual Pane, tabs, drag & drop with spring-loading; live folder sizes | Per-pane view hosts in Dual Pane, windowing in Icons view, index sheet, fit-to-names columns |
| Search & find | Instant indexed search (SQLite FTS) with walk fallback + folder watcher; command palette (`Ctrl`/`⌘K`); saved searches; Large Files and Duplicates finders | Full reconcile + encrypted index; plain-English query interpreter is a subset today |
| Files, safely | Copy queue with pause/resume, per-disk serialisation and queue ordering (Run Next/Up/Down); side-by-side conflict sheet with text diff and folder merge; append-only journal with one-step undo and redo + History window; batch rename with live preview; archive browse/extract/compress (zip/tar/tar.gz); move-to-Trash/Recycle Bin with confirmation — never silent permanent delete, never overwrite | Retry and space check on transfers; encrypted archives, 7z/rar |
| Previews | Space-key preview for text/code (lightweight syntax highlighting)/Markdown/JSON, grids (CSV/SQLite/XLSX/ODS), PDF/media/images, fonts (incl. TTC face picker), books/comics, geo tracks, Jupyter notebooks, STL/3MF 3D models, certificates; Inspector cards for Media, Project, Tags and Comments | OneNote/parquet/design previews, PDF.js upgrade, line numbers and Find in code previews |
| Remote & servers | FTP/FTPS and SFTP servers with connect sheet, OS-vaulted secrets, key/agent/ssh-config/ProxyJump-chain auth (incl. per-hop passwords/keys), remote edit-with-save-back, in-app terminal panel (backend + xterm drawer) | Cloud/SMB/containers, connection pools, FTPS live-handshake test; visual pass pending |
| Themes & migration | 18 upstream theme palettes plus light/dark; create/rename in-app; Windows Quick Access pins auto-imported into sidebar Places at startup | Quick Access unpin action; per-folder view settings are approximated today |

- **Browse:** five views (Icons, List, Columns, Gallery, Disk Usage treemap), Dual Pane, tabs, sidebar favourites, path bar, recents, shelf
- **Find:** instant indexed search as you type, plain-English and filter queries, live folder sizes, disk-usage map, large-files and duplicates finders
- **Command palette:** one shortcut (`Ctrl`/`⌘K`) to jump to folders, files, and commands
- **Files safely:** copy queue with pause/resume, side-by-side conflict review, undoable history, batch rename with live preview, archives (browse and extract)
- **Look inside:** Space-key preview for text, code, Markdown, JSON, CSV, images, PDF, audio/video, archives, and more, following the original's format list
- **For developers:** Git status beside files, project inspector, open-in-terminal/editor, SSH/SFTP and cloud server browsing

## Screenshots

Captures from in-progress Windows builds (visual passes are still pending on several slices — see the [ledger](docs/guide/implementation.md)):

<p align="center">
  <img src=".100x/shots/phase2-list.png" width="31%" alt="List view" />
  <img src=".100x/shots/phase2-columns.png" width="31%" alt="Columns view" />
  <img src=".100x/shots/phase2-gallery.png" width="31%" alt="Gallery view" />
</p>

<p align="center">
  <img src=".100x/shots/phase2-disk.png" width="31%" alt="Disk Usage treemap" />
  <img src=".100x/shots/phase2-dual.png" width="31%" alt="Dual Pane" />
  <img src=".100x/shots/phase3-transfer.png" width="31%" alt="Transfer queue" />
</p>

## Download

**There is no public download yet.** v0.1.0 is in progress, and the first tagged release will publish Windows, macOS, and Linux installers together from CI (see [Releases](https://github.com/yourbossdonpely/superfiles/releases)). Until that first tag lands, build from source (below).

Planned v0.1.0 assets (fixed naming):

| Platform | Planned download |
| --- | --- |
| Windows | `SuperFiles_0.1.0_x64-setup.exe` (NSIS) + `SuperFiles_0.1.0_x64_en-US.msi` |
| macOS | `SuperFiles_0.1.0_x64.dmg` |
| Linux | `SuperFiles_0.1.0_amd64.AppImage` / `SuperFiles_0.1.0_amd64.deb` |

Every release publishes all three from one tag, with `SHA256SUMS.txt` checksums. See [the porting plan](docs/PORTING_PLAN.md) for the release pipeline.

> **Unsigned installers:** v1 installers are unsigned — expect Windows SmartScreen and macOS Gatekeeper (right-click → Open) warnings until signing certificates are added.

## Design goal: the same app everywhere

Super Files is a rebuild of a proven macOS file-manager design as a single cross-platform app. One codebase, one design, three operating systems:

- Rounded window corners and traffic-light close/minimize/zoom controls, custom-drawn the same way on Windows, macOS, and Linux
- One sidebar, one toolbar/path bar, one set of views — Icons, List, Columns, Gallery, Disk Usage (parity target: `Ctrl`/`⌘1` Icons, `2` List, `3` Columns, `4` Gallery, `5` Disk Usage; all five exist today as working partial builds)
- Light and dark palettes plus the original macOS theme presets (Graphite, Blue, Teal, Sand, Purple, and more), ported as data, not re-invented
- Native touches per platform where they belong underneath: Recycle Bin on Windows, Trash on macOS, freedesktop Trash on Linux; system search integration per OS; Windows Quick Access import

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

Stack: **Tauri 2 + Rust** for everything that touches files (`src-tauri/src/`, 106 unit tests at the December 2026 handoff and counting — run `npm test`), one HTML/CSS/JS UI in `ui/` drawn identically on every platform (vendored xterm.js terminal emulator in `ui/vendor/xterm/`, MIT). See [docs/PORTING_PLAN.md](docs/PORTING_PLAN.md) for why Rust from the start.

## Project structure

```text
superfiles/
├── assets/                 # App icon (icon.svg source, icon.png)
├── docs/
│   ├── guide/
│   │   ├── HANDOFF.md      # Session handoff: current state, specs, gotchas
│   │   └── implementation.md # Implementation ledger (hard gate, source of truth)
│   ├── PARITY_CHECKLIST.md # 158-row upstream-parity matrix
│   ├── PORTING_PLAN.md     # Porting + release plan
│   ├── QA_GATES.md         # QA gates blocking release
│   └── RUNBOOK.md          # Agent working rules (incl. sub-agent gate)
├── src-tauri/
│   ├── icons/              # Generated platform icons
│   └── src/                # Rust backend (Tauri 2 commands in lib.rs)
│       ├── fs_engine.rs    # Local filesystem engine
│       ├── transfer.rs     # Copy queue, journal/undo, batch rename
│       ├── search_index.rs # SQLite FTS index + watcher
│       ├── archive.rs      # zip/tar browse + extract
│       ├── *_preview.rs    # Grid/book/font/track/cert previews
│       ├── remote.rs       # Server profiles, OS vault, FTP/FTPS engine
│       ├── sftp.rs         # SFTP/SSH engine (russh)
│       ├── agent.rs        # SSH-agent auth
│       ├── ssh_config.rs   # ~/.ssh/config parser
│       ├── remote_edit.rs  # Remote edit-with-save-back sessions
│       ├── terminal.rs     # Remote shell sessions (pty)
│       └── quickaccess.rs  # Windows Quick Access import
├── ui/                     # One HTML/CSS/JS UI for every platform
│   ├── index.html
│   ├── app.js
│   ├── styles.css
│   └── vendor/xterm/       # Vendored xterm.js terminal (MIT)
├── tools/                  # Every helper script (see tools/README.md)
├── .github/workflows/      # ci.yml + release.yml (Win/macOS/Linux)
├── LICENSE                 # GPL-3.0
└── NOTICE.md               # GPL + upstream MIT attribution
```

## Roadmap

The rebuild targets feature-for-feature parity with the original macOS app. Truth lives in two files — everything below is tracked there row by row:

- [`docs/guide/implementation.md`](docs/guide/implementation.md) — the implementation ledger (every feature, status, code path, evidence)
- [`docs/PARITY_CHECKLIST.md`](docs/PARITY_CHECKLIST.md) — the 158-row parity matrix (currently **2 Done / 99 Partial / 57 Not started**)

Near-term, in ledger order:

1. Close the remaining visual/QA passes and the UI gates in [docs/QA_GATES.md](docs/QA_GATES.md) (PG-1/2/4/6 via `tools/smoke.ps1` + `tools/bench.ps1`).
2. Finish in-flight slices: certificate preview UI (backend done), Quick Access follow-ups, and the remaining preview formats (certs/OneNote/parquet/design, WOFF2, CBR).
3. Remote backlog: cloud/SMB/containers, connection pools, FTPS live-handshake test.
4. First tagged release v0.1.0 (IMP-090): blocked on the GitHub remote + release pipeline (IMP-091/092) — owner action; Windows/macOS/Linux installers ship together from CI.

## Origin and attribution

Super Files by Don PELY is a renamed, relicensed rebuild based on [Strata Files](https://github.com/cristipufu/strata-files) by **Cristian Pufu**, published under the MIT License. That attribution and the MIT notice are retained in [NOTICE.md](NOTICE.md) and must stay in any distribution. All new work in this repository is © 2026 Don PELY and is licensed under GPL-3.0. Super Files is not affiliated with or endorsed by the original project or by Apple.

## Where work is tracked (for contributors and agents)

- [`docs/guide/implementation.md`](docs/guide/implementation.md) — the implementation ledger (hard gate: updated with every change)
- [`docs/guide/HANDOFF.md`](docs/guide/HANDOFF.md) — session handoff: current state, specs, gotchas, commands
- [`docs/PARITY_CHECKLIST.md`](docs/PARITY_CHECKLIST.md) — 158-row upstream-parity matrix
- [`docs/RUNBOOK.md`](docs/RUNBOOK.md) — agent working rules, including the sub-agent gate

## Contributing

Issues and pull requests are welcome once the first core slice is up. Until then, the fastest way to help is to review the [porting plan](docs/PORTING_PLAN.md) and the parity matrix in [`docs/PARITY_CHECKLIST.md`](docs/PARITY_CHECKLIST.md). When you touch a feature, update its row in [the ledger](docs/guide/implementation.md) in the same change — that file is a hard gate (`tools/verify-foundation.py` fails without it).

## License

Super Files by Don PELY (new work) is free software under the **GNU General Public License v3.0** — see [LICENSE](LICENSE). Upstream-derived material remains under its original MIT terms — see [NOTICE.md](NOTICE.md). This program is distributed without any warranty.

---

## Author

Author and maintainer: **Don PELY**
