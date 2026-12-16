# Judge — Phase 1 (cold review)

**Reviewed:** commit `0cb8b16` ("Phase 1 core slice") plus, at review start,
one uncommitted `README.md` edit in the working tree (the benchmark sentence
at `README.md:38` is not in the commit; the committed text said "pending
final Windows smoke proof"). A `docs/PARITY_CHECKLIST.md` appeared in the
working tree during this review (untracked, not in `0cb8b16`); see §5. **Method:** read-only. Compared `.100x/shots/phase1-window.png`
against `upstream/strata-files/docs/screenshots/list.png` + `hero.png` and
against the measured targets in `docs/DESIGN_SPEC.md`; read `ui/app.js`,
`ui/index.html`, `ui/styles.css`, `ui/themes.json`,
`src-tauri/src/fs_engine.rs`, `src-tauri/src/lib.rs`,
`src-tauri/tauri.conf.json`, `tools/bench.ps1`, `tools/smoke.ps1`,
`src-tauri/examples/bench.rs`, `.github/workflows/release.yml`,
`docs/PORTING_PLAN.md`, `docs/QA_GATES.md`, `README.md`. Allowed checks run:
`python tools/verify-foundation.py` → all 26 checks PASS (existence/string
checks only — proves nothing functional); `node --check ui/app.js` → PASS
(syntax only). No cargo/build run (release build in progress elsewhere).

---

## Blockers

### B1. There is no release proof at all — v0.1.0 would ship unbuilt, unrun installers

At the commit, the release build is explicitly unfinished
(`docs/PORTING_PLAN.md:131-133`: "release `.exe` build + smoke of the release
binary, then CI builds for macOS/Linux once pushed"). `docs/QA_GATES.md:351-363`
sign-off requires PG-1, PG-2, PG-6 on Windows and TC-01…09 + TW/TM/TL/TX on
all three OSes before tagging; every box is unchecked and the §4 result log
(`docs/QA_GATES.md:345-347`) is an empty template — not one TC/PG row is
recorded anywhere. The only runtime evidence is `tools/smoke.ps1`, which
launches a debug (or any) exe, sleeps a fixed 8 s (`tools/smoke.ps1:27-28`),
and checks the process has a window and the PNG is >10 KB (`:30-32,72`). The
resulting screenshot is cropped on the right edge (see §1): Size/Kind columns,
search pill, theme button and inspector toggle are cut off mid-control, so it
does not even attest the full window it is claimed to verify
(`README.md:38` "screenshot-verified"). PG-1 cold start (≤2 s,
`docs/QA_GATES.md:93,100-118`) and PG-6 idle memory (≤300 MB,
`docs/QA_GATES.md:98,214-232`) — both Phase 1 gates — have **no measurements
anywhere** in the repo.

### B2. Right-click operations act on the wrong scope (wrong-item class)

`entryContextItems` builds single-entry actions (`ui/app.js:703-718`):
Move to Trash is `trashEntries([entry])` (`:712`), Rename/Rename/Open/Reveal/
Copy Path/Get Info all take the one `entry`. The right-click handler only
collapses the selection when the clicked row was *not* already selected
(`ui/app.js:971-973`). So: select 5 items, right-click one of them (the
standard Finder/Strata gesture), choose "Move to Trash" — **only the
right-clicked item is trashed**, silently, while the confirmation lists just
that one name (`:869-872`). The user believes the batch is gone; four items
remain. This is exactly the upstream AGENTS.md worst-bug class ("Every view
hands commands exactly its selection"). `Get Info` (`:715`) also destroys a
multi-selection via `selectOnly`.

### B3. Create-path bypasses name validation; UI prompt silently renames by trimming

`validate_new_name` (reserved names incl. `CON.txt`, trailing dot/space,
bad chars) exists at `src-tauri/src/fs_engine.rs:329-379` but is only called
by `rename_path` (`:385`). `create_file`/`create_dir` (`:295-326`) never call
it. Consequences by path:

- New File/Folder named `CON.txt`, `file.`, `trailing `, `a/b.txt`: on
  POSIX these are created (or fail with raw OS errors); on Windows they fail
  with cryptic OS messages or are silently normalised by Win32 — never the
  clear, immediate rejection QA gate TW-01 requires
  (`docs/QA_GATES.md:258`). Rename rejects the same names cleanly. The two
  paths contradict each other.
- Worse, the UI trims before the engine ever sees the name:
  `promptModal` returns `input.value.trim()` (`ui/app.js:756`). Typing
  `notes.txt ` (trailing space) or ` file.txt` silently creates/renames to a
  **different name than the user typed**, defeating the engine's
  trailing-space/dot check and violating TW-01's "never silently stored under
  a different name than shown" (`docs/QA_GATES.md:258`).

Engine tests cover rename only (`fs_engine.rs:627-639`); there is no test
that create refuses a reserved name.

### B4. Case-only rename fails (TX-04 gate failure, on by default on Windows/macOS)

`rename_path` computes the target then calls `ensure_not_exists`
(`src-tauri/src/fs_engine.rs:404-405`), which does `symlink_metadata` and
reports "already exists" if anything is there. On case-insensitive Windows
NTFS / default APFS, renaming `notes.txt` → `NOTES.txt` finds **itself** and
is refused with a false "already exists". QA gate TX-04
(`docs/QA_GATES.md:284`) and TM-01 (`:266`) explicitly require this to
succeed with content intact. The UI guard (`ui/app.js:857`, exact string
equality) doesn't save it — different-case names pass through to the engine
and die there. This is a bog-standard user operation that simply does not
work on two of three target platforms.

### B5. Mutations leave stale views that lie — and can be re-operated on

Three interacting caches are never invalidated:

- **Expanded children:** `loadCurrent()` (`ui/app.js:306-330`) reloads only
  the top level; `S.children`/`S.expanded` are untouched. `refreshKeepingSelection`
  after rename/create/trash (`:828-836,850,861,879`) therefore re-renders
  expanded folders from the **stale child cache**: rename a file inside an
  expanded folder and the list keeps showing the old name/path; trash a
  child and its ghost row remains, operable — trashing it again errors, but
  operating on a *recreated* path with the same name would target the new
  file under the impression it is the old one.
- **Search results:** trashing/renaming from Home search results calls
  `loadCurrent()` (current folder only); `S.searchResults` is never refreshed,
  so trashed items stay visible as results until the next keystroke search.
- **Folder sizes:** `S.sizes` is never cleared — not on navigate
  (`ui/app.js:331-340` clears selection/expanded/children, not sizes), not
  after create/trash. `startFolderSizes` skips any path already in the map
  (`:346`) and caches `null` permanently for incomplete walks (`:355`,
  also `:638` from the inspector). Create a file, leave, return: a folder's
  "live" size is whatever it was when first measured this session. The
  headline feature is a session-long cache that goes wrong silently.

Related: a failed `trash_paths` (e.g. one locked file mid-batch,
`src-tauri/src/lib.rs:150`) does partial moves inside `delete_all` and the
UI catch path (`ui/app.js:882`) toasts but does **not** reload — the list
keeps showing items that are already in the Recycle Bin.

### B6. Window controls may be dead, and the code is arranged not to notice

There is no `src-tauri/capabilities/` directory in the tree. The traffic
lights call the Tauri window API (`close/minimize/toggleMaximize`,
`ui/app.js:1034-1042`) — plugin commands that Tauri 2 gates behind
capability permissions — every call wrapped in `.catch(() => {})`. If the
implicit default capability doesn't cover them, close/min/max do nothing,
silently, and the screenshot smoke (which never clicks anything) passes
anyway. This is unverified, one-click-to-check, release-blocking until
verified: a file manager whose drawn close button doesn't close on some
platform has failed its first job.

### B7. The benchmark numbers are not the QA gates (see §3 for the full audit)

`tools/bench.ps1:7` runs one unoptimised `cargo run --example bench` shot,
no warmup, no median-of-5, no environment record — directly violating the
measurement method in `docs/QA_GATES.md:73-76`. PG-2 is defined as
*navigating to first paint* (`:122-126`); the bench times `list_dir` inside
a CLI example (`src-tauri/examples/bench.rs:14-16`) — no IPC, no JSON, no
JS sort/render, no paint. PG-4 is defined from last keystroke over the
fixture with three accuracy queries incl. `café` (`docs/QA_GATES.md:161-170`);
the bench searches the fixture root (the shipped UI searches **Home**,
`ui/app.js:896`), has no 180 ms debounce, no IPC, and doesn't test `café` at
all. Presenting "171 ms / 225 ms / ~225 ms" as gate passes
(`README.md:38`, `docs/PORTING_PLAN.md:128-131`) is a category error, and
the bench asserts nothing — a wrong byte total would print and exit 0
(`bench.rs:19-23`).

### B8. The installer description advertises features that do not exist

`src-tauri/tauri.conf.json:41` (`bundle.longDescription`) states the app has
"five views, live folder sizes, instant search, dual pane, a copy queue with
undoable history, and previews for dozens of formats". Shipped Phase 1 has
two views, no dual pane, no copy queue, no history/undo, and previews for a
handful of types. This text ships in the Windows/macOS/Linux installers.
Trivial to fix; inexcusable to ship.

---

## Majors

### Function

- **M1. On macOS the Delete key navigates to the parent instead of trashing.**
  The handler is `if ((Delete||Backspace) && Delete) trash…` then
  `Backspace → goParent()` (`ui/app.js:1101-1102`). macOS ⌫ produces
  `Backspace`, so Mac users get parent-navigation where every file manager
  (and this app's own shortcuts sheet, `:807`) promises Trash. Backspace
  also fires parent-navigation from anywhere except buttons/inputs, an
  easy accidental navigation.
- **M2. Search is a trap.** (a) Ctrl/Cmd+K only focuses the search box
  (`ui/app.js:1066`) — the "command-palette-style quick search"
  (`README.md:38`) is not a palette; it jumps to no commands and defaults to
  filtering the current folder, not Home. (b) `navigate()` does not bump
  `searchSeq` or reset `searchMode` (`:331-340`), so an in-flight Home
  search completing after navigation repopulates stale results into the new
  folder (`:896-900`); the scope stays "all" across navigation with an empty
  box. (c) Arrow keys are dead while the search box is focused (`:1067`
  early-return), and Enter in all-files mode always opens
  `searchResults[0]` (`:1026`) regardless of what's selected — a
  wrong-item open waiting for a mouse click then refocus. (d) A 1-character
  Home query silently shows the plain folder (`:894`) — indistinguishable
  from not searching. (e) The 500-result cap (`:896`) is silent; the status
  line (`:547`) presents the count as complete.
- **M3. Keyboard-first claim vs keyboard reality.** No Shift+Arrow range
  extension (arrows always `selectOnly`, `:1053`); Left/Right don't
  expand/collapse in List (grid-only, `:1099-1100`) despite "expandable
  folders" being a headline (`README.md:38`); grid arrows move ±1 linearly
  and `ensureVisible` no-ops off-List (`:488-489`) so focus can walk
  off-screen; type-ahead starts *at* the current item (`:1110-1114`) so
  repeated same-letter typing can never cycle to the next match; Enter and
  Space with multiple/no selection silently do nothing (`:1088-1095`).
  View keys are also remapped vs upstream: ours Ctrl+1=List, Ctrl+2=Icons
  (`:1069-1070`); upstream/design spec is ⌘1=Icons … ⌘5=Disk Usage
  (`docs/DESIGN_SPEC.md:357-364`), so muscle memory and the README's
  "Ctrl/⌘+1–5" claim (`README.md:30`) are both wrong.
- **M4. Shift+click with a filtered-out anchor loses the selection.**
  `handleRowClick` finds anchor index `a`; if the anchor was filtered out
  of the current rows, `a === -1` and `slice(lo, hi+1)` is
  `slice(-1, idx+1)` — an arbitrary tail slice, usually empty
  (`ui/app.js:569-572`). No guard. Anchor is reset on navigate but not on
  filter/sort/search changes.
- **M5. Quick Look mutates selection behind its own overlay.**
  `renderQuickLook` calls `selectOnly` (`ui/app.js:663`) — stepping through
  previews destroys any multi-selection, opening QL changes the underlying
  selection without re-rendering or updating the inspector, and closing QL
  (`:658`) refreshes neither. The background list and inspector disagree
  with `S.selection` until some later render.
- **M6. Sync commands block the UI thread.** `create_dir`, `create_file`,
  `rename_path`, `trash_paths`, `read_text` are synchronous Tauri commands
  (`src-tauri/src/lib.rs:130-152,207-220`); only list/size/search use
  `spawn_blocking`. Trashing/creating on a slow or network volume freezes
  the webview — QA requires no >~200 ms main-thread freeze during file
  work (`docs/QA_GATES.md:81-84`).
- **M7. Search walks all of Home per keystroke batch, unindexed,
  uncancellable.** Every debounced query spawns a full recursive walk
  (`src-tauri/src/lib.rs:124-128`, `fs_engine.rs:196-251`) skipping only
  four dir names (`:188`) — on a real Home (AppData, `.vscode`, caches…)
  this is seconds of blocking-pool work per query, and stale walks keep
  running after their UI result is discarded. The fixture's ~225 ms says
  nothing about the shipped scope (see §3). Unicode: plain `to_lowercase`
  + `contains` (`fs_engine.rs:206,235`) won't match composed `café`
  against decomposed filenames (TM-03, `docs/QA_GATES.md:268`).
- **M8. The 18 light themes are unreadable when selected.** Light-theme
  `selection` colours are pastels (e.g. Graphite `#C0C0C0`,
  `ui/themes.json:19`; Blue `#AFB6D1`, `:41`) while selected-row text is
  hard-coded white (`ui/styles.css:217`). White on `#C0C0C0` is
  illegible. Upstream's own theme rules require ≥4.5:1 accent/surface
  contrast (`docs/DESIGN_SPEC.md:205-207`); ours invert it. The "System"
  theme also uses selection `#0a84ff` (`ui/app.js:174-175`) instead of the
  measured Strata selection `#2962D9` (`docs/DESIGN_SPEC.md:154`).
- **M9. Sidebar "Trash" opens the Recycle Bin's internals as a normal
  folder.** Windows place = `$Recycle.Bin` (`src-tauri/src/lib.rs:72-77`);
  browsing shows `$I…/$R…` hashed pair files, and nothing stops
  create/trash operations *inside* the bin view. Upstream Trash is a
  managed view with Put Back; TC-05's restore path works only via Explorer
  (`docs/QA_GATES.md:248`). `get_places` also probes `C:`–`Z:` with
  `Path::exists()` at startup (`lib.rs:51-56`) — a dead mapped network
  drive can stall first paint, and empty card-reader drives (screenshot:
  C:–H:) clutter Locations.
- **M10. Preview claims exceed preview reality.** Markdown renders as a raw
  `<pre>` dump (`ui/app.js:602-607`) vs upstream's styled rendering in
  `hero.png`; PDF is an `<embed>` (`:600`) whose behaviour differs
  wildly across WebView2/WKWebView/WebKitGTK; video/audio are bare HTML5
  elements (`:598-599`) — `mkv`/`avi` (`:103`) will sit there with dead
  controls and no error path (unlike images, `:595`). Folder Quick Look
  is an icon and an apology (`:591`). "Inspector previews for … Markdown,
  PDF, audio and video" (`README.md:38`) is at best Windows-Edge-true.

### Look (see §1 for the exhaustive list)

- **M11. The window is two bordered cards; upstream is one floating sidebar
  card and a flush content surface.** Ours: `#window` padding+gap with
  BOTH `#sidebar` and `#main` as bordered radius-12 cards
  (`ui/styles.css:45-56,68-76,138`). Upstream: sidebar card inset 9 pt,
  content flush to the window's top/right/bottom edges over a glass band
  (`docs/DESIGN_SPEC.md:54-68,74-75`). Ours adds a frame upstream doesn't
  have and borders the toolbar into a solid bar with a separator
  (`styles.css:139-142`) where upstream floats pills over glass with no bar.
- **M12. Grid view is half scale and missing its detail line.** Tiles are
  52 px icons in ≥124 px columns (`ui/styles.css:237,245`,
  `ui/app.js:476`) vs screenshot-parity ≈128 px icons, 191 px pitch,
  103×82 folder glyphs (`docs/DESIGN_SPEC.md:268-290`). No item-count /
  image-dimension detail line (`ui/app.js:477-478` renders name only), no
  size slider, and selection is a tinted tile (`styles.css:244`) not
  upstream's grey tile + blue name pill (`docs/DESIGN_SPEC.md:288-290`).
  Grid also caps at 800 unvirtualised tiles (`ui/app.js:465-485`).

### Speed / release / honesty

- **M13. PG-2/PG-3/PG-4 as published do not measure PG-2/PG-3/PG-4** —
  full audit in §3. PG-1 and PG-6 unmeasured. No environment record
  (CPU/RAM/storage/power/tester) accompanies any number, violating
  `docs/QA_GATES.md:66-69`.
- **M14. Asset protocol scope `["**"]` + `csp: null`**
  (`src-tauri/tauri.conf.json:27-31`). Any renderer compromise (the PDF
  `<embed>`, future previews) can read the entire disk via `asset://`.
  Scope should be the user's home/app roots at most. (The JS itself is
  disciplined about `textContent`/`esc()` — the hole is the config.)
- **M15. `docs/PORTING_PLAN.md` parity matrix contradicts its own roadmap**
  (§5). Matrix still says live sizes Phase 2, palette Phase 2, PDF/media
  Phase 3, themes Phase 4, copy queue "Node engine"
  (`docs/PORTING_PLAN.md:95-105`); the Phase 1 paragraph 80 lines later
  claims most of it shipped. At review start there was **no**
  `docs/PARITY_CHECKLIST.md` (glob: no match; `docs/` held only
  DESIGN_SPEC/PORTING_PLAN/QA_GATES in commit `0cb8b16`), so the matrix
  is the committed parity record and it's stale in both directions. A
  `PARITY_CHECKLIST.md` created in parallel during this review is mostly
  candid (Partial/Not started), but spot-checks show at least one
  mislabel: it marks traffic lights **Done** against exact colours
  `#EC6765/#F2CA44/#65C466` (`docs/PARITY_CHECKLIST.md:27`) while the
  shipped CSS uses `#ff5f57/#febc2e/#28c840` (`ui/styles.css:94-96`) and
  the buttons are unverified (B6) — "Done" is not true of the code as
  committed.

---

## 1. Look: ours vs upstream screenshots

Reference: `upstream/.../list.png` (light, no inspector) and `hero.png`
(light, inspector open, rendered-Markdown preview). Ours:
`.100x/shots/phase1-window.png` is **dark** — there is no dark upstream
photograph (dark values in `docs/DESIGN_SPEC.md:178-195` are flagged
estimates), so hue-for-hue comparison in dark mode is unverifiable by
construction; structural divergences below are visible regardless. The
screenshot's black surround is transparent-window alpha rendered black by
`PrintWindow` (`tools/smoke.ps1:60`), not desktop.

Frame & traffic lights:

1. Main surface is an inset bordered card; upstream content is flush
   (`ui/styles.css:138` vs `docs/DESIGN_SPEC.md:66-67`). Two-card-on-dark-
   backdrop look vs one-card-on-`#F3F3F3`.
2. Card radius 12 px both cards (`styles.css:71,138`) vs sidebar card 20
   (`docs/DESIGN_SPEC.md:62`); window radius 22 (`styles.css:16`) vs
   measured 24–26 (`:36`). Sidebar inset 10/gap 10 (`styles.css:54-55`)
   vs card inset 9, width 246/1240 → ours fixed 232 (`styles.css:47`).
3. Traffic colours are classic saturated macOS (`#ff5f57/#febc2e/#28c840`,
   `styles.css:94-96`) vs upstream's muted sampled
   `#EC6765/#F2CA44/#65C466` (`docs/DESIGN_SPEC.md:48-50`) — visible in
   the screenshot as brighter primaries. Size 14 px matches spec (`:44`).
4. Sidebar header has 2 buttons (toggle, star); upstream has 3 (toggle,
   star in a selected grey pill, filter/sort) (`docs/DESIGN_SPEC.md:90-92`;
   `ui/index.html:18-25`). The star here is a plain icon that turns accent
   blue when faved (`styles.css:98-99`), not a pill.
5. Collapsed sidebar leaves a 56 px stub with vertically stacked traffic
   lights (`styles.css:58-63`); upstream toggling removes the sidebar.

Toolbar (biggest structural divergence):

6. Solid bordered toolbar bar (`styles.css:139-145`) vs floating glass
   pills, no separator (`docs/DESIGN_SPEC.md:74-75,79-84`).
7. Back/forward are two bare icon buttons (`ui/index.html:53-60`); upstream
   is one pill with two chevrons (`docs/DESIGN_SPEC.md:92`).
8. View control: 3 segments (List, Icons, disabled Columns) in a chip,
   selected = white pill with shadow (`styles.css:164-167`,
   `ui/index.html:62-72`), order List-first. Upstream: 5 segments
   (Icons, List, Columns, Gallery, Disk) in one pill, selected bg
   `#E4E4E4` (`docs/DESIGN_SPEC.md:93-98`). Ours also invents an
   eye/"hidden files" button (`ui/index.html:73-75`) and a palette
   "Appearance" button (`:83-85`) where upstream has dual-pane + share +
   search-icon + inspector pills (`docs/DESIGN_SPEC.md:93-95`).
9. Path pill: no home icon (upstream opens with one, `:107-109`); root
   crumb renders the literal `C:\` (`ui/app.js:527`, visible in shot) vs
   a home glyph; all crumbs one weight/colour (`styles.css:156-161`) vs
   ancestors regular `#4C4C4C`, current semibold (`docs/DESIGN_SPEC.md:108,133`).
   Pill is a bordered 10 px-radius box capped at 560 px
   (`styles.css:147-155`) vs borderless 16 px pill at ~45% of content.
10. Search is an inline pill with a text scope toggle ("Folder")
    (`ui/index.html:76-82`) — invented chrome; upstream search is a
    magnifier pill-button (`docs/DESIGN_SPEC.md:94`). In the provided
    screenshot it's cut off entirely (see B1).

Sidebar:

11. Contents are Finder-style ("Favorites" = Home/Desktop/Documents/
    Downloads/Pictures/Music/Movies, `src-tauri/src/lib.rs:40-46`) mixed
    with user favourites in one undifferentiated list
    (`ui/index.html:28-32`), where upstream Favorites = Recents + starred
    folders, then Frequent / Insights (Large Files, Duplicates) /
    Locations / Tags (`list.png`, `hero.png`). Ours has no Frequent,
    Insights or Tags sections.
12. "Recent" (singular) is a self-invented visited-folders list
    (`ui/app.js:212-217,322`) — hence "fixture" sitting there in the
    shot — not upstream's Recents smart folder.
13. Locations lists every existing drive letter (C:–H: in shot, generic
    drive glyphs `ui/app.js:168`) vs upstream's Macintosh HD / Containers
    / Trash. Footer adds a two-line brand block (`ui/index.html:47`,
    `styles.css:124`) where upstream centres only "⌘ Keyboard Shortcuts"
    (`docs/DESIGN_SPEC.md:132`).

List view:

14. Header row 29 px, 12 px grey semibold (`styles.css:192-200`) vs
    26 px, 11 px `#262626` (`docs/DESIGN_SPEC.md:85,134,227`). Fixed
    columns 168/112/124 px (`styles.css:194`) vs measured 120/94/94
    (`docs/DESIGN_SPEC.md:236-241`) — Date eats 48 px that Name loses;
    at the shot's width Size/Kind fall off the right edge.
15. Sort indicator is a blue `▲` immediately after the word "Name"
    (`ui/app.js:397-399`, `styles.css:205`, visible in shot); upstream's
    is a `^` caret at the *trailing edge* of the column
    (`docs/DESIGN_SPEC.md:244-246`). No vertical column separators
    (header has only a bottom border, `styles.css:198`; upstream has
    hairlines at every column edge, `:243`).
16. Rows are 28 px (`ui/app.js:20`, `styles.css:209`) vs 26 px default
    density (`docs/DESIGN_SPEC.md:226`) — small, but every vertical
    rhythm downstream (header 29 vs 26) drifts the same way.
17. Selection is a full-bleed edge-to-edge square (`styles.css:214-217`,
    `border-radius: 0`); upstream is an inset pill, radius 6, stopping
    10 px short of the right edge (`docs/DESIGN_SPEC.md:228`). The shot
    shows no selection at all — first run opens with nothing selected,
    where both upstream shots centre on a selected row + inspector.
18. Alternating row shading is ON (`styles.css:216`, visible striping in
    shot); upstream shots have it off (`docs/DESIGN_SPEC.md:232`). Ours
    also stripes by DOM `nth-child` among *windowed* rows, so the
    striping phase crawls as you scroll the virtualised list.
19. Icons: 22 px two-tone flat folder (`ui/app.js:138-140`) and a
    lined document glyph (`:141-143`) vs upstream's 16.5×13 gradient
    folder and minimal page outline (`docs/DESIGN_SPEC.md:166,229-230`).
    The disclosure target is an 18 px hover-box button
    (`styles.css:220-224`) vs a bare chevron.
20. Secondary text 12.5 px (`styles.css:230`) vs spec 11 px
    (`docs/DESIGN_SPEC.md:129`). Dates for non-today files include the
    time — "Jan 1, 2026, 1:00 AM" (`ui/app.js:92-101`, shot) — vs
    upstream's date-only "9 Dec 2025" (`docs/DESIGN_SPEC.md:257-258`).
    Sizes are decimal (÷1000, `:84-91`) vs binary units in the shots
    (`docs/DESIGN_SPEC.md:250-256`), always with a dot decimal separator
    regardless of locale, and the loop can print "1000 KB" near the
    unit boundary (`:89-90`). Kind labels diverge in wording/case
    ("Plain Text", "ZIP Archive", `:123`) from "Plain Text Document",
    "ZIP archive" (`docs/DESIGN_SPEC.md:259-261`).

Inspector / status:

21. Inspector is a flush full-height pane with a left border, fixed
    302 px (`styles.css:271-276`); upstream's is a floating inset card,
    240–440 resizable (`docs/DESIGN_SPEC.md:68`, `hero.png`). Title is
    left-aligned 17 px bold (`styles.css:296`) vs centred 13 px
    semibold; metadata labels are left, values right
    (`styles.css:299-301`) vs upstream's right-aligned grey labels /
    left-aligned values (`docs/DESIGN_SPEC.md:306-308`). Ours adds
    Open/Reveal/Copy Path/Move to Trash buttons (`ui/app.js:642-647`)
    that upstream's inspector doesn't have in that form, and its
    Markdown preview is raw text (M10) where `hero.png` shows rendered
    headings/bullets plus a Summary card.
22. Status bar: bordered 30 px strip (`styles.css:308-316`) with
    "· Super Files by Dom Pelley" appended to every message
    (`ui/app.js:548`) and no free-space figure (no capacity command
    exists in `lib.rs`); upstream is a borderless 11 px centred line
    ending "· 322,2 GB available" (`docs/DESIGN_SPEC.md:111-114`).
23. Scrollbars are always-visible 10 px WebKit bars (`styles.css:39-43`);
    upstream uses auto-hiding 6 px overlays (`docs/DESIGN_SPEC.md:348`).

Credit where due: traffic-light placement/size, sidebar width/pitch
(`styles.css:47,109-115` ≈ spec 32 px pitch), the two-card concept,
right-aligned Size, blue focused selection, and the general pill toolbar
intent are recognisably aimed at the right target. It reads as "inspired
by the screenshots, drawn from memory at ±20%"; it does not read as
one-to-one.

## 2. Function (beyond Blockers/Majors above)

- `openEntry` won't navigate into a symlinked folder — it opens it
  externally (`ui/app.js:563`); symlink-to-file sizes display the link
  target-path length (`fs_engine.rs:53`); `dir_size` counts symlink
  entries but never their targets (`:173-174`), under-reporting vs Finder.
- `list_dir` silently drops unreadable entries (`fs_engine.rs:76-83`):
  a partially-readable folder looks complete. The root-folder error path
  is good (`ui/app.js:313-318` shows a real error state — TX-01's core
  demand is actually met for the opened folder itself).
- Windows open uses `rundll32 url.dll,FileProtocolHandler`
  (`lib.rs:169`) and reveal uses `/select,<path>` as one arg (`:191-192`)
  — both fragile with commas/special names; neither is verified by any
  test (no UI-level tests exist at all: `package.json:15` is `node --check`
  + 7 engine unit tests).
- `promptModal`'s extension-aware selection (`ui/app.js:766`) selects
  `0..lastDot` for folders too, so renaming "2026.01 Archive" starts with
  "2026" selected. Minor, daily-annoying.
- Double-clicking an expand chevron still opens the folder (dblclick
  handler resolves the row, `ui/app.js:962-964`; the chevron only stops
  the click, `:433`). Theme-menu outside-click listener leaks when the
  menu is closed by item/toggle (`:950-951`).
- Grid view builds up to 800 tiles eagerly and decodes full-size images
  via `convertFileSrc` for list icons too (`ui/app.js:408-413,471-475`);
  list scrolling rebuilds the row window (with fresh `<img>`s) on every
  scroll tick (`:450-459`,`:960`). Fine on the fixture's 8×8 PNGs;
  a real photo folder is a memory/jank risk that PG-2/PG-6 never measure.
- Dead CSS: the ≤780 px breakpoint (`styles.css:422-426`) is unreachable
  given `minWidth: 900` (`tauri.conf.json:17`); Kind silently disappears
  ≤1060 px (`styles.css:418-421`) — including most laptop windows.

## 3. Speed claims audit

QA method demands: warmup discard + median of 5, environment recorded,
fresh verified fixture (`docs/QA_GATES.md:66-87`). `tools/bench.ps1` is
seven lines ending in `cargo run --quiet --example bench`
(`tools/bench.ps1:7`) — debug profile, one run per measurement, no
fixture-count verification, no env output. `bench.rs` asserts nothing.

| Claim | As published | What was actually measured | Verdict |
|---|---|---|---|
| PG-2 171 ms | "2,000-file listing 171 ms (PG-2 ≤500 ms)" `README.md:38`, `PORTING_PLAN.md:129` | One debug-profile in-process `list_dir` call on an already-generated fixture (warm OS cache), pre-IPC/pre-render. PG-2 is *first paint + keyboard-navigable* (`QA_GATES.md:122-126`). | Not a PG-2 measurement. Engine-only number is probably fine; the gate is unproven. |
| PG-3 225 ms exact | "exact fixture size walk 225 ms / 294,183 bytes" `PORTING_PLAN.md:130` | One debug `dir_size` over the fixture root (`bench.rs:18-23`). Byte total matches QA's independent reference (294,183) — the one credible figure. But shipped path is per-folder walks (≤25k cap, 4 workers, IPC + DOM patch, `ui/app.js:345-366`), unmeasured; PG-3 budget is median-of-3 with UI-responsiveness + cancellability (`QA_GATES.md:139-142`). | Engine number credible, gate not run as defined. PG-3 "applies from Phase 2" anyway (`QA_GATES.md:95`) — claiming it in Phase 1 is premature either way. |
| PG-4 ~225 ms | "filename search ~225 ms (PG-4 ≤500 ms/1 s)" `PORTING_PLAN.md:130-131` | One debug in-process search over the **fixture root** for `component-042`, then again for `file-1999` back-to-back (`bench.rs:25-32`). Shipped search walks **Home** with 180 ms debounce + IPC + sort/render (`ui/app.js:887-907`); `café` accuracy query absent. | Measures a different operation on a different corpus. Unproven for the shipped feature. |
| PG-1 cold start | — | Nothing. Smoke sleeps a fixed 8 s. | **Unmeasured.** Phase 1 gate (`QA_GATES.md:93`). |
| PG-6 memory | — | Nothing. No working-set capture anywhere. | **Unmeasured.** Phase 1 gate (`QA_GATES.md:98`). WebView2 idle footprint + full-res image decodes (§2) make this a real risk, not a formality. |

Debug-vs-release cuts both ways: debug engine numbers are *pessimistic*
for the engine, but the shipped user path in the claim ("listing",
"search") includes IPC/JS/paint that was never timed in any profile.
As evidence for the QA gates: reject. As smoke signals that the Rust
engine isn't catastrophically slow on a tiny fixture: accepted.

## 4. Release audit (`.github/workflows/release.yml`)

What is right: least-privilege permissions (`:9-16`), no-cancel
concurrency (`:14-16`), `fail-fast: false` (`:24`), Linux deps including
the full Tauri 2 set + `patchelf` (`:58-67`), the macOS secret-export
guard is correctly written (`:82-101`), artefact flattening + SHA256SUMS
(`:135-157`), tag-only publish (`:122`).

What will bite:

- **Never run.** No CI run evidence exists in-repo; macOS/Linux jobs are
  asserted, not proven (`PORTING_PLAN.md:132-133` admits this). First
  dispatch is the test. Specific risks on first run: Linux AppImage
  bundling on `ubuntu-latest` (24.04) — linuxdeploy needs FUSE or
  extract-and-run handling; the workflow sets no `APPIMAGE_EXTRACT_AND_RUN`
  and Tauri's bundler behaviour here has changed across versions, so this
  is unverified, not asserted-fine. `libwebkit2gtk-4.1-dev` etc. are
  correct for Tauri 2.
- **macOS is unsigned and arm64-only.** `macos-latest` runners are Apple
  Silicon; no universal/Intel build — Intel Macs are silently excluded
  (upstream is also Apple-silicon-only, but the README doesn't say so).
  With no signing identity the `.dmg` builds (the secret guard is sound)
  but Gatekeeper will block first open; `PORTING_PLAN.md:152` discloses
  right-click-open, `README.md`'s downloads table does not.
- **Artefact names won't match the README table.** Tauri emits
  `SuperFiles_0.1.0_x64-setup.exe`, `SuperFiles_0.1.0_x64.dmg`-style
  names, not `SuperFiles-Setup.exe`/`SuperFiles.dmg`
  (`README.md:19-23`).
- **Icons are fine** (all five listed files exist in
  `src-tauri/icons/`; `icon.png` exists but is unlisted, so AppImage may
  upscale the 256 px `@2x` — cosmetic). No `minimumSystemVersion` for
  macOS, no entitlements file — acceptable for unsigned v1.
- **Asset scope `["**"]`** (`tauri.conf.json:30`) works on all three
  webviews (image previews depend on it) and is the M14 security issue.
- No capabilities directory (B6) — the one config gap that can silently
  kill core window chrome on every platform.
- Windows: NSIS+MSI (`package.json:12`) with WiX `en-US` (`tauri.conf.json:49-53`)
  is a sane unsigned-v1 setup; SmartScreen warning disclosed in the plan
  (`PORTING_PLAN.md:151`) but not to downloaders in the README.

## 5. One-to-one honesty

No `docs/PARITY_CHECKLIST.md` exists. The parity record is the matrix in
`docs/PORTING_PLAN.md:86-109`, and it is stale against the same file's
roadmap: matrix phases (sizes P2, palette P2, PDF/media P3, themes P4,
"Node engine" copy queue, `PORTING_PLAN.md:93-105`) vs Phase 1 text
claiming most of it shipped (`:120-125`). Specific overclaims:

| Claim | Where | Reality |
|---|---|---|
| "five views … with `Ctrl/⌘+1–5`" (present tense) | `README.md:30` | Two views; keys 1/2 remapped, 3–5 unbound (`ui/app.js:1069-1070`). |
| "command-palette-style quick search (Ctrl/⌘K)" | `README.md:38` | Ctrl+K focuses a scope-defaulted-to-folder search box (M2). Matrix itself says palette is Phase 2 (`PORTING_PLAN.md:97`). |
| "inspector previews for … Markdown, PDF, audio and video" | `README.md:38` | Raw-text Markdown; codec/OS-dependent PDF/media (M10). |
| "18 colour themes ported from upstream" | `README.md:38` | Count is right (18 entries in `ui/themes.json`), "ported" overstates: 7 tokens per theme vs upstream's seed-derived surface roles; `--chrome/--row-alt/--hover/--chip` never themed (`ui/app.js:181-197` sets only 7 vars); System selection colour invented (M8). |
| "traffic-light controls drawn identically on all platforms" / "same … on every platform" | `README.md:5,38` | One UI codebase, yes; proven only on a cropped Windows dark screenshot. macOS/Linux webviews, fonts, and window-manager behaviour unverified — and the plan itself concedes the floor (`PORTING_PLAN.md:163-165`). |
| "system search integration per OS" | `README.md:32` | Not shipped; everything is the Rust walker (M7). |
| "Every release publishes all three" + download filenames | `README.md:21-25` | No release has ever run; names don't match Tauri's (§4). The status line (`README.md:7`) honestly says "no public download yet" — the table contradicts its own caveat. |
| Bundle `longDescription` | `tauri.conf.json:41` | B8. |
| "List view (virtualised…)" | `README.md:38` | True for List; Icons is capped-unvirtualised (M12) — the sentence lumps them. |
| Benchmark parenthetical as gate proof | `README.md:38` (uncommitted), `PORTING_PLAN.md:129-131` | §3. |

Fairness notes: `README.md:7,40-46` does separate "Implemented in the
Phase 1 core slice" from target features; `PORTING_PLAN.md:173-180`
leaves the v0.1.0 definition-of-done boxes honestly unchecked; the
engine's rename/trash-safety tests are real and the "never overwrite"
claim for rename/create via the engine (TOCTOU aside) holds. The
dishonesty is in tense and scope, not in wholesale invention — which
makes it fixable in an afternoon of copy edits, and makes shipping it
as-is a choice.

## Minors

- `formatSize` "1000 KB" boundary bug and no-locale decimals
  (`ui/app.js:84-91`); `formatDate` computes "yesterday" by `setDate`
  (`:97`) — fine except across DST edges.
- `sortEntries` unknown-size folders sort as −1 (`ui/app.js:265`) and
  engine pre-sorts folders-first regardless of chosen key
  (`fs_engine.rs:90-95`) — UI re-sorts, harmless but redundant work on
  2,000-entry lists.
- `initial_path` takes the first non-`--` argv (`lib.rs:99-101`) — any
  stray positional arg becomes the start folder.
- `read_text` follows symlinks (`lib.rs:209`) while the engine's stated
  policy is never-follow (`fs_engine.rs:4-6`); previewing a symlink
  shows target content labelled "· Link" (`ui/app.js:629`) — benign,
  inconsistent.
- Inspector folder-size writes `null` into the permanent cache on
  partial walks (`ui/app.js:638`), poisoning the list value (B5/M10).
- Search results kind cell appends parent folder name (`ui/app.js:445`)
  — useful, but diverges from the narrow column it has to fit.
- `renderAll`'s first `list-view` assignment (`ui/app.js:388`) is dead
  logic immediately overwritten by `:390-391`.
- `verify-foundation.py` passing is cited nowhere as functional proof,
  but "`tools/verify-foundation.py` and the app's own checks pass"
  (`PORTING_PLAN.md:178`) is a definition-of-done line made of
  string-matching. The bench/smoke scripts similarly assert presence,
  not behaviour.
- QA_GATES fixture claims (2,623 files / 294,183 bytes) were not
  re-verified in this review (read-only, no fixture regeneration run);
  bench.ps1 doesn't verify them either (§3).

---

## Verdict

**Ready to ship Phase 1 as v0.1.0: NO** — because no release build or
macOS/Linux CI job has ever been proven (B1), the QA gates that define
"done" are unmeasured or measured against the wrong operation (B7, §3),
and three data-integrity defects (wrong-scope context-menu trash B2,
create-path validation bypass B3, case-only rename refusal B4) sit in
exactly the file-mutation paths this product category must get right
first.

**Top 5 fixes, in order:**

1. **Selection-integrity pass:** context-menu trash/rename act on the
   full selection (B2); invalidate `S.children`, `S.searchResults` and
   `S.sizes` on every mutation and navigation; refresh the list on
   partial trash failure; bump `searchSeq` and reset scope on navigate
   (B5, M2, M4, M5).
2. **Engine name rules, both paths:** call `validate_new_name` from
   create too; delete the UI `.trim()` silent-rename; make case-only
   rename succeed on case-insensitive filesystems (B3, B4). Add engine
   tests for create-reserved-name and case-only rename.
3. **Prove the release once:** click the traffic lights (B6 — add an
   explicit capabilities file if needed), run one `workflow_dispatch`
   per OS, fix the AppImage/macOS fallout, and smoke the *release*
   binaries — full-window, light + dark, on-screen screenshots.
4. **Run the gates as written:** PG-1 (cold start), PG-6 (memory), and
   PG-2/PG-4 through the real UI on the release build with the
   warmup+median+environment-record method; log TC/TW/TX results
   incl. TW-01/TX-04/TM-03 (`docs/QA_GATES.md` §4).
5. **Honesty copy pass:** fix `tauri.conf.json:41`, Ctrl+K/view-key/
   theme/preview wording in `README.md`, resync the
   `PORTING_PLAN.md` matrix with the roadmap, and rename the download
   table to the artefacts Tauri actually emits.
