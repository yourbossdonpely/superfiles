#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Inventory every icon/symbol upstream uses, from source.

Upstream (Strata Files) icons come from:
- SF Symbols via NSImage(systemSymbolName:) — macOS system font, no ship-able files
- AppIcon.icns + AppIcon.icon layered assets (Resources/)
- NSWorkspace file icons at runtime (per-file-type OS icons, not in repo)

This script lists every systemSymbolName used (with counts), plus any
NSImage(named:) bundle assets, so the port can map each to an exact SVG
recreation at the same weight/size. Writes docs/ICON_INVENTORY.md.
Stdlib only. Run: python tools/icon-inventory.py
"""
import re
import collections
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "upstream" / "strata-files" / "Sources"
OUT = ROOT / "docs" / "ICON_INVENTORY.md"

SYMBOL_RE = re.compile(r'systemSymbolName:\s*"([^"]+)"')
NAMED_RE = re.compile(r'NSImage\(named:\s*"([^"]+)"')
IMAGE_LITERAL_RE = re.compile(r'Image\(systemName:\s*"([^"]+)"')

def main():
    symbols = collections.Counter()
    named = collections.Counter()
    swiftui = collections.Counter()
    for p in SRC.rglob("*.swift"):
        t = p.read_text(errors="ignore")
        for m in SYMBOL_RE.finditer(t):
            symbols[m.group(1)] += 1
        for m in NAMED_RE.finditer(t):
            named[m.group(1)] += 1
        for m in IMAGE_LITERAL_RE.finditer(t):
            swiftui[m.group(1)] += 1

    lines = [
        "# Icon inventory — upstream symbols (port target)",
        "",
        "Every icon upstream draws comes from SF Symbols (`NSImage(systemSymbolName:)`)",
        "plus the app icon (`Resources/AppIcon.icns`, `AppIcon.icon` layers) and runtime",
        "`NSWorkspace` file icons. There are no bundled PNG icon assets to copy — the",
        "one-to-one port maps each symbol below to an SVG drawn at the same SF weight,",
        "size and optical alignment, in `ui/app.js` (`svgKind`/`sideIcon`/toolbar).",
        "",
        f"- `systemSymbolName:` uses: {sum(symbols.values())} ({len(symbols)} unique)",
        f"- SwiftUI `Image(systemName:)`: {sum(swiftui.values())} ({len(swiftui)} unique)",
        f"- `NSImage(named:)`: {sum(named.values())} ({len(named)} unique)",
        "",
        "## SF Symbols used (name — uses)",
        "",
    ]
    for name, n in symbols.most_common():
        lines.append(f"- `{name}` — {n}")
    if swiftui:
        lines += ["", "## SwiftUI Image(systemName:) (name — uses)", ""]
        for name, n in swiftui.most_common():
            lines.append(f"- `{name}` — {n}")
    if named:
        lines += ["", "## NSImage(named:) bundle assets", ""]
        for name, n in named.most_common():
            lines.append(f"- `{name}` — {n}")
    lines += [
        "",
        "## App icon",
        "",
        "- `Resources/AppIcon.icns` (692,621 bytes) — macOS app icon set.",
        "- `Resources/AppIcon.icon/` layered icon: Eye.png, Left.png, Mouth.png, Strata.png + icon.json.",
        "  Our `assets/icon.svg`/`assets/icon.png` is an original mark (folder + bolt); the",
        "  upstream icon artwork is not copied (own icon for the renamed app, per plan).",
        "",
        "## File-type icons",
        "",
        "Upstream file icons are `NSWorkspace` icons resolved per UTI/extension at runtime",
        "(not in the repo). Our port draws category glyphs (`svgKind` in `ui/app.js`):",
        "folder, image, video, audio, PDF, archive, markdown, text, generic document —",
        "each drawn to match the upstream screenshots' folder/document treatment.",
        "OS-native icon lookup (Windows Shell icons / Linux themed icons) is Phase 4.",
        "",
    ]
    OUT.write_text("\n".join(lines), encoding="utf-8")
    print(f"Wrote {OUT}: {len(symbols)} unique SF Symbols, {sum(symbols.values())} uses")

if __name__ == "__main__":
    main()
