# Porting plan — Super Files by Don PELY

Brainstorm and build plan for rebuilding the macOS file manager
[Strata Files](https://github.com/cristipufu/strata-files) (MIT, Cristian
Pufu) as **Super Files by Don PELY**: Windows, macOS, and Linux, same
macOS-style design everywhere, GPL-3.0.

## Verdict

**Yes, it can be done — as a rebuild, not a recompile.** The design can be
matched one-to-one on paper and screen. The code cannot: the original is
204,698 lines of Swift/AppKit that only run on macOS, so the Windows and
Linux apps are a fresh cross-platform implementation of the same design and
feature set, built in phases to a first release, then toward parity.

## Evidence: what upstream actually is (measured 2026-12-15)

Cloned into `upstream/strata-files/` (see `tools/clone-upstream.ps1`):

- 1,445 files; **1,080 Swift files, 204,698 lines of Swift** (622 files in
  `Sources/Strata/` alone), plus C/Obj-C preview, archive, and drawing
  subsystems and XPC worker services
- Swift Package Manager, **macOS 26+, Apple silicon only**, Swift 6.2 tools
- macOS-only APIs throughout: AppKit windowing, Quick Look, Spotlight,
  Finder tags (`FinderTagCatalogReader`), Keychain, Sparkle updates, XPC
  archive sandbox, NSScripting, tmutil/cloud folders, Bonjour discovery
- Features: 5 views + dual pane, indexed instant search, live folder sizes,
  disk-usage treemap, command palette, copy queue with history/undo,
  17 color themes + custom JSON themes, Git integration, Docker containers,
  SFTP/FTP/S3/Azure/GCS servers, and previews for 30+ file formats
- Release: one macOS GitHub Actions job — Developer ID signing, Apple
  notarization, `Strata.dmg` + `Strata.zip` + signed appcast (Sparkle)
- License: **MIT, © 2026 Cristian Pufu** — reuse and sublicensing are
  permitted provided the notice is retained (kept in `NOTICE.md`); MIT code
  may be included in a GPL-3.0 work. New work here is GPL-3.0.

## Why "exactly the same design" needs custom-drawn windows

On macOS the original gets its look from the OS: AppKit materials, native
traffic lights, system fonts, vibrancy. If we use each OS's native chrome on
Windows/Linux, the app will look like three different apps. So the port
draws its own chrome identically everywhere:

- Frameless window, rounded corners (macOS radius), traffic-light
  close/minimize/zoom buttons drawn in the same place, same size, same colors
- Same sidebar, toolbar, path bar, and view components rendered by our own
  UI layer on every OS
- Per-OS blur/material approximations underneath (Windows Mica/Acrylic via
  the framework, macOS vibrancy, plain tint on Linux) — the *layout and
  controls* stay identical; only the desktop blend differs, which is the
  honest limit of "exactly the same" on foreign window managers

## Stack choice

| Criteria | Electron (Chromium + Node) | Tauri 2 (Rust + OS webview) | Flutter (Dart canvas) |
| --- | --- | --- | --- |
| Identical pixels on Win/macOS/Linux | **Best** — same Chromium renderer everywhere | Very good — CSS mostly identical; WebKitGTK on Linux quirks | **Best** — own canvas everywhere |
| Native window effects (vibrancy/Mica) | Manual / community APIs | Built-in per-OS effects | Manual |
| File ops / indexing speed | Good; add a native helper later if needed | **Best** — Rust backend | Good |
| Preview ecosystem (PDF, Markdown, code, CSV…) | **Best** — huge JS ecosystem (PDF.js, highlighters) | Same JS frontend ecosystem | Smaller desktop ecosystem |
| Installer size | ~150–200 MB | ~10–25 MB | ~30–80 MB |
| Builds `.exe` + `.dmg` + AppImage/.deb | electron-builder, one config | tauri bundler, one config | flutter build per OS |
| Local machine today | Node 22 **present** | Rust 1.99 **present** | **Not installed** (~1 GB into `tools/sdk/`) |
| GPL-3.0 compatibility | Fine (MIT/BSD deps; Chromium LGPL) | Fine | Fine |

**Decision (owner, 2026-12-16): Rust from the get-go — Tauri 2.** The owner
asked why Electron was proposed now and Rust “later”, and directed: if Rust
is better, use Rust. It is, for this app: a file manager lives or dies in its
filesystem engine (listing, recursive folder sizes, search walks/indexing,
copying, watching), and that engine is now compiled Rust from day one
(`src-tauri/src/fs_engine.rs` + command layer in `src-tauri/src/lib.rs`).
The UI remains one HTML/CSS/JS layer (`ui/`) — in Tauri it renders in each
OS's webview (WebView2 / WKWebView / WebKitGTK) with identical layout,
verified by window screenshots per OS; custom chrome means the design does
not depend on native window decorations. Electron is kept in the table above
only as the rejected alternative (Chromium pixel-identity, at the cost of a
~150 MB runtime, higher memory, and a JS filesystem core we'd later replace).

Qt/.NET MAUI were ruled out: heavier rewrite with no identical-rendering or
preview-ecosystem advantage for this feature set.

## Parity matrix (feature → how it lands per OS)

Effort: S small · M medium · L large · XL very large. Phases in the roadmap.

| Feature | macOS original | Windows | Linux | Effort | Phase |
| --- | --- | --- | --- | --- | --- |
| Custom rounded window + traffic lights | AppKit toolbar | own chrome (same code) | own chrome (same code) | S | 1 |
| Sidebar, toolbar, path bar | AppKit | recreated UI | recreated UI | M | 1 |
| Views: Icons, List, Columns, Gallery | AppKit | recreated UI | recreated UI | M | 1–2 |
| Disk Usage treemap view | AppKit | recreated UI | recreated UI | M | 2 |
| Dual Pane + tabs | AppKit | recreated UI | recreated UI | M | 2 |
| Browse, open, create, rename, delete | NSFileManager | Node fs + shell open | Node fs + xdg-open | S–M | 1 |
| Trash / Recycle Bin | macOS Trash | Recycle Bin API | freedesktop Trash spec | M | 1 |
| Live folder sizes | custom scanner+cache | own scanner+cache (Phase 1 basic, capped walks) | own scanner+cache | M | 1 basic / 2 index-backed |
| Instant search index | own index + Spotlight | own SQLite FTS index (+ Windows Search optional) | own SQLite FTS index (+ Tracker optional) | L | 2 |
| Command palette (⌘K) | AppKit | recreated UI (quick search Phase 1; palette Phase 2) | recreated UI (Ctrl+K) | M | 2 |
| Copy queue: pause/resume, conflicts, verify | custom engine | Rust engine + journal (Phase 3, see COPY_QUEUE_SPEC) | Rust engine + journal | L | 3 |
| History / undo after restart | OperationLog journal | journal file (same format) | journal file (same format) | M | 3 |
| Batch rename with preview | AppKit sheet | recreated UI | recreated UI | M | 3 |
| Archives: browse + extract | C parser + XPC sandbox | JS/libarchive + helper | JS/libarchive + helper | M | 3 |
| Previews: text/code/MD/JSON/CSV/images | custom + Quick Look | JS renderers (same code) | JS renderers (same code) | M–L | 2–3 |
| Previews: PDF, audio, video | native + workers | webview embed / HTML5 media (basic Phase 1) | webview embed / HTML5 media | M | 1 basic / 3 full |
| Previews: exotic (STL, GPX, certs, EPUB…) | custom C readers | web ports, incremental | web ports, incremental | XL | 4 |
| Themes (17 presets + custom JSON) | `ColorTheme`/`ThemeCatalog` | palettes ported Phase 1 (core tokens); all surfaces + custom JSON Phase 4 | same data | S–M | 1 palettes / 4 complete |
| Localization (26 languages, JSON) | `Localization/*.json` | reuse catalogs | reuse catalogs | S | 4 |
| Git status + project inspector | libgit/shell git | shell git | shell git | M | 4 |
| Servers (SFTP/FTP/S3/Azure/GCS), Docker | native clients | JS/Rust clients, OS keychain per platform | same | XL | 5+ |
| Apple Intelligence summaries, Finder tags, iCloud | Apple-only | no equivalent — out of scope or best-effort per OS | out of scope | — | — |

Honest boundary: features welded to Apple frameworks (Apple Intelligence,
Finder tags, iCloud "download now", Quick Look itself) cannot be 1:1 on
Windows/Linux. They get per-OS equivalents or are dropped, and the README
says so plainly per release.

## Roadmap to first release

- **Phase 0 — Foundation (this commit):** repo down (`upstream/`), README,
  GPL-3.0 LICENSE, NOTICE attribution, `tools/` everything, this plan. ✅
- **Phase 1 — Core slice (code written 2026-12-16, verification in progress):**
  Tauri/Rust app — custom rounded window with traffic lights, sidebar,
  toolbar/path bar, virtualised List + Icons views with expandable folders,
  navigate/open, in-app create/rename, Trash/Recycle Bin with confirmation,
  live folder sizes, filename search (Home) + filter-in-folder, inspector
  previews (image/text/PDF/media), Space Quick Look, 18 ported themes.
  Proof so far (2026-12-16, Windows): `cargo test` 160/160 tests pass (incl. create-name validation + case-only rename + encrypted index + archive + transfers + SMB mount)
  (incl. create-name validation + case-only rename); release NSIS `.exe`
  (1.91 MiB) and `.msi` (2.90 MiB) built and the release binary smoke-tested
  on the QA fixture (`tools/smoke.ps1`: window in 102–143 ms, private memory
  276 MB idle incl. WebView2 children); engine component timings via
  `tools/bench.ps1` median-of-3 with asserts (debug build): list 2,000 files
  178 ms, exact fixture size walk 240 ms / 294,183 bytes verified, filename
  search 221–235 ms incl. `café` probe. Full UI gate results (partial) are
  logged in docs/QA_GATES.md §4 — PG-2 first-paint, PG-4 through the UI,
  settled PG-6, and all manual TC/TW/TM/TL/TX remain before tagging.
  Independent judge review: docs/JUDGE_PHASE1.md (verdict NO at 0cb8b16;
  blockers B2–B8 fixed in the following commit, B1 remaining only for
  macOS/Linux CI, which needs a pushed remote + tag to run).
- **Phase 2 — Find (largely landed 2026-12-23):** live folder sizes, disk-usage treemap, search index (SQLite FTS, `search_index.rs`) + search UI, command palette, dual pane (active-swap + live second-pane list), tabs + session, basic previews (text/image/MD/JSON). Remaining: index watcher, plain-English interpreter, dual-pane simultaneous hosts. Tracked row-by-row in `docs/guide/implementation.md`.
- **Phase 3 — Files safely (seam landed 2026-12-23, queue UI pending):** Rust transfer engine (`transfer.rs`: preflight-all-or-nothing, verify, move semantics, append-only journal) + F5/F6 dual-pane transfer UI; remaining: queue panel/pause/conflict sheet, undo/redo execution, batch rename, archive browse/extract, PDF.js previews.
- **Phase 4 — Polish:** all five views perfected, 17 themes, localization
  import, Git status, keyboard-first pass, screenshot parity check against
  upstream `docs/screenshots/`.
- **Phase 5 — Release:** signed installers (below), `v0.1.0` tag → Windows
  `.exe`, macOS `.dmg`, Linux AppImage/.deb, `SHA256SUMS.txt`.

## Release pipeline (first release and every one after)

One GitHub Actions workflow, three runners, one tag:

| Runner | Artifact | Notes |
| --- | --- | --- |
| `windows-latest` | `SuperFiles-Setup.exe` | NSIS installer. Code-signing certificate optional for v1 (SmartScreen warning until reputation/certificate). |
| `macos-latest` | `SuperFiles.dmg` | Unsigned builds work locally; public releases need Apple Developer ID + notarization (Apple Developer Program, paid yearly) or users must right-click-open. |
| `ubuntu-latest` | `SuperFiles.AppImage`, `SuperFiles.deb` | AppImage needs no signing. |

Tagging `vX.Y.Z` publishes a GitHub Release with all artifacts + checksums.
This machine (Windows) can build/test everything except a signed `.dmg`;
CI covers macOS/Linux builds.

## Risks and limits

- **Scale:** full parity with 204,698 LOC is a multi-phase program, not a
  weekend. Phase 1 proves the design; parity is earned release by release.
- **"Exactly" has a floor:** window-manager behavior (snapping, tiling,
  decorations on some Linux WMs) stays OS-controlled; we control the app's
  own chrome, layout, and rendering.
- **Signing costs are real:** macOS notarization needs a paid Apple
  Developer account; Windows signing needs a certificate. v1 can ship
  unsigned with clear install instructions.
- **Name/license hygiene:** MIT attribution (Cristian Pufu) stays forever;
  GPL-3.0 applies to new work; the name "Super Files by Don PELY" avoids
  upstream trademark issues.

## Definition of done — first release (v0.1.0)

- [ ] App runs on Windows (here), macOS and Linux (CI artifacts)
- [ ] Same macOS-style design on all three: rounded window, traffic lights, sidebar, views
- [ ] Browse/open/create/rename/delete/trash work on each OS
- [ ] `tools/verify-foundation.py` and the app's own checks pass
- [ ] GitHub Release with `.exe`, `.dmg`, AppImage/.deb + `SHA256SUMS.txt`
- [ ] README updated: downloads table live, status no longer "foundation"
