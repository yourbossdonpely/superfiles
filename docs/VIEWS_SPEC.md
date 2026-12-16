# Super Files — five views + dual pane + tabs: implementation spec

Port upstream Strata Files' five views (Icons, List, Columns, Gallery, Disk
Usage), dual pane and per-pane tabs **one-to-one** into our Tauri UI
(`ui/app.js`, `ui/styles.css`, `ui/index.html` toolbar/DOM skeleton; Rust
`src-tauri/src/fs_engine.rs` + `src-tauri/src/lib.rs`).

This is a build spec, not a design sketch: every metric, state field and
function below is meant to be implemented as written. Where a value is a
pseudocode-level decision rather than a measured upstream constant it is
tagged `[E]` (see `docs/DESIGN_SPEC.md` §How to read the evidence tags):
`[P]` measured from screenshots, `[D]` upstream docs, `[S]` upstream Swift
source, `[E]` our choice.

**Evidence base for this spec** (all read before writing):

- Screenshots: `upstream/strata-files/docs/screenshots/{grid,columns,gallery,disk-usage,dual}.png`
  (plus the values already measured in `docs/DESIGN_SPEC.md`, which this spec
  does not re-litigate — DESIGN_SPEC wins on colours/typography/window frame).
- Docs: `upstream/strata-files/docs/browser-view-settings.md`,
  `docs/navigation.md`, `docs/toolbar.md`.
- Source skimmed: `Sources/Strata/Views/{GridLayout,GridViewController,FileCollection,FileThumbnails,Treemap,TreemapViewController,ColumnBrowserViewController,ColumnPane,ColumnPreviewPane,GalleryViewController}.swift`,
  `Browser/BrowserViewController+Modes.swift`,
  `Window/{Pane,PaneSide,PaneHistory,PaneTabStrip,BrowserWindowController,BrowserWindowController+Tabs,BrowserSession,WindowSession,OtherPaneTransfer,CompareController}.swift`,
  `Model/{FolderCompare,FileKindGroup}.swift`, `App/StrataCommand.swift`.
- Ours: `ui/app.js` (1141 lines), `ui/styles.css`, `ui/index.html`,
  `src-tauri/src/fs_engine.rs`, `src-tauri/src/lib.rs`, `docs/DESIGN_SPEC.md`.

---

## 1. Current state audit (what exists, what is wrong for this port)

| Area | Current (`ui/app.js` / `styles.css` / `index.html`) | Problem for the port |
| --- | --- | --- |
| State | One global singleton `S` (app.js:23–52): `path, entries, rows, past/future, selection:Set, anchor, focusIndex, view, sortKey/Dir, expanded, children, sizes…`. `S.view` is `"list"\|"grid"` from `localStorage["sf-view"]`. | Dual pane and tabs need **N independent panes**. Every `S.*` read/write must become `pane.*`. This refactor is Step 0 (§13) and must land behaviour-identical first. |
| View switching | `view-list`/`view-grid` buttons; `Ctrl+1` = list, `Ctrl+2` = grid (app.js:1069–1070). `view-columns` button exists but `disabled` ("Phase 2", index.html:69). | Upstream order is **⌘1 Icons, ⌘2 List, ⌘3 Columns, ⌘4 Gallery, ⌘5 Disk Usage** (`BrowserViewMode.ordered`, FileCollection.swift:191) `[S]`. Remap in Step 1; update `shortcutsModal()` text. |
| List | Virtualised (`renderListWindow`, overscan 5), `ROW_H = 28` const, CSS grid `minmax(170px,1fr) 168px 112px 124px`, in-place expansion via `expanded`+`children` Map + lazy `list_dir`, alternating rows on. | Row height must become the upstream formula (§5). Expansion machinery is good and is kept — but per-pane. |
| Grid | CSS `repeat(auto-fill,minmax(124px,1fr))`, 52px icons, renders **all items capped at 800** with a "switch to List" note (`renderGrid`, app.js:460). No detail line. | Cap must go: windowed rendering + upstream `GridMetrics` formulas (§6). Folder detail needs child counts; image detail needs dimensions (§4.4). |
| Thumbnails | `cellIcon()`/`renderGrid()` put a lazy `<img src=convertFileSrc(path)>` for images only, `onerror` → SVG kind icon (app.js:405, 471). Full-size decode in list rows. | Needs the bucketed cache/coalescing layer (§4.3) before Columns preview and Gallery can be built sanely. |
| Folder sizes | `startFolderSizes()` — 4 workers × `dir_size{maxEntries:25000}`, writes into `S.sizes`, patches `.c-size` cells by path (app.js:345). | Reusable almost as-is per-pane; Disk Usage needs a second, explicitly-requested pass with partial states (§9.3). |
| Entry (Rust) | `Entry{name,path,is_dir,is_symlink,size:Option,modified_ms,extension}` (`fs_engine.rs:17`). `dir_size → {size,files,entries,complete}`. No copy/move/compare/thumbnail command. `lib.rs` commands run walks in `spawn_blocking`. | Extensions needed: §4.4 (Entry fields), §10.3 (`copy_paths`), §10.4 (`compare_folders`). |
| DOM | `#content` holds `#list-view`, `#grid-view`, `#state-view` (index.html:92–110); `#inspector` sibling; single `#statusbar`. All IDs global. | Per-pane DOM (classes, not IDs) under `.pane-host`; window toolbar/pathbar/status follow the **active** pane; dual mode adds per-pane header + per-pane status (§3.2, §10). |
| Keyboard | `Ctrl/Cmd+K,A,1,2`, `F2` rename modal, `Enter` open, `Space` Quick Look, arrows ±1 (grid Left/Right ±1 too), type-to-jump, `Alt+←/→`, `Mod+↑` parent, `F5`. Toolbar docs in `shortcutsModal()`. | Add `3/4/5`, `+/-` (§4.2), per-view arrow semantics (§5–§9), `Tab` pane switch, mouse buttons 3/4 (§10). Keep `Enter`=open / `F2`=rename (see deviation note §4.2). |

Non-goals for this slice (upstream features explicitly **not** in scope):
toolbar customisation palette (`docs/toolbar.md` describes it; we keep the
fixed toolbar), watchers/live refresh (no `watch_dir` — refresh stays
manual/`F5`/after-operations), server/container/archive panes, tags,
git/cloud badges, drag-and-drop **out** of the app, `Recents`/`Duplicates`
virtual folders, native window tabs (ours are in-window pane tabs, §11),
allocated-size ("on disk") treemap mode (we show logical file size, which
upstream itself falls back to — TreemapLegendView `"file size"` string `[S]`).

---

## 2. View order, names, persistence keys

Canonical mode strings (JS): `"grid" | "list" | "columns" | "gallery" | "treemap"`.

- Toolbar segment order and `Mod+1..5` order: `grid, list, columns, gallery, treemap` `[S]` (FileCollection.swift:191 `ordered`). Titles: Icons / List / Columns / Gallery / Disk Usage.
- Existing `S.view` values `"list"/"grid"` and `localStorage["sf-view"]` stay valid; migrate: read legacy key once into defaults, write defaults under the new key, stop using the old key (Step 1).

Per-folder view settings `[D]` (browser-view-settings.md): view mode, sort
column/direction and icon size are remembered **per local folder**;
uncustomised folders use the defaults; changing the view updates the
default only for uncustomised folders. No `.DS_Store`. Implement §4.5.

---

## 3. Target architecture

### 3.1 The one rule everything hangs off

Upstream AGENTS.md, verbatim:

> Every view hands commands exactly its selection (List incl. open folders,
> Icons, Columns incl. deeper columns, Gallery, Disk Usage, results, both
> panes), and it stays the same items when the folder changes.

Translation into our code — a single contract, no exceptions:

```js
pane.selectedEntries()          // -> Entry[], in the view's underlying order
pane.select(paths, {scroll})    // per-view implementation (§5–§9)
pane.onSelectionChange()        // -> renderStatus, renderInspector, context-menu enables
```

- **Every** command call site must go through the active pane's
  `selectedEntries()`: `openEntry`/`openEntries`, `trashEntries`,
  `renameEntry`, Quick Look (`openQuickLook` seeds from the selection),
  Inspector, status-bar totals, context menus, `copy/moveToOtherPane`
  (§10.3), drag payloads (future). Today these read the global
  `selectedEntries()` (app.js:299) — after Step 0 they read
  `activePane().selectedEntries()`.
- Switching views: capture `const keep = pane.selectedEntries().map(e=>e.path)`
  **before** `pane.view` changes, then `pane.select(keep)` on the new view
  (upstream `applyMode`, BrowserViewController+Modes.swift:70–88 `[S]`).
  Paths not present in the new view are dropped by that view's `select`
  (Gallery additionally falls back so its selection is never empty, §8).
- Folder change (`navigate`): selection clears (current behaviour), except
  an explicit pending selection supplied by an operation completion
  (existing `refreshKeepingSelection`, app.js:828) — applied **after** the
  new listing lands (`navId` token check), never on a timer (upstream
  "selection waits for entries to be applied" `[S]`).
- Same-folder refresh: selection = intersection with still-present paths
  (so List expansion children, Columns deeper items etc. survive a reload
  exactly when their paths still exist).

### 3.2 Pane / Side / Window state model

```js
// One browser (upstream `Pane`, Window/Pane.swift). A pane owns everything
// that today lives in the global S plus per-view state.
function makePane(id, path) {
  return {
    id,                                   // "p1","p2",… stable for DOM keys
    path: path || "",                     // folder being shown (root for Columns)
    entries: [],                          // list_dir result for `path`
    rows: [],                             // computed flat rows (List) — see §5
    past: [], future: [],                 // destinations (paths), see PaneHistory
    loading: false, error: null, navId: 0,
    // view + ordering (per-folder overridable, §4.5)
    view: "list", sortKey: "name", sortDir: 1, iconSize: 128, nameTextSize: 13,
    includeHidden: false,
    filter: "", searchMode: "folder", searchResults: null, searchQuery: "",
    // selection — THE contract (§3.1). Semantics per view (§5–§9).
    selection: new Set(), anchor: null, lead: -1,   // lead = keyboard/click lead index or path key
    // List expansion
    expanded: new Set(), children: new Map(),      // path -> Entry[]
    sizes: new Map(),                   // path -> {bytes, complete} (dir_size cache)
    sizeState: new Map(),               // path -> "measuring"|"partial"|"unavailable"
    // Columns (§7)
    columns: [],                        // [{folder, entries, loaded, error, navId, scrollTop, selection:Set, anchor, lead}]
    activeColumn: 0, previewEntry: null, columnWidths: {},
    // Gallery (§8)
    galleryLead: 0,
    // Disk Usage (§9)
    disk: { token: 0, requested: false, pending: 0, awaiting: new Set() },
    // scroll memory per view
    scroll: { list: 0, grid: 0, galleryStrip: 0 },
    statusText: "",
    hostEl: null,                       // .pane-host element (when shown)
  };
}

// One side of the window (upstream `PaneSide`, Window/PaneSide.swift:4).
function makeSide(firstPane) {
  return { tabs: [firstPane], shown: 0,
           get pane() { return this.tabs[this.shown]; } };
}

// The window (upstream `sides: [PaneSide]` + focused `pane`).
const W = {
  sides: [makeSide(makePane(...)), makeSide(makePane(...))],  // side 1 may be hidden
  dual: false, activeSide: 0, splitRatio: 0.5,
  tabsInPanes: true,                    // sf-tabs-in-panes, default on
};
const activePane = () => W.sides[W.activeSide].pane;
const otherPane  = () => W.sides[1 - W.activeSide].pane;
```

Rules mirroring upstream (PaneSide / BrowserWindowController+Tabs `[S]`):

- `sides` always has 2 entries. `dual=false` hides side 1 but **keeps its
  tabs** (upstream HiddenSide); toggling dual back on restores it. Only on
  the very first run is side 1 created with one pane at the start folder.
- A side always has ≥1 tab; closing/moving the last tab of a side is refused.
- Focus keeper: the focused pane is always `sides[activeSide].pane`.
  Showing a tab in the unfocused side does **not** move focus; clicking a
  tab (`focusTab`) does.
- `destinations` are folder paths only in this slice (no search/recents
  destinations in history; search state is per-pane ephemeral, as today).
  History step semantics port `PaneHistory` exactly: `leave()` pushes
  current to `back` and clears `forward`; `step()` pops and pushes current
  the other way `[S]`.

**DOM strategy (keep it simple, upstream-shaped):** each side has one
`.pane-side` container; at most one pane's DOM is attached per side at a
time (upstream `PaneSideViewController.show` swaps hosts `[S]`). Hidden
tabs keep **state only** — their DOM is discarded and rebuilt from cached
`entries` on show (no refetch if `entries` loaded and `navId` unchanged;
scroll restored from `pane.scroll`). Dual pane therefore needs exactly two
live DOM hosts. Build them from `app.js` (`buildPaneHost(pane)`), keyed by
`dataset.paneId`; query views inside the host (`host.querySelector`), never
by global id. Static `#list-view/#grid-view` ids in index.html are replaced
by classes `.view-list/.view-grid/…` inside the host (§13 Step 0/1).

### 3.3 Renderer dispatch

Replace `renderAll()` with:

```js
function renderPane(pane) {            // one pane only
  const host = pane.hostEl; if (!host) return;
  host.dataset.view = pane.view;
  hideAllViewRoots(host);
  if (pane.error) { showStateIn(host, pane); }
  else if (!visibleEntries(pane).length && !pane.filter && !pane.searchResults)
    { showStateIn(host, pane, "empty"); }
  else RENDERERS[pane.view](pane, host);
  if (pane === activePane()) { updateChrome(); renderInspector(); }
  if (W.dual) renderPaneStatus(pane);  // per-pane footer (§10.1)
}
const RENDERERS = { list: renderList, grid: renderGrid,
                    columns: renderColumns, gallery: renderGallery,
                    treemap: renderTreemap };
```

`updateChrome()` (back/forward enabled, breadcrumb, fav star, search input
value, view segments, hidden-files pressed) always reads **the active
pane**; in dual mode the breadcrumb pill is hidden and each pane shows its
own header instead (§10.1, `dualPaneAddressBars=false` default matching
dual.png `[P]`).

`visibleEntries(pane)` = today's `baseEntries()` generalised: search-all
results, else folder-filtered `pane.entries`, **sorted** (except search
results keep incoming order until a sort column is chosen — upstream
`BrowserOrdering` rule `[S]`; our current `sortEntries(results)` is close
enough, keep). List additionally flattens expansion (`visibleRows(pane)`).

### 3.4 Async ownership (upstream: "one owner per async request; late results never win")

- Every pane load increments `pane.navId`; continuations check
  `token === pane.navId && pane.path === requestedPath` before applying
  (today's `S.navId` pattern, per-pane). Columns columns each have their
  own `navId`. Treemap sizes have `pane.disk.token`.
- Hiding a tab / closing it / navigating away calls
  `stopPaneWork(pane)`: bump `navId`+`disk.token`, cancel thumbnail tickets
  for that pane, pause nothing else (no watchers in this slice).
- Focus changes alone cancel **nothing**.

---

## 4. Shared machinery

### 4.1 Keyboard: view switching (`Mod+1..5`) and text/icon size (`Mod+=/+`, `Mod+-`)

`Mod` = `metaKey` on macOS, `ctrlKey` elsewhere (existing `IS_MAC`/`MOD`;
accept either flag on all platforms, as today). Handler order in the
existing document `keydown` (app.js:1058): modal-open guard → search/input
guard → **`Mod+1..5`, `Mod+=/+`, `Mod+-`** → Quick Look mode → per-view
handler of the active pane → type-to-jump.

| Keys | Action | Source |
| --- | --- | --- |
| `Mod+1` | Icons (grid) | `[S]` ordered[0] |
| `Mod+2` | List | `[S]` |
| `Mod+3` | Columns | `[S]` |
| `Mod+4` | Gallery | `[S]` |
| `Mod+5` | Disk Usage | `[S]` |
| `Mod+=` or `Mod+Shift+=` (`+`), `NumpadAdd` | **Bigger**: in grid `iconSize = clamp(round(iconSize×1.25), 32, 256)`; otherwise `nameTextSize + 1` clamp 11–20 | `[S]` Modes.swift:92–110, StrataCommand `biggerIcons "+"` + alias `"="` |
| `Mod+-`, `NumpadSubtract` | **Smaller**: grid `iconSize = clamp(round(iconSize/1.25), 32, 256)`; otherwise `nameTextSize − 1` clamp 11–20 | `[S]` |
| at bound | do nothing, do **not** save, brief toast ("Largest text size" / "Smallest text size") — upstream beeps `[S][E]` | |

Per-view effects of the two sizes:

- `nameTextSize` (default 13, range 11–20 `[S]` Prefs): List row height
  `listRowHeight()` and Columns `columnRowHeight()` (§5, §7); Grid label
  line-height and `labelWidth` scaling (§6). Gallery name (15 semibold) and
  treemap labels have **fixed** sizes upstream and ignore it `[S]` — `+/-`
  still steps the preference there (no visible change in that view).
- `iconSize` (range 32–256): only Grid consumes it `[S]`. **Default-on-
  first-run decision:** upstream code default is 64 `[S]` but every
  screenshot shows ≈128 `[P]` (DESIGN_SPEC §7, discrepancy #1). Ship
  **128** as our built-in default for screenshot parity; the slider/key
  range still follows the source formulas.
- Persistence: both are app-level prefs today; with §4.5 they become
  (per-folder record) → (global default). `nameTextSize` stays app-global
  (upstream: Appearance setting shared by all windows `[S]`; only the
  *folder* record carries mode/sort/icon size `[D]`).

`setViewMode(pane, mode, {remember=true, restore=false})` ports
`applyMode` (Modes.swift:57):

```js
function setViewMode(pane, mode, opts = {}) {
  if (!supportsMode(pane, mode)) return;              // search-results gating: §14
  const keep = pane.selectedEntries().map(e => e.path);   // §3.1
  pane.view = mode;
  if (opts.remember && !opts.restore) saveFolderViewPref(pane); // §4.5 rules
  if (mode === "treemap") startDiskUsage(pane);       // §9.3 (explicit request)
  if (pane._wasTreemap) stopDiskUsage(pane);          // cancel token, keep cache
  renderPane(pane);
  pane.select(keep, {scroll:false});                  // dropped paths filtered per view
  updateChromeSegments();
}
```

### 4.2 Other shared keys (`FileViewKey` contract `[S]`)

Every view routes unhandled keys to `paneHandleKey(pane, key)` — upstream's
`FileCollectionViewDelegate.fileView(_:handle:)`:

| Key | Shared behaviour |
| --- | --- |
| `Return`/`Enter` | Open the selection. **Deviation `[E]`:** upstream default is *rename* unless the `returnOpens` setting (or Disk Usage, or a filter is active) `[S]` Modes.swift:261–265. We keep our shipped behaviour — `Enter` opens, `F2`/context-menu renames (modal) — and do not add the setting in this slice. Columns: folders already open to the right, so Enter opens files only (§7). Treemap: Enter activates the single selected tile (§9). |
| `Space` (not repeat) | Quick Look for a single selection (existing). While QL open: `Space`/`Esc` close, `←/→` step (existing). |
| `Esc` | Close menu → clear type-filter/search (existing `clearSearch`) → (Treemap only) clear selection (§9). |
| `Tab` | Dual pane: focus other pane (§10). Single pane: fall through to browser focus behaviour. |
| printable (no Mod) | Type-to-jump within the active view's entries (existing typeBuffer, 800 ms) — in Columns root column it instead feeds the pane filter upstream `[S]`; we keep jump-to everywhere for this slice `[E]` (filtering is via the search box). Deeper Columns columns: type-select = same jump scoped to that column (§7). |
| `Backspace` | Existing behaviour (parent folder when not in a text field/button) — kept; upstream edits the type-filter `[S]`, we have no type-filter state to edit `[E]`. |

`Mod+J` (View Options `[D]`) is **Step 10 polish** (§13): a modal with the
folder's mode/sort/icon-size + **Use as Defaults** + **Reset** (removes only
that folder's record). Until then per-folder records (§4.5) are written by
toolbar/keyboard changes themselves.

### 4.3 Thumbnails (shared service, built before Columns/Gallery)

Port `FileThumbnails` (Views/FileThumbnails.swift) `[S]`:

- Buckets (px): `[32, 64, 128, 256, 512]`; request = smallest bucket
  `>= cssSize × devicePixelRatio` (cap 512). Consumers: List/Columns rows
  32, Grid `iconSize`, Gallery strip 64, Gallery/Columns preview 256 `[S]`.
- Cache key: `` `${path}|${modified_ms}|${size}|${bucketPx}` `` `[S]`;
  in-memory `Map` (LRU, cap ~400 entries, evict blob URLs), `pending: Map`
  coalescing concurrent requests for the same key, `failed: Set` (asked
  once, never again — upstream keeps QL "no thumbnail" keys `[S]`).
- Concurrency: max 4 generations in flight (upstream `ReadQueue(limit: 4)`);
  each caller gets a ticket; cancelling the last ticket for a key cancels
  the generation (JS: `AbortController`-equivalent token check).
- Eligibility `canThumbnail(e)`: `!e.is_dir && !e.is_symlink`, and **not**
  archive/disk-image/app-bundle/executable/alias by extension (upstream
  UTType conformance list `[S]` → our extension sets: `ARCHIVE_EXTS` +
  `exe,msi,dmg,iso,app,deb,rpm` etc.). Everything else is *asked*; failure
  → kind SVG icon.
- Phases:
  - **A (this slice, no new Rust):** generation = `<img src=convertFileSrc(path)>`
    with `loading="lazy"`, `decoding="async"`; onload also records image
    dimensions into `dimsCache` (§4.4 fallback). Same UX as today, but
    routed through the cache/queue and sized per bucket via CSS
    `object-fit: contain` — decode cost remains (documented deviation).
  - **B (optional follow-up):** Rust `thumbnail{path, max_px} -> Option<String>`
    returning a cached resized file path in the app-cache dir (needs an
    image crate — dependency decision at build time, not assumed). JS
    treats `null` as "icon". Do not block Steps 2–6 on B.

API: `thumbURL(entry, cssPx) -> Promise<string|null>`, `thumbInto(el, entry, cssPx, fallbackHTML)` (sets `el.innerHTML` placeholder first — icon, never blank), `cancelThumbsFor(pane)` on hide/navigate.

### 4.4 Rust `Entry` extensions (feeds Grid detail, Columns preview, Gallery detail)

Additive, serde-compatible fields in `fs_engine.rs::Entry` + `entry_for`
(std-only; no new crates):

| Field | Needed by | How computed |
| --- | --- | --- |
| `created_ms: Option<i128>` | Columns preview "Created" row `[P]` | `metadata.created()` → ms since epoch; `None` where unsupported |
| `child_count: Option<u64>` | Grid folder detail `1 item` / `N items` `[P]` | Dirs only. In `list_dir`: count `read_dir` children applying the same hidden-filter as the listing; read error → `None`. `entry_for` alone leaves `None` (documented). |
| `width: Option<u32>, height: Option<u32>` | Grid image detail `1600 × 1000` `[P]`, Columns preview "Dimensions" `[P]` | Std-only header parse for PNG (IHDR), GIF (logical screen), BMP (DIB header), JPEG (SOFn marker scan). ~60 lines; non-images → `None`. Unit tests with minimal crafted headers in `fs_engine.rs` tests. |
| `added_ms` | Columns preview "Added" row (macOS only upstream) | Always `None` in this slice (no portable birth-vs-added distinction); row simply omitted (§7). Listed so the field doesn't surprise later. |

JS fallbacks while rows are offscreen: `<img>.naturalWidth/Height` onload
fills `dimsCache[path]`; `entryDims(e)` = `e.width ?? dimsCache…`. Folder
detail while `child_count == null` → show nothing (not `—`; upstream shows
`…` while measuring `[S]` — we use `…` for treemap-pending folders only).

### 4.5 Per-folder view settings + defaults (`localStorage`)

```js
LS_FOLDER_VIEWS = "sf-folder-views-v1"   // { [path]: {mode, sortKey, sortDir, iconSize} }
LS_VIEW_DEFAULTS = "sf-view-defaults-v1" // {mode, sortKey, sortDir, iconSize, nameTextSize}
```

- On `navigatePane` landing (not on request — upstream waits for the actual
  resolved folder `[D]`): record = `LS_FOLDER_VIEWS[path]`; if present,
  apply mode/sort/iconSize with `remember:false` (restoring must not rewrite
  the record); else apply defaults.
- `setViewMode`/sort-header click/icon-size change with `remember:true`:
  if the folder **has** a record → update record; else → update **defaults**
  (so all uncustomised folders move together `[D]`).
- Invalid record (unknown mode, non-finite iconSize) → fall back to
  defaults **without rewriting** the record `[D]`.
- Search-all results / filter: never write folder records (Folder controls
  disabled there upstream `[D]`); our search input changes don't call
  `saveFolderViewPref`.
- `Use as Defaults` (Step 10): copy current pane choices into defaults.
  `Reset`: delete only this folder's record, re-apply defaults.

---

## 5. List view (existing, corrected)

### 5.1 Metrics

| Item | Value | Tag |
| --- | --- | --- |
| Row height | `[22,26,32][density] + ceil(nameTextSize − 13)` → **26** at defaults. Density pref doesn't exist yet → regular only `[E]`; formula kept so a density setting slots in. `listRowHeight(pane)` replaces const `ROW_H=28`. | `[S]` FileCollection.swift:469 |
| Header row | 26 high, hairlines/separators `#E6E6E6` 1px; column separators at Date/Size/Kind boundaries | `[P]` DESIGN §6 |
| Columns (wide) | `Name minmax(170px,1fr) · Date 120 · Size 94 (right) · Kind 94` — replace current `168/112/124` template at ≥1060px; existing breakpoints (hide Kind ≤1060, hide Date ≤780) kept | `[P]` DESIGN §6 / `[E]` breakpoints |
| Selection | Full-row pill radius 6, right inset 10 (`margin-right:10px` on absolutely-positioned row), focused `#2962D9`/theme `--selection` white text; unfocused pane `--selection-unfocused` (§10.1) | `[P]` DESIGN §6 |
| Folder icon | 16.5×13 box (CSS `22px` cell today is fine `[E]`), chevron zone 18px before icon, rows indent `depth×18px` (existing) | `[P]` |
| Fonts | Name `var(--name-size)`, secondary columns 11–12.5 grey; Size tabular-nums (existing) | `[S][P]` |

### 5.2 Behaviour

- **Expansion (List only):** existing `toggleExpand` machinery, per-pane
  (`pane.expanded`, `pane.children`), token-guarded `list_dir` per folder,
  cleared on navigate and on hidden-files toggle. Chevron click stops
  propagation (existing). No expansion in search/filter mode (existing).
  `visibleRows(pane)` flattens expanded children under their parent with
  `depth` — **selection includes expanded children** ("List incl. open
  folders" `[S]`): `selectedEntries()` resolves paths via `findEntry`
  across `entries` + all `children` maps (existing `findEntry`, per-pane).
- Virtualisation: existing pattern verbatim — spacer `height = rows × rowH`,
  render window `scrollTop/rowH ± 5` overscan, rows absolutely positioned
  `top = i*rowH`. Recompute on `nameTextSize` change. Scroll handler bound
  per host (passive), updates `pane.scroll.list`.
- Folder sizes: existing background `dir_size` workers (maxEntries 25000)
  fill the Size column; `—` while pending (existing). In List this is the
  "known sizes" behaviour; treemap walks are separate (§9.3).
- Thumbnails: rows use `thumbURL(e, 32)` (§4.3A); non-images/failures → `svgKind`.

### 5.3 Selection & keyboard

- Click: plain = only; `Mod` = toggle (anchor := clicked); `Shift` =
  range anchor→clicked over flattened rows (existing `handleRowClick`,
  per-pane). Checkbox-less.
- Arrows: `↑/↓` ±1 row; `Shift+↑/↓` extend from anchor; `Home/End`
  first/last; `PageUp/PageDown` ± visible page `[E]` (upstream outline
  behaviour, not separately verified). `→` on collapsed folder expands, on
  expanded folder moves to first child; `←` collapses / moves to parent row
  `[E]` — new, small, and matches Finder/outline expectations.
- `Enter` open, `Space` Quick Look, `F2` rename, type-to-jump (existing).
- `select(paths)`: set ∩ known paths; `lead` = index of first found;
  scroll only if `{scroll:true}`.

**CSS targets:** `.list-head/.frow` get `height` from JS (`rowH`), template
columns per table; `.frow.selected` radius/inset; `.pane-host.inactive
.frow.selected` unfocused colours. No new classes beyond `.pane-host` scoping.

---

## 6. Icons (grid) view — rewrite to `GridMetrics`

### 6.1 Metrics (port `GridLayout.swift`/`GridMetrics` literally `[S]`)

```js
function gridMetrics(pane) {
  const iconSize = clamp(Math.round(pane.iconSize) || 128, 32, 256);
  const iconPad  = clamp(Math.round(iconSize * 0.07), 3, 10);
  const lineHeight = Math.ceil(pane.nameTextSize * 1.25) + 1;   // ≈ AppKit ascender… [E] mapping
  const detailHeight = Math.ceil(11 * 1.25) + 2;                // 11pt detail font
  const twoShortWords = Math.round(94 * Math.max(1, pane.nameTextSize / 16));
  const labelWidth = Math.max(iconSize + 34, twoShortWords);
  return { iconSize, iconPad, iconBox: iconSize + 2*iconPad, lineHeight, detailHeight,
           labelWidth, minCell: labelWidth + 16,
           itemHeight: 6 + (iconSize + 2*iconPad) + 4 + 2*lineHeight + 2 + detailHeight + 6 };
}
// layout in viewport width W (CSS px):
avail = max(W - 28, minCell);                 // insets L/R 14
cols  = max(1, floor(avail / minCell));
cellW = floor(avail / cols);
pitch = itemHeight + 2;                       // rowSpacing 2
insets: top 10, bottom 18
```

Sanity at defaults (`iconSize 128, name 13`): pad 9, box 146, label 162,
minCell 178 → 5 cols in the 950-wide screenshot content `[P]` (DESIGN §7
measured pitch 191 — within mock-up variance; source formulas win `[S]`).

### 6.2 Rendering (windowed — the 800 cap dies)

Absolute tiles inside a spacer (`height = insets + rows×pitch`):

- Visible band: rows intersecting `scrollTop..scrollTop+clientHeight`,
  overscan ±2 rows. Rebuild on scroll (passive) and on `ResizeObserver`
  width change (upstream invalidates layout only on width change `>0.5px` `[S]`).
- Tile: centred in cell (`left = 14 + slack/2 + col×cellW`, slack centred
  like `GridLayout.left` `[S]`); icon box `iconBox×iconBox` centred;
  image thumbs `object-fit: contain` radius 6 (aspect preserved `[P]`),
  non-images `svgKind(e, iconSize)`; name ≤2 lines centred
  (`-webkit-line-clamp:2`, existing), detail 11px grey centred:
  folders `child_count` → `1 item`/`N items` (or `…` if null while folder
  unmeasured — §4.4), images `W × H`, other files: nothing (upstream shows
  size only via item-info setting `[E]` — omit).
- Selected: icon-box bg `#DCDDDC` (theme: `color-mix(--text 14%)`) around the
  icon box; **name becomes a blue pill** (`--selection`, white text,
  radius 5, height ≈18) `[P]` DESIGN §7; detail stays grey. Unfocused pane:
  name pill `--selection-unfocused`, dark text (§10.1). Multi-select bg for
  non-focused… all selected tiles get the treatment (upstream GridItem `[S]`).

### 6.3 Selection & keyboard

- Multi-select, **empty allowed**. Plain click only; `Mod` toggle (anchor
  :=); `Shift` click = linear range anchor→clicked in entry order.
  Clicking empty tile area clears (upstream context-menu path `[S]`; plain
  click on background clears too `[E]`).
- Arrows (`move` in GridViewController.swift:342 `[S]`, ported):
  `←/→` ±1; `↑/↓` vertical neighbour = same column ±1 row via layout math
  (`row = floor(i/cols)±1`, clamp into last row's end — short last row
  clamps to the final item, per `verticalNeighbor`); `Home/End` first/last.
  `Shift` extends range from anchor. Lead item scrolls into view
  (`ensureGridVisible`: minimal scroll so tile band is visible).
- `Enter` opens selection (all selected; `openEntries` loops `open_path`
  for files, navigates for a single folder — multiple folders: open each
  in the OS `[E]`), double-click same, `Space` QL, type-to-jump.
- `Mod+=/-`: icon size ± (§4.1), persisted via §4.5.
- **Expansion:** none. Folder double-click navigates (existing `openEntry`).

**CSS targets:** replace `.grid-inner/.grow` block: `.grid-spacer{position:relative}`,
`.gtile{position:absolute; display:flex; column; align-items:center; text-align:center}`,
`.gtile .gicon-box`, `.gtile.selected .gname{background:var(--selection);color:#fff;border-radius:5px}`,
`.gdetail{color:var(--secondary);font-size:11px}`. Keep `.grid-note`? Remove
with the cap.

---

## 7. Columns view

Layout `[P]` (columns.png) + `[S]` (`ColumnBrowserViewController`, defaults
`defaultColumnWidth=230`, `previewColumnWidth=290`, min 140, max manual 640):

- Horizontal strip (`overflow-x:auto`, no vertical scrollbar on the strip),
  each column `flex:0 0 auto` width **230px** default, 1px separator
  `#E6E6E6`. Column resizes (drag right-edge 5px divider; double-click
  divider = fit-to-names upstream `[S]`) — **Phase 2 within this step**:
  fixed `columnWidths[depth]` from state, drag handling optional stretch;
  min 140 / max 640 clamp either way `[E]`.
- Row height `columnRowHeight(pane) = [20,24,30][density] + ceil(nameTextSize−13)`
  → **24** at defaults `[S]`. Rows: 16px icon/thumb (bucket 32), name
  truncated tail, folder chevron `›` at right (~14 from edge `[P]`).
  Virtualised per column exactly like List (§5.2 window math, overscan 5).
- Selection pill: inset ≈11 left / 10 right within column, radius 5.
  **Focused (active) column:** `--selection` blue/white. **Other columns:**
  `--selection-unfocused` (`#E0E0E0` light `[P]`) black text. This is the
  visual signature of the active-column rule below.

### 7.1 State & the deeper-column selection rule (the critical semantics)

```js
pane.columns = [ { folder, entries, loaded, error, navId, scrollTop,
                   selection:Set<path>, anchor, lead } ]  // depth 0 = root
pane.activeColumn = 0;
```

Upstream (`ColumnBrowserViewController.selectionChanged` `[S]`), ported
exactly — walk through columns.png to sanity-check:

1. **The pane's selection is the active column's selection, only.**
   `selectedEntries = columns[activeColumn].selection` resolved to entries.
   In the screenshot: focus is in column 3 (`Alpine Morning.jpg` blue);
   columns 1–2 show `Selects` / `Autumn Campaign` grey-selected but Trash,
   Rename, Copy etc. act **only on `Alpine Morning.jpg`**.
2. Clicking/focusing a column makes it active (`paneBecameActive`) even
   when its selection doesn't change → its (grey) selection becomes *the*
   selection, reported upward. Earlier columns keep their visual selection
   but stop being the command selection.
3. When the active column's selection changes:
   - exactly **1 folder** → truncate columns after it; append a new column
     loaded with that folder (async `list_dir`, generation-guarded);
     preview removed. If the next column already shows that folder, keep
     it (and anything deeper that is still valid) — upstream checks
     `panes[index+1].folder == entry.url` `[S]`.
   - exactly **1 file** → truncate after it; show the preview pane (§7.2).
   - **0 or ≥2** → truncate after it; no preview; selection may be empty/multi.
4. Root column (depth 0) is fed the pane's sorted/filtered `entries`
   (browser order `[S]`); deeper columns load themselves with the same
   sort comparator (`sortEntries`) and `includeHidden`, **unfiltered**
   (type-select jump instead of filter — upstream `[S]`; our typeBuffer
   scoped to the active column, §4.2).
5. Location (breadcrumb/status/header): chain of single-folder selections
   from the root to the active column's folder — i.e.
   `location = (active column has exactly 1 selected folder) ? that.url
   : activeColumn.folder`, reported via `onLocationChange` upstream `[S]`.
   Screenshot breadcrumb `… › Selects › Autumn Campaign` while focus sits
   in Autumn Campaign's contents. Single-pane breadcrumb + dual pane
   headers use this location, **not** `pane.path`.
6. Creation target: New Folder/File, paste, background-drop go into the
   **active column's folder** (upstream `targetDirectory` `[S]`), and the
   created item is selected in that column after its reload lands.
   `newItem()`/`refreshKeepingSelection()` become column-aware (§13 Step 4).
7. Double-click: folder = no-op beyond selection (already open to the
   right `[S]` `open(from:)` filters files); file = open. `Enter` same.
8. `←`: deselect-all in current column, drop columns after the previous
   one, activate previous column (its selection resurfaces) `[S]`
   `moveLeft`. `→`: activate next column; if it has no selection, select
   its first entry once loaded (`focusWhenLoaded`) `[S]`. If next column
   still loading, `→` queues focus for when it lands.
9. `select(paths)` from outside (view switch back, op completion):
   - all paths' parent == an already-open deeper column's folder → select
     there, activate that column `[S]`;
   - single path whose parent is not the root and not open → **reveal**:
     walk the ancestor chain root→target (`splitPath`), opening/selecting
     each column in turn (async chain with `pendingReveal`, token-guarded)
     `[S]`;
   - else select in root column.
10. Empty/error columns: spinner while `!loaded`, centred message if the
    folder can't be read (per-column error, root keeps the pane error
    state) `[S]` ColumnPane. Column scroll positions persist in column
    state across selection changes.

`pane.select`/`selectedEntries` dispatch on `pane.view === "columns"` to
the column implementations; all other views ignore `pane.columns`.

### 7.2 Preview pane (last "column" when a single file is selected)

Width `max(290, remainingStripWidth)` (`previewColumnWidth=290` `[S]`;
screenshot remainder 291 `[P]`), 1px separator before it. Contents
(`ColumnPreviewPane` `[S]`, screenshot `[P]`):

- Image side `clamp(paneWidth − 56, 96, 260)`, height = side ×
  `clamp(aspect, 0.45, 1)`; thumb bucket 256 (§4.3), icon fallback
  immediately (`thumbInto` placeholder = kind icon). Reuse
  `previewContent(entry, true)` for media/pdf/text? Upstream shows a
  *thumbnail/icon*, not a live player, in this pane `[S]` — images +
  icon only; text/pdf/video fall back to the big kind icon `[E-col]`…
  decision: images get the 256 thumb, everything else the SVG icon at
  `side` size. (Live previews remain Quick Look's job.)
- Name: 13 semibold centred, ≤3 lines, middle-truncate.
- Subtitle: 11 grey centred — `` `${kindLabel} · ${formatSize(size)}` `` (files).
- Hairline, then metadata rows every ~19px: labels right-aligned grey in a
  `max(40, 0.4×(w−36))` column, values left black: **Created**
  (`created_ms`, §4.4), **Modified** (`modified_ms`), **Added** (omit —
  always null §4.4), **Dimensions** (images, `…` until known).
  Folders selected singly open a column instead — no preview pane for them.
- Preview updates only on single-file selection in the active column;
  stale `show()` calls token-guarded by entry path.

---

## 8. Gallery view

Layout `[P]` (gallery.png) + `[S]` (`GalleryViewController`):

- Preview box: insets top 16, sides 24; content = `previewContent(entry,
  true)` (existing media/pdf/text renderers) with the kind icon centred
  (≤256px box, ≤80% width / ≤90% height) as instant fallback while the
  real preview loads. Folders/apps: icon only (upstream QL is not invoked
  for folders `[S]`).
- Name: **15 semibold centred** (fixed — ignores `nameTextSize` `[S]`),
  top gap 10. Detail: 11 grey centred — `` `${kind} · ${size} · ${longDate}` ``
  (size omitted for folders) `[S]`.
- Separator hairline, then filmstrip height `76 + 16 + 12 (+12 legacy
  scroller → treat as +0 with overlay scrollbars `[E]`)` ≈ **104**.
  Tiles 76×76, thumbnail 64 centred (6 inset `[S]`), inter-item 6,
  strip insets 8/12. Selected tile: `--selection` fill radius ≈10 `[P]`;
  unselected: plain (folder icon / thumb with subtle shadow).

### 8.1 Selection — never empty, one lead

`allowsEmptySelection = false` upstream `[S]` — port as an invariant:

- `setEntries`: keep selection ∩ present; if empty and entries exist →
  select first entry; `lead` = previous lead's new index if still present
  else first selected. (Refresh while arrowing must not jump the preview.)
- `select(paths)`: unknown paths ignored; if result empty → select
  current `lead` (clamped) or index 0. **The preview always shows the
  lead item**, which may differ from the full selection when multi-selected.
- Click: plain → only + lead:=clicked; `Mod` toggle — refusing to empty
  the selection (toggling the sole selected item is a no-op `[E]` guarding
  the invariant); `Shift` → range anchor..clicked, lead:=clicked.
- Commands hand over **all** selected (multi allowed); preview/lead is
  only a display concept. `Enter`/double-click opens the whole selection
  (`openEntries`); Quick Look steps from the lead through `visibleEntries`
  order (reuse existing QL stepping on pane rows).
- Keys: `←/→` and `↑/↓` step lead ±1 (`Home/End` first/last);
  `Shift+arrow` extends anchor..lead `[S]` `move(by:extend:)`;
  strip scrolls minimally to keep lead visible (scroll-left = lead tile
  left − 24 inset `[S]`). Arrow-key repeat must **not** re-render the big
  preview per step: schedule after 120 ms settle (upstream
  `schedulePreview` delay `[S]`), icon/thumb placeholder instantly.
- Strip virtualisation: horizontal window over pitch `76+6=82`, spacer
  width `count×82 + 24`, overscan ±5 tiles, rebuilt on `scrollLeft`
  (passive) — same pattern as List with axis swapped. `scrollToItem`
  after keyboard moves.
- Expansion: none. Double-click tile opens selection; double-click preview
  opens lead entry `[E]`.

**CSS targets:** `.gallery-root{display:flex;flex-direction:column}`,
`.gallery-preview{flex:1;min-height:0;margin:16px 24px 0; display:grid;place-items:center}`,
`.gallery-name/.gallery-detail` centred, `.gallery-strip{height:104px;overflow-x:auto;border-top:1px solid var(--border)}`,
`.gtile76{position:absolute;width:76px;height:76px}` selected bg.

---

## 9. Disk Usage (treemap) view

Screenshot (`disk-usage.png` `[P]`) + `[S]` (`Treemap.swift`,
`TreemapViewController.swift`). This is the only view whose data is not
`list_dir` alone: it needs **child sizes**, arriving asynchronously.

### 9.1 Layout algorithm — squarified treemap (port `Treemap.tiles`/`squarify` `[S]`)

Inputs: items `[{key:path, name, bytes:number|null, isFolder, group, incomplete:bool, unavailable:bool}]`,
rect = container minus 8px padding on all sides (`mapRect` inset 8 `[S]`),
constants `minArea = 34×26 = 884`, `maxTiles = 300`, **gap 2px** (each
frame drawn inset by 1px on every side `[S]`; screenshot white runs 2px `[P]`).

```js
// --- pure functions, unit-testable, no DOM (§13 Step 6 tests) ---
function treemapTiles(items, rect) {
  const measured = items.filter(i => (i.bytes ?? 0) > 0)
                        .sort((a,b) => b.bytes - a.bytes);     // largest first
  const total = measured.reduce((s,i) => s + i.bytes, 0);
  const W = rect.width, H = rect.height;
  if (!total || !isFinite(W) || !isFinite(H) || W <= 4 || H <= 4) return [];
  const area = W * H;
  let kept = [], otherBytes = 0, otherCount = 0;
  for (const it of measured) {
    const share = it.bytes / total * area;
    if (kept.length < 299 && share >= 884) kept.push(it);
    else { otherBytes += it.bytes; otherCount++; }
  }
  if (otherCount === 1 && kept.length < measured.length) {     // lone small item
    kept.push(measured[kept.length]); otherCount = 0; otherBytes = 0;
  }
  const tiles = kept.map(it => ({ key: it.key, item: it, bytes: it.bytes, otherCount: 0 }));
  if (otherCount > 0) {
    const other = { key: "\u0000other", item: null, bytes: otherBytes, otherCount };
    const at = tiles.findIndex(t => t.bytes < otherBytes);
    tiles.splice(at < 0 ? tiles.length : at, 0, other);        // keep desc order
  }
  const frames = squarify(tiles.map(t => t.bytes), rect);
  tiles.forEach((t,i) => t.frame = frames[i]);
  return tiles;
}

function squarify(values, rect) {          // values > 0, desc; Bruls–Huizing–van Wijk
  if (!values.length) return [];
  const total = values.reduce((a,b) => a+b, 0);
  const scale = (rect.width * rect.height) / total;
  const areas = values.map(v => v * scale);        // nil-guard: non-finite/<=0 -> all zero frames
  const out = new Array(values.length);
  let rem = {...rect}, i = 0;
  const worst = (sum, lo, hi, side) =>
    Math.max(side*side*hi/(sum*sum), (sum*sum)/(side*side*lo));
  while (i < areas.length) {
    if (rem.width <= 0 || rem.height <= 0) {       // pin the rest to the corner
      for (let k = i; k < areas.length; k++) out[k] = {x:rem.x, y:rem.y, width:0, height:0};
      break;
    }
    const side = Math.min(rem.width, rem.height);
    let sum = areas[i], lo = areas[i], hi = areas[i], cur = worst(sum, lo, hi, side), j = i + 1;
    while (j < areas.length) {                     // rowEnd: extend while worst-aspect doesn't worsen
      const a = areas[j], cand = worst(sum + a, Math.min(lo,a), Math.max(hi,a), side);
      if (cand > cur) break;
      sum += a; lo = Math.min(lo,a); hi = Math.max(hi,a); cur = cand; j++;
    }
    const isLast = j >= areas.length;
    if (rem.width >= rem.height) {                 // column along left edge
      const w = isLast ? rem.width : Math.min(rem.width, sum / rem.height);
      let y = rem.y;
      for (let k = i; k < j; k++) {
        const h = (k === j-1) ? Math.max(0, rem.y + rem.height - y)
                              : Math.min(Math.max(0, rem.y + rem.height - y), areas[k] / w || 0);
        out[k] = {x: rem.x, y, width: w, height: h}; y += h;
      }
      rem = {x: rem.x + w, y: rem.y, width: Math.max(0, rem.width - w), height: rem.height};
    } else {                                       // row along top edge (mirror)
      const h = isLast ? rem.height : Math.min(rem.height, sum / rem.width);
      let x = rem.x;
      for (let k = i; k < j; k++) {
        const w = (k === j-1) ? Math.max(0, rem.x + rem.width - x)
                              : Math.min(Math.max(0, rem.x + rem.width - x), areas[k] / h || 0);
        out[k] = {x, y: rem.y, width: w, height: h}; x += w;
      }
      rem = {x: rem.x, y: rem.y + h, width: rem.width, height: Math.max(0, rem.height - h)};
    }
    i = j;
  }
  return out;
}
```

Rendering: one absolutely-positioned `<div class="tm-tile">` per tile
(≤300 — no virtualisation needed), `left/top/width/height` from
`frame` inset by 1, `border-radius: min(6, min(w,h)/3)`, `overflow:hidden`.
Relayout on: container resize (`ResizeObserver`, immediate, no animation
upstream `[S]`), item set change, size arrival batch (coalesced §9.3).
(The 0.32 s frame-lerp animation upstream `[S]` is a stretch goal — DOM
tiles can `transition: all .32s` only if entering/leaving tiles are
handled; ship instant layout first `[E]`.)

### 9.2 Tile painting: colours, labels, states

Port `drawTile`/`drawLabels` `[S]` (screenshot `[P]`):

- **Group colour:** folders get a *per-folder shade* hashed from the path
  (FNV-1a over UTF-8, `1469598103934665603 × 1099511628211`, pick from
  `[(.585,.78),(.62,.62),(.55,.70),(.66,.55),(.60,.48),(.53,.60),(.635,.72)]`
  HSL, brightness .85 light / .95 dark) so neighbours differ but a folder
  keeps its colour between visits `[S]`. JS: `folderShade(path)` → `hsl()`.
  Non-folders use the `FileKindGroup` colour `[S]` (Model/FileKindGroup.swift:
  folders, images, video, audio, code, archives, documents, pdfs→documents
  for the map, apps, other). Our `category(e)` (app.js:108) extends to:

  | group | match (extension, after folder check) |
  | --- | --- |
  | folders | `is_dir` |
  | images | `IMAGE_EXTS` |
  | video | `VIDEO_EXTS` |
  | audio | `AUDIO_EXTS` |
  | code | source/script exts in existing `TEXT_EXTS` minus prose + `json,xml,yaml,yml,html,htm` `[S]` |
  | archives | `ARCHIVE_EXTS` + `iso,dmg` |
  | documents | `pdf` (merged), `md,txt,log,doc*,xls*,ppt*,rtf,epub,csv` |
  | apps | `exe,msi,app,deb,rpm,pkg` |
  | other | everything else (incl. the "Other" aggregate tile) |

  Fill: solid white base, then group colour at alpha — light: 0.22
  (folder +0.06, other-tile 0.20), dark: 0.36 (folder +0.06, other 0.26);
  hover +0.12; selected +0.14 `[S]` → CSS `color-mix(in srgb, COLOR X%, white)`.
  Edge: 1px group colour alpha .42/.5. Screenshot pale tints (`#DBEFF6`
  folders, `#C6C9EF` selected `[P]`) are this formula photographed `[E]`.
- **Selected:** 2.5px ring inset 1.25px — `var(--selection)` when the pane
  is focused, `--selection-unfocused` grey when not `[S]` (emphasised check).
- **Labels:** inset `w>120&&h>60 ? 8 : 5` (top inset −1); skip entirely if
  content `<40×13` (tooltip carries it `[E]`). `large = w>=150 && h>=64`.
  Name 13 semibold (large) / 11 semibold-folder·medium-file; icon (kind
  SVG or folder) 18/14px before the name — folders always when `w>=90`,
  files only when large `[S]`; name middle-truncated, drawn only if it
  fits or ≥56px remains. Detail line (monospace digits, 12/10.5):
  `` `${bytes}${incomplete?"+":""}` `` and, **only when large**, append
  `` ` · ${pct}` `` where `pct` formats with 1 decimal if share <10% else
  0 decimals (`2,9%` / `49%` `[P]`, locale percent `[E]`). Numbers are
  never truncated: too wide → amount only; still too wide → no detail `[S]`.
- **Tooltip** (native `title` is acceptable `[E]`): name `\n` bytes[`+`]
  ` — X% of this folder` `\n` `Folder`|group title; Other tile:
  `N smaller items \n bytes — share` `[S]`.
- **Placeholder** when no tiles but items exist: pending → `Calculating sizes…`;
  unavailable → `Sizes unavailable`; else `Nothing here takes up space` `[S]`.

### 9.3 Compute model (async sizes, partial states)

Port `DiskSizeMeasurement` + `TreemapViewController.updateFolderSize` `[S]`
onto our existing `dir_size` (cap = **250 000** entries here vs 25 000 for
List rows `[E]` — a treemap of a big folder is the explicit request):

```
per item state: { bytes:number|null,
                  status: "measured" | "partial" | "measuring" | "notRequested" | "unavailable" }
```

- Files/symlinks: `measured` immediately from `Entry.size` (symlink→dir
  counts as a file item; its `size` is the link's own length `[E]`, never
  walked — matches Rust no-follow rule). Symlink items are never drilled.
- Folders: on **entering** the treemap view (`requestedDiskUsage=true`
  upstream `[S]`) — *not* during ordinary browsing — every folder without a
  cached size becomes `measuring` and is queued to a 4-worker pool of
  `invoke("dir_size", {path, maxEntries:250000})` (reuse
  `startFolderSizes` workers, new token `pane.disk.token`). On arrival:
  `complete → measured`, `!complete → partial` (label `+`, legend `+`),
  error → `unavailable`. Items with `bytes==null` are **not drawn** until
  measured `[S]` — tiles pop in as sizes land.
- **Burst coalescing:** arrivals set `items[i].bytes`, then one relayout is
  scheduled 150 ms out (further arrivals during the window just update
  data) `[S]` — this is what prevents layout thrash on a 200-folder tree.
- Leaving the treemap (view switch / navigate / hide tab): `disk.token++`
  (in-flight results discarded), workers stop at next check; completed
  sizes stay in `pane.sizes` cache for re-entry (upstream keeps known sizes
  but stops disk-usage-asked walks `[S]`).
- Footer legend (30px, top hairline `[S]`): left — one entry per group
  present, sorted desc by bytes: 9×9 swatch (radius 2.5) + `Title bytes`;
  drop smallest from the right when narrow (CSS `overflow:hidden; flex-wrap:nowrap` `[E]`).
  Right — spinner while pending + `` `${n} visible items · ${formatSize(total)}${anyPartial?"+":""} file size` ``,
  prefixed `Measuring ${pending} folders… ` when pending `[S]`;
  `N sizes unavailable` appended when applicable. The window status bar
  (below the legend) keeps the standard `` `N items · M selected, size · …` ``.
- **Calculate Size button** (footer right, upstream `[S]`): shown only when
  some folders are `notRequested` — in our flow that is folders whose
  `dir_size` errored or was capped-outside… concretely: retry button
  appears when `unavailable` count > 0; click resets those to `measuring`
  and re-queues. (Upstream's Full-Disk-Access "unmeasured" case has no
  Windows/Linux analogue here `[E]`.)
- No Rust change needed for Phase A (existing `dir_size` suffices,
  §12). Optional Phase B: single-walk `children_sizes` command (one
  traversal accumulating per-child totals) if per-folder walks prove slow
  — noted, not scheduled.

### 9.4 Selection & keyboard

- Multi-select, empty allowed. **Other-tile** is never selectable/openable
  (clicking it plain-clears selection like empty space `[S]`).
- Mouse (port `mouseDown` `[S]`): plain click on unselected tile → only it;
  plain click inside a multi-selection → collapse to it; `Mod` toggles;
  `Shift` **adds** the clicked tile (no range — treemap tiles have no
  linear order `[S]`); plain click on empty/Other → clear. Double-click:
  folder tile → **drill** = `navigatePane` to that folder (history push —
  upstream `onDrill` navigates the browser, it does not zoom the map `[S]`);
  file → open. `Mod`+double-click folder → new tab (§11, `navigation.md` `[D]`).
- Context menu on tile: if tile unselected, select it first; empty → clear
  + background menu. Commands = `selectedEntries()` (§3.1) — treemap tiles
  resolve through `indexByKey` to the pane's entries `[S]`.
- Keyboard: arrows move to the **nearest tile by centre** in that direction
  — score `along + 2×across`, `along>1` required, from the lead tile
  (`moveSelection` `[S]`); no selection → first (largest) tile. Arrows set a
  **single** selection (Shift ignored upstream `[S]`). `Enter` activates if
  exactly one selected (drill/open), `Esc` clears selection, `Space` QL
  (single), type-to-jump by name `[E]` (filter jump via existing buffer,
  filtered items simply aren't in `items`).

**CSS targets:** `.treemap-root`, `.tm-map{position:relative;flex:1}`,
`.tm-tile{position:absolute;overflow:hidden}`, `.tm-legend{height:30px;border-top:1px solid var(--border);display:flex;…}`,
`.tm-tile.selected{box-shadow: inset 0 0 0 2.5px var(--selection)}` +
`.pane-host.inactive .tm-tile.selected{…var(--selection-unfocused)}`.

---

## 10. Dual pane

Screenshot (`dual.png` `[P]`): two independent panes (List `acme-web` |
Icons `Photos`), per-pane 30px headers (folder icon + name; **active pane
= right, marked by a 2px accent underline**), per-pane 26px status bars
(`10 items · 322,22 GB available` / `8 items · …`), window toolbar keeps
back/forward + view segments + dual toggle (filled ←→ icon when on) +
share + search + inspector. Upstream `PaneHostViewController`: header 30,
status 26 `[S]`.

### 10.1 Layout & activation

- `#panes` flex row; `body[data-dual="true"]` shows side 1 with
  `flex: 0 0 calc(splitRatio×100%)`, a 6px `.pane-splitter` (drag: pointer
  events, ratio clamp 0.25–0.75, persisted in session §11.3), side 0 flex 1.
  Inspector stays to the right of `#panes` (shared, follows active pane).
- Per-pane header (dual only): 30px, folder icon 14 + title 12 semibold
  (title = pane location name — Columns-aware §7.1 rule 5), 2px accent
  underline iff pane is active; click activates. The window breadcrumb
  pill is **hidden** in dual (`dualPaneAddressBars=false` `[E]` matching
  the screenshot; upstream also supports per-pane address bars — out of scope).
- Per-pane status (dual only): 26px, hairline top, centred 11px —
  `renderPaneStatus(pane)` = `N items[ · M selected, size]` (+ available
  space only if a future `volume_space` lands, §12 — omit now `[E]`).
  Window status bar hides in dual. Single-pane mode: headers/statuses
  hidden, window status bar shows active pane (today's behaviour).
- **Activation** (`activatePane(side)`, upstream `activate` `[S]`):
  set `W.activeSide`, cancel path editing (search input keeps its value —
  reload it from the newly active pane's filter/query), refresh all window
  chrome from the active pane, inspector from its selection, header
  underlines, save session (§11.3). Triggers: mousedown anywhere in a pane
  host (before view click handling), header click, tab-strip focus (§11),
  `Tab` key, mouse buttons 3/4 (§10.2), sidebar navigation (navigates the
  active pane — sidebar itself is window-level).
- **Unfocused selection:** `.pane-host.inactive` reThemes every view's
  selected colours to `--selection-unfocused` (define the var in
  `applyTheme`: theme `chrome` role if present else `#E0E0E0` light /
  `#3A3A3C` dark `[E]` from DESIGN_SPEC §4/§5) — List pill, Grid name pill,
  Columns focused-column pill, Treemap ring. Gallery strip selection in an
  inactive pane: same unfocused treatment `[E]`.

### 10.2 Focus & pointer navigation

- `Tab` (plain) in dual → other pane, focus its view root `[S]`
  (`FileViewKey.tab` → `focusOtherPane`).
- Mouse buttons 3/4 (`mousedown` `button===3||button===4` on a pane host):
  activate that pane + Back/Forward on **that** pane `[D]` navigation.md.
  preventDefault (WebView back-nav), never when a modal/input is active.
- Keyboard focus target per pane after activation: its view root gets
  `tabindex=0`/`.focus()` so arrows work (list scroll container today;
  add `tabIndex=0` to each view root; Columns: active column's list).

### 10.3 Copy / Move to Other Pane

Commands (context menu when dual + selection non-empty; also blank-area
menu): **Copy to Other Pane**, **Move to Other Pane** (upstream F5/F6-style
commander commands `[S]` `copyToOtherPane/moveToOtherPane`).

```js
async function transferToOtherPane(move) {
  const src = activePane(), dst = otherPane();
  const target = displayedDirectory(dst);          // §7.1 rule 5/6 aware; null in search
  const items = src.selectedEntries();
  if (!target || !items.length) return;
  if (isTrashPath(target)) return toast("…read-only…");   // route==refused [S]
  const token = dst.navId, at = target;
  const res = await invoke("copy_paths", {           // §12 Rust contract
    sources: items.map(e => e.path), dest: at, mode: move ? "move" : "copy" });
  // success path only (upstream rechecks revision + folder identity [S]):
  if (dst.navId === token && displayedDirectory(dst) === at && res.created.length) {
    await loadPane(dst); dst.select(res.created, {scroll:true}); renderPane(dst);
  }
  await loadPane(src);                               // move: items left; copy: harmless refresh
  src.select(intersect(src.selection, src.entries)); renderPane(src);
  if (res.errors.length) toast(res.errors.join("\n"), true);
}
```

Rust `copy_paths` contract (§12): validates **everything before changing
anything** (dest exists & is a dir & not a symlink; every source exists;
no source is an ancestor of dest or vice versa-nesting into itself;
**no name conflicts** at dest — v1 refuses the whole batch listing the
conflicting names, never overwrites, never partially copies `[E]` safe
default); dedupes nested sources (reuse `plan_trash` logic); copies
trees without following symlinks (recreate links); move = copy then
`trash_paths(sources)` in `lib.rs` (recoverable, not `remove_dir_all`).
Returns `{created: string[], errors: string[]}` (top-level dest paths, in
source order). Drag-between-panes (§14 stretch) reuses the same command.

### 10.4 Compare & Sync entry points

Toolbar button `Sync` is a *customisable* upstream item `[D]` toolbar.md —
we add a fixed dual-only button (next to dual toggle) **Compare with
Other Pane…**, plus the same item in pane blank-area context menus.
Enabled iff `paneFolders()` valid — port upstream guards `[S]`:

```js
function paneFolders() {
  if (!W.dual) return null;
  const L = folderDestination(side0.pane), R = folderDestination(side1.pane);
  if (!L || !R || isTrashPath(L) || isTrashPath(R)) return null;
  if (pathsNested(L, R)) return null;        // lexical; Rust rechecks [S]
  return { left: L, right: R };
}
```

Opens a modal (`modalShell`) backed by Rust `compare_folders` (§12):
summary line (`N differences · M identical`), rows
`path | kind (Only on the left / Newer on the right / Different, same date /
File vs. folder / Can't be compared) | left size·date | right size·date |
action select (Copy → / ← Copy / Trash right / Trash left / Skip)`.
Defaults from pure `defaultAction(kind, direction, mirror)` (port
FolderCompare `[S]`: both-ways copies newer/only-side across; one-way +
mirror trashes extras on the target side; `changed/kindsDiffer/unknown`
default Skip). Controls: direction menu (Both ways / Left→Right /
Right→Left), Mirror checkbox (one-way only, enables trash actions),
Compare-contents checkbox (re-run with hashing). **Sync** button disabled
unless `result.isComplete && ≥1 actionable row` `[S]`; executes
`syncPlan(diffs, actions, L, R)` (pure, ported `[S]`) as grouped
`copy_paths` batches + one `trash_paths`, then reloads both panes if their
folders are unchanged. A truncated comparison (> itemLimit) can be
reviewed but **cannot sync** `[S]`. This modal is the last dual-pane step
(§13 Step 9) — entry points above exist from Step 7 but may toast
"Compare arrives in the next step" until then `[E]`.

---

## 11. Tabs (per pane side)

Runtime model §3.2. UI (upstream `PaneTabStrip` `[S]`, screenshot states):

- Strip height **32px** `[E]` (upstream `PaneTabStrip.height`; not skimmed —
  flagged). Shown **iff any side has >1 tab**; in dual both strips show
  together so file lists stay level `[S]` (`showsTabStrips`).
- Tab item: 14px folder icon + title (pane location name, Columns-aware)
  + close `×` (hover or when active). Active tab: highlighted chip
  (`--chip` bg) + semibold. `+` button at the end: new tab in *that* side
  at the folder it currently shows `[S]`.
- Hit actions: click = `focusTab` (show + activate side); close btn =
  `closeTab`; right-click menu: New Tab / Close Tab / Close Other Tabs /
  Move Tab to Other Pane (dual only) `[S]`.

Operations (port `BrowserWindowController+Tabs` `[S]` one-to-one):

```js
openTabAt(side, path, {afterShown=true})  // new Pane, navigate(record:false), show+focus
focusTab(tab) / showTab(tab)              // showTab: no focus change unless its side is active
closeTab(tab)                             // refuse if side's only tab; neighbour = PaneTabOrder rule:
                                          //   show tab at same index (or previous at end); stopPaneWork(tab)
closeOtherTabs(tab); moveTab(tab, toSide, atIndex)  // other-side: refuse sole tab; insert, show, focus
reorderTab(tab, toIndex)                  // drag in strip — stretch; context-menu move covers v1 [E]
```

Shown-index bookkeeping on close/move/reorder follows
`PaneTabOrder.shownAfterClosing/shownAfterMoving` `[S]` — implement as
pure helpers and unit-reason them in Step 8 (the classic off-by-one:
closing a tab *before* the shown one decrements `shown`; closing the shown
tab picks its next sibling).

Mod+double-click `[D]`: with `tabsInPanes` on, `Mod`+double-click a folder
in any view opens it in a new tab *after the current tab in the clicked
pane*; first click selects as usual; guard: pane must be fully loaded
(stale-row protection — check `pane.loading`/`navId` at click time) `[S]`.
Files keep normal open behaviour. Wiring points: List/Grid row `dblclick`
handlers, Columns folder rows, Gallery strip tiles, Treemap folder tiles
(double-click already drills — `Mod` variant opens tab instead).

Keyboard: `Mod+T` new tab in active side at current folder `[E]` (upstream
⌘T exists via native tabs `[S]`), `Mod+W` close active tab (refused if
sole tab) `[E]`. No `Mod+1..9` tab jumping (numbers are views here).

### 11.3 Persistence (session + restore)

Upstream persists windows as workspaces/session in prefs
(`WindowSession`, `BrowserSession.snapshotPaneTabs` `[S]`) behind a
"reopen windows" setting. Ours, `localStorage`:

```js
LS_SESSION = "sf-session-v1"
// { v:1, dual, activeSide, splitRatio,
//   sides: [ { shown, tabs: [SavedPane] }, { shown, tabs: [SavedPane] } ] }
SavedPane = { path, mode, view?, sortKey, sortDir, iconSize,
              past: string[] (≤50), future: string[] (≤50) }
```

- Save: debounce 300 ms on navigate/view/sort/icon/tab ops/dual toggle/
  activation; also on `beforeunload`. Selection and scroll are **not**
  persisted `[E]` (upstream SavedNavigation carries history+destination,
  not selection `[S]`).
- Restore (init): parse defensively — unknown fields ignored, invalid
  paths dropped, each side guaranteed ≥1 tab (fallback: home/initial
  path), `shown` clamped, `activeSide` clamped to visible sides. Shown
  panes load immediately with `restore` semantics (§4.5: apply saved mode
  **without** rewriting folder records; history stacks restored, no visit
  counted). Background tabs are constructed but **not loaded** until first
  shown (lazy `loadPane` on `showTab` if `!pane.loadedOnce`) — the
  upstream deferred-destination idea, simplified `[E]`.
- Folder view records (§4.5) and the session are independent stores: a
  restored tab's saved mode wins for that tab's first folder only; later
  navigation re-reads folder records `[D]`.

---

## 12. Rust backend: command summary

Existing (unchanged): `list_dir`, `entry_info`, `dir_size`, `search_names`,
`create_dir`, `create_file`, `rename_path`, `trash_paths`, `open_path`,
`reveal_path`, `read_text`, `get_places`, `initial_path`
(`fs_engine.rs` pure functions + `lib.rs` thin `spawn_blocking` wrappers).

| Command | Signature (lib.rs) | Engine (`fs_engine.rs`) | Needed by |
| --- | --- | --- | --- |
| *(extend)* `Entry` fields | `created_ms, child_count, width, height: Option<_>` (§4.4) | `entry_for` (created, dims) + `list_dir` (child_count) | Grid detail, Columns preview |
| *(new)* `copy_paths` | `copy_paths(sources: Vec<String>, dest: String, mode: String) -> Result<CopyResult, String>` | `pub fn copy_paths(sources, dest, mode) -> Result<CopyResult,String>`; `CopyResult{created: Vec<String>, errors: Vec<String>}`; preflight-all-or-nothing, no overwrite (v1), no symlink follow, dest-not-inside-source; move = copy + trash in lib.rs. Tests: nested sources deduped, conflict refuses *before* any copy (assert dest untouched), copy-into-itself refused, symlink not followed. | §10.3 dual copy/move (also future drag) |
| *(new)* `compare_folders` | `compare_folders(left, right, include_hidden, contents) -> Result<CompareResult, String>` in `spawn_blocking` | Port `FolderCompare` `[S]`: scan both trees → `HashMap relKey→Item{is_dir,is_link,size,modified_ms,path}`; key lowercase iff either side case-insensitive (Windows: always; else exact `[E]`); diff kinds `onlyLeft/onlyRight` (topmost only — skip descendants of a missing folder), `leftNewer/rightNewer` (date diff > 2 s), `changed` (same date, size differs or content hash differs when `contents`), `kindsDiffer` (dir/link mismatch), `unknown` (unreadable). `item_limit = 300_000`, `date_tolerance_ms = 2000`; result `{differences:[{id,left_path,right_path,kind,left:{…}\|null,right:{…}\|null,note?}], identical, scanned, truncated}`. Top-level unreadable side → `failure` string. Tests: each kind, topmost-only, case-insensitive match, truncated flag, nested refusal. | §10.4 compare/sync modal |
| *(optional)* `children_sizes` | one-walk per-child totals | single traversal accumulating per top-level child — Phase B optimisation for §9.3 only. | treemap perf |
| *(optional)* `thumbnail` | resized-image cache path | needs image crate decision — Phase B (§4.3). Explicitly **not** in the critical path. | thumbs B |
| *(optional)* `volume_space` | `{total, available}` for status-bar "· X available" `[P]` | needs platform call/crate — omit until post-views polish `[E]`. | dual.png status text |

All new walk-heavy commands follow the existing pattern: pure function in
`fs_engine.rs` (unit-tested there, std-only) + `#[tauri::command]` wrapper
in `lib.rs` using `spawn_blocking` + registration in `invoke_handler!`.

---

## 13. Build order (step-by-step, each step shippable)

Verify after every step: `node --check ui/app.js`, `cargo test` in
`src-tauri` (engine steps), manual run `npm run dev` through the step's
checklist. Steps 0–1 are the refactor everything stands on — do not skip.

**Step 0 — Pane refactor, behaviour-identical.**
`makePane/makeSide/W/activePane()` (§3.2); move every `S.*` field into the
pane; `buildPaneHost()` constructs `.pane-host > .view-root` DOM per shown
pane (classes `.view-list/.view-grid/.state-view`, `data-pane-id`);
`renderAll → renderPane(pane)` + `RENDERERS` dispatch with only list/grid
implemented; all event handlers (content clicks, context menu, search,
toolbar, keyboard, inspector, QL, modals that touch files
`newItem/rename/trash/refreshKeepingSelection`) resolve through
`activePane()` and the pane's host element. Sidebar clicks navigate the
active pane. *Check:* today's full manual pass (list expand, grid click,
search folder/all, rename F2, trash, QL Space/step, inspector, themes,
hidden toggle) behaves exactly as before.

**Step 1 — View enum, toolbar, sizes, folder prefs.**
Five segment buttons in index.html (`data-mode`, order grid/list/columns/
gallery/treemap; enable/replace the disabled columns placeholder), `Mod+1..5`
remap, `setViewMode()` (§4.1) with selection carry-over, `Mod+=/-`
(icon-size ×1.25 in grid steps; `nameTextSize` ±1 elsewhere; Gallery/
treemap step the pref silently), CSS vars `--name-size` on host,
`listRowHeight()/columnRowHeight()` formulas (§5; wire List now, Columns
later), `LS_VIEW_DEFAULTS`/`LS_FOLDER_VIEWS` (§4.5) applied on navigate.
Columns/Gallery/Treemap segments render the empty-state placeholder until
their steps. *Check:* ⌘/Ctrl+1…5 switch grid↔list preserving selection;
`+` grows grid icons (32↔256 clamp), in list grows row/name; per-folder
record survives leave+return.

**Step 2 — Thumbnail service (§4.3A) + Entry extensions (§4.4, Rust).**
`thumbURL/thumbInto`, buckets, cache/pending/failed, concurrency 4;
wire into `cellIcon` (list) replacing raw `convertFileSrc` imgs. Rust:
`created_ms/child_count/width/height` + `fs_engine` tests (PNG/GIF/BMP/JPEG
headers, child_count hidden filtering, created on tmpfs).
*Check:* list folder counts/dates sane in devtools; broken-image fallback
unchanged; `cargo test` green.

**Step 3 — Grid rewrite (§6).**
`gridMetrics()`, windowed absolute tiles + `ResizeObserver`, vertical-
neighbour arrows, Shift-range, selection pill styling, folder/image
detail lines, `Mod+=/-` relayout. Delete the 800-cap. *Check:* 5 cols at
128 in a 950px pane; 10k-item folder scrolls; ↑/↓ moves by column incl.
short last row; view switch grid↔list keeps selection both ways.

**Step 4 — Columns (§7).**
Column state + strip scroll container, per-column `list_dir` loads with
tokens, `selectionChanged` truncation/preview rules, active-column-only
`selectedEntries`, `←/→` column movement, location chain for breadcrumb,
creation into active column (`newItem` column-aware), preview pane
(§7.2, Creation/Modified/Dimensions rows), `reveal()` deep-path select.
*Check:* reproduce columns.png walk — select `Selects` (grey) → drill to a
photo (blue) → Trash acts on the photo only; `←` resurfaces the parent
selection grey; New Folder lands in the active column.

**Step 5 — Gallery (§8).**
Preview box + debounced `previewContent`, name/detail, windowed strip,
never-empty selection with lead semantics, `←/→` stepping + strip scroll.
*Check:* empty folder → empty state (no crash); first item auto-selected;
arrowing 50 photos doesn't thrash decodes; multi-select preview follows
lead; Enter opens all selected.

**Step 6 — Disk Usage (§9).**
Pure `squarify()/treemapTiles()/folderShade()` ported first (hand-check
against a fixed 6-value case: areas sum to rect, desc order, Other-tile
folding at minArea/maxTiles), then DOM tiles/labels/legend/tooltip, then
the async size workers + 150 ms coalescing + partial/`+` states +
Calculate-retry. *Check:* a known tree matches `du`-style totals per tile;
huge folder (cap hit) shows `+`; leaving mid-measure cancels cleanly
(no late relayouts after navigating away).

**Step 7 — Dual pane (§10.1–10.3).**
Two side hosts + splitter, walk chrome per §10.1 (hidden breadcrumb pill,
per-pane headers/statuses), `activatePane` on mousedown/header/Tab,
unfocused-selection theming, mouse 3/4 navigation, Rust `copy_paths` +
context-menu Copy/Move to Other Pane with post-op selection in the target
pane. Compare entry points present but stubbed. *Check:* dual.png layout;
operations/save-session don't leak between panes (trash in left pane never
touches right's selection); copy refuses conflicts/nesting with dest
untouched.

**Step 8 — Tabs (§11).**
Strip UI + ops (`openTabAt/focusTab/closeTab/closeOtherTabs/moveTab`),
Mod+double-click folders → tab, `Mod+T/W`, session persist/restore
(§11.3) including per-tab mode/history. *Check:* close middle tab (shown
index math), move tab between sides in dual, restart app restores tabs/
dual/active side, bogus saved path falls back to Home for that tab only.

**Step 9 — Compare & Sync (§10.4).**
Rust `compare_folders` + tests; pure `defaultAction()/syncPlan()` in JS;
modal with direction/mirror/contents, sync executes via
`copy_paths`/`trash_paths`, reloads both panes. *Check:* each diff kind
renders; mirror-one-way trashes only extras on target; truncated result
disables Sync; sync into nested folder refused.

**Step 10 — View Options + polish.**
`Mod+J` modal (mode/sort/icon size; Use as Defaults; Reset — §4.5);
density setting only if wanted (formulas already parameterised);
`volume_space` status text if a no-new-dependency route exists;
treemap relayout animation (0.32 s) if time; tab drag-reorder.
*Check:* browser-view-settings.md scenarios (customise folder A, B follows
defaults, Reset A only).

---

## 14. Risks, deviations, open decisions

- **Enter = open, not rename** (§4.2): deliberate deviation from upstream's
  default (rename-on-Return behind `returnOpens` `[S]`). Revisit only with
  a settings toggle.
- **Icon-size default 128 vs upstream code 64** `[P]` vs `[S]` — DESIGN_SPEC
  discrepancy #1; screenshot parity chosen. One-line flip if Dom prefers
  upstream density.
- **Phase-A thumbnails decode originals** (§4.3): correct but heavy for
  huge photos in Grid; the Rust `thumbnail` command (Phase B) is the fix
  and is intentionally off the critical path.
- **Treemap uses logical sizes** (existing `dir_size`), labelled "file
  size" exactly as upstream's own fallback `[S]`; allocated ("on disk")
  sizes need a platform API — deferred with `volume_space`.
- **Search-results restrictions:** upstream limits which modes results
  support (`PaneResults.supports` `[S]`) and forbids folder-pref writes
  there `[D]`. This slice: all five views render over `visibleEntries`
  (results included), folder-pref writes suppressed while
  `searchMode==="all"` `[E]`. Tightening to upstream's per-mode support
  table is a follow-up once search semantics are revisited.
- **`formatSize` stays 1000-based** (existing) while DESIGN_SPEC examples
  are binary — consistency within our UI beats mock-up parity here; the
  treemap shares the formatter so its legend/status always agree `[E]`.
- **No watchers:** panes go stale until manual refresh/operation reload
  (existing app behaviour). Upstream watches folders before reading `[S]`;
  a Tauri-event watcher is a separate spec, not smuggled into this one.
- **Tab-strip height 32** and several `[E]` paddings are flagged inline;
  eyeball against a real upstream window when available and adjust the
  constants (they are single-point definitions in `styles.css`).
