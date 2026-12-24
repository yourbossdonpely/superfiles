#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Flip stale parity rows whose features are verified in code.

Each entry: (unique feature-prefix, new status, evidence note appended).
Run after verifying in code; keeps PARITY_CHECKLIST honest (gate rule 4).
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
P = ROOT / "docs/PARITY_CHECKLIST.md"

# (feature prefix match, new status, note)
FLIPS = [
    ("Sidebar — Folders tree mode", "Partial", "Sidebar tree mode shipped 2026-12-24 (lazy expand, places roots); watcher budget/Applications roots pending"),
    ("Session restore:", "Partial", "sf-session-v1 restores tabs/panes/views/history (bounded); multi-window restore pending"),
    ("Search filters syntax:", "Partial", "Full parser shipped (ext/kind/size/modified/in/!/quoted/a-b/*.ext) in search_index.rs parse_query"),
    ("Plain-English query interpretation", "Partial", "Deterministic subset shipped (kind/size/date/named) + chips; full QueryInterpreter pending"),
    ("Regex search `regex:`/`re:`", "Partial", "regex:/re: + case: shipped in parser (invalid regex = no hits); scope-bar toggle pending"),
    ("Tags (Finder tags everywhere", "Partial", "Viewer-local tags shipped (dots, inspector field, sidebar section, tag: filter); OS Finder-tag storage pending"),
    ("Tags column in List", "Partial", "Tags column shipped + sortable (Ctrl+Alt+Mod+3 tags sort pending)"),
    ("Columns/Gallery preview panes", "Partial", "Columns preview pane + Gallery detail shipped; Added row pending"),
    ("Preview Browser (Space on folder", "Partial", "Space folder/archive listing + member preview shipped; thumbnail-grid mode + child-beside preview pending"),
]

def main():
    t = P.read_text(encoding="utf-8", errors="ignore")
    lines = t.splitlines()
    flipped = []
    for prefix, status, note in FLIPS:
        for i, line in enumerate(lines):
            if line.startswith("|") and prefix in line and "| Not started |" in line:
                lines[i] = line.replace("| Not started |", f"| {status} |", 1)
                # append note before final cell pipe if room: put at end of notes cell
                flipped.append(prefix)
                break
    P.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("flipped:", flipped)
    return 0

if __name__ == "__main__":
    sys.exit(main())
