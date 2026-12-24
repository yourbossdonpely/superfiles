#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Verify ledger + parity counts from the actual files. Stdlib only."""
import pathlib
import re
import subprocess
from collections import Counter

ROOT = pathlib.Path(__file__).resolve().parent.parent

ledger = (ROOT / "docs/guide/implementation.md").read_text(encoding="utf-8", errors="ignore")
lrows = []
for line in ledger.splitlines():
    m = re.match(r"\|\s*(IMP-\d+)\s*\|\s*([^|]+?)\s*\|\s*([^|]+?)\s*\|", line)
    if m:
        lrows.append((m.group(1), m.group(2).strip(), m.group(3).strip()))
lc = Counter()
for _, _, st in lrows:
    if st.startswith("Done"):
        lc["Done"] += 1
    elif st.startswith("Partial"):
        lc["Partial"] += 1
    elif st.startswith("Not started"):
        lc["Not started"] += 1
    else:
        lc["other"] += 1
print(f"LEDGER: total={len(lrows)} Done={lc['Done']} Partial={lc['Partial']} NotStarted={lc['Not started']} other={lc['other']}")
for imp, feat, st in lrows:
    if not st.startswith("Done"):
        print(f"  OPEN {imp} [{st.split('—')[0].strip()}] {feat}")

parity = (ROOT / "docs/PARITY_CHECKLIST.md").read_text(encoding="utf-8", errors="ignore")
prows = []
for line in parity.splitlines():
    if not line.startswith("|"):
        continue
    m = re.match(r"\|\s*([^|]+?)\s*\|[^|]*\|\s*(Done|Partial|Not started|Blocked)\s*\|", line)
    if m:
        prows.append((m.group(2), m.group(1).strip()))
pc = Counter(s for s, _ in prows)
print(f"PARITY: rows={len(prows)} Done={pc['Done']} Partial={pc['Partial']} NotStarted={pc['Not started']} Blocked={pc['Blocked']}")

print("\nPARITY NOT-STARTED rows:")
for s, feat in prows:
    if s == "Not started":
        print(f"  ❌ {feat[:110]}")
