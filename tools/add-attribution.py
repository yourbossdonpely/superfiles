#!/usr/bin/env python3
"""Ensure every owned source file carries Don PELY's GPL-3.0 §7(b) attribution.

Adds (only where missing) the standard header:
  Super Files by Don PELY — <one-line description>
  Copyright (C) 2026 Don PELY
  This program is free software under GPL-3.0(+ §7(b) attribution preservation; see NOTICE.md)
  ... warranty disclaimer pointer ...

Skips: ui/vendor/**, upstream/, node_modules/, target/, .100x/, generated
files, binary files. Idempotent. Run: python tools/add-attribution.py
"""
import pathlib

ROOT = pathlib.Path(__file__).resolve().parent.parent

RS_HDR = """// Super Files by Don PELY
// Copyright (C) 2026 Don PELY
//
// This program is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or (at your
// option) any later version, WITH the additional term in GPLv3 section
// 7(b) requiring preservation of the author attribution
// "Super Files by Don PELY — Copyright (C) 2026 Don PELY" in this material
// and in Appropriate Legal Notices. See NOTICE.md.
// This program is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
// General Public License for more details.

"""
JS_HDR = """/* Super Files by Don PELY
   Copyright (C) 2026 Don PELY
   Free software under GPL-3.0 with the GPLv3 §7(b) additional term requiring
   preservation of the attribution "Super Files by Don PELY — Copyright (C)
   2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY WARRANTY. */
"""
PY_HDR = '''"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

'''
HTML_COMMENT = "<!-- Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md) -->\n"
CSS_HDR = "/* Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md) */\n"
PS_HDR = "# Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md)\n"
TOML_HDR = "# Super Files by Don PELY — Copyright (C) 2026 Don PELY — GPL-3.0 §7(b) attribution must be preserved (see NOTICE.md)\n"

SKIP_DIRS = {"vendor", "upstream", "node_modules", "target", ".100x", ".git"}
HDRS = {".rs": RS_HDR, ".js": JS_HDR, ".py": PY_HDR, ".html": HTML_COMMENT, ".css": CSS_HDR, ".ps1": PS_HDR, ".toml": TOML_HDR}


def should_skip(p: pathlib.Path) -> bool:
    return any(part in SKIP_DIRS for part in p.parts)


def main():
    changed = []
    for root_name in ("src-tauri/src", "ui", "tools"):
        root = ROOT / root_name
        if not root.exists():
            continue
        for p in sorted(root.rglob("*")):
            if not p.is_file() or p.suffix not in HDRS or should_skip(p):
                continue
            try:
                text = p.read_text(encoding="utf-8")
            except (UnicodeDecodeError, OSError):
                continue
            head = text[:1200]
            if "Don PELY" in head and "Copyright (C) 2026 Don PELY" in head:
                continue
            hdr = HDRS[p.suffix]
            # Shebang files: insert after shebang line.
            if text.startswith("#!") and p.suffix in (".py", ".ps1"):
                nl = text.find("\n")
                new = text[: nl + 1] + hdr + text[nl + 1:]
            elif p.suffix == ".html":
                idx = text.lower().find("<head")
                if idx >= 0:
                    nl = text.find("\n", idx)
                    new = text[: nl + 1] + hdr + text[nl + 1:] if nl >= 0 else hdr + text
                else:
                    new = hdr + text
            else:
                new = hdr + text
            p.write_text(new, encoding="utf-8")
            changed.append(str(p.relative_to(ROOT)))
    for c in changed:
        print("attributed:", c)
    print(f"Done. {len(changed)} file(s) updated.")


if __name__ == "__main__":
    main()
