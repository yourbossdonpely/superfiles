#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Generate assets/icon.png (1024x1024) for Super Files by Don PELY.

Draws the same mark as assets/icon.svg (blue-to-teal squircle, white folder,
bolt) with Pillow at full resolution, since the Tauri bundler needs raster
icons (.png/.ico/.icns generated from this by `tauri icon`). Stdlib + Pillow.
Re-run: python tools/make-icon.py
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "icon.png"
SIZE = 1024


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def main():
    try:
        from PIL import Image, ImageDraw, ImageFilter
    except ImportError:
        print("Pillow is required: pip install pillow", file=sys.stderr)
        sys.exit(1)

    img = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    # Diagonal blue -> teal gradient, clipped to a squircle.
    grad = Image.new("RGBA", (SIZE, SIZE))
    gp = grad.load()
    c1, c2, c3 = (48, 111, 255), (14, 155, 216), (0, 191, 166)
    for y in range(SIZE):
        for x in range(0, SIZE, 4):
            t = (x + y) / (2 * SIZE)
            col = lerp(c1, c2, t * 2) if t < 0.5 else lerp(c2, c3, (t - 0.5) * 2)
            for dx in range(4):
                if x + dx < SIZE:
                    gp[x + dx, y] = col + (255,)
    mask = Image.new("L", (SIZE, SIZE), 0)
    md = ImageDraw.Draw(mask)
    md.rounded_rectangle([0, 0, SIZE - 1, SIZE - 1], radius=225, fill=255)
    img.paste(grad, (0, 0), mask)

    d = ImageDraw.Draw(img, "RGBA")
    # Folder shadow.
    shadow = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    sd = ImageDraw.Draw(shadow)
    sd.rounded_rectangle([232, 368, 802, 712], radius=36, fill=(0, 40, 90, 90))
    shadow = shadow.filter(ImageFilter.GaussianBlur(18))
    img.alpha_composite(shadow)
    d = ImageDraw.Draw(img, "RGBA")

    # Folder back panel with tab.
    d.rounded_rectangle([222, 318, 812, 392], radius=30, fill=(232, 243, 255, 255))
    tab = [(262, 322), (262, 262), (472, 262), (512, 322)]
    d.polygon(tab, fill=(232, 243, 255, 255))
    # Folder front panel.
    d.rounded_rectangle([222, 382, 812, 712], radius=34, fill=(244, 250, 255, 255))
    d.line([(250, 414), (784, 414)], fill=(190, 220, 245, 255), width=6)
    # Bolt (the "Super" mark), centred on the front panel.
    bolt = [(548, 452), (442, 592), (508, 592), (482, 678), (612, 522), (538, 522), (578, 452)]
    d.polygon(bolt, fill=(37, 99, 235, 255))
    # Inset rim so the edge stays defined on light backgrounds.
    d.rounded_rectangle([7, 7, SIZE - 8, SIZE - 8], radius=218, outline=(255, 255, 255, 41), width=3)

    OUT.parent.mkdir(parents=True, exist_ok=True)
    img.save(OUT, "PNG")
    print(f"Wrote {OUT} ({SIZE}x{SIZE})")


if __name__ == "__main__":
    main()
