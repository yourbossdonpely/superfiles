# Super Files by Dom Pelley — Phase 1 design spec

Concrete values for replicating the Strata Files look ("identical macOS-style
design on Windows/macOS/Linux", see `docs/PORTING_PLAN.md`) in a custom-drawn
cross-platform renderer. Phase 1 implements the window frame, sidebar,
toolbar/path bar, List and Icons (grid) views first; Columns, Gallery and
Disk Usage values are included where the screenshots show them.

## How to read the evidence tags

Every value carries one tag. Do not treat them as equally certain.

| Tag | Meaning |
| --- | --- |
| `[P]` | **Measured from pixels** in `upstream/strata-files/docs/screenshots/*.png` (scripted sampling, see method below). |
| `[D]` | **Read from upstream docs** (`themes.md`, `toolbar.md`, `navigation.md`, `browser-view-settings.md`). |
| `[S]` | **Read from upstream Swift source** in `upstream/strata-files/Sources/Strata/`, used only for constants the pictures/docs cannot show (ranges, formulas, shortcut maps). |
| `[E]` | **Estimated / inferred** — a sensible value the implementer must choose; flagged so it can be revisited. |

Method `[P]`: the five main screenshots are 2704×1784 px =
1352×892 pt at 2×. The window inside the black marketing canvas spans
x 112–2592 px, y 76–1636 px, i.e. **1240×780 pt exactly** `[P]`. All values
below are in CSS px = macOS pt at 1× (divide sampled px by 2). These are
marketing mock-up renders, not raw OS screenshots (flat sampled colours,
fictional "Acme Studio" data), so treat them as *design targets*; where the
upstream source constants differ, both are given and labelled.

---

## 1. Window frame

| Item | Value | Tag |
| --- | --- | --- |
| Screenshot window size | 1240 × 780 | `[P]` |
| Minimum window size | 760 × 420 | `[S]` |
| Outer corner radius | 24 (fit range 24–26 from corner arc) | `[P]` |
| Window background (behind floating cards) | `#F3F3F3` (samples `#F1F1F1`–`#F5F5F5`) | `[P]` |
| Drop shadow | soft, ~0 12px 40px rgba(0,0,0,.18) | `[E]` |

### Traffic lights (custom-drawn, identical on every OS)

| Item | Value | Tag |
| --- | --- | --- |
| Diameter | 14 | `[P]` (28 px bbox) |
| Centre pitch | 23 (gap between circles 9) | `[P]` |
| First (red) centre | 26 from window-left, 26 from window-top | `[P]` |
| Edge insets | 19 from left, 19 from top | `[P]` |
| Red fill | `#EC6765` | `[P]` centre sample |
| Yellow fill | `#F2CA44` | `[P]` |
| Green fill | `#65C466` | `[P]` |
| Inactive window | flat grey ≈`#D9D9D9` (one light sampled `#D1D1D1`) | `[P]/[E]` |
| Glyphs × / – / + | shown on hover only, ~8px dark glyph | `[E]` |

### Floating sidebar card

The sidebar is an inset rounded card, not a full-height pane `[P]`:

| Item | Value | Tag |
| --- | --- | --- |
| Card inset from window edges | 9 on left/top/bottom (±1) | `[P]` |
| Card right edge (screenshot) | 255 from window-left → card width 246 | `[P]` |
| Card corner radius | 20 | `[E]` |
| Card border | 1px rgba(0,0,0,.06) | `[E]` (edge gradient sampled) |
| Card shadow | soft shadow falling into the 255→266 gap | `[P]` (gradient sampled) |
| Sidebar split-item range | min 180, max 320 | `[S]` |
| Content viewport left edge | 266.5 (11.5 gap after card) | `[P]` |
| Content right inset | selection right edge 1229.5 → ~10 from window-right | `[P]` |
| Inspector (when open) range | 240–440 | `[S]` |

---

## 2. Toolbar / header

The header is a row of floating glass "pills" over a near-white glass band;
there is no solid toolbar bar `[P]`.

| Item | Value | Tag |
| --- | --- | --- |
| Pill centre-line | y=26 (aligned with traffic-light centres) | `[P]` |
| Pill height | ≈32 (top ≈9–10, bottom ≈41–42, shadow below to ≈56) | `[P]/[E]` |
| Pill radius | 16 (full pill) | `[E]` |
| Pill background | `#FFFFFF` on glass band `#FAFAFA`–`#FDFDFD` | `[P]` |
| Pill shadow | 0 1px 4px rgba(0,0,0,.08) | `[E]` |
| Toolbar zone height (pills + padding) | 52 | `[E]` from `[P]` pill metrics |
| List column-header row | y ≈53–79 (26 tall), hairline at y=79 | `[P]` |
| Content top (non-list views) | ≈83 | `[P]` |
| First list row top | ≈85 | `[P]` |

Layout left→right `[P]` (widths approximate where the pill blends into the
glass band): traffic lights → sidebar toggle, favourites (star) and filter
icons inside the sidebar-card header zone (star pill selected, bg
`#E0E0E0`) → back/forward pill (≈270–334, two chevrons) → path pill
(flexible, ≈45% of content width in the shots) → view segmented control
(≈856–1058, five ≈40px segments) → dual-pane + share group → search →
inspector toggle. Group gaps ≈12 `[E]`.

Segmented control: selected segment bg `#E4E4E4` `[P]`, unselected icons
`#4C4C4C` `[P]`, disabled chevron light grey `[P]`.

Toolbar customisation behaviour `[D]` (docs/toolbar.md): View ▸ Customize
Toolbar or native context menu; drag items in/out/reorder; optional items
include New Folder, New File, Move to Trash, Copy To, Move To, Sync,
Connect, Open in Terminal, Quick Look, Reload (only when added; disabled
in search/Recents/Duplicates), Hidden Files (label says Show/Hide, open-eye
icon while shown) and Command Palette. Default set is the restore point.

Path bar `[P]`: home icon, centred-chevron separators, ancestor segments
regular weight in `#4C4C4C`, current folder semibold in primary text; the
pill truncates from the left on overflow `[E]`.

Status bar `[P]`: centred, 11px, `#808080`, no visible separator line in
the shots; text patterns are
`10 items · 1 selected, 1,65 GB · 322,2 GB available` (list) and
`8 items · 1 selected, 425 KB · 322,2 GB available` (grid).

---

## 3. Typography

| Item | Value | Tag |
| --- | --- | --- |
| macOS family | `-apple-system, "SF Pro Text"` | `[E]` (upstream uses system font `[S]`) |
| Windows family | `"Segoe UI Variable Text", "Segoe UI"` | `[E]` |
| Linux family | `Inter, "Noto Sans", "Ubuntu"` | `[E]` |
| CSS stack (one line) | `-apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI Variable Text", "Segoe UI", Inter, "Noto Sans", Roboto, sans-serif` | `[E]` |
| Monospace stack | `ui-monospace, "SF Mono", "Cascadia Mono", Consolas, "DejaVu Sans Mono", monospace` | `[E]` |
| Base / name size | 13 regular (400) | `[S]` default `nameTextSize` 13, range 11–20 `[S]`; `[P]` glyph cap-height ≈9 |
| Search-match highlight in names | bold (700) + accent colour | `[S]` |
| Detail / secondary column text | 11 regular | `[S]` `detailFont` 11; `[P]` |
| Sidebar item text | 13 regular; icon 14 wide at card-left+18.5, text at card-left+42 | `[P]` |
| Sidebar section headers | 11 semibold (600), `#7A7A7A` | `[P]` |
| Sidebar footer ("⌘ Keyboard Shortcuts") | 12 regular, `#7D7D7D`, centre ≈26 above card bottom | `[P]` |
| Path bar | 13; ancestors regular `#4C4C4C`, current semibold | `[P]` |
| List column headers | 11, medium/semibold, `#262626` | size/colour `[P]`, weight `[E]` |
| Grid name / detail | 13 regular (≤2 lines) / 11 `#808080`, centred | `[S]` formula, `[P]` |
| Columns preview title / metadata | 13 semibold centred / 11, labels `#808080` right-aligned | `[P]` |
| Gallery name / detail | 15 semibold centred / 11 centred `#808080` | `[S]` name font 15 semibold; detail `[P]` |
| Status bar | 11 regular `#808080`, tabular figures | `[P]` colour; tabular `[E]` |
| Settings window title ("Appearance") | 15 semibold, centred | `[P]` |

Use `font-variant-numeric: tabular-nums` for Size/Date/status columns `[E]`.

---

## 4. Colours — light (System, as photographed)

| Token | Value | Tag |
| --- | --- | --- |
| `--window-bg` | `#F3F3F3` | `[P]` |
| `--sidebar-bg` / `--inspector-bg` | `#F9F9F9` | `[P]` sidebar (inspector `[S]` same role) |
| `--content-bg` | `#FFFFFF` | `[P]` |
| `--toolbar-bg` | glass gradient `#FAFAFA`→`#FDFDFD`, or rgba(253,253,253,.85) | `[P]` |
| `--pill-bg` | `#FFFFFF` | `[P]/[E]` |
| `--selection-focused` | `#2962D9` (samples `#2962D9`, `#2A63D8`, `#2D64D6`), white text | `[P]` |
| `--selection-unfocused` (sidebar, other panes/columns) | `#E0E0E0`, black text | `[P]` |
| `--segment-selected` | `#E4E4E4` | `[P]` |
| `--grid-tile-selected-bg` | `#DCDDDC` | `[P]` |
| `--border` / header hairline | `#E4E4E4`, 1px | `[P]` at y=79 |
| `--separator` (column/view dividers) | `#E6E6E6`, 1px | `[P]` |
| `--text` (list names, headers) | `#262626` (flat glyph core `#272727`) | `[P]` |
| `--text-sidebar` | `#141414` | `[P]` |
| `--text-secondary` (date/size/kind, status, grid detail) | `#808080` | `[P]` |
| `--text-tertiary` (section headers) | `#7A7A7A` | `[P]` |
| `--text-path-ancestor` | `#4C4C4C` | `[P]` |
| Selected-row text | white on `--selection-focused`, incl. secondary columns | `[P]` |
| Folder icon gradient | `#85C9F0` top → `#71B9E4` mid → `#68B1DF` bottom | `[P]` (grid folder samples) |

Disk-Usage category tints (pale fills) `[P]` samples: top-level folders
`#DBEFF6`/`#DCF0F6` (pale cyan), second-level folders `#C6C9EF`/`#D9DBF4`
(lavender), selected tile fill `#C6C9EF` + 2px `#2962D9` border. Upstream
category hues `[S]`: folders blue, images purple, video orange, audio
pink, code green, archives brown, documents/PDFs teal, apps indigo,
other grey — implement treemap fills as pale tints (e.g. colour-mix
18% category colour on white) `[E]`.

## 5. Colours — dark, and themes

**No dark-mode screenshot exists in the set** — every main shot is light
System; `themes.png` shows *colour themes* (deep navy/teal/sand windows,
e.g. navy sidebar sampled `#373F66` `[P]`), not OS dark mode. The dark
table below is therefore estimated from macOS conventions `[E]` and must
be eyeball-checked against a real dark render later.

| Token | Dark estimate | Tag |
| --- | --- | --- |
| `--window-bg` | `#1E1E1E` | `[E]` |
| `--sidebar-bg` | `#2A2A2C` | `[E]` |
| `--content-bg` | `#1E1E1E` | `[E]` |
| `--toolbar-bg` | rgba(44,44,46,.85) glass | `[E]` |
| `--pill-bg` | `#3A3A3C` | `[E]` |
| `--selection-focused` | `#2962D9` (keep) or brighter `#3B74E8` | `[E]` |
| `--selection-unfocused` | `#3A3A3C` | `[E]` |
| `--border` / `--separator` | rgba(255,255,255,.08) | `[E]` |
| `--text` | `#F5F5F5` | `[E]` |
| `--text-secondary` | `#9A9A9E` | `[E]` |

Theme rules `[D]` (docs/themes.md) — port these as data, not code:

- Surface roles: `content` (list + toolbar), `sidebar`, `inspector`,
  `preview` (fields/text previews), `chrome` (unfocused-list selection),
  `alternatingRow`, plus `selection` and `accent`.
- A theme is a `seed` sRGB colour + `tintStrength` (0–1.25) +
  `lightnessShift` (light −0.02…0.04, dark −0.12…0.04); surfaces derive
  from the seed. Published palettes may instead state exact colours.
- Text stays black on light surfaces / white on dark: light surfaces need
  relative luminance ≥ 0.4, dark ≤ 0.12; accent needs ≥ 4.5:1 against
  every surface; inspector text ≥ 4.5:1 on every palette `[D]`.
- System theme seed is rgb(0.38, 0.44, 0.67) ≈ `#6170AB` `[S]`; System
  selection is the OS selection blue measured above `[P]`.
- Increase Contrast restores native colours `[D]`; support System/Light/
  Dark appearance and Reduce Transparency (solid fallbacks) `[D]`.
- 17 bundled themes `[S]`: System, Graphite, Blue, Green, Purple, Sand,
  Teal, Rose, Amber, Slate, Sage, Coral, Plum, Ice, Midnight, Catppuccin,
  Dracula, Tokyo Night (15 visible in appearance.png, rest below fold `[P]`).
- Catppuccin exact values `[D]`: light content `#eff1f5`, sidebar
  `#e6e9ef`, chrome `#ccd0da`, selection `#d8c9f4`, accent `#702fc5`;
  dark content `#1e1e2e`, sidebar `#181825`, preview `#11111b`, chrome
  `#313244`, selection `#5b4e74`, accent `#cba6f7`.

---

## 6. List view

| Item | Value | Tag |
| --- | --- | --- |
| Row height (default density) | 26 | `[P]` pitch + `[S]` densities 22 / 26 / 32, plus `ceil(nameTextSize−13)` when ≥0 |
| Header row height | 26 (y 53–79) | `[P]` |
| Selection pill | height ≈25.5, radius 6, left edge = viewport left (266.5), right edge = viewport-right−10 | `[P]` (radius from corner-row fit) |
| Folder icon | 16.5 wide × 13 tall, at row-left+16.5, vertically centred | `[P]` |
| Disclosure chevron | at row-left+6…16, folders only; file rows keep icon alignment | `[P]` |
| Name text | ≈8 after icon | `[E]` |
| Alternating rows | off in shots (token exists for themes) | `[P]` off; `[D]` token |

Columns (x from window-left, screenshot width 1240) `[P]`:

| Column | Span | Width | Align | Padding |
| --- | --- | --- | --- | --- |
| Name | 266→924 | flexible (658) | left | header text at col-left+19; rows: chevron zone first |
| Date Modified | 924→1044 | 120 | left | text at col-left+9…11 |
| Size | 1044→1138 | 94 | **right** | value right edge = col-right−8; header also right-aligned |
| Kind | 1138→~1232 | ~94 | left | text at col-left+9 |

Vertical header separators at x=924, 1044, 1138, 1px `#E6E6E6` `[P]`.
Sort indicator: `^` glyph 10px at x910–916 — trailing edge of the active
column header, ~8 before the separator, in a Name-sorted (A→Z, folders
first) list `[P]`.

Text formats `[P]` examples; rule `[E]`:

- **Size:** binary units (B, KB, MB, GB, TB), locale decimal separator
  (mock-ups mix `1,49 GB` and `1.49 GB` — follow OS locale). Examples:
  `0 bytes`, `108 bytes`, `285 bytes`, `99 KB`, `333 MB`, `80,9 MB`,
  `809.1 MB`, `1,49 GB`, `5,71 GB`, `322,2 GB available`. Folder sizes are
  recursive totals; show `—` while a folder is still being measured `[E]`.
  Implement ≈: integer bytes under 1 KB; trim trailing `.0`; 2 decimals
  under 10 units, 1 decimal above.
- **Date:** `Today at 13:43` (24h in shots; hero shot shows `6:55 AM`
  locale) `[P]`; otherwise `Yesterday at …`, then `9 Dec 2025` `[E]`.
- **Kind:** `Folder`, `Markdown Document` (truncates to `Markdown…` at
  column width `[P]`), `Plain Text Document`, `QuickTime movie`,
  `ZIP archive` `[P]`.

## 7. Icons (grid) view

Source formulas `[S]` (GridLayout.swift / GridMetrics) — implement these;
they scale the whole grid from the icon-size slider:

- `iconSize` range 32–256; code default 64 `[S]`. **Screenshot parity
  needs ≈128** `[P]` (see below) — Phase 1 should ship the screenshot
  value and expose the slider.
- `iconPad = clamp(round(iconSize × 0.07), 3, 10)`; `iconBoxSide =
  iconSize + 2×iconPad` `[S]`.
- `labelWidth = max(iconSize + 34, 94 × max(1, namePt/16))`;
  `minCellWidth = labelWidth + 16` `[S]`.
- Columns = `floor((viewportWidth − 28) / minCellWidth)`; cell width =
  `floor(avail / columns)` (justified, items centred) `[S]`.
- Insets: top 10, left/right 14, bottom 18; row spacing 2 `[S]`.
- Item height = 6 + iconBox + 4 + 2×nameLine + 2 + detailHeight + 6 `[S]`.

Screenshot-parity measurements `[P]` (content width ≈950):

- 5 columns → cell pitch **191** horizontally.
- Folder glyph 103.5 × 82.5; photo thumbnail 106.5 × 68.5 (aspect
  preserved, images fitted inside the icon box, corner radius ≈6 `[E]`).
- Row pitch ≈197 (photo-top to photo-top 114→311).
- Labels: name (≤2 lines, 13px) then detail (11px `#808080`): folders show
  item count (`1 item`), images show dimensions (`1600 × 1000`) `[P]`.
- Selected tile: bg `#DCDDDC` around the icon box (measured 127.5 wide
  `[P]`), name label becomes a blue pill `#2962D9`/white text, height ≈18,
  radius 5 `[P]`; detail line stays grey below `[P]`.

## 8. Columns view

| Item | Value | Tag |
| --- | --- | --- |
| Row height (default) | 24 | `[P]` + `[S]` densities 20 / 24 / 30 + size adjustment |
| Column width | 230 | `[P]` separators at x=489, 719, 949 (first column 259–489) |
| Column separator | 1px `#E6E6E6` | `[P]` |
| Row icon | 16.5 × 13, as list | `[P]` |
| Focused-column selection | `#2962D9` pill, inset ≈11 left / 10 right within column, radius 5 | `[P]` |
| Unfocused-column selection | `#E0E0E0` pill (e.g. "Selects", "Autumn Campaign" rows) | `[P]` |
| Folder chevron | right side of row, ~14 from column-right | `[P]` |

Preview pane `[P]`: remainder width (291 in shot); image at pane-left+19,
width ≈254, top y=83 (content top), radius ≈8 `[E]`; centred semibold
title, centred `#808080` detail (`JPEG image · 425 KB`), then metadata
rows every 19px — labels right-aligned grey, values left-aligned black
(Created / Modified / Added / Dimensions).

## 9. Gallery view

| Item | Value | Tag |
| --- | --- | --- |
| Big preview box (in 974-wide content) | x ≈346–1150, y ≈68–598; aspect preserved, sharp corners | `[P]` |
| Name / detail under preview | 15 semibold centred / 11 `#808080` centred (`JPEG image · 425 KB · Today at 13:43`) | `[S]`/`[P]` |
| Filmstrip tile | 76 × 76 (thumbnail 64 drawn inside, 6 padding) | `[S]`; `[P]` selected tile 75.5×75.5 |
| Filmstrip spacing / insets | inter-item 6, line 6; insets top/bottom 8, left/right 12 | `[S]` |
| Strip height | tile 76 + 16 + 12 + scroller ≈119 | `[S]` formula |
| Selected thumbnail | blue `#2962D9` tile, radius ≈10 | colour `[P]`, radius `[E]` |
| Strip separator | 1px hairline above strip | `[P]` |

## 10. Disk Usage (treemap) view

| Item | Value | Tag |
| --- | --- | --- |
| Tile gap | 2 white | `[P]` (white runs at x=741–742, 968.5–970; y=309.5, 611.5) |
| Tile corner radius | 6 | `[E]` |
| Treemap bottom | y≈695; legend text y≈714–724 (11px) | `[P]` |
| Tile label | folder icon + name 13 semibold, inset ≈10; detail 11 below: `5,71 GB · 49%` | `[P]` |
| Percent rule | ≥10% → 0 dp (`49%`); <10% → 1 dp (`2,9%`) | `[P]` examples, `[E]` rule |
| Selected tile | 2px `#2962D9` border, deeper lavender fill `#C6C9EF` | `[P]` |
| Legend (bottom-left) | `■ Folders 11,58 GB ■ Documents 108 bytes` | `[P]` |
| Legend (bottom-right) | `10 items · 11,58 GB` | `[P]` |

---

## 11. Spacing rhythm, scrollbars, states

Spacing scale actually observed `[P]`: 9 (card inset) · 10–12 (group
gaps, cell insets) · 14 (grid insets) · 16 (pill radius) · 19 (traffic
inset) · 24 (selection pill height) · 26 (row pitch) · 32 (sidebar row
pitch, pill height). Base rhythm for new layout: 4/8/12/16/24/32 `[E]`.

| Item | Value | Tag |
| --- | --- | --- |
| Sidebar row pitch | 32; selection pill height 24, radius 6, inset 9 from card edges | `[P]` |
| Sidebar section gap | header centre ≈26 above first row centre; ≈40 below previous row centre | `[P]` centres measured |
| Scrollbar style | overlay, auto-hides (absent in all five main shots); thumb ≈6 wide, radius 3, `#808080`, inset ≈2 from edge; track transparent | `[P]` colour/width from appearance.png, behaviour `[E]` |
| Row hover | rgba(0,0,0,.05) wash, radius 6 | `[E]` (not visible in shots) |
| Focused selection | `#2962D9` pill, white text | `[P]` |
| Unfocused selection | `#E0E0E0` pill, black text | `[P]` |
| Toolbar `:active` segment | `#E4E4E4` | `[P]` |
| Focus ring | 3px accent outline, 2 offset | `[E]` |

## 12. Keyboard & view switching

View order is ⌘1–⌘5 = Icons, List, Columns, Gallery, Disk Usage
(toolbar segments left→right in the shots show the same order) `[S]`
`[P]`; tooltip: "Change how items are shown (⌘1–⌘5)" `[S]`. On
Windows/Linux map Cmd→Ctrl (hence Ctrl+1…5) `[E]`; Option→Alt.

| Keys (macOS) | Action | Tag |
| --- | --- | --- |
| ⌘1 ⌘2 ⌘3 ⌘4 ⌘5 | Icons / List / Columns / Gallery / Disk Usage | `[S]` `[P]` |
| ⌘K | Command palette | `[P]` shortcuts.png |
| ⌘L | Type a path (Tab completes) | `[P]` |
| ⇧⌘G | Go to folder | `[P]` |
| ⌘[ / ⌘] | Back / Forward | `[P]` |
| ⌘↑ / ⌘↓ | Enclosing folder / Open selection | `[P]` |
| ⇧⌘F H D O, ⌥⌘L, ⇧⌘A | Recents / Home / Desktop / Documents / Downloads / Applications | `[P]` |
| (type a–z) | Type-to-filter this folder (fuzzy); Return opens top match; Esc clears ★partially cut off in shot | `[P]` |
| ⌘J | View Options for the pane | `[D]` browser-view-settings.md |
| Space | Quick Look preview | `[S]` |
| ⌘Z / ⇧⌘Z | Undo / Redo | `[S]` |
| ⌃⌥⌘1 2 5 6 7 | Sort by Name / Kind / Date Modified / Date Created / Size | `[S]` MainMenu comment |
| Mouse buttons 3/4 | Back / Forward on the pane under pointer (focuses it) | `[D]` navigation.md |
| ⌘-double-click | Open folder in new tab beside current (when "Tabs in each pane" on) | `[D]` navigation.md |

Per-folder behaviour `[D]` (browser-view-settings.md): view mode, sort
column/direction and icon size are remembered per local folder; changing
view mode updates the default for uncustomised folders; ⌘J View Options
has **Use as Defaults** and **Reset** (removes only that folder's choice);
no `.DS_Store` files are created.

## 13. Appearance settings window (from appearance.png)

520 × 608 window `[P]` (1040×1216 px), same 24 radius `[E]`; centred
15px semibold title; tab row (General, Search & Index, Terminal,
Appearance, Shortcuts) with icon+label, selected tab blue `[P]`; theme
cards in a 3-column grid, card ≈149 × 84 `[E]`, radius ≈10 `[E]`,
selected card 2px `#2962D9` border `[P]`; thin scrollbar at right `[P]`.
Phase 1 may ship a minimal version (System/Light/Dark + a few themes).

## 14. Known discrepancies to resolve while building

1. **Grid icon size:** code default 64 `[S]` vs screenshot ≈128 `[P]`.
   Follow the screenshot for parity; keep the 32–256 slider/formulas `[S]`.
2. **Dark mode:** unphotographed — §5 dark values are estimates `[E]`.
3. **Mock-up locale mixing:** comma vs dot decimals, 24h vs AM/PM across
   shots `[P]` — always use the OS locale formatter.
4. **Treemap folder hues:** cyan vs lavender by depth in the shot `[P]` —
   depth-based pale tints `[E]`, category hues from source `[S]`.
5. **Traffic-light size:** 14 in the mock-ups `[P]` vs macOS-native ~12 —
   use 14 for cross-platform parity in Phase 1.
