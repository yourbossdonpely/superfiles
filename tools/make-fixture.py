#!/usr/bin/env python3
"""Super Files by Don PELY
Copyright (C) 2026 Don PELY

Free software under GPL-3.0 with the GPLv3 section 7(b) additional term
requiring preservation of the attribution "Super Files by Don PELY —
Copyright (C) 2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY
WARRANTY; see the GNU General Public License for more details.
"""

"""Create the deterministic Super Files demo/test fixture tree.

Target (relative to the repository root, regardless of the current
working directory)::

    .100x/fixture/

Contents:
- Nested project trees: Projects/web-app and Projects/rust-cli
- Photos/2026 (month subfolders), Documents (reports/notes)
- 600 small main-corpus files (.txt/.md/.json/.png/.zip)
- One folder with 2,000 tiny files (Performance/2000-files) for
  list-performance testing
- A 12-level deep path, an empty folder, and files whose names
  contain spaces and non-ASCII (unicode) characters

Usage::

    python tools/make-fixture.py

Safety and determinism:
- Idempotent: re-running deletes only ``.100x/fixture/`` and then
  recreates it. Nothing outside ``.100x/fixture/`` is ever touched;
  the target is validated before any deletion and the script aborts
  if the resolved target is not exactly ``<repo>/.100x/fixture``.
- Deterministic: file names and contents are derived from fixed
  labels (hash-based), PNG/ZIP payloads are generated with fixed
  bytes, and timestamps are pinned, so two runs produce the same
  tree (same names, sizes, and bytes).
- Python 3 standard library only.
"""
import binascii
import hashlib
import io
import json
import os
import shutil
import struct
import sys
import zipfile
import zlib
from collections import Counter
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
FIXTURE_PARENT = REPO_ROOT / ".100x"
FIXTURE_ROOT = FIXTURE_PARENT / "fixture"

FIXED_EPOCH = 1767225600  # 2026-01-01T00:00:00Z, pinned for determinism

# --- Main corpus: 600 small files -------------------------------------------
# (relative directory, file count, filename prefix, extension rotation pool)
WEB_EXTENSIONS = ("txt", "md", "json", "txt", "md", "png", "txt", "json", "zip", "md")
RUST_EXTENSIONS = ("txt", "md", "txt", "json", "md", "txt", "json", "zip", "txt", "md")
PHOTO_EXTENSIONS = ("png", "png", "png", "png", "txt", "png", "png", "json", "png", "zip")
DOC_EXTENSIONS = ("txt", "md", "json", "zip", "txt", "md", "txt", "json", "md", "txt")

SECTIONS = [
    (Path("Projects/web-app/src/components"), 50, "component", WEB_EXTENSIONS),
    (Path("Projects/web-app/src/utils"), 40, "util", WEB_EXTENSIONS),
    (Path("Projects/web-app/src/pages"), 30, "page", WEB_EXTENSIONS),
    (Path("Projects/web-app/public/assets"), 30, "asset", WEB_EXTENSIONS),
    (Path("Projects/web-app/docs"), 30, "guide", WEB_EXTENSIONS),
    (Path("Projects/rust-cli/src"), 60, "module", RUST_EXTENSIONS),
    (Path("Projects/rust-cli/tests"), 40, "test", RUST_EXTENSIONS),
    (Path("Projects/rust-cli/crates/core/src"), 20, "core", RUST_EXTENSIONS),
    (Path("Projects/rust-cli/docs"), 20, "manual", RUST_EXTENSIONS),
    (Path("Photos/2026/2026-01"), 40, "photo-jan", PHOTO_EXTENSIONS),
    (Path("Photos/2026/2026-02"), 40, "photo-feb", PHOTO_EXTENSIONS),
    (Path("Photos/2026/2026-03"), 40, "photo-mar", PHOTO_EXTENSIONS),
    (Path("Photos/2026/2026-04"), 40, "photo-apr", PHOTO_EXTENSIONS),
    (Path("Documents/reports/2025"), 40, "report-2025", DOC_EXTENSIONS),
    (Path("Documents/reports/2026"), 40, "report-2026", DOC_EXTENSIONS),
    (Path("Documents/notes"), 40, "note", DOC_EXTENSIONS),
]
MAIN_CORPUS_COUNT = sum(count for _, count, _, _ in SECTIONS)  # 600

# --- Extra fixtures ----------------------------------------------------------
DEEP_LEVELS = 12  # one file per level; the deepest is leaf-at-bottom.txt
DEEP_FILE_COUNT = DEEP_LEVELS

UNICODE_DIR = Path("Names With Spaces") / "Ünïcödé Files"
UNICODE_FILES = [
    "my report final.txt",
    "café notes.md",
    "naïve résumé — final.json",
    "日本語 ファイル.txt",
    "smörgåsbröd ünïcödé.md",
    "photo 2026 — été.png",
    "archive (copy 2).zip",
    "résumé (final) — copy.txt",
    "Москва отчёт.md",
    "Ωμέγα report.json",
]
EMPTY_DIR = Path("Empty")

PERF_DIR = Path("Performance") / "2000-files"
PERF_FILE_COUNT = 2000

ROOT_README = "README-fixture.txt"
EXPECTED_TOTAL_FILES = (
    MAIN_CORPUS_COUNT
    + PERF_FILE_COUNT
    + DEEP_FILE_COUNT
    + len(UNICODE_FILES)
    + 1  # README-fixture.txt
)


# --- Deterministic payload helpers -------------------------------------------

def seed_text(label, size):
    """Return `size` bytes of deterministic text derived from `label`."""
    chunks = []
    total = 0
    counter = 0
    while total < size:
        digest = hashlib.sha256(f"{label}:{counter}".encode("utf-8")).hexdigest()
        chunks.append(digest)
        total += len(digest)
        counter += 1
    return "".join(chunks)[:size]


def tiny_png(label):
    """Return the bytes of a valid deterministic 8x8 RGB PNG."""
    seed = hashlib.sha256(label.encode("utf-8")).digest()
    red, green, blue = seed[0], seed[1], seed[2]

    def chunk(tag, data):
        crc = binascii.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", 8, 8, 8, 2, 0, 0, 0)  # 8x8, 8-bit RGB
    row = b"\x00" + bytes((red, green, blue)) * 8  # filter byte + 8 pixels
    idat = zlib.compress(row * 8, level=9)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", idat)
        + chunk(b"IEND", b"")
    )


def tiny_zip(label):
    """Return the bytes of a valid deterministic ZIP holding one text file."""
    buffer = io.BytesIO()
    info = zipfile.ZipInfo("inner.txt", date_time=(1980, 1, 1, 0, 0, 0))
    info.compress_type = zipfile.ZIP_DEFLATED
    info.create_system = 0
    info.external_attr = 0o644 << 16
    with zipfile.ZipFile(buffer, "w", compression=zipfile.ZIP_DEFLATED,
                         compresslevel=9) as archive:
        archive.writestr(info, f"fixture zip payload: {label}\n{seed_text(label, 200)}\n")
    return buffer.getvalue()


def payload_for(path, label):
    """Build deterministic file bytes for `path` based on its extension."""
    ext = path.suffix.lower()
    if ext == ".png":
        return tiny_png(label)
    if ext == ".zip":
        return tiny_zip(label)
    if ext == ".json":
        doc = {
            "name": path.name,
            "indexLabel": label,
            "fixture": "Super Files by Don PELY",
            "generatedBy": "tools/make-fixture.py",
            "seed": hashlib.sha256(label.encode("utf-8")).hexdigest()[:16],
        }
        return (json.dumps(doc, indent=2, sort_keys=True, ensure_ascii=False) + "\n").encode("utf-8")
    if ext == ".md":
        text = (
            f"# {path.stem}\n\n"
            f"Fixture file `{path.name}` (label: {label}).\n\n"
            f"- deterministic: yes\n"
            f"- seed: {seed_text(label, 60)}\n"
        )
        return text.encode("utf-8")
    # .txt and anything else
    text = (
        f"fixture file: {path.name}\n"
        f"label: {label}\n"
        f"{seed_text(label, 400)}\n"
    )
    return text.encode("utf-8")


def write_file(path, label):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(payload_for(path, label))
    os.utime(path, ns=(FIXED_EPOCH * 1_000_000_000, FIXED_EPOCH * 1_000_000_000))


# --- Safe reset of the fixture root ------------------------------------------

def _chmod_and_retry(func, path, _exc_info):
    os.chmod(path, 0o700)
    func(path)


def reset_fixture_root():
    # Validate lexically first: the target must be exactly <repo>/.100x/fixture.
    if FIXTURE_ROOT.name != "fixture" or FIXTURE_ROOT.parent != FIXTURE_PARENT:
        raise SystemExit(f"Refusing to delete unexpected target: {FIXTURE_ROOT}")
    # A symlink/junction named "fixture" could point outside the repo; never
    # follow it - just remove the link itself.
    is_junction = getattr(FIXTURE_ROOT, "is_junction", lambda: False)()
    if FIXTURE_ROOT.is_symlink() or is_junction:
        FIXTURE_ROOT.unlink()
    elif FIXTURE_ROOT.exists():
        # Resolve and re-check so a redirected parent cannot aim deletion
        # outside .100x/fixture.
        expected = (FIXTURE_PARENT.resolve() / "fixture")
        if FIXTURE_ROOT.resolve() != expected:
            raise SystemExit(f"Refusing to delete unexpected target: {FIXTURE_ROOT.resolve()}")
        if FIXTURE_ROOT.is_dir():
            # onerror was deprecated in favour of onexc in Python 3.12.
            kwarg = "onexc" if sys.version_info >= (3, 12) else "onerror"
            shutil.rmtree(FIXTURE_ROOT, **{kwarg: _chmod_and_retry})
        else:
            FIXTURE_ROOT.unlink()
    if FIXTURE_ROOT.exists() or FIXTURE_ROOT.is_symlink():
        raise SystemExit(f"Could not clear old fixture at {FIXTURE_ROOT}")
    FIXTURE_ROOT.mkdir(parents=True)


# --- Tree construction ---------------------------------------------------------

def build_tree():
    if MAIN_CORPUS_COUNT != 600:
        raise SystemExit(f"Section counts must total 600, got {MAIN_CORPUS_COUNT}")

    # Main corpus (600 files across Projects/, Photos/2026/, Documents/).
    for rel_dir, count, prefix, pool in SECTIONS:
        for i in range(count):
            ext = pool[i % len(pool)]
            name = f"{prefix}-{i + 1:03d}.{ext}"
            write_file(FIXTURE_ROOT / rel_dir / name, f"{rel_dir}/{name}")

    # Deep path: Deep/level-01/.../level-12/leaf-at-bottom.txt (12 levels).
    deep_dir = FIXTURE_ROOT / "Deep"
    current = deep_dir
    for level in range(1, DEEP_LEVELS + 1):
        current = current / f"level-{level:02d}"
        name = "leaf-at-bottom.txt" if level == DEEP_LEVELS else f"deep-level-{level:02d}.txt"
        write_file(current / name, f"Deep/level-{level:02d}/{name}")

    # Spaces / unicode names.
    for name in UNICODE_FILES:
        write_file(FIXTURE_ROOT / UNICODE_DIR / name, f"{UNICODE_DIR}/{name}")

    # Empty folder (for the empty-folder QA case).
    (FIXTURE_ROOT / EMPTY_DIR).mkdir(parents=True, exist_ok=True)

    # Performance folder: 2,000 tiny files.
    perf_path = FIXTURE_ROOT / PERF_DIR
    perf_path.mkdir(parents=True, exist_ok=True)
    for i in range(PERF_FILE_COUNT):
        target = perf_path / f"file-{i:04d}.txt"
        body = f"perf file {i:04d}\n{seed_text(f'perf-{i:04d}', 48)}\n"
        target.write_bytes(body.encode("utf-8"))
        os.utime(target, ns=(FIXED_EPOCH * 1_000_000_000, FIXED_EPOCH * 1_000_000_000))

    # Root README inside the fixture (explains the tree to a human opening it).
    readme = (
        "Super Files fixture (generated)\n"
        "===============================\n\n"
        "Generated by tools/make-fixture.py. Safe to browse, rename, trash,\n"
        "and delete inside this folder - regenerate it any time with:\n\n"
        "    python tools/make-fixture.py\n\n"
        f"Main corpus files: {MAIN_CORPUS_COUNT} (Projects/, Photos/2026/, Documents/)\n"
        f"Performance files: {PERF_FILE_COUNT} (Performance/2000-files/)\n"
        f"Deep path files:   {DEEP_FILE_COUNT} (Deep/level-01 ... level-{DEEP_LEVELS:02d}/)\n"
        f"Spaces/unicode:    {len(UNICODE_FILES)} ({UNICODE_DIR}/)\n"
        "Empty folder:      Empty/\n"
    )
    write_file(FIXTURE_ROOT / ROOT_README, "README-fixture")

    # Pin directory timestamps too (deepest first so parents keep theirs).
    for dirpath, _dirnames, _filenames in os.walk(FIXTURE_ROOT, topdown=False):
        os.utime(dirpath, ns=(FIXED_EPOCH * 1_000_000_000, FIXED_EPOCH * 1_000_000_000))


# --- Verification + summary -----------------------------------------------------

def count_files_under(path):
    return sum(1 for _ in path.rglob("*") if _.is_file())


def main():
    reset_fixture_root()
    build_tree()

    dir_count = 0
    file_count = 0
    total_bytes = 0
    by_extension = Counter()
    for dirpath, dirnames, filenames in os.walk(FIXTURE_ROOT):
        dir_count += 1  # includes the fixture root itself
        for name in filenames:
            p = Path(dirpath) / name
            file_count += 1
            total_bytes += p.stat().st_size
            by_extension[p.suffix.lower() or "(none)"] += 1

    perf_count = count_files_under(FIXTURE_ROOT / PERF_DIR)
    corpus_count = sum(
        count_files_under(FIXTURE_ROOT / top)
        for top in ("Projects", "Photos", "Documents")
    )
    deep_leaf = FIXTURE_ROOT / "Deep" / "/".join(
        f"level-{level:02d}" for level in range(1, DEEP_LEVELS + 1)
    ) / "leaf-at-bottom.txt"

    failures = []
    if file_count != EXPECTED_TOTAL_FILES:
        failures.append(f"total files {file_count} != expected {EXPECTED_TOTAL_FILES}")
    if corpus_count != MAIN_CORPUS_COUNT:
        failures.append(f"main corpus {corpus_count} != expected {MAIN_CORPUS_COUNT}")
    if perf_count != PERF_FILE_COUNT:
        failures.append(f"performance files {perf_count} != expected {PERF_FILE_COUNT}")
    if not deep_leaf.is_file():
        failures.append(f"missing deep leaf: {deep_leaf}")
    if not (FIXTURE_ROOT / UNICODE_DIR).is_dir():
        failures.append(f"missing unicode folder: {UNICODE_DIR}")
    if not (FIXTURE_ROOT / EMPTY_DIR).is_dir():
        failures.append(f"missing empty folder: {EMPTY_DIR}")

    print(f"Fixture created: {FIXTURE_ROOT}")
    print(f"Directories (including fixture root): {dir_count}")
    print(f"Files: {file_count}")
    print(f"Total bytes: {total_bytes} ({total_bytes / (1024 * 1024):.2f} MiB)")
    print("By extension:")
    for ext in sorted(by_extension):
        print(f"  {ext}: {by_extension[ext]}")
    print(f"Main corpus (Projects+Photos+Documents): {corpus_count}")
    print(f"{PERF_DIR}: {perf_count}")
    print(f"Deep path: Deep/level-01 ... level-{DEEP_LEVELS:02d}/leaf-at-bottom.txt")
    print(f"{UNICODE_DIR}: {len(UNICODE_FILES)} files")
    print(f"{EMPTY_DIR}: 0 files (empty folder)")

    if failures:
        print()
        print("Fixture verification FAILED:")
        for failure in failures:
            print(f"  FAIL  {failure}")
        return 1
    print()
    print("Fixture verification passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
