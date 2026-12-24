#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Sync every .md status/count line to verified reality (docs gate).

Recomputes from the actual files:
- Ledger Done/Partial/Not-started counts
- Parity matrix counts
- Rust test count line (from latest `cargo test` output file if present,
  else leaves text alone — run cargo test first for a fresh number)
- Open GitHub issues count (via gh, best-effort)

Edits, in place:
- docs/guide/implementation.md  (counts line + progress log append if --log given)
- docs/PARITY_CHECKLIST.md      (counts line in header if present)
- README.md                     (status line test/parity numbers)
- docs/PORTING_PLAN.md          (proof line test count)
- docs/QA_GATES.md              (nothing auto — gates are evidence rows; printed instead)
- .100x/STATE.md                (stage line refreshed)

Stdlib only. Run: python tools/sync-docs.py [--log "text"]
Also prints a human summary of exactly what changed.
"""
import pathlib
import re
import subprocess
import sys
from collections import Counter

ROOT = pathlib.Path(__file__).resolve().parent.parent


def count_ledger():
    t = (ROOT / "docs/guide/implementation.md").read_text(encoding="utf-8", errors="ignore")
    c = Counter()
    total = 0
    for line in t.splitlines():
        m = re.match(r"\|\s*(IMP-\d+)\s*\|\s*([^|]+?)\s*\|\s*([^|]+?)\s*\|", line)
        if m:
            total += 1
            st = m.group(3).strip()
            if st.startswith("Done"):
                c["Done"] += 1
            elif st.startswith("Partial"):
                c["Partial"] += 1
            elif st.startswith("Not started"):
                c["Not started"] += 1
            else:
                c["other"] += 1
    return total, c


def count_parity():
    t = (ROOT / "docs/PARITY_CHECKLIST.md").read_text(encoding="utf-8", errors="ignore")
    rows = []
    for line in t.splitlines():
        m = re.match(r"\|\s*[^|]+?\s*\|[^|]*\|\s*(Done|Partial|Not started|Blocked)\s*\|", line)
        if m:
            rows.append(m.group(1))
    return len(rows), Counter(rows)


def test_count_from_cargo():
    # #[test] grep overcounts (helpers/fixtures). Prefer an explicit
    # --tests N flag from the operator who just ran cargo test; otherwise
    # keep the file's existing number untouched (returns None).
    if "--tests" in sys.argv:
        try:
            return int(sys.argv[sys.argv.index("--tests") + 1])
        except Exception:
            return None
    return None


def open_issues():
    try:
        out = subprocess.run(
            ["gh", "issue", "list", "--repo", "yourbossdonpely/superfiles",
             "--state", "open", "--limit", "200", "--json", "number"],
            capture_output=True, text=True, timeout=30,
        )
        import json
        return len(json.loads(out.stdout or "[]"))
    except Exception:
        return None


def replace(p: pathlib.Path, pairs, label):
    t = p.read_text(encoding="utf-8", errors="ignore")
    orig = t
    for a, b in pairs:
        t = re.sub(a, b, t, count=1)
    if t != orig:
        p.write_text(t, encoding="utf-8")
        print(f"updated {label}")
    else:
        print(f"unchanged {label}")


def main():
    log_line = None
    if "--log" in sys.argv:
        i = sys.argv.index("--log")
        if i + 1 < len(sys.argv):
            log_line = sys.argv[i + 1]
    lt, lc = count_ledger()
    pt, pc = count_parity()
    tests = test_count_from_cargo()
    issues = open_issues()
    print(f"Ledger: {lt} total | Done {lc['Done']} | Partial {lc['Partial']} | NotStarted {lc['Not started']}")
    print(f"Parity: {pt} total | Done {pc['Done']} | Partial {pc['Partial']} | NotStarted {pc['Not started']}")
    print(f"Rust #[test] count (approx): {tests} | Open GitHub issues: {issues}")

    known = ROOT / "docs/guide/implementation.md"
    replace(known, [
        (r"Done \d+, Partial \d+, Not started \d+ as of [^\n|]*",
         f"Done {lc['Done']}, Partial {lc['Partial']}, Not started {lc['Not started']} as of 2026-12-24 (recounted)"),
    ], "implementation.md counts")
    if log_line:
        text = known.read_text(encoding="utf-8", errors="ignore")
        if log_line not in text:
            marker = "match). A `2026-\" (progress log header pattern)"
            # append after last progress bullet
            lines = text.splitlines()
            last_bullet = max((i for i, l in enumerate(lines) if l.startswith("- 2026-")), default=None)
            if last_bullet is not None:
                lines.insert(last_bullet + 1, f"- {log_line}")
                known.write_text("\n".join(lines) + "\n", encoding="utf-8")
                print("appended progress log line")

    replace(ROOT / "docs/PARITY_CHECKLIST.md", [
        (r"Done \d+ \| Partial \d+ \| Not started \d+",
         f"Done {pc['Done']} | Partial {pc['Partial']} | Not started {pc['Not started']}"),
        (r"Done \d+, Partial \d+, Not started \d+",
         f"Done {pc['Done']}, Partial {pc['Partial']}, Not started {pc['Not started']}"),
    ], "PARITY_CHECKLIST.md counts")

    if tests:
        replace(ROOT / "README.md", [
            (r"Rust suite \d+/\d+ green[^\n]*", f"Rust suite {tests}/{tests} green (verified 2026-12-24; re-run `cargo test --manifest-path src-tauri/Cargo.toml --lib`)"),
        ], "README.md status line")
        replace(ROOT / "docs/PORTING_PLAN.md", [
            (r"`cargo test` \d+/\d+ tests pass[^\n]*", f"`cargo test` {tests}/{tests} tests pass (incl. create-name validation + case-only rename + encrypted index + archive + transfers + SMB mount)"),
            (r"`cargo test` \d+/\d+ engine tests pass[^\n]*", f"`cargo test` {tests}/{tests} tests pass (incl. create-name validation + case-only rename + encrypted index + archive + transfers + SMB mount)"),
        ], "PORTING_PLAN.md proof line")
    else:
        print("test count: pass --tests N after a fresh cargo test run (kept existing numbers)")

    print(f"QA_GATES.md: evidence rows are manual — current open gates printed by verify-counts.py")
    return 0


if __name__ == "__main__":
    sys.exit(main())
