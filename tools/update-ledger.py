#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Update IMP statuses in docs/guide/implementation.md (gate helper).

Usage: python tools/update-ledger.py IMP-026=Done IMP-032=Done ...
Also appends a progress-log line with --log "text". Stdlib only.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "docs" / "guide" / "implementation.md"


def main():
    args = sys.argv[1:]
    changes = {}
    log_line = None
    i = 0
    while i < len(args):
        a = args[i]
        if a == "--log" and i + 1 < len(args):
            log_line = args[i + 1]
            i += 2
            continue
        m = re.match(r"(IMP-\d+)=(.+)", a)
        if m:
            changes[m.group(1)] = m.group(2)
        i += 1
    if not changes and not log_line:
        print(__doc__)
        return 1
    text = LEDGER.read_text(encoding="utf-8")
    lines = text.splitlines()
    applied = []
    for idx, line in enumerate(lines):
        m = re.match(r"\|\s*(IMP-\d+)\s*\|", line)
        if m and m.group(1) in changes:
            parts = line.split("|")
            # parts: ['', id, feature, status, upstream, ours, notes, '']
            if len(parts) >= 4:
                parts[3] = f" {changes[m.group(1)]} "
                lines[idx] = "|".join(parts)
                applied.append(m.group(1))
    missing = set(changes) - set(applied)
    if missing:
        print(f"WARNING: not found in ledger: {sorted(missing)}")
    text = "\n".join(lines) + "\n"
    if log_line:
        marker = "Progress log:"
        pos = text.find(marker)
        if pos >= 0:
            line_end = text.find("\n", pos)
            # insert after the last progress bullet in that block
            block_end = text.find("\n\n", line_end)
            block = text[line_end:block_end]
            bullets = [l for l in block.splitlines() if l.strip().startswith("- 20")]
            insert_at = line_end + 1 + sum(len(l) + 1 for l in bullets)
            text = text[:insert_at] + f"- {log_line}\n" + text[insert_at:]
    LEDGER.write_text(text, encoding="utf-8")
    print(f"Updated: {', '.join(applied) or '(none)'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
