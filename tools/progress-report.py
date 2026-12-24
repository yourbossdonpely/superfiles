#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Print the full zero-to-end progress checklist from the ledger + parity matrix."""
import pathlib
import re
from collections import Counter

ROOT = pathlib.Path(__file__).resolve().parent.parent
t = (ROOT / "docs/guide/implementation.md").read_text(encoding="utf-8", errors="ignore")
rows = []
for line in t.splitlines():
    m = re.match(r"\|\s*(IMP-\d+)\s*\|\s*([^|]+?)\s*\|\s*([^|]+?)\s*\|", line)
    if m:
        rows.append((m.group(1), m.group(2).strip(), m.group(3).strip()))

done = partial = todo = blocked = 0
for imp, feat, st in rows:
    if st.startswith("Done"):
        mark, done = "✅(blue tick)", done + 1
        symbol = "✔️"
    elif st.startswith("Partial"):
        mark, partial = "◐ partial", partial + 1
        symbol = "◐"
    elif st.startswith("Not started"):
        mark, todo = "❌", todo + 1
        symbol = "❌"
    else:
        mark, blocked = "⛔ blocked", blocked + 1
        symbol = "⛔"
    print(f"{symbol} **{imp}** {feat} — {st.split('—')[0].strip()}")

print()
print(f"Ledger: {len(rows)} items | Done {done} | Partial {partial} | Not started {todo} | Blocked {blocked}")

p = (ROOT / "docs/PARITY_CHECKLIST.md").read_text(encoding="utf-8", errors="ignore")
c = Counter(re.findall(r"\| (Done|Partial|Not started) \|", p))
print(f"Parity matrix (158 upstream features): Done {c['Done']} | Partial {c['Partial']} | Not started {c['Not started']}")
print(f"Parity Done={c['Done']} Partial={c['Partial']} NotStarted={c['Not started']}")
