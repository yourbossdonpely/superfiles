# Judge - Phase 2 (independent re-review)

> **FIXES APPLIED 2026-12-24 (commit `80a00d6`):** NB1 fixed (replace parks by
> rename to private sibling + restore on failure; error path never deletes
> dest). NB2 fixed (journal from/to zipped 1:1 over landed pairs only).
> NB3 fixed (SFTP/FTP rename/move/upload/download refuse existing
> destinations; save-back uses internal force path for its own staged file).
> B1 remains open pending green macOS/Linux release proof (IMP-090).

**Reviewed:** HEAD `51b3ee4` ("IMP-052 OneNote preview"), tree clean at write
time. The tree moved during this review (`56b5060` → `51b3ee4`, parallel
agents committing); every `file:line` below was re-verified by grep/read
against `51b3ee4` after the last commit. **Method:** read-only, no cargo
runs (lock contention, per brief). Read `docs/JUDGE_PHASE1.md` first, then
`ui/app.js`, `ui/index.html`, `ui/styles.css`, `src-tauri/src/{fs_engine,transfer,trash_ops,remote,sftp,lib,search_index}.rs`,
`.github/workflows/{release,ci}.yml`, `README.md`, `docs/guide/implementation.md`,
`docs/QA_GATES.md`, `docs/DESIGN_SPEC.md`, `docs/PARITY_CHECKLIST.md`,
`docs/PORTING_PLAN.md`, `tools/{bench,smoke}.ps1`,
`src-tauri/examples/bench.rs`, `src-tauri/tauri.conf.json`, upstream
`App/StrataCommand.swift`, and visually inspected the screenshots listed in
§1. GitHub Release objects were **not** checked (main thread's `gh`); tag
existence below is from git refs only.

---

## B1–B8 scorecard (Phase 1 blockers, re-verified)

| # | Disposition | One-line evidence |
|---|---|---|
| B1 release unproven | **STILL BROKEN** (mitigated) | Local Windows bundles + tags exist, but no in-repo proof any macOS/Linux CI job finished green or any Release published; QA sign-off still all-unchecked |
| B2 context-menu scope | **FIXED** (list/grid) | `entryContextItems` now targets the full selection (`ui/app.js:2831-2832,2863`); residuals in §2 |
| B3 create validation | **FIXED** (local) | Engine validates on create (`fs_engine.rs:408,424,444`), UI no longer trims (`app.js:2930,3071`); remote trim remains |
| B4 case-only rename | **FIXED** | Canonical-identity temp rename (`fs_engine.rs:566-591`) + tests (`:927-949`) |
| B5 stale caches | **FIXED** (primary pane) | `loadCurrent` clears children/expanded/search/sizes (`app.js:731`); dual-pane residuals in §2 |
| B6 window controls | **FIXED** (core) | Rust `win_*` commands (`lib.rs:882-899`); no capabilities dir, but custom commands don't need one |
| B7 bench honesty | **FIXED** (honesty) | Bench now labels itself engine-only/not-PG (`bench.rs:2-5,35`), asserts (`:37,43-58`); method residuals in §3 |
| B8 installer overclaim | **FIXED** (now understates) | `tauri.conf.json:41` rewritten Phase-1-scoped; text now stale in the opposite direction |

**Score: 6 FIXED, 1 FIXED-with-residuals counted above as fixed-core
(B2/B5), 1 STILL BROKEN (B1).** The Phase 1 fixes are real and mostly
well-built. They are not sufficient: three new safety blockers (§New
Blockers) were found in code written since Phase 1.

### B1 detail — STILL BROKEN

Mitigations since Phase 1: Windows release bundles were built locally
(`src-tauri/target/release/bundle/{nsis,msi}` present on disk;
`docs/PORTING_PLAN.md:127-130` records NSIS 1.91 MiB / MSI 2.90 MiB +
smoke numbers), git tags `v0.1.0`, `v0.1.1`, `v0.1.2` exist and were seen
on origin via `git ls-remote`, smoke now polls for the window and reports
memory (`tools/smoke.ps1:28-39,84-93`), and `docs/QA_GATES.md:348-353`
logs honest "Partial — engine component only" rows.

Why still broken: (a) no in-repo evidence any `release.yml` macOS or
Linux job has ever completed — `docs/guide/implementation.md:70`
(IMP-090, Partial) says "v0.1.1 tagged, CI building", i.e. in flight at
ledger time, and IMP-010 (`:22`, marked Done) admits "macOS/Linux jobs
unproven"; (b) `README.md:19,81` still tells downloaders "There is no
public download yet" while tags exist — either the Releases are empty
(tag push published nothing) or the README is false; files alone cannot
tell which, and that ambiguity itself blocks a public tag;
(c) `src-tauri/tauri.conf.json:4` and `package.json:3` still say version
`0.1.0`, so a `v0.1.2` tag would publish `SuperFiles_0.1.0_*` installers
under a v0.1.2 release name; (d) QA sign-off remains entirely unchecked
(`docs/QA_GATES.md:357-369`), IMP-093 UI gates/manuals pending
(`implementation.md:73`), PORTING_PLAN definition-of-done all unchecked
(`docs/PORTING_PLAN.md:177-182`).

### B2 detail — FIXED (list/grid), residuals below

`entryContextItems` computes `targets = inMulti ? selectedEntries() :
[entry]` (`ui/app.js:2831-2832`); Open/Rename/Duplicate/Compress/Trash/
Delete-Immediately/Copy-Paths all act on `targets` with counted labels
(`:2836-2868`); right-click collapses selection only when the clicked
item wasn't selected; Get Info no longer destroys selection (`:2868`).
Residuals: Reveal still fires on `targets[0]` only (`:2851`); the
inspector's Trash button always passes `[entry]`
(`ui/app.js:2404`) — defensible (inspector shows one entry) but wrong
under a multi-selection; and right-click in Columns/Gallery/Disk/pane-2
never reaches this code at all (§2, M-new1).

### B3 detail — FIXED (local)

`create_dir`/`create_file` call `validate_path_file_name`
(`fs_engine.rs:408,424`); `create_dir_in`/`create_file_in` call
`validate_new_name` (`:444-452`); lib commands route through the `_in`
forms async (`lib.rs:238-246`). `promptModal` returns the raw value
(`app.js:2930`); `newItem` guards non-empty on the trim but passes the
raw name (`:3071`); local rename passes raw `name` (`:3093`). Engine
tests cover create refusal (`fs_engine.rs:927-932`). Residual: the
**remote** branches still silently trim — remote mkdir
(`app.js:3055`) and remote rename (`:3086`) pass `name.trim()`, so a
server name with leading/trailing spaces is stored under a different
name than typed (and the success path re-selects the trimmed join).
Compress also trims its archive name. Local TW-01 behaviour is fixed;
remote naming is not held to the same rule.

### B4 detail — FIXED

`rename_path` detects "target is the same file" by canonical identity
and goes via a temp sibling, refusing anything else
(`fs_engine.rs:566-591`); rollback on second-rename failure is coded.
Tests: `rename_case_only_preserves_content` (`:946`) and the
cross-file case-collision refusal in the same test block. This is the
correct algorithm (canonicalize follows links, so a case-variant of a
symlink's own name also resolves correctly; a broken-symlink target
fails closed as "already exists").

### B5 detail — FIXED (primary pane)

`loadCurrent` now clears `children`, `expanded`, `searchResults`,
`sizes` up front with a comment citing B5 (`app.js:731`); `navigate`
bumps `searchSeq` and resets `searchMode="folder"` (`:775`);
`startFolderSizes` only caches `r.complete` sizes (`:795`; inspector
same rule `:2390`); trash's catch path reloads instead of leaving
ghosts (`:3142` comment + reload). Residuals (all §2): pane-2 snapshots
restore stale listings without reload; no external-change watcher for
the open folder (TC-09 passes only via manual F5/Refresh); mutating
from all-files search drops the result set but leaves `searchMode="all"`
with a stale query box; search-hit sizes are written into the same
`S.sizes` map the folder view trusts (`app.js:3401` area).

### B6 detail — FIXED (core controls)

Close/minimize/zoom are now Rust commands over `tauri::Window`
(`lib.rs:882-899`, registered `:913-915`); JS invokes them and toasts on
error instead of swallowing (`app.js:4017`). IMP-009 records
click-verification on Windows (`implementation.md:21`). Custom commands
need no capability permissions, so the still-absent
`src-tauri/capabilities/` directory no longer gates the traffic lights.
Residual: `isMaximized`/`onResized` still go through the window JS API
and fail silently into `catch {}` (`app.js:4017` neighbourhood) — those
reads *are* capability-gated in Tauri 2, so maximized-state styling may
be dead on all platforms; macOS/Linux clicks remain unverified.

### B7 detail — FIXED as honesty, method still not the gates

`bench.rs` now opens with "these are NOT the UI gates" (`:2-5`), labels
every line "component" (`:35,41,52`), takes median-of-3 (`:16-24`),
asserts the 2,000 count, exact 294,183 bytes / 2,623 files, and both
search hits (`:37,43-58`), and prints an environment line (`:32`).
README no longer publishes millisecond numbers as gate passes;
`QA_GATES.md:348-353` and `PORTING_PLAN.md:131-135` log the figures as
debug engine components. Residuals (§3): median-of-3 with **no warmup
discard** vs QA's warmup + median-of-5 for PG-2 (`QA_GATES.md:73-76,124`);
`bench.ps1:7` still runs the debug profile; the `café` probe asserts
nothing — it prints the hit count and exits 0 even at zero hits
(`bench.rs:60-63`); smoke's PG-1 is window-handle appearance, not
"painted and responsive" (`smoke.ps1:35-39`), and its PG-6 is a
+2 s snapshot, not settled/growth/return (`:40,93`).

### B8 detail — FIXED (overclaim removed; text now stale-inverse)

`tauri.conf.json:41` no longer advertises dual pane/queue/previews as
shipped Phase 1 features. But the replacement text now tells installer
users that Columns/Gallery/Disk, indexed search, dual pane and the copy
queue are "in active development" — all of which ship in this build.
Under-claiming in a shipped installer description is the safe direction
and a one-line fix; it is still wrong text in every installer.

---

## New Blockers

### NB1. Transfer-queue Replace flow permanently deletes the pre-existing destination on failure — and overwrites race-created files with no decision

`src-tauri/src/transfer.rs:1270`: at run time, `exists =
symlink_metadata(destp).is_ok()` sends **any** existing destination into
the replace flow (stage → `trash::delete(&destp)` at `:1276` → rename
staging into place), regardless of origin. The per-item user decision
computed at plan time (`Resolution::Replace`, `:1194-1195`) is then
explicitly discarded (`let _ = replace_existing;` `:1226`). Two failure
modes, both data-destroying:

1. **Trash fails → original deleted anyway.** If `trash::delete` fails
   (locked file, permission), the staging copy is removed and `Err`
   propagates to the outer handler, which unconditionally runs
   `remove_path_quiet(&destp)` (`:1323`) — deleting the *original*
   destination file that the user asked to replace only after a
   complete copy existed. A failed replace becomes a permanent delete
   of the existing file.
2. **Race-created destination → overwritten, then deleted on error.**
   A Keep-Both/fresh item whose destination name is taken between
   plan and run (job queued/paused) hits the same `exists` branch and
   is replaced with no decision ever presented for that file. The
   alt-name race branch (`:1299-1309`) is worse: if copying to the
   alternate name fails, the outer handler again removes `destp` —
   the *other* file that won the race.

`execute_plan` (`:330-333`) refuses on existing dest; the queue runner
diverges from it. This is the upstream worst-bug class (changes things
nobody chose, replaces without an explicit decision, and failure
becomes destruction). **Blocker.**

### NB2. Journal `from`/`to` misalignment on partial moves — Undo renames a landed file to the wrong original path

On a partially-failed job the journal entry is still written
(`transfer.rs:1341-1345` Finished-with-error), with
`from =` **all** planned sources (`:1346`) but `to =` landed only
(`:1356`), and `from_ids` for moves cloned from `to_ids` (`:1350`).
Undo zips the two lists (`:1807` preflight, `:1824` execute,
`:1827` `fs::rename(to, from)`; staged path `:1860` same zip). If item
1 failed and item 2 landed, Undo moves item 2's content to item 1's
original path. The identity preflight (`:1809-1811`) checks
`to_ids[i]` against `to[i]` — aligned with *landed*, so it passes;
the `from` pairing is never identity-checked on undo (`from_ids` is
only consulted in redo, `:1934`). Wrong-item move on an explicit Undo
click. **Blocker.**

### NB3. Remote rename/move/upload/download overwrite existing files with no decision

- SFTP rename/move are bare `sftp.rename` calls (`sftp.rs:526,540`);
  POSIX rename replaces an existing destination file by construction.
  No existence preflight on the target in either `rename_sftp` or
  `move_sftp`, and none in the FTP twins (`remote.rs:741-742,756-757`,
  where most servers likewise replace).
- Downloads truncate: FTP `File::create` (`remote.rs:818,868`), SFTP
  `File::create` (`sftp.rs:569`) — an existing local file of the same
  name is silently destroyed.
- Uploads truncate remote files: FTP `put_file` (`remote.rs:902`),
  SFTP `CREATE|TRUNCATE|WRITE` (`sftp.rs:675`).

The UI paths (`downloadRemoteEntries`/`uploadLocalEntries`,
`app.js:6810,6827`) present no conflict decision at any layer. The
local engine's whole design (plan → refuse → decide) stops at the
server boundary. **Blocker** (silent overwrite of chosen-by-nobody
files, both directions).

---

## New Majors

### Function / selection integrity

- **M-new1. Columns view: deeper-column selection is invisible to every
  command.** `findEntry` searches only `baseEntries()` + expanded
  `S.children` (`app.js:706`); column children live only in
  `S.columns` (`:1240`). So for any selection in column ≥ 1,
  `selectedEntries()` (`:719`) returns `[]`: Enter (`:7961`-area),
  Delete → `trashEntries()` (same), `⌘O`, status-bar counts
  (`renderStatus` `:1684`) all see "nothing selected" while a row is
  visibly selected. Fail-safe direction (nothing is acted on), but a
  headline view where Delete does nothing to the selected item is a
  broken view. Compounding: `activateColumn` forces single selection
  (`:1218-1219` — no ⌘/Shift multi-select in Columns at any depth);
  right-click in Columns/Gallery/Disk/pane-2 produces the **blank**
  menu because `rowEntryFromEvent` only matches `.frow,.grow`
  (`:3482`) and `Disk`/`Gallery`/`colrow`/`pane2-*` tiles don't match;
  Disk tiles are click-single-only (`:1563-1565` pre-shift numbering,
  function `renderDisk`); Gallery/Disk keyboard arrows fall through to
  list-row movement (`moveSelection`, `app.js:7807` area) so Home/End
  select top-level items invisibly in those views.
- **M-new2. Dual Pane resurrects stale snapshots.** `activateSide`
  restores `tab.snap` and, when the path is unchanged, renders without
  reloading (`app.js:8265-8274`). Mutations made in pane 1 (or
  externally) while pane 2 slept come back as ghost entries; pane-2
  tile click/dblclick handlers (`paintSecondPaneList`, `:8716-8726`
  area) then `selectOnly(entry.path)` / `openEntry(entry)` on the
  stale closure object — opening a *recreated* same-name file under
  the impression it's the old one. `renderSecondPane` also swaps the
  global `S` for the duration of its `await` (`:8441` area,
  snap/restore `:8447/8683` pre-shift numbering), so input during a slow
  pane-2 load addresses pane-2 state; and `navId` is part of the
  snapshot (`PANE_SNAP_KEYS`, `:8416`), so restoring a snap rewinds the
  monotonic token `loadCurrent` relies on (`:731` area) — an in-flight
  pane-1 load can pass its guard after a round-trip.
- **M-new3. Async stale-win in Columns.** `activateColumn` slices
  `S.columns` *before* its `await listDirAny` and pushes the result
  after with no nav/sequence guard (`app.js:1236-1247` area; push at
  `:1240`). Navigate (or activate another column) during the await and
  the stale folder's children land in the new columns array.
  `initColumns` same shape (`:1131` area, view-check only). Every
  other async surface (load, sizes, disk `diskSeq`, inspector
  `inspSeq`, palette seqs, search `searchSeq`) has a guard; Columns —
  the view with the deepest nesting — does not.
- **M-new4. Quick Look still eats multi-selections.** `renderQuickLook`
  calls `selectOnly` (`app.js:2723`) on every step (`stepQuickLook`);
  Phase 1's M5 is half-fixed (close now re-renders, `:2719` area) but
  stepping through previews still permanently destroys the user's
  multi-selection behind the overlay. Upstream explicitly checks QL
  against "the full selection" (AGENTS.md, Pane actions).
- **M-new5. Search traps remaining.** (a) The 1-char note lies:
  `renderStatus` says "Type at least 2 characters" (`app.js:1703`)
  while `onSearchInput` searches at ≥1 (`:3383` area) and the scope
  toggle requires ≥2 to trigger (`:3984`) — three different rules.
  (b) Arrow keys remain dead while the search box is focused (handler
  returns at `inSearch`; the search input's own keydown handles only
  Enter/Escape), so results can't be walked without blur-first.
  Enter with no selection still opens `searchResults[0]` (`:3992`) —
  better than Phase 1 (selection wins when present) but the
  open-first-result behaviour is undiscoverable. (c) Every completed
  search clears selection (`:3401`); `pollLiveSearch`'s restore races
  a fixed 350 ms `setTimeout` (`:3425-3426`) — on any index slower
  than that, live refresh loses the selection it promised to keep.
  (d) Walk-fallback search has no Unicode normalization
  (`fs_engine.rs:307,336`) while the index path does
  (`search_index.rs:18`) — TM-03 decomposed-`café` only works indexed.
- **M-new6. Keyboard gaps vs upstream `StrataCommand.swift`.** Present
  and correct: ⌘K/⌘F/⌘L/⇧⌘G/⌘I/⌘±/⌘1–5 (order now Icons…Disk,
  `app.js:7987`)/⌘A/⌘D/⌘E/⇧⌘N/⌘↑/⌘[/]/⌥⌘Z/⌥⌘⌫/⇧⌘⌫/⌘Z⇧⌘Z/⌘O/⌘J/⌘\\/⌥⌘K/
  ⌥⌘S/⌥⌘\\/⌘T/⌘W/⇧⌘W/tab-cycle/F5/F6. Missing vs upstream table:
  ⌘Y Quick Look (`StrataCommand.swift:82`; ours Space-only,
  `app.js:8050`), ⌥⌘N New File (`:70`), ⌘C/⌘X/⌘V file copy/cut/paste
  (`:140-142`; ours has menu Copy-Path only, no ⌥⌘C `:96`), ⇧⌘H/D/O/A/L
  Go-places (`:122-127`) — the palette *advertises* ⌘⇧H/D/O in its
  hints (`app.js:4075-4078` area) but the keydown handler never binds
  them, ⌘↓ Open Selection (`:139`; only ⌘↑ bound), ⌘R Reload (`:119`),
  ⇧⌘. hidden-files (`:101`; ours ⌘. without Shift), ⌃⌘S Toggle
  Sidebar (`:114`), ⌃⌘T Open in Terminal (`:77`), ⌘N New Window
  (`:61`). Shift+Arrow extension exists for list rows but not in
  Columns/Gallery/Disk (handlers ignore `shiftKey`, `:7986-8020`
  area); Icons arrows move ±1 linearly, not grid-geometrically.
- **M-new7. PG-5 is measured nowhere.** No QA log row
  (`QA_GATES.md:345-353` stops at PG-1/2/3/4/6 partials), no
  `.100x/qa-copy*` evidence in tree, no pause/resume test in
  `transfer.rs` (only a pause-refusal assertion at `:2549`), while
  `docs/COPY_QUEUE_SPEC.md:1142-1144` lists "PG-5 manual gate
  attempted" as a phase exit criterion. Structurally PG-5 *should*
  pass (pause blocks at chunk checkpoints, `transfer.rs:684-695,1666`;
  resume continues the same open staging file, `:1661-1672`) — but
  "should" is exactly what Phase 1 B7 was about. Unproven.

### Look (ranked; §1 evidence)

- **M-new8. The screenshots do not show what their names claim** (see
  §1) — five of six README shots mislabelled, one blank. Whatever the
  current CSS does, the *evidence* for Icons/Columns/Gallery/Disk/Dual/
  Transfers does not exist in `.100x/shots/`.
- **M-new9. Toolbar is still a solid bar with a separated search pill**
  (`styles.css:139-145` border-bottom bar; selected segment white pill
  `styles.css:166` vs spec `#E4E4E4`, `DESIGN_SPEC.md:97`; inline
  search + "Folder" scope label `ui/index.html:107-113` vs spec's
  magnifier pill-button `:94`; invented hidden-eye/theme buttons
  `index.html:115-120` crowd the right edge off-screen in every shot).
- **M-new10. Six fixed list columns crop Size/Kind at any realistic
  width** (`styles.css:193,209` — 126/96/126/104/108 px fixed on top
  of Name, vs spec Date 120 / Size 94 / Kind 94,
  `DESIGN_SPEC.md:239-241`). Every shot shows only Name+Date with size
  values clipped at the right edge (`45…`, `64…`).
- **M-new11. Parity/ledger honesty drift.** Three different parity
  counts are simultaneously published: checklist file itself counts
  **2 Done / 108 Partial / 48 Not started**, README says 2/99/57
  (`README.md:44,182`), and `implementation.md:81` attributes
  **41/5/1** (the *ledger-row* counts) to the checklist file.
  `README.md:102` still claims "system search integration per OS"
  (unshipped — internal SQLite index + walk) and `:61` "cloud server
  browsing" (unshipped). Ledger "Done" inflation: IMP-010 Done with
  unproven macOS/Linux (`implementation.md:22`), IMP-022 Columns Done
  despite M-new1, IMP-029/030 Dual Pane Done while their own cells say
  simultaneous hosts pending (`:38-39`), IMP-032 Done while its cell
  lists pending surfaces (`:41`). README's roadmap column is stale
  against the ledger in the other direction (encrypted index
  `README.md:50` vs `search_index.rs:177-204`; transfer retry/space
  `:51` vs IMP-045; OneNote/parquet/design `:52` vs IMP-052
  `implementation.md:62`).

### Release / security

- **M-new12. Asset protocol scope is still `["**"]`**
  (`tauri.conf.json:28-31`). CSP is now set (`:27`, real improvement,
  incl. PDF worker), but any renderer compromise can still read the
  whole disk via `asset://`. Phase 1 M14, unfixed.
- **M-new13. Release-workflow residuals.** No
  `APPIMAGE_EXTRACT_AND_RUN` for the Linux AppImage step (grep: none;
  `release.yml:58-67` unchanged in this respect) — still unverified on
  `ubuntu-latest`. README's macOS asset name `…_x64.dmg`
  (`README.md:88`) cannot be produced by the arm64 `macos-latest`
  runner (`release.yml:30`) — expect `…_aarch64.dmg`. `PORTING_PLAN.md:153-155`
  still lists pre-Tauri artifact names (`SuperFiles-Setup.exe`…).
  Unsigned disclosures are now correct in README (`:93` SmartScreen +
  Gatekeeper) — that part of Phase 1 §4 is fixed.

---

## 1. Look: shots vs upstream vs DESIGN_SPEC

`.100x/shots/` contains 16 PNGs: `metrics`, `phase1-{2000files,bottom,
release,release2,window}`, `phase2-{columns,disk,dual,gallery,icons,
list,photos,release}`, `phase3-transfer`, `v010-release`.
Upstream reference: `upstream/strata-files/docs/screenshots/*.png`
(13 images: appearance, columns, devmode, disk-usage, dual, gallery,
grid, hero, list, palette, project, quicklook, search, shortcuts,
themes, treemap — plus .webp twins).

**The shots are not evidence of the views they name.** Inspected
personally at 1515×929:

- `phase2-icons.png`, `phase2-columns.png`, `phase2-gallery.png` all
  show the **List** view of `.100x/fixture` (only the toolbar segment
  highlight differs). `phase2-dual.png`, `phase3-transfer.png` and
  `phase2-release.png` are byte-identical files (MD5 `E12A9EE4…`) —
  again the List view, no dual pane, no transfer panel.
  `phase2-disk.png` is a blank light-mode empty list — no treemap.
  `phase2-photos.png` shows List view of `Photos/2026`. README embeds
  six of these as List/Columns/Gallery/Disk/Dual/Transfer proof
  (`README.md:68-76`): five of six labels are false.
- Every dark shot crops the window's right side: view segments past
  Columns, the search pill, theme/transfers/dual/inspector buttons,
  and the Size/Kind columns are cut off mid-control (size values
  clipped: `45…`, `64…`). `metrics.png` (an overlay measuring a
  1500×920 layout: sidebar 232, main 1238, inspector 302) explains
  part of it — the toolbar simply doesn't fit its own minimum window
  with the invented buttons — but PrintWindow files at the full
  window rect should not clip; either the shots predate current CSS
  or the layout overflows. Either way they attest nothing about the
  right third of the app.
- `phase2-list.png`/`phase2-photos.png` show a `\\?\C:\` root crumb
  (canonical-prefix leak). Current `splitPath` strips `\\?\`
  (`app.js:77-80`), so the shots predate that fix — more evidence the
  shot set is stale relative to the code it claims to document.

Remaining divergences ranked (after the evidence problem):
1. **Toolbar**: solid bordered bar vs floating glass pills, no
   separator (`styles.css:139-145` vs `DESIGN_SPEC.md:74-75`);
   selected segment white+shadow (`:166`) vs flat `#E4E4E4` (`:97`);
   inline search-with-scope vs magnifier pill (`index.html:107-113`
   vs `:94`); back/forward as separate `icon-btn`s (`index.html:82-88`)
   vs one two-chevron pill (`DESIGN_SPEC.md:92`).
2. **List columns**: six fixed columns incl. invented Created/Tags
   (`index.html:142-144`, `styles.css:193`) eat the width spec gives
   Name (flexible 658 of 1240, `DESIGN_SPEC.md:238`); no header
   hairlines (`:197` border-bottom only vs `:243`); sort arrow still
   glued after the word (`styles.css:204`, spec trailing-edge `^`
   `:244-246`).
3. **Frame geometry**: window radius 22 (`styles.css:16`) vs 24–26
   (`DESIGN_SPEC.md:36`); sidebar 232 px (`:47`) vs 246 (`:61`),
   radius 18 (`:71`) vs ~20 (`:62`); collapsed sidebar keeps a 56 px
   stub (`:58`) where upstream removes it. (Improved since Phase 1:
   content now flush right via `padding: 9px 0 9px 9px` `:54`,
   traffic colours exact `#ec6765/#f2ca44/#65c466` `:94-96` ✓,
   scrollbars 6 px `:39` ✓, row 26 px + header 26 px `:192,208` ✓,
   selection pill radius 6 inset (`:213`) ✓, pastel-selection text
   readability fixed via luminance choice (`app.js:253-262`) ✓.)
4. **Sidebar contents**: Favorites = OS places (`index.html:33-38`)
   vs upstream Recents+starred; "Recent" (singular) is still the
   visited-folders list (`:44-47`); header has 2 buttons vs upstream
   3 (no filter/sort, `index.html:20-25`); brand block in footer
   (`:75`) vs shortcuts-only (`DESIGN_SPEC.md:132`); every drive
   letter C:–H: listed (all shots).
5. **Path pill / status**: crumbs uniform weight 500
   (`styles.css:157`) vs ancestor-regular/current-semibold
   (`DESIGN_SPEC.md:108`); pill capped 560 px (`:148`) vs ~45%;
   status line still appends "· Super Files by Don PELY" to every
   message (`app.js:1695`) and has no free-space figure (spec pattern
   ends "· 322,2 GB available", `DESIGN_SPEC.md:113`).
6. **Inspector**: now a floating card (`styles.css:481-489`) with
   centred 13 px title (`:509`) — closer; still fixed 302 px, not
   the 240–440 resizable card (`DESIGN_SPEC.md:68`).
7. **Grid**: 88 px icons (`styles.css:454`) in ≥150 px cells (`:445`)
   vs spec ~103–128 px glyphs at 191 px pitch (`DESIGN_SPEC.md:282-290`);
   detail line and grey-tile/blue-name-pill selection now match spec
   (`:452-455`) ✓.

## 2. Function: selection integrity, async, search, keyboard

Selection per view — List ✓ (shift range, ⌘-toggle, anchor guard at
`app.js:1756` area fixed vs Phase 1 M4), Icons ✓ same paths via
`handleRowClick`, Search results ✓ via `baseEntries` returning
`searchResults` (`:666` area) **except** Enter-in-search-box
first-result fallback (M-new5b), Gallery single-lead by design +
`stepGallery` selectOnly (acceptable alone; QL stepping is M-new4),
Columns ✗ (M-new1, the worst), Disk single-click only, no keyboard
selection semantics of its own, Dual Pane pane-2 stale (M-new2),
remote selections funnel through the same `selectedEntries` but
remote rename/move overwrite (NB3). Async stale-wins: guarded
everywhere except Columns (M-new3) and the pane-swap window itself
(M-new2). Search: indexed path is genuinely good (FTS + watcher +
live poll + NFC), traps are the paragraph in M-new5. Keyboard:
M-new6 table.

## 3. Speed honesty: what's claimed vs QA gates

| Gate | Published claim now | Actually measured | Verdict |
|---|---|---|---|
| PG-1 ≤2 s interactive | "window in 102–143 ms" (`PORTING_PLAN.md:129`, QA log `348`) | Window *handle* appearance via smoke poll (`smoke.ps1:35`) | Component only, honestly labelled. Gate as written still unrun. |
| PG-2 ≤500 ms first paint | list 178 ms median (`PORTING_PLAN.md:131`) | Debug in-process `list_dir`, median-of-3, no warmup (`bench.rs:35-38`) — same category error as Phase 1, now labelled | Unproven as PG-2. |
| PG-3 ≤2 s exact | 240 ms / 294,183 B verified | Engine `dir_size` + asserts (`bench.rs:41-50`) | Credible component; shipped per-folder UI path (4 workers, IPC, `app.js:773-794` area) unmeasured. |
| PG-4 ≤500 ms/1 s | 221–235 ms incl. café | Fixture-root engine search (`bench.rs:52-63`); café probe prints, asserts nothing | Shipped Home-index path unmeasured; probe can pass with 0 hits. |
| PG-5 500 MB copy | — | Nothing. No log row, no qa-copy evidence, no pause test | **Unmeasured anywhere.** |
| PG-6 ≤300 MB idle | 276 MB private snapshot | +2 s after paint, working-set doubles-count note (`smoke.ps1:40,93`) | Snapshot honestly caveated; settled/growth/return unmeasured. 316 MB shortly after 2,000-folder (`QA_GATES.md:349`) already brushes the budget. |

`tools/smoke.ps1` also still defaults to an 8 s wait budget and a
fixed 2 s post-paint sleep (`:7,40`) — improved from Phase 1 (polls,
reports), still not a responsive-frame measurement.

## 4. Release

Workflows are structurally sound (least-privilege, tag-only publish,
SHA256SUMS — `release.yml:9-16,117-166`, unchanged from Phase 1's
praise). Open items: B1 detail above; macOS `x64` naming error
(M-new13); version still 0.1.0 against v0.1.2 tags; `PORTING_PLAN.md:153-155`
artifact names stale; Linux AppImage unverified (no
`APPIMAGE_EXTRACT_AND_RUN`); unsigned disclosures now present and
correct (`README.md:93`). Whether GitHub Releases exist for the three
tags is a `gh` question for the main thread — locally, README still
says no download exists, and the ledger says CI was "building".

## 5. One-to-one honesty (big slices)

Index: genuinely shipped (FTS trigram, watcher, reconcile, AES-GCM
envelope at `search_index.rs:177-204`) — but the envelope decrypts to
a **plaintext temp DB for the whole session** (`:268,290-294`), so
"encrypted at rest" holds only between runs and a crash leaves
plaintext behind until next open adopts it (`:306-316`). README
roadmap column still lists it as future work (`README.md:50`) while
the code exists and the ledger cell says "pending" (`implementation.md:51`)
— three documents, three states.
Queue: shipped and mostly well-built (plan/preflight/merge/diff/
retry/space-check all present) — but NB1/NB2 live in its runner, and
IMP-045's Done (`implementation.md:55`) should not have survived them.
Previews: breadth is real (PDF.js, grid suite, books/fonts/tracks/
models/certs/design/OneNote/parquet all have Rust+JS) — ledger
IMP-052 Partial is honest; README roadmap text (`:52`) lags behind it.
Servers: FTP/SFTP/SSH-config/agent/terminal/edit-back all present;
NB3's overwrite holes and the missing cloud browsing (claimed
`README.md:61`, roadmap `README.md:53`) are the gaps.
Views: all five render (code exists for each; shots don't prove it);
Columns command-deadness (M-new1) and single-mode Dual Pane
(IMP-029/030 cells admit it) are beneath their Done labels.

## 6. Safety (file-mutation paths)

- `transfer.rs`: NB1, NB2. Also `identity_check(None) → Ok`
  (`:534-535`) contradicts its own doc ("missing ownership refuses",
  `:373-376`) — entries whose identity capture failed still undo by
  path alone (ledger IMP-046 admits "entries without ids still
  undo"). Direct undo path has no rollback on mid-batch failure
  (`:1824-1834`): partial undo leaves the journal entry applied with
  moved items preflight-blocking any retry.
- `fs_engine.rs`: create/rename/trash-plan paths are now the strongest
  part of the codebase (validation both paths, case-only rename,
  exclusive create). Residue: `list_dir` silently drops unreadable
  entries (`:177-184`) so a partially-readable folder looks complete;
  symlinked folders can't be navigated to by path (`:166-170`,
  `symlink_metadata().is_dir()` false for links).
- `trash_ops.rs`: guards are literal-path only — `cleaned()` trims
  trailing separators but never normalizes `..` or resolves symlinked
  parents (`:22-48`), so a path spelled through a link/`..` can slip
  the home/root refusals (UI passes selection paths, so this needs a
  browsed-via-link or typed path — hardening, not a live exploit).
  Preflight-then-remove TOCTOU is the usual accepted shape. Empty
  Trash on Unix touches plain children only (`:216-225`) ✓.
- `remote.rs`/`sftp.rs`: NB3, plus `check_remote_path` (`remote.rs:560-565`)
  accepts `/a/../b` and `/..` (root-delete refusal is exact-`"/"` only,
  `:703`); batch remote delete validates per-item inside the loop
  (UI `trashEntries` remote branch) rather than preflighting the
  whole batch before the first DELETE — upstream's explicit rule.

---

## Minors

- `README.md:136` "106 unit tests" stale (160 claimed `:19`); `:186`
  roadmap still prescribes `bench.ps1`/`smoke.ps1` as the PG-1/2/4/6
  vehicles their own headers disclaim.
- `implementation.md:81` parity-count misattribution (41/5/1 are
  ledger rows, sourced to the checklist) — see M-new11.
- `parse_server_address`/vault code aside, `remote.rs:105` renames a
  corrupt servers file to `.json.corrupt` (overwrites a previous
  corrupt backup silently) — acceptable, noted.
- `tauri.conf.json:41` understates shipped views (B8 residual);
  `assetProtocol.scope ["**"]` (M-new12).
- F5 means "copy to other pane" upstream; ours means copy only in
  dual, else Refresh (`app.js:8035` area) — documented in our
  shortcuts sheet, divergences like this should be listed in one
  place (they aren't).
- Palette command hints advertise ⌘⇧H/D/O/F bindings that don't exist
  as keys (M-new6); palette itself works.
- `search_index.rs` plaintext-session caveat (§5); crash-left plain
  file re-encrypted only on next open.
- `fs_engine.rs:191-196` engine folders-first pre-sort runs before
  every UI sort (harmless duplicate work on 2,000-entry lists).
- Inspector `formatDate` "yesterday" via `setDate` — DST-edge minor,
  unchanged since Phase 1.
- `tools/verify-counts.py` (untracked at review start) exists because
  counts kept drifting; the counts in M-new11 show it wasn't run
  against all three documents, or was and lost.

---

## Verdict

**Ready to tag v0.1.0 publicly: NO** — because B1 is still unproven
(no evidence in-repo that a tagged release has ever published all
three installers, version/artifact naming contradicts the tags that
do exist), and the Phase 2/3 code that was supposed to close Phase 1
introduced three new safety blockers in the exact paths this product
must get right first: the transfer queue can permanently delete a
pre-existing destination when a Replace fails (NB1), Undo of a
partially-failed move can rename a file to the wrong original path
(NB2), and every remote rename/move/upload/download can overwrite a
file nobody chose to replace (NB3). PG-5 remains unmeasured, the
Columns view cannot act on its own selection, and the public
screenshots mislabel five of six views.

**Top 5 fixes, in order:**

1. **Transfer runner safety (NB1+NB2):** gate the replace flow on the
   recorded per-item decision (never `exists` alone); on any failure
   remove only staging/partial files the job itself created — pointed
   identity, never a bare `remove_path_quiet(&destp)`; journal only
   landed pairs with aligned `from`/`to`/`from_ids`. Add tests:
   trash-fails-during-replace preserves the original; partial move
   undo round-trips each item to its own path.
2. **Remote overwrite decisions (NB3):** preflight existence on
   rename/move targets (FTP `SIZE`/`MLSD` probe, SFTP `lstat`) and
   refuse-or-confirm; downloads/uploads go through Keep-Both naming
   or the existing conflict sheet. Refuse batch-wide before the first
   byte/delete.
3. **Selection integrity pass (M-new1/M-new2/M-new4):** teach
   `findEntry`/`selectedEntries` about `S.columns` (and disk/gallery
   hosts); context menus for `colrow`/tiles/`gal-tile`; pane-2
   activation always reloads when its snapshot predates a mutation
   (or stamps snapshots with destination-folder generation); Quick
   Look steps without touching `S.selection`. Guard `activateColumn`
   awaits with `navId` (M-new3).
4. **Prove one release end-to-end (B1):** bump version in config to
   match the tag, fix the macOS asset name (`aarch64`), run one
   dispatch per OS, publish-or-explain the three existing tags,
   correct README download text to match reality, and recapture the
   six README screenshots from the current build (full window,
   each named view actually shown).
5. **Measure PG-5 and the UI gates as written (M-new7/B7 residuals):**
   one `.100x/qa-copy` 500 MB run (uninterrupted + pause/resume,
   hashes logged in `QA_GATES.md` §4 fixing the empty PG-5 row),
   PG-2/PG-4 through the release UI with warmup+median-of-5 and
   environment recorded, PG-1 to interactive (not handle), PG-6
   settled/growth — and assert `café` ≥ 1 hit in `bench.rs`.
