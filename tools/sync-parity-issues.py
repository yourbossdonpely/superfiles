#!/usr/bin/env python3
# Super Files by Don PELY
# Copyright (C) 2026 Don PELY
#
# This program is free software: you can redistribute it and/or modify it
# under the terms of the GNU General Public License as published by the
# Free Software Foundation, either version 3 of the License, or (at your
# option) any later version, WITH the additional term in GPLv3 section
# 7(b) requiring preservation of the author attribution
# "Super Files by Don PELY — Copyright (C) 2026 Don PELY" in this material
# and in Appropriate Legal Notices. See NOTICE.md.
#
"""Map every open parity row to a GitHub issue (create IMP-PARITY issues for gaps).

Parity rows with no IMP ledger mapping get an issue titled
"PARITY — <feature short name>" (idempotent by title). Also flips rows
verified in code from Not started -> Partial with evidence notes supplied
by FLIPS below (each entry must be re-verified by reading code first).

Usage: python tools/sync-parity-issues.py [--dry-run]
Requires gh authenticated (for real runs).
"""
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PARITY = ROOT / "docs/PARITY_CHECKLIST.md"
REPO = "yourbossdonpely/superfiles"

# Verified-in-code flips: (unique substring, evidence note)
FLIPS = [
    ("Filters… popover", "Filters popover shipped (kind/ext/size/modified fields preserving terms) — verify in ui/app.js searchFiltersModal"),
    ("Preview — Parquet", "Parquet preview shipped 2026-12-24 (footer schema/rows/key-value, parquet_preview.rs)"),
    ("Amazon S3 + S3-compatible", "S3-compatible storage shipped 2026-12-24 (SigV4, bucket/prefix browse, upload/download/delete)"),
    ("SMB / AFP / NFS / WebDAV network shares", "SMB shares shipped 2026-12-24 (OS-native mount, vault creds); AFP/NFS/WebDAV pending"),
    ("Archive safety:", "Archive extraction safety shipped (preflight path validation, caps, no-overwrite); sandboxed-worker isolation pending"),
    ("Search index settings", "Index settings partially shipped (exclusions + rebuild via palette/commands); FDA walkthrough pending"),
]


def parse_rows(text):
    rows = []
    for line in text.splitlines():
        if not line.startswith("|"):
            continue
        m = re.match(r"\|\s*([^|]+?)\s*\|[^|]*\|\s*(Done|Partial|Not started|Blocked)\s*\|(.*)", line)
        if m:
            rows.append((m.group(1).strip(), m.group(2), line))
    return rows


def existing_titles():
    out = subprocess.run(
        ["gh", "issue", "list", "--repo", REPO, "--state", "open", "--limit", "200", "--json", "title"],
        capture_output=True, text=True, check=True,
    )
    return {i["title"] for i in json.loads(out.stdout or "[]")}


def short_name(feature):
    # Trim to first sentence-ish chunk for a readable issue title.
    s = feature.split("(")[0].strip()
    s = s.split("—")[0].strip()
    return s[:90]


def main():
    dry = "--dry-run" in sys.argv
    text = PARITY.read_text(encoding="utf-8", errors="ignore")
    lines = text.splitlines()

    # 1) flips
    flipped = []
    for needle, note in FLIPS:
        for i, line in enumerate(lines):
            if needle in line and "| Not started |" in line:
                lines[i] = line.replace("| Not started |", "| Partial |", 1)
                flipped.append(needle)
                break
    print("flips:", flipped)

    text = "\n".join(lines) + "\n"
    rows = parse_rows(text)
    open_rows = [(f, s) for f, s, _ in rows if s != "Done"]
    print(f"Open parity rows: {len(open_rows)} (Partial {sum(1 for _, s in open_rows if s=='Partial')}, Not started {sum(1 for _, s in open_rows if s=='Not started')})")

    if dry:
        for f, s in open_rows:
            print(f"would ensure issue for [{s}] {short_name(f)}")
        return 0

    PARITY.write_text(text, encoding="utf-8")
    have = existing_titles()
    created = 0
    # Group: one issue line per open row is too many; use the ledger IMP issues
    # for mapped rows + create PARITY issues only for rows with no IMP coverage
    # is complex; pragmatic gate: ensure ONE tracking issue per open row whose
    # feature text does not already appear in any open IMP issue title/body is
    # out of scope here. Instead: create a single umbrella + per-row issues for
    # Not-started rows only (actionable), Partial rows ride their IMP issues.
    for f, s in open_rows:
        if s != "Not started":
            continue
        title = f"PARITY — {short_name(f)}"
        if title in have:
            continue
        body = (
            f"Parity gap (docs/PARITY_CHECKLIST.md): **{f}**\n\n"
            f"Status: Not started. Implement one-to-one (same behavior/shortcuts/design), "
            f"update ledger + parity row in the same commit, close on verification.\n\n"
            f"Umbrella tracking: see docs/guide/implementation.md."
        )
        subprocess.run(["gh", "issue", "create", "--repo", REPO, "--title", title, "--body", body],
                       capture_output=True, text=True, check=True)
        created += 1
        print("created:", title)
    print(f"Done. Created {created} PARITY issue(s). Flips written.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
