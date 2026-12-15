#!/usr/bin/env python3
"""Verify the Super Files by Dom Pelley foundation documents.

Checks (the one thing that must not break for this foundation):
- README names the project and its GPL-3.0 license and upstream attribution
- LICENSE is intact GPL-3.0 text
- NOTICE retains the upstream MIT copyright (Cristian Pufu) and the
  Dom Pelley GPL-3.0 copyright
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
check("README title is Super Files by Dom Pelley",
      readme.startswith("# Super Files by Dom Pelley"))
check("README states GPL-3.0", "GPL-3.0" in readme)
check("README attributes upstream Cristian Pufu", "Cristian Pufu" in readme)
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
check("NOTICE carries Dom Pelley copyright", "Copyright © 2026 Dom Pelley" in notice)

plan = read("docs/PORTING_PLAN.md")
check("PORTING_PLAN exists", bool(plan))
check("PORTING_PLAN compares Electron and Tauri",
      "Electron" in plan and "Tauri" in plan)
check("PORTING_PLAN covers all three platforms",
      all(w in plan for w in ("Windows", "macOS", "Linux")))

for rel in ("tools/check-env.ps1", "tools/clone-upstream.ps1",
            "tools/fetch-gpl3.ps1", "tools/verify-foundation.py",
            "tools/README.md"):
    check(f"{rel} exists", (ROOT / rel).exists())

print()
if failures:
    print(f"{len(failures)} check(s) FAILED")
    sys.exit(1)
print("All foundation checks passed.")
