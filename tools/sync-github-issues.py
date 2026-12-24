#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Create GitHub issues for every unimplemented IMP row in the ledger.

Gate (docs/guide/implementation.md §5): every Not-started/Partial row gets a
GitHub issue titled "IMP-### — <feature>". Idempotent: existing open issues
with the same prefix are skipped. Requires `gh` authenticated.

Usage: python tools/sync-github-issues.py [--dry-run]
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "docs" / "guide" / "implementation.md"
REPO = "yourbossdonpely/superfiles"


def parse_rows(text):
    rows = []
    for line in text.splitlines():
        m = re.match(r"\|\s*(IMP-\d+)\s*\|\s*([^|]+?)\s*\|\s*([^|]+?)\s*\|(.*)", line)
        if not m:
            continue
        imp, feature, status, rest = m.groups()
        status = status.strip()
        if status in ("Done", "Blocked"):
            continue
        cells = [c.strip() for c in rest.split("|")]
        upstream = cells[0] if len(cells) > 0 else ""
        ours = cells[1] if len(cells) > 1 else ""
        notes = cells[2] if len(cells) > 2 else ""
        rows.append({
            "id": imp,
            "feature": feature.strip(),
            "status": status,
            "upstream": upstream,
            "ours": ours,
            "notes": notes,
        })
    return rows


def existing_titles():
    out = subprocess.run(
        ["gh", "issue", "list", "--repo", REPO, "--state", "open", "--limit", "200",
         "--json", "title"],
        capture_output=True, text=True, check=True,
    )
    return {i["title"] for i in json.loads(out.stdout or "[]")}


def main():
    dry = "--dry-run" in sys.argv
    text = LEDGER.read_text(encoding="utf-8", errors="ignore")
    rows = parse_rows(text)
    print(f"Unimplemented ledger rows: {len(rows)}")
    if dry:
        for r in rows[:40]:
            print(f"would create: {r['id']} [{r['status']}] {r['feature']}")
        if len(rows) > 40:
            print(f"... and {len(rows) - 40} more")
        return
    have = existing_titles()
    created = 0
    for r in rows:
        title = f"{r['id']} — {r['feature']}"
        if title in have:
            continue
        body = (
            f"Ledger row: `{r['id']}` [{r['status']}] — see "
            f"[docs/guide/implementation.md](https://github.com/{REPO}/blob/master/docs/guide/implementation.md)\n\n"
            f"- Upstream source: {r['upstream']}\n"
            f"- Our code: {r['ours']}\n"
            f"- Notes: {r['notes']}\n\n"
            f"Part of the one-to-one parity program (Super Files by Don PELY, GPL-3.0). "
            f"Close when the ledger row flips to Done with test evidence."
        )
        subprocess.run(
            ["gh", "issue", "create", "--repo", REPO, "--title", title, "--body", body],
            capture_output=True, text=True, check=True,
        )
        created += 1
        print(f"created: {title}")
    print(f"Done. Created {created} issue(s).")


if __name__ == "__main__":
    main()
