# QA gates — Super Files by Don PELY

Release-blocking quality gates for Super Files: performance budgets that
must hold on the generated fixture, functional test cases for each OS,
and the safety rules that keep testing away from real user files.

Rules of the road:

- **Phase 1 is proven on Windows here first.** The performance gates
  below are run on the Windows reference machine before Phase 1 is
  called done; the same gates are re-run on the release candidate for
  Windows, macOS, and Linux before any public release tag.
- **A failed gate blocks the tag.** No "ship now, fix later" for a red
  PG or TC item in scope for that release. A gate can only be waived
  by a written exception recorded in the result log (§4) naming the
  gate, the reason, and the release it applies to — never silently.
- **Fast *and* correct.** A timing pass with wrong results (wrong
  folder size, missing search hits, corrupt copy) is a fail. Every
  performance gate pairs its budget with an accuracy check against an
  independent reference (OS tools or a short Python `os.walk`).
- **Features gate in when they ship** (see "Applies from" in §1):
  folder sizes and search from Phase 2, the copy queue from Phase 3.
  From the first public release onward, any gate covering a feature
  included in that release is a blocker for that release.

## The fixture (prerequisite for every gate)

Generate (or regenerate) the test tree with:

```powershell
python tools/make-fixture.py
```

This is idempotent: it deletes only `.100x/fixture/` and recreates it
(relative to the repo root, from any working directory). Verified
output of a fresh run:

| Measure | Value |
| --- | --- |
| Total files | 2,623 |
| Directories (incl. fixture root) | 46 |
| Total bytes | 294,183 (0.28 MiB) |
| Main corpus (`Projects/` + `Photos/2026/` + `Documents/`) | 600 files |
| Performance folder (`Performance/2000-files/`) | 2,000 files |
| By extension | `.txt` 2,190 · `.md` 135 · `.json` 106 · `.png` 131 · `.zip` 61 |
| Deep path | `Deep/level-01/…/level-12/leaf-at-bottom.txt` (12 files) |
| Spaces/unicode | `Names With Spaces/Ünïcödé Files/` (10 files) |
| Empty folder | `Empty/` (0 files) |

`.png` files are real generated 8×8 PNGs and `.zip` files are real
ZIPs (`guide-009.zip` etc. pass `testzip()`), so preview/open tests in
§2 use genuine payloads. Sizes, contents, and timestamps are pinned,
so totals above are stable across runs and machines; if your run
differs, stop and fix the fixture before trusting any gate result.

Special folders used by the gates:

- `Performance/2000-files/` — PG-2 list performance (`file-0000.txt` … `file-1999.txt`)
- `Deep/level-01 … level-12/` — TC-08 deep navigation
- `Names With Spaces/Ünïcödé Files/` — TC-07 spaces/unicode (`café notes.md`, `日本語 ファイル.txt`, …)
- `Empty/` — TC-06 empty folder
- `Projects/web-app/src/components/` — 50 files, e.g. `component-042.md` (PG-4)

## How to measure (applies to all of §1)

- **Record the environment with every run** (§4 template): date, tester,
  app build/commit, OS version/build, CPU/RAM, whether storage is an
  internal SSD / HDD / external drive, power source, and fixture counts.
  A timing without its hardware record is not evidence.
- **Reference machine:** internal SSD, plugged in, no other heavy load.
  Note antivirus / Windows Search activity if it plausibly interfered;
  re-run rather than annotating away a slow result.
- **Timing method:** one discarded warmup, then a median of 5 runs
  (3 where §1 says so). Cold start is the exception: PG-1 defines its
  own repeatable "process-cold" method and labels boot-cold numbers
  separately — never average the two together.
- **CI timing is advisory, local timing is blocking.** Shared CI
  runners vary too much for millisecond budgets; on CI, record the
  numbers and enforce the functional cases. The Phase 1 Windows gate
  is enforced on the local reference machine.
- **Responsiveness is part of every budget:** during size computation,
  search, and copying the UI must stay usable (keyboard/pointer
  respond, pane navigation works). A main-thread freeze over ~200 ms
  at any point is a fail even if the final time is inside budget.
- **Fresh fixture for timing runs.** Regenerate with
  `tools/make-fixture.py` before a timing session; destructive
  functional tests (§2) run on a copy, or regenerate afterwards.

## 1. Performance gates (release blockers)

| ID | Gate | Budget (median) | Applies from |
| --- | --- | --- | --- |
| PG-1 | Cold start to first interactive window | ≤ 2.0 s | Phase 1 |
| PG-2 | Open 2,000-file folder to first paint | ≤ 500 ms | Phase 1 |
| PG-3 | Folder-size computation over the fixture | ≤ 2 s, exact bytes | Phase 2 (surface ships) |
| PG-4 | Filename search over the fixture | first hit ≤ 500 ms; complete ≤ 1 s | Phase 2 (surface ships) |
| PG-5 | Copy a 500 MB file with pause/resume | ≤ 10 s; pause ≤ 1 s; hash-identical | Phase 3 (copy queue ships) |
| PG-6 | Idle memory | ≤ 300 MB; ≤ 20 MB growth / 10 min idle | Phase 1 |

### PG-1 — Cold start

- **Budget:** from launch to a first window that is painted *and*
  responsive (accepts a keystroke, e.g. starts navigating) in
  **≤ 2.0 s**, median of 5 process-cold launches.
- **Method:** quit the app completely and wait ≥ 30 s before each
  launch (process-cold: OS file caches stay warm — that is the
  repeatable version of "cold"; if you reboot, record the first
  launch after login separately as boot-cold evidence, do not fold
  it into the median). Stopwatch/screen recording from invoking the
  app to the responsive frame.
- **Rationale:** a file manager is launched dozens of times a day; a
  multi-second cold start is felt on every single use and was the
  upstream app's core promise ("fast"). 2 s is generous for an
  Electron-class shell doing no I/O beyond initial folder listing —
  exceeding it means startup work (indexing, theme loading, sync
  calls) is blocking first paint and must move off the launch path.
- **Fail looks like:** blank/splash window past budget, window painted
  but frozen, or median over budget on the reference SSD machine.

### PG-2 — Opening the 2,000-file folder (list performance)

- **Budget:** navigating to `.100x/fixture/Performance/2000-files`
  shows the first viewport of rows, scrollable and
  keyboard-navigable, within **≤ 500 ms** (median of 5); jumping to
  the end of the list and back (End/Home keys, scrollbar drag) stays
  responsive with no freeze > 200 ms.
- **Accuracy check:** the view/status reports 2,000 entries;
  `file-0000.txt` and `file-1999.txt` are both reachable and open
  correctly.
- **Rationale:** this folder exists to catch the classic file-manager
  failure — building a UI element per row for every entry. First
  paint must be viewport-sized (virtualised), not total-sized;
  500 ms is the "feels instant" bound for a local folder listing.
- **Fail looks like:** blank pane while thousands of rows build, jank
  or a hang on scroll-to-end, wrong entry count, or a crash/OOM.

### PG-3 — Folder-size computation over the fixture

- **Budget:** computing sizes for the fixture root completes in
  **≤ 2 s** (median of 3) on the reference SSD, progress/result
  visible without blocking the UI, and **cancellable** (or at worst
  dismissible while remaining responsive).
- **Accuracy check:** the computed size of `Projects/` and of the
  fixture root equals an independent reference sum (e.g. a Python
  `os.walk(..., followlinks=False)` byte sum, or
  `Get-ChildItem -Recurse -File | Measure-Object Length -Sum` on
  Windows: 294,183 bytes for the whole fixture). Record the surface
  used (size column, inspector, context command, Disk Usage view).
- **Rationale:** live folder sizes are a headline upstream feature;
  computing them synchronously on the UI thread freezes the app, and
  computing them wrong (symlink double-counts, stale cache) destroys
  trust in every other number the app shows. 2,623 files is a small
  tree — 2 s already allows a slow-but-concurrent walker; blowing it
  here means real photo libraries will be unusable.
- **Fail looks like:** UI freeze during the walk, size never settles,
  size ≠ reference bytes, or size grows unboundedly on the TX-02
  symlink loop (see §2.5 — that case must terminate).

### PG-4 — Filename search over the fixture

- **Budget:** with the fixture root (or repo copy of it) as scope,
  pasting the query `component-042` yields the first correct result
  within **≤ 500 ms** of the last keystroke (debounce end), and the
  complete result set within **≤ 1 s** (median of 5).
- **Accuracy checks:** `component-042` finds
  `Projects/web-app/src/components/component-042.md`; `file-1999`
  finds the single `Performance/2000-files/file-1999.txt`;
  `café` finds `café notes.md` in the unicode folder. Opening a
  result lands on the right file. Record whether the index was
  prebuilt or built on first search, and its build time, on first use.
- **Rationale:** "instant indexed search as you type" is a parity
  feature; 500 ms-to-first-hit is the threshold where search stops
  feeling instant. The budget also guards against accidentally
  re-walking the disk synchronously per keystroke or starting an
  unbounded debounce. 2,623 files is a *minimum* corpus (see §5) —
  passing here is necessary, not proof of scale.
- **Fail looks like:** laggy/partial results past budget, missing or
  phantom hits, results that open the wrong file, or a freeze while
  typing.

### PG-5 — Copy of a 500 MB file with pause/resume (Phase 3)

- **Applies from Phase 3**, when the copy queue ships; from then on it
  blocks any release that includes the copy queue.
- **Setup:** create a deterministic 500 MB source file under
  `.100x/qa-copy/` (not inside the fixture — `make-fixture.py` must
  stay small and fast). Copy to `.100x/qa-copy-dest/` on the **same
  internal SSD volume** as the source. Record SHA-256 of the source.
- **Budgets (internal SSD reference machine, median of 3):**
  - Uninterrupted 500 MB copy completes in **≤ 10 s** (≥ ~50 MiB/s
    effective) — achievable on any SATA/NVMe SSD; a slower result
    means the copy path is doing per-chunk logging, hashing on the
    hot path, or other work that must not be there.
  - **Pause:** progress stops within **≤ 1 s** of pressing pause;
    the partial destination is visibly marked incomplete (not
    presented as a finished file).
  - **Resume:** continues from the paused position — transferred
    bytes never restart from 0 and total bytes transferred stays
    below 2× the file size (use the app's progress counter as
    evidence).
  - **Integrity (absolute):** SHA-256 of the destination equals the
    source after uninterrupted *and* paused/resumed copies. A hash
    mismatch fails the gate regardless of timing.
- **Rationale:** safe copying with pause/resume is a Phase 3 core
  promise; the risks are silent corruption, restart-from-zero
  resumes that double transfer time, and partial files mistaken for
  complete ones. Speed and integrity are both gated because users
  will copy exactly this kind of large file for backups/archives.
- **Fail looks like:** hash mismatch, pause ignored > 1 s, resume
  restarting at 0 %, hang on pause/resume, or a partial file shown
  as complete. Cancelling mid-copy and its cleanup follow the same
  "no silent partial success" rule (record the behaviour).

### PG-6 — Idle memory

- **Budget:** app open on the fixture root, settled 60 s (window open,
  user idle): private memory **≤ 300 MB** — Windows: Private Working
  Set in Task Manager › Details; macOS: Memory footprint in Activity
  Monitor; Linux: RSS (`top`/`ps`) summed over app processes.
  Additional 10 minutes idle: growth **≤ 20 MB**. After opening and
  leaving the 2,000-file folder and running a search/size pass,
  memory returns within 20 % of the settled baseline after 60 s.
- **Rationale:** a Chromium-based shell idles around 150–300 MB; over
  300 MB on an idle home folder means an unbounded cache or a leak,
  which punishes exactly the low-end machines a fast file manager
  should serve. The growth and return-to-baseline checks catch
  caches that never release (search index, thumbnails, sizing
  results) even when the headline number passes.
- **Fail looks like:** > 300 MB settled, monotonic growth while idle,
  or memory stuck high after closing the 2,000-file folder. If the
  stack changes to something leaner (e.g. Tauri), the budget does
  **not** get raised — passing easily is fine.

## 2. Functional test cases

Run core cases on a copy of the fixture (see §3) on each OS's release
candidate. "Copy" below always means a working copy under `.100x/`
that you may mutate freely; regenerate or re-copy afterwards.

### 2.1 Core smoke — all OSes

| ID | Case | Steps (high level) | Expected |
| --- | --- | --- | --- |
| TC-01 | Browse nested folders | Open fixture root → `Projects/web-app/src/components` | 50 entries listed; path bar correct at every level; back/forward and breadcrumb navigation work |
| TC-02 | Open every file type | Open one each of `.txt`, `.md`, `.json`, `.png`, `.zip`; open one `.txt` in the OS default app | Text/Markdown/JSON readable; PNG preview shows the 8×8 image with no decode error; ZIP recognised as an archive and opening it does not modify the file; external open works and the file manager stays responsive |
| TC-03 | Create folder + file | In a copy of `Documents/`: create a folder, then a new file with spaces in the name | Both appear without manual refresh; the spaced name is stored verbatim |
| TC-04 | Rename | Rename a copied file to a spaced/unicode name; then try renaming another file onto an existing name | First rename succeeds, neighbours untouched; second is rejected with a clear "already exists" error — no silent overwrite |
| TC-05 | Trash and restore | Trash a copied file and a copied folder; restore both from the OS trash | Both disappear from the fixture copy, appear in the OS trash (Recycle Bin / Trash / freedesktop Trash), and restore to their original path with identical content (hash) |
| TC-06 | Empty folder | Open `Empty/`; create a file inside it | Empty state shown immediately (no spinner, no error); creating a file works and is listed on return |
| TC-07 | Spaces & unicode names | Browse `Names With Spaces/Ünïcödé Files/`; open `café notes.md` and `日本語 ファイル.txt`; search `café` and `日本語`; rename a copy to another accented/CJK name | Correct characters everywhere (no mojibake/`?` substitution); search finds both files; rename round-trips the exact name |
| TC-08 | Deep path | Navigate `Deep/level-01` … `level-12`; open `leaf-at-bottom.txt`; rename it in a copy | Full path shown correctly; leaf opens with its labelled content; rename at depth works |
| TC-09 | External change refresh | While the app shows a folder, create a file in it via Explorer/Finder/terminal | New file appears automatically within a few seconds, or after the app's refresh action at minimum — record which; the list is never stuck showing stale contents with no way to refresh |

### 2.2 Windows-specific

| ID | Case | Steps | Expected |
| --- | --- | --- | --- |
| TW-01 | Reserved names (CON, PRN, …) | In a copy: try to create files named `CON`, `CON.txt`, `PRN`, `PRN.txt`, `AUX`, `NUL`, `COM1`, `LPT1`; try renaming an existing file to `CON.txt` and a folder to `PRN`; also try `file.` and a trailing-space name | Every reserved form is rejected immediately with a clear error naming the problem; nothing is created or truncated, no existing file is harmed, no hang/crash. Trailing dot/space names are either rejected or normalised *with notice* — never silently stored under a different name than shown |
| TW-02 | Long paths (> 260 chars) | Record `LongPathsEnabled` (registry policy). In a `.100x/` copy, create (via the app, or a long-path-capable method such as Python with `\\?\` paths) a chain whose absolute path exceeds 260 characters; browse to the leaf, open its `.txt`, rename it, trash it | Where OS policy allows: all operations succeed on the true path. Where policy disallows: a clear long-path/access error. **Blocker either way if:** crash, hang, wrong file opened, or a silently truncated path. Record the policy + method with the result |
| TW-03 | Recycle Bin integration | Run TC-05 and inspect the Windows Recycle Bin in Explorer | Trashed items are real Recycle Bin entries; Explorer restore puts them back; the app never permanently deletes by default |

### 2.3 macOS-specific

| ID | Case | Steps | Expected |
| --- | --- | --- | --- |
| TM-01 | Case-insensitive APFS behaviour | Note whether the test volume is case-insensitive (default) or case-sensitive APFS. On a default volume, in a copy: create `File.txt`; try creating `file.txt`; try renaming another file to `FILE.txt`; rename the sole `file.txt` to `File.txt` (case-only) | `file.txt` creation and the collision rename are rejected with an "already exists (case-insensitive)" style error — no overwrite, no data loss. The case-only rename of a single file succeeds with content intact. On a case-sensitive volume record that and invert the first two expectations (both names coexist) |
| TM-02 | Trash integration | Run TC-05; check `~/.Trash` | Items land in the macOS Trash and restore from Finder to the original path; no permanent delete by default |
| TM-03 | Unicode normalisation | In a copy, create a file whose name uses a decomposed accent (e.g. `cafe` + combining acute + `.txt`) via Terminal | Listed and openable; searching the composed form `café` finds it; no mojibake or duplicate-looking ghost entries |

### 2.4 Linux-specific

| ID | Case | Steps | Expected |
| --- | --- | --- | --- |
| TL-01 | Case-sensitive filesystem | In a copy (ext4 etc.): create `File.txt` and `file.txt` with different contents; open each; rename one | Both coexist as distinct entries; each opens its own content; renaming one never touches the other. (Search *matching* may legitimately be case-insensitive — the filesystem objects must still stay distinct.) |
| TL-02 | freedesktop Trash | Run TC-05; inspect `~/.local/share/Trash/files/` | Trashed items follow the freedesktop Trash spec there and restore to their original path; no permanent delete by default |

### 2.5 Cross-platform edge cases

| ID | Case | Applies | Steps | Expected |
| --- | --- | --- | --- | --- |
| TX-01 | Permission-denied folder error state | All OSes (Phase 1+) | In a copy, make a subfolder unreadable for your normal user — Windows: remove Read & Execute for your account in folder Security properties (or `icacls … /deny`); macOS/Linux: `chmod 000 <copy>/Locked`. Run the app as that normal user (not admin/root) and open it | A clear error state naming the folder and that access was denied, with a way forward (retry / go elsewhere). No crash, no endless spinner, no silently-empty listing presented as success. Sibling folders and other panes stay usable. Restore permissions afterwards and confirm the folder opens again (mandatory cleanup step — see §3) |
| TX-02 | Symlink loop safety (size + search walks) | All OSes; walks from Phase 2 | In a disposable copy create: a directory loop link to its parent (`loop -> .`), a self-link, and a broken link to a missing target — macOS/Linux: `ln -s`; Windows: `mklink /D` (needs Developer Mode or elevation — record which). Then browse the folder, run folder-size over it and a filename search scoped to it | Everything terminates: browsing the loop does not hang or recurse forever; size computation finishes within the PG-3 spirit (fixture + 3 links) and matches a `followlinks=False` reference; search returns without duplicates exploding; the broken link is shown as broken or skipped, and opening it shows a not-found error — app responsive throughout. (The generator creates no symlinks on purpose: Windows privileges vary per machine.) |
| TX-03 | External-drive eject path | All OSes; mid-copy variant from Phase 3 | Put a fixture copy on a USB/external volume (or disk image). Open it in a pane. Eject/unmount/remove the drive via the OS (Explorer/Finder/GNOME eject) while the pane is showing it. Reconnect/remount and reopen. Phase 3: eject *during* a copy to that volume | On eject: the affected pane switches to a clear "drive unavailable" state or a safe fallback (e.g. Home), with no crash, hang, or eternal spinner; other drives/panes keep working; no phantom operations target the gone volume. After remount, manual navigation works again. Phase 3: an interrupted copy is reported as failed/incomplete — never as success — and leaves no complete-looking destination file |
| TX-04 | Case-only rename (cross-check) | Windows/macOS (case-insensitive) | Rename `notes.txt` → `NOTES.txt` in a copy with no other `notes.txt` present | Succeeds, content intact, no "already exists" false positive against itself (see also TM-01) |

## 3. Safety rules for testing

- **Destructive tests only on `.100x/` copies.** Rename/trash/delete/
  permission/symlink tests run against `.100x/fixture/` itself
  (regenerable: `python tools/make-fixture.py`) or a copy under
  `.100x/qa-*`. Never against `Documents/`, Downloads, home folders,
  `upstream/`, or the repo source tree. If a test needs a named
  scenario (TX-01/TX-02/TW-02), build it inside such a copy.
- **The generator only ever deletes `.100x/fixture`.** It validates
  the resolved target before deleting and aborts on any mismatch.
  Manual cleanup follows the same rule: delete only paths under
  `.100x/` that you created for the test. If anything ever asks to
  delete outside `.100x/`, stop — that is a bug, not a workflow.
- **Regenerate before timing, re-copy before destructive batches.**
  Mutating tests (TC-03…TC-08, TX-01, TX-02) change counts; timing
  gates require the verified fresh counts (2,623 files, §"The
  fixture"). Record when a session mutated the tree and how it was
  reset.
- **Trash, not delete, by default.** The app's delete action moves
  items to the OS trash (Windows Recycle Bin, macOS Trash, Linux
  freedesktop Trash). Tests verify items land there and restore
  (TC-05/TW-03/TM-02/TL-02). Permanent deletion, if it exists, must
  be a separate, clearly labelled action — exercised only on fixture
  copies — and must never be reachable from the default delete
  shortcut. Emptying the OS trash during tests: only entries you
  know came from the test.
- **Undo journal checks (later phases).** Phase 1/2 have no journal:
  the undo mechanism is OS-trash restore, tested by TC-05. From
  Phase 3 (copy queue + history), additionally gate on: a journal
  entry written before/with each mutating operation; undo after app
  restart restores original path and content hash for rename, move,
  copy, and trash operations; if the original target was recreated
  in the meantime, undo fails safe and asks instead of overwriting;
  a corrupt/truncated journal tail makes the app start with a warning
  and no partial undo. Forged/corrupt-journal tests run only on
  copies of the journal under `.100x/`.
- **Large-file tests stay in `.100x/`.** The PG-5 500 MB source and
  destinations live under `.100x/qa-copy*`, hashing is recorded, and
  the files are deleted after the run (only from `.100x/`).
- **Permission tests:** run the app as a normal user, not
  admin/root (elevation defeats TX-01). Restore permissions before
  deleting the copy — the fixture generator cannot remove a folder
  its own account cannot list.
- **Symlink/reserved-name/long-path setups** are created only inside
  disposable `.100x/` copies, removed before regenerating the
  fixture. Record the creation method and privilege used (Windows
  `mklink` needs Developer Mode/elevation; TW-02 depends on the
  `LongPathsEnabled` policy).
- **If data outside `.100x/` is ever harmed, stop the session** and
  file it as a P0 with: app build, steps, fixture counts before/
  after, screenshots, and OS logs. Data-loss/trash-correctness bugs
  are blockers by definition.

## 4. Result log and release sign-off

One row per gate/case per run (store evidence — screenshots, screen
recordings, hash outputs — alongside the log, not in the repo tree
outside `.100x/`):

| Date | Gate/TC ID | OS + build | App version/commit | Hardware (storage) | Tester | Result | Evidence | Notes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| | PG-1 … PG-6, TC/TW/TM/TL/TX-… | | | | | Pass / Fail / N/A + reason | | |
| 2026-12-16 | PG-1 (window component) | Windows, release 0.1.0 local build | 0cb8b16 + judge fixes | 24-core Windows dev machine (storage not recorded) | automated `tools/smoke.ps1` ×3 | Partial — window handle in 102–143 ms; first paint not measured | `.100x/shots/phase1-release.png` | Gate as written (cold start to interactive) still to run on release candidate |
| 2026-12-16 | PG-6 (memory snapshot) | Windows, release 0.1.0 local | same | same | automated smoke | Partial — private 276 MB idle on fixture root (≤300), 316 MB shortly after opening 2,000-file folder; settled/growth/return-to-baseline not measured (working-set sums double-count shared WebView2 pages: ~350 MB) | smoke output | Re-measure settled after render + idle growth before tagging |
| 2026-12-16 | PG-2 (engine component only) | Windows, debug engine | same | same | `tools/bench.ps1` median-of-3 | Partial — `list_dir` 2,000 files median 178 ms (debug, warm cache); UI first-paint/kb-navigable unmeasured; 2,000-row folder renders virtualised (screenshot) | `.100x/shots/phase1-2000files.png` | Measure through UI on release build |
| 2026-12-16 | PG-3 (engine component only) | Windows, debug engine | same | same | bench median-of-3 + asserts | Component pass — exact 294,183 bytes / 2,623 files, median 240 ms (debug); shipped per-folder UI path unmeasured; gate applies Phase 2+ | bench output (asserts exit non-zero on mismatch) | |
| 2026-12-16 | PG-4 (engine component only) | Windows, debug engine | same | same | bench median-of-3 + asserts | Partial — fixture-root search medians 221–235 ms incl. `café` accuracy probe (1 hit); shipped Home scope + debounce/IPC/render unmeasured; index is Phase 2 | bench output | |
| 2026-12-16 | TW-01 / TX-04 (engine) | Windows, debug+release engine | same | same | `cargo test` 9/9 | Engine pass — create/rename refuse reserved names, trailing dot/space, separators; case-only rename preserves content (new tests). Manual UI TCs pending | test output | Run TC-01…09/TW/TX manually on candidates per OS |
| 2026-12-24 | PG-2/3/4 (engine components, re-run) | Windows, debug engine (`tools/bench.ps1`, median-of-3) | `470d118` | 24-core Windows dev machine | automated bench | PG-2 list 2,000 files median 189.5 ms; PG-3 exact fixture walk median 222.7 ms (294,183 bytes asserted); PG-4 search medians 274–466 ms incl. `café` probe (1 hit). UI first-paint + PG-5 500MB copy still unmeasured | bench output | PG-5 gate (copy pause/resume + SHA-256) still to run once queue ships publicly |

Release sign-off checklist (all boxes for the release's phase scope):

- [ ] PG-1, PG-2, PG-6 pass on the Windows reference machine (Phase 1),
      and on the release candidate for each platform before tagging
- [ ] PG-3, PG-4 pass once the size/search surfaces ship (Phase 2+)
- [ ] PG-5 passes once the copy queue ships (Phase 3+), hashes recorded
- [ ] TC-01 … TC-09 pass on Windows, macOS, and Linux candidates
- [ ] TW-01 … TW-03 pass on Windows; TM-01 … TM-03 on macOS
      (TM-01 N/A only with case-sensitive-volume evidence);
      TL-01 … TL-02 on Linux
- [ ] TX-01 … TX-04 pass on every OS they apply to
- [ ] No open P0/P1 bugs (data loss, trash/journalling failures,
      crashes on the fixture, wrong-size or corrupt-copy results)
- [ ] Fixture regenerated clean after the campaign: 2,623 files /
      294,183 bytes verified, test copies under `.100x/` cleaned up

## 5. Known limits of these gates

- **Timings are hardware-relative.** Budgets are defined for the
  internal-SSD reference machine; on slower hardware the same build
  may legitimately miss PG-3/PG-5 numbers. That is not a waiver
  mechanism — record the hardware and judge on the reference class.
- **The fixture is a minimum corpus, not a scale proof.** 2,623
  files catch loading/virtualisation and per-keystroke pathologies,
  but say nothing about 100k-file libraries or a cold search index
  over a full disk. A larger scale fixture is future work; until
  then, do not claim "fast on huge libraries" from these gates.
- **OS policy changes the ground truth** for TW-01/TW-02 (reserved
  names are enforced by Windows itself; long paths by
  `LongPathsEnabled`), TM-01/TX-04 (APFS volume case sensitivity),
  and symlink creation on Windows (privilege). Results must record
  the policy/volume/privilege in effect; "pass" under a policy that
  made the case vacuous must be labelled as such.
- **PG-5 throughput is volume-dependent** (same-volume SSD copies
  only). Network-share or external-drive copies get recorded
  numbers and the same integrity/pause/resume correctness checks,
  but the ≤ 10 s budget does not apply to them.
