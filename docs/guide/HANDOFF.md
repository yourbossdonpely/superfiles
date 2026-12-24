# Handoff / audit — Super Files by Don PELY (updated 2026-12-24)

Read this file first, then `docs/guide/implementation.md` (the ledger — the
source of truth for every IMP row), then `docs/PARITY_CHECKLIST.md` (158-row
parity matrix). Everything below was true at handoff time and the tree was
clean and pushed.

## 1. Status snapshot (2026-12-24, continued)

- **Branch:** `master`, remote `https://github.com/yourbossdonpely/superfiles`.
  **The working tree is clean and every change is pushed to `origin master`.**
  `HEAD` is “IMP-052 Sketch/Procreate design previews” (run `git log -1
  --oneline` to confirm; earlier batch commits are listed in §3).
- **Checks at handoff:** `cargo test --manifest-path src-tauri/Cargo.toml`
  → **156 passed, 0 failed, zero warnings**; `node --check ui/app.js` → clean;
  `python tools/verify-foundation.py` → “All foundation checks passed.”
- **Ledger (`docs/guide/implementation.md`): 47 rows → 41 Done, 5 Partial,
  1 Not started.** Partial rows: IMP-049 (other AI's claim — check its note),
  IMP-052 (left: parquet, OneNote; Sketch/Procreate), IMP-054 (left: cloud
  storage, SMB, Docker containers, FTPS live TLS handshake, connection pools),
  IMP-090 (release: Windows/Linux CI green, macOS job queued), IMP-093 (manual
  QA/UI campaign). Not started: IMP-094 (judge re-review — needs an external
  judge).
- **Parity (`docs/PARITY_CHECKLIST.md`, 158 rows): 2 Done / 99 Partial /
  57 Not started.** The counts line in ledger §5 rule 4 and `README.md` match.
- **GitHub issues:** 5 open at handoff — #28 (IMP-049, other AI's claim), #31,
  #33, #34, #35. Issues mirror ledger rows (`tools/sync-github-issues.py`);
  the other AI closes issues when it marks rows Done.
- **Not verified visually:** no agent has looked at the new UI in a browser
  (shelf panel, archive/design previews, eject menu, etc.). The owner checks
  visuals. Treat all new UI as “built + syntax-checked, visual pass pending”.

## 2. Standing conventions (do not break these)

1. **Commit and push immediately.** Owner rule (RUNBOOK §1c, 2026-12-24):
   every verified major change is committed and pushed to `origin master` in
   the same turn. No finished batch waits in the worktree.
2. **Ledger + parity in the same commit:** every change updates the IMP row
   (status, code paths, evidence), the progress log line, the matching
   `docs/PARITY_CHECKLIST.md` row note, the parity counts (158 rows), the
   counts line in `docs/guide/implementation.md` §5.4, and the counts in
   `README.md`. `python tools/verify-foundation.py` must pass.
3. **Verify before claiming done:** `cargo test --manifest-path
   src-tauri/Cargo.toml` (whole suite, zero warnings), `node --check
   ui/app.js`, `python tools/verify-foundation.py`. For UI work that was never
   viewed, say “visual pass pending” in the row and in the reply.
4. **Two AIs can share the working tree.** The other AI runs in parallel:
   - Before starting a batch, check `git fetch` / `git log origin/master` /
     `git status` to see what it is editing (uncommitted hunks) and avoid
     those functions/files.
   - Claim the ledger row(s) first: write “CLAIMED by parallel AI (date): …”
     into the Status cell of the row, commit only `docs/guide/implementation.md`
     and push. Remove the claim when the work lands.
   - If both AIs changed the same file, stage only your hunks (split `git
     diff` by `@@` and `git apply --cached --recount` from a patch written
     under `.git/`).
   - The other AI often commits with `git add -A`; your work may already be
     in its commit — check `git status` and `git log` before pushing.
   - If a push is rejected, `git fetch`, integrate, push again.
5. **Final replies** are short, in plain English, and end with the 3-line
   `[SUGGEST]` block (chip label `|` full follow-up message). Report only
   what was checked; say what was not checked.
6. **No secrets in the repo.** Test keys are generated at runtime. Rust
   checks that touch the real `servers.json` must hold `TEST_SERVERS_LOCK`
   and back up/restore the file.
7. **Docs for every change:** HANDOFF (this file) is refreshed at the end of
   each session; the ledger progress log is the chronological record.

## 3. What was built in the latest sessions (2026-12-24)

Committed history (newest last; all on `origin master`):

| Commit (short) | Content |
|---|---|
| `d1c9f85` and earlier | Phase 1 core + views, queue lanes/reorder/conflict sheet, retry + space check, file identity undo/redo, inspector cards/tags/comments, syntax highlighting, slideshow, lazy disk sizes, sidebar Frequent/Tags, archive compress, index reconcile, cert preview |
| `a41d21a`, `9ec67b0`, `afd6903`, `bf59043`, `fc67e03`, `70873c8` (other AI) | IMP-051 PDF previews, palette slash listing, pane2 Icons/Gallery, IMP-020 created column, IMP-024 treemap drill-in, IMP-025 global defaults, IMP-028 folder-tree mode, trash work swept |
| `d64ccaf` | IMP-049 preview toolbar (line numbers, Wrap, Find), IMP-022 columns fit-to-names, IMP-023 gallery Index Sheet (⌘Return), IMP-031 tab drag-reorder + drag to other pane |
| `2841133` | IMP-053 Git + Scripts cards: new `git.rs` (read-only Git, hooks/fsmonitor/external diff/textconv off, prompts off), branch pill, M/A/D/R/U/! badges, View Changes diff modal, Scripts card (lists only, never runs) |
| `afd6903`/`bf59043` sweep | IMP-045: `duplicate_paths`, Duplicate ⌘D, Verify Copies toggle, Compare Selected Files modal; Delete Immediately + Empty Trash (`trash_ops.rs`) |
| `19a0192`, `c5c9213`, `71b0b68` (other AI) | IMP-043 live search refresh, IMP-047 EXIF camera tokens (Done); commit-immediately gate in RUNBOOK; `tools/progress-report.py` |
| `5af1f07` (other AI) | IMP-041 encrypted-at-rest search index (AES-256-GCM envelope, keychain key) — Done |
| `15a36bb` (parallel AI) | **Package archives** (`.apk`, `.ipa`, `.jar`, `.whl`, `.nupkg`, `.vsix`, `.xpi`, plus `.cbz`/`.epub` browse/extract as zip; `list_archive` labels jar/apk/ipa/whl/…; 1 Rust test) + **design previews** `.kra`/`.ora` (`design_preview.rs`: saved `mergedimage.png` or `Thumbnails/thumbnail.png`, canvas size, layer names, bounded; 3 Rust tests; `preview_design` command + `previewDesign` card) |
| `a466107` (parallel AI) | **Frecency ranking in palette** (`freqRank` from `sf-freq`; prefix tier first, then frecency) + **Eject volume ⌘E** (`volumes.rs`: Windows kernel32 lock/dismount/allow-removal/eject-media for removable drives and optical discs, refuses system/fixed/network; macOS `diskutil eject`; Linux `umount` on `/proc/mounts` removable mounts; 2 Rust tests; drive context menu, palette, shortcut rows) |
| `91c3ee3` (other AI) | IMP-044 palette indexed results — palette row marked Done |
| 860ca13 | **Shelf panel (⌥⌘S)**: floating 240×210 panel (`#shelf` in `ui/index.html`, `.shelf-*` in `ui/styles.css`, Shelf section in `ui/app.js`), persisted in `sf-shelf`; collect by dropping file-list rows or OS files, context-menu/palette “Add to Shelf”/“Add Selection to Shelf”; drag one item or the ⠿ grip to drag all out onto any drop target; Copy Here / Move Here via the transfer queue; Clear; double-click reveals; + handoff/audit refresh |
| 634a91a, 6becf70 | IMP-052 cert close-out: kind labels + shield icon + `formatCertValidity` (5 headless); parity certs row notes |
| HEAD (this commit) | IMP-052 Sketch/Procreate: `document.json` pages/artboards + previews PNG for `.sketch`, QuickLook thumbnail + bplist `Document.archive` canvas/layers for `.procreate` (new `bplist.rs` minimal reader + test-only writer, no new deps); shared `previewDesign` card + labels/icons; 5 new Rust asserts; + this handoff refresh |

Parity rows flipped Not started → Partial in these sessions: Packages
(JAR/APK/IPA/WHL), Preview design files `.kra/.ora`, Frecency ranking in
search/palette, Eject volume (⌘E), Shelf (⌥⌘S).

## 4. Architecture map (what lives where)

Rust (`src-tauri/src/`, crate `superfiles_lib`; every command needs a
`#[tauri::command]` fn in `lib.rs` AND an entry in `generate_handler!`; async
commands use `spawn_blocking`):

| Module | Owns / status |
|---|---|
| `fs_engine.rs` | Local filesystem engine (list/sizes/create/rename/trash-plan, `same_volume`) |
| `transfer.rs` | Copy queue, lanes, conflicts, verify, journal/undo/redo, batch rename, `duplicate_paths`, `conflict_diff`, file identity (kernel32 FFI on Windows) |
| `archive.rs` | zip/tar/tar.gz list/extract/member-read/compress; package containers `.apk .ipa .jar .whl .nupkg .vsix .xpi .cbz .epub` are zip; `zip_format_label`; 7z/rar unsupported |
| `design_preview.rs` | `.kra` / `.ora` / `.sketch` (document.json) / `.procreate` (QuickLook + bplist meta) saved artwork + size + layers (6 tests) |
| `bplist.rs` | Minimal Apple binary-plist + NSKeyedArchive reader for Procreate docs (2 tests) |
| `book_preview.rs` | EPUB/CBZ/CBT/subs/JSONL + STL/3MF + base64 helpers (`base64_encode` pub) |
| `grid_preview.rs` | Delimited/SQLite/XLSX/ODS parsing (quick-xml, rusqlite bundled, zip) |
| `font_preview.rs`, `track_preview.rs`, `cert_preview.rs` | Font (TTF/OTF/WOFF/TTC), GPX/KML/GeoJSON, PEM/DER certs |
| `exif.rs` | EXIF camera tokens for search (IMP-047) |
| `search_index.rs` | SQLite FTS index, notify watcher, reconcile, large-files/duplicates, query syntax/scoring, encrypted index (IMP-041), palette index search |
| `git.rs` | Read-only Git helpers (`git_info`, `git_diff`) — never runs hooks/diff drivers; 4 tests incl. live temp repo |
| `trash_ops.rs` | Permanent delete guards, Recycle Bin stats/empty (Windows FFI; Unix Trash folders); 4 tests |
| `volumes.rs` | `eject_volume` (removable media only; 2 tests) |
| `quickaccess.rs` | Windows Quick Access pin import (PowerShell/COM; best-effort) |
| `remote.rs`, `sftp.rs`, `ssh_config.rs`, `agent.rs`, `remote_edit.rs`, `terminal.rs` | FTP/FTPS, SFTP (russh 0.67, russh-sftp 4.0), SSH agent, ssh_config, save-back edit sessions, remote terminal sessions |
| `lib.rs` | Tauri command surface + registration |

Test seams and locks: `TEST_SERVERS_LOCK` + backup/restore of the REAL
`servers.json` for all tests touching profiles; memory vault under
`#[cfg(test)]`; `JOURNAL_LOCK` for tests touching the journal; scratch
`SUPERFILES_TEST_KNOWN_HOSTS`; toy FTP/SFTP servers in `remote.rs`/`sftp.rs`.

JS (`ui/app.js`, plain script, no bundler; `node --check` is the gate):

- State in `S` (per-folder prefs, entries, rows, selection …), window/tabs in
  `W`; localStorage keys `sf-freq`, `sf-tags`, `sf-comments`, `sf-shelf`,
  `sf-verify-copies`, `sf-session-v1`, etc.
- Views: `renderAll` dispatch → icons/list/columns/gallery/disk; dual pane via
  `renderSecondPane` (pane hosts); tabs (`tabstrip-0/1`).
- Search: `onSearchInput` → Rust `search_index`/`search_names` (index) or
  `S.filter` (folder); palette in `openPalette`/`buildPaletteItems` (+
  `buildPaletteSlashListing`, `buildPaletteIndexResults`, `freqRank`).
- Previews: `previewContent` dispatch → `previewDesign`, `previewComic`,
  `previewCert`, `previewNotebook`, `gridPreviewStatic`, `previewPdf`,
  archive listing (`list_archive`, `read_archive_member`,
  `extract_archive`), etc. Quick Look reuses the same code.
- DnD: `DD.paths`, `onDragStart`/`onDragOver`/`onDrop`, `dropTransfer`,
  `decideDrop`, `spring`; Shelf uses the same drop pipeline.
- Other surfaces: `appendInspectorCards`, `openGitChanges`,
  `compareSelectedModal`, `duplicatePaths`, `deleteImmediately`,
  `emptyTrashConfirm`, `ejectCurrentVolume`, `viewOptionsModal`, Save/Load
  session, `initShelf`.
- Tauri calls go through `invoke(cmd, args)`; camelCase JS args map to
  snake_case Rust params. Events via guarded `window.__TAURI__.event.listen`.

UI files: `ui/index.html` (overlays: `#shelf`, `#index-sheet`, `#quicklook`,
`#palette`, `#transfers-panel`, `#slideshow`), `ui/styles.css`,
`ui/themes.json`, `ui/vendor/{xterm,pdfjs}`.

Tools (`tools/`): `verify-foundation.py` (hard gates: ledger, names, license,
parity counts), `progress-report.py` (checklist printer),
`sync-github-issues.py` (GitHub issues mirror ledger rows),
`update-ledger.py`, `check-env.ps1`, `check-clean.ps1`, `smoke.ps1`,
`bench.ps1`, `view-shot.ps1`, `make-fixture.py`, `make-icon.py`,
`icon-inventory.py`.

## 5. Open work / next steps for the next agent

1. **Read the ledger and parity matrix first.** Pick the next unclaimed
   Partial or Not started row. Check `git fetch` + `git status` + `git log`
   for the other AI's activity, then claim the row (convention §2.4).
2. **IMP-052 leftovers:** Parquet preview (needs a Parquet reader; no crate
   exists in `Cargo.toml` yet — pick a maintained pure-Rust one or propose
   one), OneNote `.one` preview; WOFF2 needs a Brotli crate; CBR needs a RAR
   crate. (Sketch/Procreate landed — see §3.)
3. **IMP-054 leftovers:** cloud storage (S3/Azure/GCS), SMB, Docker
   containers, FTPS live TLS handshake test, connection pools.
4. **Parity Not started rows (57 at handoff):** run
   `python tools/progress-report.py` (or read `docs/PARITY_CHECKLIST.md`) to
   list them. Highlights seen in earlier audits: search filter syntax
   (`ext:`, `kind:`, `size:`, `modified:`, `in:`, `!word`, quoted phrases),
   regex search + Match Case, Filters popover, plain-English queries, content
   search/embeddings, download-source search, search index settings,
   workspaces, session restore audit, New Window (⌘N, single Tauri window
   today), Compare & Sync, sandbox worker, markup, summaries, models
   `.npy`/GGUF, tags in search, project cleanup, Open in Terminal for local
   folders, SMB, containers, cloud, Bonjour, Settings window, localization,
   URL scheme, updates, Ask Strata, sounds.
5. **IMP-090 release:** Windows/Linux CI jobs green; macOS job queued —
   owner/CI action. **IMP-093:** manual QA gates through the real UI — needs
   a human. **IMP-094:** judge re-review — needs an external judge.
6. **Visual pass:** the owner must look at the new UI (shelf, previews, eject
   menu, palette ranking, status badges, etc.) in a running build.
7. **Refresh this file at the end of each session** (state, commits, checks,
   open items) so the next platform can continue without guessing.

## 6. Commands cheat sheet (Git Bash on Windows; POSIX syntax)

```bash
cargo test --manifest-path src-tauri/Cargo.toml    # full Rust suite (156/156 at handoff, zero warnings)
node --check ui/app.js                             # JS syntax gate
python tools/verify-foundation.py                  # repo hard gates
python tools/progress-report.py                    # print the full parity checklist
npm test                                           # node check + cargo test (package.json)
git fetch origin && git status --short && git log --oneline -3
```

Parity recount (must total 158):

```bash
python - <<'EOF'
t = open("docs/PARITY_CHECKLIST.md", encoding="utf-8").read()
main = t.split("## No Windows/Linux equivalent")[0]
c = {"Done":0,"Partial":0,"Not started":0}
for line in main.splitlines():
    if not line.startswith("| "): continue
    cells = [x.strip() for x in line.strip().strip("|").split("|")]
    if len(cells) >= 3 and cells[2] in c: c[cells[2]] += 1
print(c, sum(c.values()))
EOF
```

## 7. Gotchas (hard-won, do not relearn)

- **Terminal is Git Bash, not PowerShell.** Use POSIX (`ls`, `mv`, `rm`, `cp`,
  `grep`); write paths with `/`. PowerShell only via a `.ps1` file. PowerShell
  reports stderr as errors even on success (cargo “Finished” lines).
- **Windows kernel32 FFI signatures must match across the crate.** `transfer.rs`
  declares `CreateFileW -> *mut c_void` and `CloseHandle(*mut c_void) -> i32`;
  `volumes.rs` was aligned to the same types to avoid “redeclared with a
  different signature” warnings.
- **Rust tests on Windows:** `Path::join("/repo","src/a.rs")` yields
  `/repo\src/a.rs`; compare with `root.join(...)`.
- **zip-based previews must be bounded** (read caps, member-name validation,
  50k entry cap in archive.rs); never extract member paths from previews.
- **Tauri:** camelCase JS args → snake_case Rust params; register every
  command in BOTH `lib.rs` places; `AppHandle::emit` needs `use tauri::Emitter`.
- **Async + std Mutex:** never hold a `std::sync::MutexGuard` across `.await`.
- **russh seams (keep):** `SUPERFILES_TEST_KNOWN_HOSTS`, `stash_test_agent`,
  `TEST_SERVERS_LOCK`, memory vault under `#[cfg(test)]`. `rand` 0.10 has no
  `OsRng`; use seeded `StdRng`. See `agent.rs`/`sftp.rs` comments for the
  agent signature wrapper and `authenticate_publickey_with` behaviour.
- **`ui/vendor/` is vendored MIT code** (xterm 6.0.0 + fit 0.11.0, pdf.js) —
  never edit bundles; replace files to upgrade.
- **Visuals untested by agents:** no browser/screenshot verification was done
  for any recent UI slice; the owner checks visually.
- **Known untested by design:** FTPS live TLS handshake (toy is plaintext),
  RSA agent path, cert identities, real removable-media eject on hardware,
  cross-window Shelf.
- **Open design decisions:** Shelf items stored in `sf-shelf` (viewer-local,
  max 100, local paths only); tags/comments/frecency are viewer-local
  localStorage (no sync); Scripts card lists project scripts but never runs
  them; Git helpers are read-only.
