# Icon inventory — upstream symbols (port target)

Every icon upstream draws comes from SF Symbols (`NSImage(systemSymbolName:)`)
plus the app icon (`Resources/AppIcon.icns`, `AppIcon.icon` layers) and runtime
`NSWorkspace` file icons. There are no bundled PNG icon assets to copy — the
one-to-one port maps each symbol below to an SVG drawn at the same SF weight,
size and optical alignment, in `ui/app.js` (`svgKind`/`sideIcon`/toolbar).

- `systemSymbolName:` uses: 53 (37 unique)
- SwiftUI `Image(systemName:)`: 7 (7 unique)
- `NSImage(named:)`: 0 (0 unique)

## SF Symbols used (name — uses)

- `sparkles` — 6
- `magnifyingglass` — 3
- `folder` — 3
- `trash` — 2
- `line.3.horizontal.decrease` — 2
- `star` — 2
- `chevron.left` — 2
- `chevron.right` — 2
- `command` — 2
- `checkmark.circle.fill` — 2
- `rectangle.stack` — 1
- `arrow.up.arrow.down` — 1
- `rectangle.stack.badge.plus` — 1
- `arrow.triangle.2.circlepath` — 1
- `app.badge` — 1
- `smallcircle.filled.circle` — 1
- `play.fill` — 1
- `play` — 1
- `doc.on.doc` — 1
- `arrow.clockwise` — 1
- `ellipsis` — 1
- `exclamationmark.triangle.fill` — 1
- `eject` — 1
- `cloud.fill` — 1
- `chevron.forward` — 1
- `rectangle.3.group` — 1
- `plus.circle` — 1
- `gearshape` — 1
- `list.bullet.indent` — 1
- `arrow.triangle.branch` — 1
- `doc` — 1
- `plus` — 1
- `xmark` — 1
- `arrow.right` — 1
- `bookmark` — 1
- `tray.and.arrow.down` — 1
- `macwindow` — 1

## SwiftUI Image(systemName:) (name — uses)

- `checkmark.circle.fill` — 1
- `arrow.uturn.backward.circle` — 1
- `pencil` — 1
- `minus` — 1
- `arrow.up` — 1
- `arrow.down` — 1
- `arrow.right` — 1

## App icon

- `Resources/AppIcon.icns` (692,621 bytes) — macOS app icon set.
- `Resources/AppIcon.icon/` layered icon: Eye.png, Left.png, Mouth.png, Strata.png + icon.json.
  Our `assets/icon.svg`/`assets/icon.png` is an original mark (folder + bolt); the
  upstream icon artwork is not copied (own icon for the renamed app, per plan).

## File-type icons

Upstream file icons are `NSWorkspace` icons resolved per UTI/extension at runtime
(not in the repo). Our port draws category glyphs (`svgKind` in `ui/app.js`):
folder, image, video, audio, PDF, archive, markdown, text, generic document —
each drawn to match the upstream screenshots' folder/document treatment.
OS-native icon lookup (Windows Shell icons / Linux themed icons) is Phase 4.
