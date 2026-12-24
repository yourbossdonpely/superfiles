#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Verify the Super Files by Don PELY foundation documents.

Checks (the one thing that must not break for this foundation):
- README names the project and its GPL-3.0 license and upstream attribution
- LICENSE is intact GPL-3.0 text
- NOTICE retains the upstream MIT copyright (Cristian Pufu) and the
  Don PELY GPL-3.0 copyright
- docs/PORTING_PLAN.md covers Windows, macOS, Linux, Electron, Tauri
- tools/ contains the documented helper scripts

Exits 0 when every check passes, 1 otherwise. Stdlib only.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
failures = []


def check(label, ok):
    print(f"{'PASS' if ok else 'FAIL'}  {label}")
    if not ok:
        failures.append(label)


def read(rel):
    p = ROOT / rel
    return p.read_text(encoding="utf-8", errors="ignore") if p.exists() else ""


readme = read("README.md")
check("README exists", bool(readme))
check("README title is Super Files by Don PELY",
      readme.startswith("# Super Files by Don PELY")
      or '<h1 align="center">Super Files by Don PELY</h1>' in readme[:2000])
check("README states GPL-3.0", "GPL-3.0" in readme)
check("README attributes upstream Cristian Pufu", "Cristian Pufu" in readme)
check("author name is Don PELY (owner correction 2026-12-23)",
      "Don PELY" in readme and "Dom Pelley" not in readme)
check("README mentions Windows, macOS and Linux",
      all(w in readme for w in ("Windows", "macOS", "Linux")))

license_text = read("LICENSE")
check("LICENSE exists", bool(license_text))
check("LICENSE is GPL-3.0", "GNU GENERAL PUBLIC LICENSE" in license_text
      and "Version 3, 29 June 2007" in license_text)
check("LICENSE text is complete", "END OF TERMS AND CONDITIONS" in license_text)

notice = read("NOTICE.md")
check("NOTICE retains upstream MIT copyright",
      "Copyright (c) 2026 Cristian Pufu" in notice and "MIT License" in notice)
check("NOTICE carries Don PELY copyright", "Copyright © 2026 Don PELY" in notice)
check("NOTICE carries required GPLv3 7(b) attribution term",
      "7(b)" in notice and "Don PELY" in notice and "preserv" in notice.lower())
check("LICENSE stays verbatim GPL-3.0 (name lives in NOTICE/headers per FSF)",
      "GNU GENERAL PUBLIC LICENSE" in license_text and "Version 3, 29 June 2007" in license_text)
# Every owned source file must carry the attribution header (tools/add-attribution.py).
_missing = []
for _root in ("src-tauri/src", "ui", "tools"):
    for _p in (ROOT / _root).rglob("*"):
        if not _p.is_file() or _p.suffix not in (".rs", ".js", ".py", ".ps1", ".css"):
            continue
        if "vendor" in _p.parts:
            continue
        _head = _p.read_text(encoding="utf-8", errors="ignore")[:1200]
        if "Don PELY" not in _head or "Copyright (C) 2026 Don PELY" not in _head:
            _missing.append(str(_p.relative_to(ROOT)))
if _missing:
    print("  missing attribution in:", ", ".join(_missing[:8]))
check("every owned source file carries Don PELY attribution header", not _missing)

plan = read("docs/PORTING_PLAN.md")
check("PORTING_PLAN exists", bool(plan))
check("PORTING_PLAN compares Electron and Tauri",
      "Electron" in plan and "Tauri" in plan)
check("PORTING_PLAN covers all three platforms",
      all(w in plan for w in ("Windows", "macOS", "Linux")))

for rel in ("tools/check-env.ps1", "tools/clone-upstream.ps1",
            "tools/fetch-gpl3.ps1", "tools/verify-foundation.py",
            "tools/make-fixture.py", "tools/make-icon.py", "tools/smoke.ps1",
            "tools/README.md"):
    check(f"{rel} exists", (ROOT / rel).exists())

pkg = read("package.json")
check("package.json is Super Files (Tauri scripts)",
      '"super-files-by-don-pely"' in pkg and "tauri build" in pkg)
cargo = read("src-tauri/Cargo.toml")
check("Cargo project depends on tauri + trash (Rust core)",
      "tauri" in cargo and "trash" in cargo)
check("Rust filesystem engine present",
      (ROOT / "src-tauri/src/fs_engine.rs").exists())
check("Rust command layer present",
      (ROOT / "src-tauri/src/lib.rs").exists())
for rel in ("ui/index.html", "ui/styles.css", "ui/app.js", "ui/themes.json"):
    check(f"{rel} exists", (ROOT / rel).exists())
runbook = read("docs/RUNBOOK.md")
check("RUNBOOK exists with the hardcoded sub-agent gate",
      "Sub-agent gate (hardcoded)" in runbook
      and "Heavy" in runbook and "Light" in runbook
      and "spawn" in runbook.lower())
check("RUNBOOK gate routes heavy jobs to sub-agents, light jobs sequential",
      "sub-agents mandatory" in runbook and "sequentially" in runbook)

ledger = read("docs/guide/implementation.md")
check("implementation ledger exists (hard gate, owner 2026-12-23)",
      "Implementation ledger" in ledger
      and "IMP-###" in ledger
      and "GitHub issue" in ledger)
check("implementation ledger tracks statuses for backlog",
      "Not started" in ledger and "Partial" in ledger and "Done" in ledger)

check("commit-immediately gate exists (RUNBOOK s3b)",
      "Commit-immediately gate (hardcoded)" in read("docs/RUNBOOK.md")
      and "committed immediately" in read("docs/RUNBOOK.md"))
check("check-clean gate script exists",
      (ROOT / "tools/check-clean.ps1").exists())

rel_yml = read(".github/workflows/release.yml")
check("release workflow builds Windows, macOS and Linux",
      all(w in rel_yml for w in ("windows", "macos", "ubuntu"))
      and "build:win" in rel_yml and "build:mac" in rel_yml and "build:linux" in rel_yml)

print()
if failures:
    print(f"{len(failures)} check(s) FAILED")
    sys.exit(1)
print("All foundation checks passed.")
