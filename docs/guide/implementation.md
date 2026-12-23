# Implementation ledger — Super Files by Don PELY

**This file is a hard gate (owner instruction, 2026-12-23).** Every implementation change must update this ledger in the same commit, and `tools/verify-foundation.py` fails if the ledger is missing. Nothing implemented may be left unrecorded here; nothing unimplemented may exist without a row and a GitHub issue (see §4).

How to use it: each feature row has a stable ID (`IMP-###`), status, upstream source of truth, our code location, and evidence. Update the row the moment you touch the feature. Review order for “what’s left”: filter Status = Not started → Partial, highest ID order = backlog order.

Statuses: **Done** = implemented + verified by running it. **Partial** = reduced version exists. **Not started** = no code yet. **Blocked** = waiting on a decision/remote/access.

## 1. Platform & foundation

| ID | Feature | Status | Upstream source | Our code | Evidence / notes |
|---|---|---|---|---|---|
| IMP-001 | GPL-3.0 LICENSE (verbatim gnu.org) | Done | — | `LICENSE`, `tools/fetch-gpl3.ps1` | Verified complete by `tools/verify-foundation.py` |
| IMP-002 | MIT attribution retained (Cristian Pufu) | Done | upstream `LICENSE` | `NOTICE.md` | Verifier checks both copyrights |
| IMP-003 | App name “Super Files by Don PELY” everywhere | Done | — | README, NOTICE, `package.json`, `src-tauri/tauri.conf.json`, `ui/` | Owner correction 2026-12-23; verifier fails on stale name |
| IMP-004 | `tools/` holds every working tool | Done | — | `tools/README.md` | env/clone/gpl/fixture/icon/smoke/bench/view-shot/inventory |
| IMP-005 | Runbook sub-agent gate | Done | — | `docs/RUNBOOK.md` §1 | Heavy→parallel sub-agents, Light→sequential; verifier-enforced |
| IMP-006 | Rust filesystem engine (list/sizes/search walk/create/rename/trash-plan) | Done | upstream `Model/FileOps`, `Index/` scanner concepts | `src-tauri/src/fs_engine.rs` | `cargo test` 9/9 engine tests |
| IMP-007 | Tauri command layer (async, spawn_blocking) | Done | — | `src-tauri/src/lib.rs` | list/size/search/create/rename/trash/open/reveal/read_text/windows |
| IMP-008 | App icon (original mark) | Done | NOT upstream artwork (renamed app) | `assets/icon.svg`, `assets/icon.png`, `src-tauri/icons/` | Generated via `tools/make-icon.py` + `tauri icon` |
| IMP-009 | Custom window chrome (rounded + traffic lights, identical all OSes) | Partial | `App/HeaderMaterialTint`, `Toolbar/` | `ui/index.html`, `ui/styles.css`, Rust `win_*` commands | Muted colours `#EC6765/#F2CA44/#65C466`; click-verified on Windows; macOS/Linux CI pending (IMP-090) |
| IMP-010 | Release CI (Win/macOS/Linux matrix, checksums) | Partial | upstream `.github/workflows/release.yml` | `.github/workflows/release.yml`, `ci.yml` | Windows bundles built+smoked locally; macOS/Linux jobs unproven until remote exists (IMP-091) |
| IMP-011 | GitHub issues for every unimplemented item | Blocked | — | this ledger §4 | No remote yet — owner to provide GitHub repo (IMP-091) |

## 2. Views & panes (Phase 2 in progress)

| ID | Feature | Status | Upstream source | Our code | Evidence / notes |
|---|---|---|---|---|---|
| IMP-020 | List view (virtualised, expandable, sortable) | Partial | `Browser/FileOutlineView`, `BrowserOrdering` | `ui/app.js` renderListWindow | Density 22/26/32, header sort; ⌘[/] + mouse 3/4, sort shortcuts, tags column pending |
| IMP-021 | Icons/Grid view | Partial | `Views/GridLayout`, `GridViewController` | `ui/app.js` renderGrid | GridLayout metrics (72 default, pad/label formulas); item-count detail; 1500 cap (windowing pending) |
| IMP-022 | Columns view + preview pane | Partial | `Views/ColumnBrowserViewController`, `ColumnPreviewPane` | `ui/app.js` initColumns/renderColumns | 230/290px, deeper-selection rule, divider drag; fit-to-names pending |
| IMP-023 | Gallery view + filmstrip | Partial | `Views/GalleryViewController` | `ui/app.js` renderGallery | 76px strip, lead+debounce approximation; slideshow pending |
| IMP-024 | Disk Usage treemap | Partial | `Views/Treemap*` | `ui/app.js` squarify/renderDisk, `measureTree` | 884/300 rules, category colours, legend; Calculate-Size lazy flow pending |
| IMP-025 | Per-folder view settings + View Options ⌘J | Partial | `Settings/FolderViewSettings`, `docs/browser-view-settings.md` | `ui/app.js` folderKey/saveFolderPrefs/viewOptionsModal | base64(path) keys, Use-as-Defaults/Reset semantics approximated |
| IMP-026 | Group By (Kind) | Not started | `Browser/ListKindSections`, `Views/FileKindSections` | — | Headings = kind titles only; Phase 2 |
| IMP-027 | Text/icon size (⌘+/⌘−), alternating rows, extension toggle | Partial | `App/StrataCommand`, `Settings/ViewSettings` | `ui/app.js` bumpSize, prefs | Alternating-rows CSS var wired; verify visually |
| IMP-028 | Sidebar: Favorites/Recent/Locations, star toggle | Partial | `Sidebar/*`, `Model/Places` | `ui/app.js` renderSidebar, `lib.rs` get_places/get_drives | Drag-in/reorder, Frequent, Tags sections pending |
| IMP-029 | Dual Pane (⌘\) + activation | Partial | `Window/BrowserWindowController`, `Pane` | `ui/app.js` toggleDualPane/activateSide/renderSecondPane | Active-swap model; second pane shows live folder list (click activates + loads full views); full simultaneous hosts pending |
| IMP-030 | Dual-pane full rendering (pane hosts) | Partial | `Window/MainSplitViewController` | `ui/app.js` renderSecondPane/paintSecondPaneList, `data-pane` hosts | List rendering in both panes; per-pane view hosts (columns/gallery/disk in pane 2) pending |
| IMP-031 | Tabs (+ strips, cycling, close/move, session) | Partial | `Window/PaneTabStrip`, `PaneTabOrder` | `ui/app.js` newTab/closeTab/focusTab/sf-session-v1, shownAfterClosing | Snapshot model; ⌘-double-click open-in-tab pending; duplicate grid listeners removed per audit |
| IMP-032 | Drag & drop (move/copy, spring-load) | Not started | `Views/FileDrop*`, `SpringLoader` | — | Phase 3 |
| IMP-033 | Path bar suggestions / Go to Folder (⌘L, ⇧⌘G) | Not started | `Toolbar/PathSuggestions` | — | Editable path field pending |
| IMP-034 | Customize Toolbar | Not started | `docs/toolbar.md`, `Toolbar/WindowToolbarItems` | — | Item catalog in research notes; Phase 4 |

## 3. Search, index, operations, previews (Phase 2 core → Phase 3)

| ID | Feature | Status | Upstream source | Our code | Evidence / notes |
|---|---|---|---|---|---|
| IMP-040 | Instant search index (name+metadata) | Partial | `Index/FileIndex`, `IndexStore` | `src-tauri/src/search_index.rs` | SQLite FTS5 trigram; scanner noise rules; UI wired with walk fallback; watcher/incremental pending (IMP-041) |
| IMP-041 | Index watcher + reconcile + encryption | Not started | `IndexWorker`, `IndexPersistence` | — | notify crate phase; SQLCipher later phase per spec |
| IMP-042 | Query syntax + scoring | Partial | `Index/IndexSearch`, `NaturalQuery` | `search_index.rs` parse_query/scoring | Filters/scoring ported; plain-English interpreter subset pending |
| IMP-043 | Saved/live searches, Large Files, Duplicates | Not started | `Model/SavedSearches`, `Index/DuplicateFinder` | sidebar placeholders only | Phase 2 after index watcher |
| IMP-044 | Command palette (⌘K) | Partial | `Palette/` | `ui/app.js` openPalette | Folder/command jump works; Dock search box = macOS-only (honest gap) |
| IMP-045 | Copy queue (pause/resume/conflicts/verify) | Partial | `Queue/Transfer*`, `Transfers/` | `src-tauri/src/transfer.rs` plan_copy/execute_plan, `copy_paths` command, F5/F6 UI | Preflight-all-or-nothing + verify + move semantics tested (CQ-01/04/05/06 subset, 18 tests green); queue UI (pause/resume/conflict sheet) pending |
| IMP-046 | History / undo / redo journal | Partial | `Model/OperationLog`, `FileIdentity` | `transfer.rs` JournalEntry/append_journal/load_journal | Append-only JSONL + corrupt-tail tolerance tested; undo/redo execution pending |
| IMP-047 | Batch rename | Not started | `BrowserRename` | — | Phase 3 |
| IMP-048 | Archives browse/extract | Not started | `Archives/`, `CArchive*` | placeholder note in preview | Phase 3 (Rust zip/tar/7z) |
| IMP-049 | Previews: text/code/Markdown/JSON | Partial | `Previews/CodePreviewView`, `Markdown*` | `ui/app.js` previewContent/renderMarkdown | Plain/code text + basic MD render; syntax highlighting pending |
| IMP-050 | Previews: CSV/SQLite/XLSX/grid suite | Not started | `DelimitedPreviewView`, `SQLitePreviewView` | — | Shared grid component first (research order #4) |
| IMP-051 | Previews: PDF/media/images | Partial | `PDFPreviewView`, `MediaPreviewView` | `<embed>`/HTML5 media | PDF.js upgrade + codec errors pending |
| IMP-052 | Previews: exotic (STL/GPX/certs/EPUB/fonts/OneNote…) | Not started | `Previews/*` (inventory in research) | — | Ordered in previews research §5 |
| IMP-053 | Inspector/Get Info (full cards) | Partial | `Inspector/*` | `ui/app.js` renderInspector | Size/Modified/Where + actions; Media/Tags/Comments/Project cards pending |
| IMP-054 | SSH/SFTP/FTP/cloud servers, Docker containers | Not started | `Remote/`, `Connections/`, `Containers/` | — | Phase 5+ program |

## 4. Release engineering & process

| ID | Item | Status | Notes |
|---|---|---|---|
| IMP-090 | First tagged release v0.1.0 (exe+dmg+linux) | Blocked | Needs GitHub remote (IMP-091); Windows bundles built locally (NSIS 3.04 MiB, MSI 4.40 MiB) |
| IMP-091 | Push repo to GitHub remote (owner provides account/repo) | Blocked | Placeholder git email must be replaced before push |
| IMP-092 | GitHub issues created for every Not started/Partial row | Blocked | Create when IMP-091 lands; ledger rows are the source list, issue numbers appended here |
| IMP-093 | QA gates PG-1/2/4/6 through UI + manual TC/TW/TM/TL/TX | Partial | Engine components measured (bench median-of-3, asserts); UI gates + per-OS manuals pending — see `docs/QA_GATES.md` §4 results log |
| IMP-094 | Judge re-review after Phase 2 | Not started | `docs/JUDGE_PHASE1.md` verdict was NO at `0cb8b16`; B2–B8 fixed, B1 pending CI/tagger |

## 5. Gate rules (enforced)

1. **No commit without a ledger update** when behavior/code changes: update the feature row (status, code path, evidence) in the same commit. `tools/verify-foundation.py` checks this file exists and contains the gate.
2. **Every unimplemented item gets a GitHub issue** once the remote exists (IMP-092): issue title = `IMP-### — <feature>`, body links this row + upstream source. Until then the row itself is the issue record; do not delete rows when issues are created — append the issue number/link.
3. **Work the backlog in ID order within each phase** (100x pipeline: core → build → depth → polish → must-not-break → review → ship). Heavy jobs spawn sub-agents per `docs/RUNBOOK.md` §1; each sub-agent task references its IMP IDs.
4. **Parity counts** (from `docs/PARITY_CHECKLIST.md`, 158 rows): Done 2, Partial 41, Not started 115 as of 2026-12-23 (checklist rows are updated per phase; recount after each phase and update this line + the checklist together). Ledger rows IMP-001…094 are the implementation backlog; checklist rows map to them 1:many.

Progress log:
- 2026-12-23 Phase 2 core: five views, search index, dual pane/tabs, palette (commits `687b407`, `10e71c9`, `3a631de`)
- 2026-12-23 Phase 3 seam: transfer engine + journal (IMP-045/046 Partial), F5/F6 transfer UI, 18/18 Rust tests
5. Apple-only features with no Windows/Linux equivalent are listed in `docs/PARITY_CHECKLIST.md` “honest gaps” and marked dropped-with-reason here, never silently omitted.
