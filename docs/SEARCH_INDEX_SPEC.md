# Search index spec (Phase 2) — Super Files by Dom Pelley

Design for porting upstream Strata Files' instant search one-to-one into the
Rust backend. Phase 1 ships only the filename walk:
`fs_engine::search_names` (`src-tauri/src/fs_engine.rs`) — a stack walk from
one `root`, case-insensitive substring on the entry name, symlinks never
followed, dirs named `.git` / `node_modules` / `target` / `.cache` skipped,
sorted by depth then name, capped by `limit`, wrapped in `lib.rs` as
`search_names` via `spawn_blocking`. The UI (`ui/app.js`) already has the
search-results mode this spec plugs into: `S.searchMode`
(`"folder"` = in-memory filter of the loaded folder, `"all"` = backend search
scoped to Home), `S.searchResults`, a 180 ms debounce, a `searchSeq` guard so
late results never win, `limit: 500`, and the filter note in `renderStatus()`.

This spec replaces the walk with a persistent SQLite FTS5 index for the
"all files" scope. The walk stays as the fallback for folders the index does
not cover and while the index is still building (upstream does the same:
`FolderSearch` reads folders outside the index directly).

Sources read: upstream `docs/index-maintenance.md`,
`docs/search-filters.md`, `docs/settings-search.md`,
`Sources/Strata/Index/` (`FileIndex.swift`, `IndexStore.swift`,
`IndexSearch.swift`, `NaturalQuery.swift`, `SearchTerms.swift`,
`SpotlightSearch.swift`, `IndexPersistence.swift`, `IndexDatabase.swift`,
`FileIndex` config section), upstream `AGENTS.md` §"Index storage",
`Sources/Strata/Model/SecureStorage.swift`, `SavedSearches.swift`,
`AI/QueryInterpreter.swift`, this repo's `docs/QA_GATES.md` (PG-4),
`docs/PORTING_PLAN.md` parity matrix ("Instant search index … own SQLite FTS
index", Phase 2), and `ui/app.js`.

---

## 1. Upstream behaviour (what we are porting)

### 1.1 What the index is

`FileIndex` is "instant folder sizes and search across the home folder and
Applications". The filename/metadata index (`StrataIndex`) is **not** a
content index: `IndexStore` is a columnar in-memory tree (parent /
firstChild / nextSibling / nameStart / nameLength / size / allocated /
fileCount / mtime / fileKey / flags / names — about 48 bytes + the name per
entry, children always get larger ids than parents so folder sizes aggregate
in one reverse pass). Per entry it records only:

- name (raw bytes; a `unicodeName` flag when non-ASCII, so search folds it)
- logical size (files) / subtree total (folders, after aggregation),
  allocated size, file count under a folder
- `mtime` (32-bit), the filesystem file key folded to 32 bits (tells a
  folder swapped into a name apart from the one that was there)
- flags: directory, package, symlink, hidden, **noise**, deleted,
  unicodeName, unknownAllocation, unreadDirectory, mountPoint

File **contents** are indexed elsewhere and searched separately: plain words
with no filters run the name search first, then a content/semantic search
(`SemanticIndex`, plus Dock search) merges matches "by content" after the
name hits (`PaneSearch.contentMatches`); a leading-dot term or any explicit
filter makes the query name-only (`IndexQuery.searchesContent`). Spotlight
adds file-metadata conditions the index does not record (§1.4).

### 1.2 Index roots, exclusions, noise

- **Roots:** exactly `[home, "/Applications"]` (`FileIndex.roots(home:)`,
  real/canonical paths, home first). Anything else — another disk, `/tmp`,
  an external volume — is searched by a direct folder read
  (`FolderSearch`), which takes the indexed parts inside it (e.g. home
  inside `/`) from the index and reads the rest itself.
- **User exclusions** (Settings ▸ Search & Index, at most 100): whole-path
  , case-insensitive coverage — the folder and everything inside it. Scan,
  events, refreshes and views all ask the same one rule. An excluded folder
  stays in the index as a *never-read* entry: no size shown, no walk started
  until asked (Inspector / Calculate Size). Excluding empties it at once and
  compacts ~1 s later; un-excluding re-indexes it through its parent folder.
  >1,024 saved exclusions (or an over-long path) means the saved index is not
  trusted → rescan.
- **Built-in exclusions:** Strata's own storage and caches dirs, container
  copies, server copies and clipboard staging roots, and — without Full Disk
  Access — the guarded relatives `Desktop`, `Documents`, `Downloads`,
  `Library/Containers`, `Library/Group Containers`,
  `Library/Mobile Documents`, `Pictures/Photos Library.photoslibrary`,
  `.Trash` (until the user has opened them in Strata). Our equivalents are
  named in §2.3.
- **Mounted volumes inside a root** (network share, disk image, external
  disk mounted in home) are excluded like a user exclusion for as long as
  they are mounted. The set comes from the system's mount table, read by the
  index worker only, before anything is read; a newly mounted volume drops
  what the index held of it, an unmounted one is re-read.
- **Noise ≠ excluded.** Noise folders are descended into and indexed (so
  folder sizes still work) but kept out of default search results. Noise is:
  `~/Library` as a whole, folder names `node_modules`, `.git`, `.hg`, `.svn`,
  `DerivedData`, `__pycache__`, `.venv`, `venv`, `.gradle`, `.next`, `.nuxt`,
  `.turbo`, `.cache`, `Caches`, `.npm`, `.yarn`, `.pnpm-store`, `.build`,
  `.swiftpm`, `.Trash`, `.godot`, `.mypy_cache`, `.pytest_cache`,
  `.ruff_cache`, `Pods`; build output beside its marker file (`target` next
  to `Cargo.toml`/`pom.xml`, `bin`/`obj` next to `*.csproj`/`*.fsproj`,
  `dist`/`out`/`coverage` next to `package.json`, `build` next to
  `build.gradle[.kts]`); and the insides of opaque packages (`.app`,
  `.framework`, `.photoslibrary`, `.pages`, … — the package itself stays
  searchable, its internals are implementation detail). A *leading dot*
  includes hidden names only; naming a noise/build folder (`in:target`) or
  scoping a search inside one includes its contents.
- **Hidden:** dot-prefixed names (inherited down the tree). Excluded from
  search by default, for sizes still counted.
- **Unread folders:** a folder only in the cloud (dataless — reads are made
  on threads told never to materialise, `EDEADLK`), unreadable, or given up
  after 30 s without progress (`ETIMEDOUT`, ≤32 given-up reads at a time,
  roots always waited for) stays as a never-read entry with no total: views
  show no size and start no walk until asked; first change re-reads it whole.
- **Index off:** the worker ends, nothing is indexed/watched/kept, the saved
  index file (and stale temporaries) is removed on the worker's own queue,
  and turning it back on starts a fresh scan once the old worker has ended.
  "Search across the Mac", Recents and Duplicates then say they need the
  index. The content index keeps its own file but its gathering stops.
  Launching with the index off removes a previously saved index.

### 1.3 Maintenance (why it stays correct)

- FSEvents feed folder refreshes (aggregated, ≤4,096 folders between
  deliveries, ≤128 requests per worker batch, repeats share). Changes inside
  already-read cache/build trees wait for 5 s of quiet (30 s max) — the
  "wait for quiet" tier; everything else is the fast tier.
- The saved index records the event cursor **and** the per-volume journal
  identity it belongs to. At launch it replays "what changed while Strata
  was closed" only if every root's volume still has that journal; otherwise
  it compares the roots with disk (reconcile). Lost events are never treated
  as ordinary changes: recovery waits for 10 s of quiet (forced after
  10 min), replays from a point ≥1 min before the first report, and falls
  back to a root comparison when the journal changed or replay fails.
- Persistence: live columns in memory; SQLCipher base snapshot in 16 KiB
  blocks; each checkpoint commits changed values **and** the event cursor in
  one transaction (1-minute timer; sleep/quit/loss save sooner). Folds update
  the base and retire rows atomically; write budgets are release-gated
  (90 MiB physical / 75 MiB logical over 240 checkpoints in the repair
  suite). A missing/unusable index or changed roots → new scan. v9→v10
  import preserves entry ids and checkpoint.

### 1.4 Query syntax

Explicit syntax always wins over plain English. Word-splitting is
`SearchTerms.split`: quotes group phrases, `\"`/`\\` escapes round-trip (this
is what the Filters popover edits against).

| Form |meaning|
|---|---|
| `invoice` | plain words: every word must appear in the name (substring, folded), |
| `"exact phrase"` | quoted phrase (still substring on the name) |
| `!word`, `-word` | exclude names containing the word |
| `projects/app` | path term: an ancestor folder matches `projects`, the name matches `app` (contiguous/exact components rank highest) |
| `in:~/Documents`, `in:/path` | scope to that path |
| `in:github` | scope to any enclosing folder whose name contains `github` |
| `ext:pdf;png`, `ext:pdf,png` | extension filter (split on `;,|`) |
| `*.pdf`, `*.tar.gz` | extension (+ the whole suffix `tar.gz` as a name term) |
| `kind:image` / `type:` / `is:` | kind: `folder(s)`, `file`, `image/photo/pic`, `video/movie`, `audio/music/song`, `doc(s)/document/text`, `book`, `comic`, `code/source`, `archive/zip`, `app(s)`; `kind:spreadsheet|presentation|slides|diskimage|pdfs` expand to extension groups; any other value (`kind:pdf`, `kind:swift`) is treated as an extension |
| `size:>100mb`, `size:>=`, `size:<`, `size:<=`, `size:1mb..1gb`, `size:500`, `size:empty|tiny|small|medium|large|huge` | size range; units `b,kb,mb,gb,tb` are decimal, `kib,mib,gib,tib` binary; `>` is `≥ bound+1` |
| `modified:today\|yesterday\|thisweek\|thismonth\|<7d\|>30d\|2026\|2026-10-24\|a..b` (aliases `mod:`, `date:`, `dm:`) | `mtime` range, `[after, before)`; `<7d` = younger than 7 days, `>30d` = older; durations `h,d,w,m(30d),y` |
| `regex:pat`, `re:pat` | name must match the pattern (≤500 chars; invalid pattern matches nothing; per-name 20 ms and 4 s total budgets upstream) |
| `case:`, `case:yes\|on\|match\|sensitive` / `case:off\|no\|ignore` | **Match Case**: exact letter case *and* accents (names/terms compared NFC-composed). The scope-bar checkbox adds/removes the `case:` token in the query text, so a saved search keeps it. Folder parts of `a/b` and `in:` stay case-folded either way |
| `.gitignore`, `in:target`, naming `library/node_modules/caches/deriveddata/pods/.git` | leading dot → include hidden; naming a noise word → include noise; `in:` + a build word (`target,dist,build,bin,obj,out,coverage`) → include that tree |

Matching is case- **and** diacritic-insensitive with NFC composition by
default (`café` ≡ `cafe` ≡ decomposed `Cafe` + combining acute), which is
what makes macOS decomposed filenames findable (cf. TM-03).

**Plain English.** When (and only when) no explicit filter is present,
`NaturalQuery` runs the deterministic `QueryInterpreter` rules (no model on
this path; the optional on-device model only fills leftover words in
full `interpret`). Examples upstream shows the user:

- `videos bigger than 500 MB` → Movies · Over 500 MB  *(there is no
  `bigger:` token upstream — "bigger than" is plain English for
  `size:>500mb`; §2.5 adds `bigger:`/`smaller:` as aliases for parity with
  user expectation)*
- `pdfs from last month`, `pdfs from last week` → extension `pdf` + date range
- `big videos from last month`, `pdfs from last week bigger than 10mb about
  invoices`, `notes about the Lisbon trip` (→ content query), `photos taken
  with iPhone` (→ Spotlight), `in 2024`, `since March`, `older than 30 days`,
  `named …`, `called …`

The plain reading's name matches come **first** (plain parse, limit 50 —
`"Code"`, `"Pictures"`, `"notes.txt"` are also filenames), then the
interpreted results, de-duplicated; the interpretation is shown as a
summary/chips. Sizes/dates/kinds understood from English are made explicit
when the Filters popover opens, so they survive editing; invalid/reversed
bounds never silently broaden a search.

**Filters popover** (`docs/search-filters.md`): kind, extension, size,
modification date, download source. Editable fields accept the same syntax
(`pdf,png`, `>10mb`, `1mb..1gb`, `today`, `2026-10-24`). Apply updates the
current search in place (no extra Back step); `SearchFilterDraft` preserves
unrelated terms, exclusions, quoted names, patterns and folder filters —
only changed fields are replaced.

**Spotlight-only conditions** (`SpotlightSearch`) — asked of macOS metadata
(`kMDItem*`), *not* answered by the filename index; `kind:`/`ext:`/plain
words/size/dates can narrow them:

| Syntax | Spotlight attribute |
|---|---|
| `tag:Red`, `tag:"Client X"` | `kMDItemUserTags` (Finder tags) |
| `source:github.com`, `from:github.com`, "downloaded from github" | `kMDItemWhereFroms` (saved download source; no network) |
| `camera:iphone`, `device:` | acquisition model/make ("photos taken with iPhone") |
| `author:Ana`, `by:` / `artist:"Miles Davis"` | authors / composer+authors |
| `width:>1920`, `height:<1000` | pixel dimensions |
| `pages:>20` | page count |
| `duration:>10m`, `length:` | seconds ("videos longer than 10 minutes") |

The editor refuses Spotlight combinations the index options can't express
(regex, exclusions, path filters, `case:`). Values are typed predicate
arguments, never executable predicate syntax.

**Settings search** (`docs/settings-search.md`) is a different thing: typing
a setting name in the ⌘K palette (`verify copies`, `turn off index`,
`exclude folders`) opens/scrolls to that Settings control. It is not file
search and is out of scope here beyond "the ⌘K palette must not be confused
with the search field".

### 1.5 Saved and live searches

`SavedSearch { name, query, scopePath? }` lives in preferences (JSON), shown
in the sidebar; identity is the whole triple — same name with a different
query/scope is a different search, an exact duplicate is refused. Saving
captures the **query text as typed**, so `case:`, filters and plain English
round-trip. Saved searches are **live**: results re-run when the index
changes (visible panes refresh; background tabs note what they missed and
catch up when shown). Leaving the search field returns to the folder the
search started from; typing in the list itself only filters that folder.

### 1.6 Privacy: encrypted index, keychain-held key

Upstream's rationale (`SecureStorage.swift`): the index reveals what is
inside macOS-guarded folders (Documents, Desktop, Downloads), so a plain
copy would let anything running as you read it without ever asking.

- Storage under `~/Library/Application Support/Strata` (+ caches dir),
  directories created owner-only (`0700`, never through a symlink).
- A 256-bit key lives in the **login keychain** (generic password
  `Strata Safe Storage` / `dev.strata.app`, `AfterFirstUnlockThisDeviceOnly`,
  non-synchronising). Per-store keys are HKDF-SHA256-derived
  (salt `"Strata SQLCipher"`, info = store name), so a database can't be
  transplanted to another store/machine.
- The index DB (`index-v10.sealed`) is **SQLCipher**: 32-byte raw key,
  `SQLITE_OPEN_NOFOLLOW | PRIVATECACHE | NOMUTEX`, existing files refused if
  not a regular single-link file owned by the euid, `synchronous = FULL`,
  32 MiB max value. If the keychain key is unavailable, saved state is
  *disabled* — there is no plaintext fallback. Tests inject a throwaway
  context/key and never touch application storage or the real keychain.

---

## 2. Our Rust design

### 2.1 Module layout (new code, `src-tauri/src/search_index/`)

| File | Owns |
|---|---|
| `mod.rs` | `IndexService`: enabled/root/exclusion config, worker lifecycle, status; Tauri state |
| `db.rs` | schema, pragmas, batch inserts, queries, checkpoint meta |
| `scanner.rs` | initial walk + per-folder refresh/diff (§2.4), reusing `fs_engine::entry_for` semantics (never follow symlinks) |
| `query.rs` | query parser (§2.5), plain-English subset, SQL translation, scoring |
| `watcher.rs` | `notify` subscription, coalescing, quiet-tier timers (§2.4) |
| `settings.rs` | persisted index settings (separate from the DB, survives index-off) |

`fs_engine::search_names` is **not** deleted: it becomes the folder-search
fallback (§2.7) and keeps its tests.

### 2.2 SQLite FTS5 schema

One database file, WAL mode. The `entries` table is the source of truth
(mirrors `IndexStore` columns); FTS5 narrows substring candidates; exact
upstream semantics (folding, scoring, path terms, regex, case) are verified
in SQL/Rust over the candidates, never delegated to FTS ranking alone.

```sql
CREATE TABLE meta (                       -- key/value TEXT
  key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- keys: schema_version, roots_hash, excluded_hash, scan_complete,
--       checkpoint_id (monotonic), built_ms, watcher_state

CREATE TABLE roots (
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,              -- as walked, OS separators
  device_id INTEGER NOT NULL);            -- for mount detection, §2.3

CREATE TABLE entries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,   -- stable, parent id < child id
  parent_id INTEGER NOT NULL REFERENCES entries(id),  -- -1 for roots
  root_id INTEGER NOT NULL REFERENCES roots(id),
  name TEXT NOT NULL,                     -- display name, verbatim
  name_folded TEXT NOT NULL,              -- NFC, lowercased, diacritics stripped
  stem_folded TEXT NOT NULL,              -- name_folded minus final extension
  ext TEXT,                               -- lowercased, no dot; NULL if none
  kind TEXT NOT NULL DEFAULT 'file',      -- folder|file|image|video|audio|
                                          -- document|book|comic|code|archive|app
  path TEXT NOT NULL,                     -- full path as walked
  path_folded TEXT NOT NULL,              -- '/' joined, folded components
  depth INTEGER NOT NULL,
  is_dir INTEGER NOT NULL, is_package INTEGER NOT NULL DEFAULT 0,
  is_symlink INTEGER NOT NULL DEFAULT 0,
  is_hidden INTEGER NOT NULL DEFAULT 0,
  is_noise INTEGER NOT NULL DEFAULT 0,
  is_mountpoint INTEGER NOT NULL DEFAULT 0,
  unread INTEGER NOT NULL DEFAULT 0,      -- never read / read failed (§2.3)
  size INTEGER,                           -- file: logical bytes;
                                          -- dir: subtree total, NULL = unknown
  allocated_size INTEGER,                 -- NULL = unknown (upstream flags it)
  file_count INTEGER,                     -- dir: files beneath; file: 1
  mtime_ms INTEGER,                       -- from Entry.modified_ms, clamped i64
  file_key INTEGER NOT NULL DEFAULT 0);   -- unix (dev,ino) hashed / win file-id

CREATE UNIQUE INDEX entries_path ON entries(path);
CREATE INDEX entries_parent ON entries(parent_id);
CREATE INDEX entries_ext ON entries(ext);
CREATE INDEX entries_mtime ON entries(mtime_ms DESC);
CREATE INDEX entries_size ON entries(size);
CREATE INDEX entries_flags ON entries(is_noise, is_hidden, is_dir, unread);
CREATE INDEX entries_name_prefix ON entries(name_folded);

-- Trigram FTS over folded names only: substring (not just prefix/token)
-- matching, which is what `search_names` and upstream terms do.
CREATE VIRTUAL TABLE entries_fts USING fts5(
  name_folded, content='entries', content_rowid='id',
  tokenize='trigram case_sensitive 0');
-- + standard ai/ad/au triggers keeping entries_fts in sync.

CREATE TABLE saved_searches (             -- §2.6 note: mirrored to
  id INTEGER PRIMARY KEY AUTOINCREMENT,   -- localStorage, see §3
  name TEXT NOT NULL, query TEXT NOT NULL, scope_path TEXT,
  created_ms INTEGER NOT NULL);
```

Reserved for later phases (created empty in Phase 2, §2.6):

```sql
CREATE TABLE entry_tags (entry_id INTEGER NOT NULL REFERENCES entries(id),
  tag_folded TEXT NOT NULL, PRIMARY KEY(entry_id, tag_folded));
CREATE INDEX entry_tags_tag ON entry_tags(tag_folded);
CREATE TABLE entry_meta (entry_id INTEGER PRIMARY KEY REFERENCES entries(id),
  width INTEGER, height INTEGER, pages INTEGER, duration_s REAL,
  author_folded TEXT, source_folded TEXT);          -- Spotlight equivalents
```

Connection pragmas (writer): `journal_mode=WAL`, `page_size=8192` (set
before first create), `synchronous=NORMAL` (§2.8), `foreign_keys=ON`,
`temp_store=MEMORY`, `busy_timeout=5000`, `cache_size=-16000` (16 MiB —
keeps PG-6 idle memory honest; the index is *not* loaded into RAM like
upstream's columns). Schema version in `meta`; a version mismatch or
roots/exclusions hash mismatch → drop and rebuild (upstream: missing/
unusable index or changed roots requires a new scan). Path-length guard:
Windows walks use `\\?\`-prefixed paths internally where needed and store
the display path without the prefix.

**Known costs to verify in the Phase 0 spike (§3):** bundled SQLite must
report `ENABLE_FTS5` and the `trigram` tokenizer
(`PRAGMA compile_options`); trigram postings are the size driver — budget
≤200 bytes/entry averaged at 1M entries (measure; if exceeded, drop
`path_folded` from any FTS use — it is a plain column, never FTS-indexed —
and narrow FTS to `name_folded` only, which is already the design). Terms
shorter than 3 folded chars cannot use trigram (§2.5 fallback).

**Folder aggregation:** ids are assigned parent-before-child (BFS walk), so
one reverse pass after a scan fills `size`/`allocated_size`/`file_count` for
dirs (exactly upstream's `aggregate()`), batched `UPDATE`s in one
transaction. `unread`/excluded/mountpoint subtrees contribute nothing and
their ancestors' totals over the unread part are `NULL`-incomplete rather
than quietly wrong (upstream shows no size for never-read folders; our UI
already renders `—` for unknown dir size). Size/date filters therefore use
the aggregate for folders, matching upstream `passesFilters`.

### 2.3 Scan roots, exclusions, noise, placeholders

**Roots per OS** (parity with upstream `[home, /Applications]`):

| OS | Roots |
|---|---|
| Windows | `%USERPROFILE%` (`dirs::home_dir()`). Not `C:\` — `Program Files`/`Windows` are the `/Applications`+system equivalent upstream also leaves to folder search. Own state lives under profile, so own-state exclusion below matters. |
| macOS | home + `/Applications` (exactly upstream) |
| Linux | `$HOME` only (`/usr/share/applications` is a documented Phase-later candidate; upstream's second root exists to find apps, and `kind:app` parity is already macOS-only, §2.5) |

Roots are canonicalised (symlinks resolved, 2 s budget per upstream's
chosen-folder rule), de-duplicated if nested, and hashed into `meta`;
changing roots ⇒ rebuild. A root override for QA
(`SUPERFILES_INDEX_ROOTS`, `;`/`:`-separated) lets gates index the fixture
tree instead of a real profile — §2.7's PG-4 run uses it.

**Hard-excluded** (entry recorded `unread=1`, never descended — upstream's
never-read entry):

1. User exclusions from Settings (UI caps at 100; stored as real paths;
   whole-component, case-insensitive prefix match — adopted verbatim,
   including on case-sensitive Linux volumes, for parity).
2. Our own index DB dir and cache dir; OS trash locations
   (`%USERPROFILE%\.local\share\Trash`, `~/.Trash`, `$Recycle.Bin`).
3. Mounted volumes inside a root: a directory whose device id differs from
   its root's (`MetadataExt::dev()` on unix; `volume_serial_number()` on
   Windows via `std::os::windows::fs::MetadataExt`). Recorded
   `is_mountpoint=1, unread=1`; re-checked before each batch read and on
   config change, upstream-style. An explicit folder search *inside* such a
   mount still works through the fallback walk.
4. macOS guarded relatives (§1.2) when Full Disk Access is absent and the
   folder has not been opened in-app yet. (Our Phase 1 has no FDA concept;
   treat "known accessible" as "stat succeeded as this user" and revisit when
   a settings surface exists. Divergence noted, not hidden.)

**Noise** (descended, indexed for sizes, excluded from default search):
upstream's `noiseNames` list verbatim (§1.2), marker-based build-output
rules verbatim, plus per-OS cache roots that are the same idea:
`~/Library` (macOS, upstream's noise root), `%LOCALAPPDATA%\Temp` and
`%LOCALAPPDATA%\Microsoft\Windows\INetCache` (Windows),
`~/.cache` (Linux — already in `noiseNames` as `.cache`). Opaque packages:
same extension list as upstream (`.app`, `.framework`, …) — on Windows/Linux
this is mostly inert except `.app` bundles; package *contents* are noise,
the package entry itself is a searchable `kind:app` hit.

**Hidden:** dot-prefix (consistent with `fs_engine::list_dir`) plus the
Windows hidden file attribute (`MetadataExt::file_attributes() &
0x2`). Inherited down the tree, as upstream.

**Cloud placeholders — never fetched.** Phase 2 never opens file *contents*
at all (§2.6), so listing a folder that contains placeholders is safe
everywhere (upstream lists cloud-only files by name too). The risk is only
*descending* into a cloud-only folder, which can trigger a download:

- macOS: `~/Library/CloudStorage/*` and the iCloud Drive folder are recorded
  as unread entries, not descended, unless the search scope is inside them
  (then the fallback walk reads them — the user asked). A future phase can
  add the `IOPOL_MATERIALIZE_DATALESS_FILES_OFF` thread policy upstream uses.
- Windows: entries with `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS (0x400000)`
  or `OFFLINE (0x1000)` (OneDrive etc.) are indexed by name/size from
  metadata only; a recall-only *directory* is recorded unread.
- Linux: no standard placeholder attribute; mounts are caught by the
  device-id rule above. Documented divergence.

**Unreadable / hanging folders:** permission errors, broken symlinks and
disappearing entries never abort a scan — the entry is kept, `unread=1`
(for dirs), the walk continues (consistent with `search_names`/`dir_size`
already skipping unreadable subfolders). A read that stops answering cannot
be interrupted in Rust any more than in Swift; Phase 2 accepts one blocked
scanner thread per stuck folder behind a timeout-less `read_dir`, mitigated
by mount/cloud rules above, and notes upstream's 30 s give-up threads as a
later hardening item rather than porting them now.

### 2.4 Incremental updates: watcher + reconcile

**Watching.** `notify::RecommendedWatcher` (ReadDirectoryChangesW /
FSEvents / inotify per OS) on each root, recursive. Events feed a coalescer
thread (upstream's inbox: folder requests de-duplicated, bounded):

- Excluded / mountpoint / outside-root paths consume no slots (checked
  before queueing, whole-component match).
- Ordinary folders refresh promptly, batched ≤128 folder refreshes per pass
  (upstream's bound; ours is a batch size, not a correctness limit).
- **Quiet tier:** changes under a noise tree that the index has already read
  wait for 5 s without another event, 30 s max, then refresh together
  (upstream `IndexWaitingTrees`). A first-time-seen folder is read
  immediately whatever it is, so nothing is ever listed without a refresh.
- Refresh of one folder = list it (via `entry_for` semantics), diff against
  `entries WHERE parent_id=?`: insert new, update changed (name fold, size,
  mtime, flags, file_key), delete gone (+subtree). A `file_key` change at
  the same path means the item was swapped → replace the subtree. A
  never-read folder is read whole at its first change.
- Our own mutations (`lib.rs` create/rename/trash) are caught by the
  watcher; Phase 3 may also call `note_path()` after a successful command
  for immediacy — refresh-by-parent is idempotent, so double delivery is
  harmless.

Platform limits, stated plainly: inotify watch limits
(`fs.inotify.max_user_watches`) can be exhausted by a large home on Linux —
on watcher error the service degrades to reconcile-only and says so in
status instead of silently going stale. Windows' watcher buffer can
overflow during build storms — same fallback: queue a root reconcile.
FAT/exFAT and network mounts get no reliable events; reconcile covers them.

**Reconcile (the "what changed while we were closed" path).** There is no
per-volume journal cursor to replay cross-platform, so launch reconciliation
is a stat-only comparison walk (background, utility priority, cancellable):
roots and directory mtimes prune nothing for correctness (a file edit does
not change its parent dir's mtime), but creates/renames/deletes do — so the
walk is `read_dir` + `symlink_metadata` per entry comparing
`(path, size, mtime_ms, file_key, flags)` against the DB, applying diffs
folder-by-folder exactly like a refresh. Full stat walk at 1M entries is
seconds on SSD and runs in the background while search over the
already-built index keeps answering (results may trail until it finishes —
upstream likewise counts the index complete only as far as replay reached).
Also run: on watcher-loss, on demand ("Rebuild index" does a full rescan),
and a daily idle pass. Checkpoint (`meta.checkpoint_id`) is bumped inside
the same transaction as each applied batch, the SQLite analogue of
"values and event cursor together".

### 2.5 Query translation layer

`query.rs` ports upstream's parser (`IndexQuery.parse` + `SearchTerms.split`
+ the deterministic half of `NaturalQuery`/`QueryInterpreter`) into a typed
`ParsedQuery`, then translates to parameterised SQL. User text is never
spliced into SQL or FTS expressions unescaped: FTS phrase terms are built as
`"<term with " doubled>"` and bound as parameters; `LIKE` terms escape
`% _ \`.

**Folding (the `name_folded` column and all folded comparisons):** NFC →
lowercase → strip diacritics. Implemented with the `unicode-normalization`
crate (NFD, drop combining marks, lowercase) at scan time; queries fold with
the same function. This covers `café`/`cafe`/decomposed (TM-03) and is the
reason the fold lives in Rust, not in a SQLite collation (SQLite's
`NOCASE`/`LIKE` are ASCII-only).

| Parsed element | Translation |
|---|---|
| term, ≥3 folded chars | `entries_fts MATCH '"term"'` (trigram substring) **and** verify `instr(name_folded, term) > 0` |
| term, 1–2 chars or FTS unavailable | `name_folded LIKE '%term%' ESCAPE '\'` (scan; bounded by other filters when present) |
| `case:` on | replace folded verify with `instr(name, term) > 0` (byte-exact, NFC-composed name stored verbatim — Windows/macOS names are already stored composed by the OS in practice; composed on insert for macOS) |
| `!word`/`-word` | `AND instr(name_folded, excluded) = 0` (or `instr(name,…)` when `case:`) |
| `ext:a;b`, `*.ext` | `ext IN (…)` (lowercased, dotless). `*.tar.gz` also adds name term `tar.gz` |
| `kind:folder` | `is_dir=1 AND is_package=0`; `kind:file` → `is_dir=0 OR is_package=1`; `kind:app` → `is_package=1`; other kinds → `ext IN (upstream's extension sets, copied verbatim)`; unknown kind value → `ext = value`; group words (`spreadsheet`, `slides`, …) → their sets |
| `size:…` | `size >= min AND size <= max` per upstream range rules (`>` ⇒ `min = bound+1`, `empty` ⇒ `0..0`, word sizes verbatim); decimal vs binary units preserved |
| `modified:…` | `mtime_ms >= after AND mtime_ms < before`; relative dates at *day* granularity via local calendar (DST-safe), durations `h,d,w,m=30d,y`, `<7d` younger / `>30d` older |
| `in:/path` / scope param | `path >= scope AND path < scope_successor` (range on the `path` index; successor = scope with last byte incremented per separator rules) — plus auto-include noise/hidden when the scope folder itself is noise/hidden (upstream `matches()`) |
| `in:name` (scope names) | candidate prefilter `path_folded LIKE '%/name/%'` (leading `/` normalised), exact component check in Rust |
| `a/b` path terms | prefilter as above for leading parts; Rust verifies ancestor components in order, last part against the name (case rules per upstream: ancestors folded always, name follows `case:`) |
| `regex:pat` / `re:pat` | Rust `regex` crate over candidate names (`RegexBuilder::case_insensitive(!case_sensitive)`); pattern >500 chars or invalid ⇒ matches nothing + `invalid_regex` flag in the result (upstream behaviour). Regex crate is linear-time — no catastrophic backtracking, an improvement we state openly |
| `bigger:X`, `smaller:X`, `larger:X` *(our alias, not upstream)* | `size:>X` / `size:<X` |
| hidden/noise inclusion | port upstream `finish()`: any term starting `.` ⇒ include hidden; any term in `noiseWords` (`library,node_modules,caches,deriveddata,pods,.git`) ⇒ include noise; `in:` naming a build word (`target,dist,build,bin,obj,out,coverage`) ⇒ include noise. Default: `is_hidden=0 AND is_noise=0 AND unread=0` |
| `tag:`, `camera:`, `author:`, `artist:`, `width:`, `height:`, `pages:`, `duration:`, `source:`/`from:` | Phase 2: **not silently name-searched.** Parsed into `unsupported: Vec<String>`; if any present, the query returns the name/ext/kind narrowing *plus* a visible "not indexed on this system yet" note and zero metadata matches for that condition (i.e. the condition filters to nothing) — mirroring upstream's refusal to broaden. Population of `entry_tags`/`entry_meta` is Phase 4 (§2.6); macOS can then match upstream exactly via Spotlight/xattrs, Windows via Zone.Identifier (`source:`) and ADS, Linux via xdg user tags where present |

**Plain English (deterministic subset).** Port `QueryInterpreter.parse`
rules only — no LLM (Apple Intelligence has no cross-platform equivalent;
that is a stated boundary, cf. `PORTING_PLAN.md` "Apple-only" row):
kind words (`pdfs`, `photos`, `videos`, `movies`, `music`, `books`,
`comics`, `archives`, `code`, `documents`, `spreadsheets`, `presentations`,
`apps`, `disk images`, `folders`), size comparators (`bigger/larger/over/
more than X`, `smaller/under/less than X`, `at least`, `between X and Y`),
dates (`today`, `yesterday`, `last/next week|month|year`, `this week`,
`in 2024`, `<N> days ago`, `older than N days`, `since <month|date>`,
weekday names), `named/called/titled X` → name terms, `downloaded from X`
→ unsupported `source:` condition. `about X` → `contentQuery`, unsupported
in Phase 2 (surfaced in the interpretation note, §2.6). Explicit syntax
suppresses the plain-English reading entirely (upstream rule). Result
merging follows upstream: plain-name hits first (limit 50), then the
interpreted query, de-duplicated by path; `total` = named + interpreted −
overlap; the interpretation renders as chips, e.g. `Movies · Over 500 MB`.

**Scoring** (replicate upstream `match()` weights, computed in SQL `CASE`
over `instr(name_folded, first_term)` where cheap, else in Rust over the
bounded candidate set):

- name position: exact whole name 120 · prefix 70 · after `space - _ .` 45 ·
  other substring 20 (first term only; later terms +10 each)
- path terms: +20, +4096 exact contiguous path / +1024 partial (outranks recency)
- recency: +12 (<1 d), +8 (<7 d), +4 (<30 d); package +10, folder +4
- penalties: `depth*2 + name_len/6`
- order: `score DESC`, then depth asc, then `name_folded` asc (deterministic;
  upstream's heap ties break on id — noted, not copied)

`total` is a separate `count(*)` over the same `WHERE` (FTS-narrowed where
applicable); candidates are never all retained in Rust.

### 2.6 Content scope decision

**Phase 2 indexes names + metadata only. File contents are not indexed.**
Rationale: that *is* upstream's `FileIndex`; its content search is a
separate system (`SemanticIndex` embeddings + Spotlight) layered on top for
plain word queries. Porting embeddings is neither feasible nor needed for
parity of the filename index, and text-content FTS is a bigger, riskier
build (extraction, size caps, churn) than the name index.

Consequences, stated openly:

- Plain queries (`invoice`) match names only in Phase 2 — no "by content"
  section. The `searchesContent` gate is preserved in the parser so the
  merge point exists later.
- Later phase (own spec): a separate `content.db` (own file so index-off /
  rebuild semantics stay independent, as upstream) with FTS5
  `tokenize='unicode61'` over extracted text for `.txt/.md/.json/.csv/.log`
  and source extensions, capped file size, snippet column; merged after
  name hits with the same de-dup rule. `entry_tags`/`entry_meta` (§2.2) get
  populated in that phase too (macOS first).

### 2.7 Cancellation, fallback, and the walk's retirement

- Every search carries a `request_id` (the UI's existing `searchSeq`).
  Backend: `HashMap<request_id, Arc<AtomicBool>>`; SQL queries register a
  rusqlite `progress_handler(256, …)` that aborts with `SQLITE_INTERRUPT`
  when cancelled; Rust-side loops (regex, path-term verification, LIKE
  scans) check their token every 256 rows — upstream's chunk size. Scanner
  and watcher check between batches. A cancelled search returns `Err`/
  empty; the UI's seq guard already discards late arrivals, and
  `cancel_search` makes the backend stop work promptly.
- Fallback order for a scoped ("all files") search: index ready → FTS/SQL;
  index absent/building/off → `fs_engine::search_names` walk of the scope
  (Home when unscoped), with a status note that results are by folder walk.
  Folder-scoped searches outside the roots (e.g. a USB drive) always use the
  walk — upstream `covers()`/`FolderSearch` behaviour. Symlink-loop trees
  terminate because the walk never follows links (TX-02).
- The walk's skip list (`.git`, `node_modules`, `target`, `.cache`) is
  superseded inside the index by the noise rules; the walk keeps its list
  unchanged (documented divergence while falling back).

### 2.8 Performance gates and budgets

From `QA_GATES.md` PG-4 (release-blocking from Phase 2):

- Fixture scope (2,623 files), query `component-042`: **first hit ≤500 ms**
  from debounce end, **complete ≤1 s**, median of 5 after 1 warmup.
  Accuracy: `component-042` → `Projects/web-app/src/components/component-042.md`;
  `file-1999` → the single `Performance/2000-files/file-1999.txt`;
  `café` → `café notes.md` (unicode folder content, TC-07). Record whether
  the index was prebuilt or built on first search, and its build time.
- QA §5 is explicit: the fixture is a *minimum* corpus. Scale targets below
  are design targets, becoming gates only when a scale fixture exists.
- Responsiveness: no main-thread freeze >200 ms at any point; all index
  work is on worker/`spawn_blocking` threads (existing `lib.rs` pattern).

Design targets (internal SSD reference machine, median of 5):

| Corpus | First hit | Complete (incl. count) | Initial scan |
|---|---|---|---|
| fixture 2,623 | ≤500 ms (PG-4) | ≤1 s (PG-4) | — |
| 100k entries | ≤500 ms | ≤1 s | ≤60 s background |
| 1M entries | ≤500 ms | ≤2 s | ≥20k entries/s ⇒ ≤60 s background |

Memory: search opens a short-lived read connection per query (WAL readers
don't block the writer); `cache_size` capped at 16 MiB; scanner batches are
bounded (1,000 rows/txn). PG-6 (≤300 MB idle, ≤20 MB growth/10 min) must
still hold with the index resident-but-idle — the DB is on disk, not mapped
wholesale into RAM. `synchronous=NORMAL` + checkpoint-on-quiet/idle trades
upstream's FULL-sync-per-checkpoint durability for write volume; a crash can
lose the last checkpoint minute, which launch reconcile (§2.4) repairs —
the same *outcome* (correct after restart) by a cheaper mechanism, stated
honestly. Phase 1 spike measures scan throughput and DB bytes/entry before
these targets are promised in the README.

### 2.9 Storage location and encryption story

| OS | Index DB (rebuildable cache) | Settings (survives index-off) |
|---|---|---|
| Windows | `%LOCALAPPDATA%\SuperFiles\index.db` (`dirs::cache_dir()`) | `%APPDATA%\SuperFiles\search-settings.json` (`dirs::config_dir()`) |
| macOS | `~/Library/Caches/SuperFiles/index.db` | `~/Library/Application Support/SuperFiles/…` (`dirs::config_dir()`) |
| Linux | `$XDG_CACHE_HOME/superfiles/index.db` (~/.cache) | `$XDG_CONFIG_HOME/superfiles/search-settings.json` |

**Encryption — honest tradeoff, phased:**

- **Phase 2 (ship): plain SQLite + OS permissions.** Directory `0700` on
  unix (created component-wise, never through a symlink — port of
  `SecureStorage.prepare`); on Windows the per-user `LocalAppData` ACL is
  the boundary (std cannot set ACLs; noted, not papered over). Threat model
  accepted and documented: any process running *as the same user* can read
  filenames/paths/sizes/mtimes — exactly the leak upstream's keychain design
  exists to prevent for guarded folders. README must not claim encryption
  until the next bullet ships.
- **Later phase (parity): SQLCipher + OS keystore.** `rusqlite` with its
  SQLCipher bundled feature (verify per-platform build in CI; fallback is
  the `sqlcipher` crate) — per-store 32-byte key derived HKDF-SHA256
  (salt `"SuperFiles SQLCipher"`, info = store-relative name, upstream's
  scheme) from a master key held in: macOS Keychain (`security-framework`
  crate), Windows DPAPI (`windows` crate, `CryptProtectData` blob in
  settings dir — same-user processes can technically unwrap it; stated),
  Linux Secret Service (`secret-service` crate; absent ⇒ saved state
  disabled, never plaintext fallback, matching upstream). Index-off deletes
  `index.db` + `-wal`/`-shm`; DB format is versioned in `meta` from day one
  so migration is a re-encrypt, not a redesign. Costs accepted then: slower
  writes in CI/release builds, key-availability failure modes in tests
  (inject a throwaway key, as upstream does).

### 2.10 Saved searches (storage decision)

Backend `saved_searches` table exists (§2.2) for the future, but Phase 2
persists saved searches in `localStorage` (`sf-saved-searches`, same pattern
as existing `LS_FAVS`/`LS_RECENTS` in `app.js`): identity
`{name, query, scopePath}`, exact-duplicate refused, same-name-different-
query allowed. Either store works because running a saved search is just
issuing `search_index` with its query; localStorage keeps them alive across
index rebuild/off (upstream keeps them in prefs, independent of the index
file) without a settings backend. Clicking one sets the search field/scope
and runs it; **live refresh** (re-run on index-change events for a visible
results pane) is Phase 4 alongside the status-event listener (§3).

---

## 3. Phased build steps

Crates (add to `src-tauri/Cargo.toml`; `dirs`, `serde`, `tauri` already
present):

```toml
rusqlite = { version = "0.3x", features = ["bundled"] }  # FTS5 trigram, §2.2
notify   = "8"        # pin after Phase 0 verification; hand-rolled coalescer
regex    = "1"        # regex: queries (linear-time)
unicode-normalization = "0.1"  # name_folded / query folding
keyring / security-framework / windows / secret-service  # encryption phase only
```

Phase 0 pins exact versions against what builds on the Windows reference
machine and in macOS/Linux CI; no version above is committed blind.

| Phase | Build | Exit criteria |
|---|---|---|
| **0 — Spikes** | rusqlite bundled: assert `ENABLE_FTS5` + trigram on all 3 OSes; trigram substring behaviour for `component-042`, `café`, 2-char terms; `notify` recursive-watch cost + inotify limits on a large tree; `volume_serial_number()` availability; measure DB bytes/entry + scan rate on a generated 100k tree | Spike notes appended to this spec (numbers, go/no-go on trigram); if trigram fails on any OS, fallback is prefix-index + `LIKE` (§2.5 rows 1–2 swap) |
| **1 — Schema + scanner** | `db.rs` (§2.2, triggers, pragmas), `scanner.rs` initial walk (roots §2.3, noise/hidden/mount/unread rules, aggregation pass), `index_status` command + throttled status events, `SUPERFILES_INDEX_ROOTS` override, settings file with `enabled` + user exclusions. **No watcher yet** — rebuild-on-launch if `scan_complete=0` or hashes differ | Fixture tree indexed via override: row count == reference walk (2,623 files + dirs), `café notes.md` folded correctly, symlink loop tree terminates with link entries (TX-02 shape), build time recorded in `meta`/status. Headless Rust tests mirror `fs_engine` temp-tree style |
| **2 — Query + UI swap** | `query.rs` parser (§2.5 explicit syntax first, plain-English subset second, scoring, `total`), `search_index`/`cancel_search` commands, per-query read connections, fallback to walk while scanning/off (§2.7). `ui/app.js`: replace `invoke("search_names", {root: S.home…})` in `onSearchInput` (line ~896) with `invoke("search_index", {query, scopePath: null, limit: 500, requestId: seq})`; keep seq guard; `clearSearch` also fire-and-forget `cancel_search`; hit shape is additive (`Entry` fields + `folder_size` for dirs so `entrySize()` shows index totals in results, + `score`); `renderStatus` search note shows `total` and the interpretation/unsupported notes; min-length rule relaxes to ≥1 char once index ready (FTS handles 1–2 chars via fallback) | **PG-4 passes on Windows reference machine** (component-042/file-1999/café, first ≤500 ms, complete ≤1 s, median 5); parser table-tests from §1.4 examples incl. `size:1mb..1gb`, `<7d`, `kind:pdf`→ext, `case:` round-trip, invalid regex → empty+flag; folder-mode filter unchanged |
| **3 — Incremental** | `watcher.rs`: notify + coalescer + quiet tier; launch/daily reconcile; index-off deletes DB+wal+shm and stops worker (upstream semantics); match-case checkbox in the scope bar adding/removing the `case:` token (upstream `settingCase`); exclusions editing wired to settings (minimal UI: reuse favourites-style sidebar context menu "Exclude from search", full Settings surface later) | External create/rename/trash visible in search without restart (TC-09 shape); edits while app closed found by launch reconcile; hot `node_modules` churn doesn't thrash (quiet tier); index-off → walk fallback + "needs index" note, saved searches intact; TX-03 eject → mountpoint/unread handling, no phantom hits after remount+reconcile |
| **4 — Saved/live + filters** | Sidebar Saved Searches section (localStorage per §2.10): save current query (name := query text), click-to-run, remove; live re-run on `index-status` change events while results pane visible (listen via `window.__TAURI__.event`; `app.js` currently destructures only `core` — add `event`); Filters popover (kind/ext/size/modified fields editing the query via a JS port of `SearchTerms.quote/split`, upstream `SearchFilterDraft` preservation rules) | Saved `case:`/plain-English queries round-trip; results update live as files change; Filters Apply doesn't add a Back step, Cancel leaves query untouched; invalid bounds never broaden |
| **5 — Content + metadata** | Separate spec/phase: `content.db` text FTS (§2.6) merged after name hits; populate `entry_tags`/`entry_meta` (macOS tags/Spotlight attrs first, then Windows Zone.Identifier/ADS, Linux xdg tags); `tag:`/`camera:`/`author:`/`width:`/`duration:`/`source:` become real conditions | Upstream Spotlight table (§1.4) answered on macOS; unsupported-note path retained per-OS where no source exists |
| **6 — Encryption** | SQLCipher feature (§2.9): keystore key per OS, HKDF per-store keys, migration + index-off wipe, throwaway-key tests | DB file unreadable without keystore key (headless test with injected key); key unavailable ⇒ index disabled, never plaintext; write-volume measured vs Phase 2 |

### UI integration points (existing surface, `ui/app.js`)

- `onSearchInput()` (~line 887): backend swap only; debounce/seq logic kept.
- `baseEntries()` / `visibleRows()`: unchanged — `S.searchResults` already
  feeds list+grid, selection, inspector, Quick Look, context menu.
- `buildListRow`: dir size in results from the hit's `folder_size`
  (fallback to walked `S.sizes`); kind cell already shows parent folder in
  search mode — keep.
- `renderStatus()` / `#search-note`: show `total`, interpretation chips,
  unsupported-condition notes, and index phase ("Indexing… 42% — results by
  folder walk meanwhile") from `index_status` / status events.
- `navigate()`/`clearSearch()`: already reset search state and bump
  `searchSeq`; add `cancel_search` alongside.
- Scope toggle (`btn-scope`, "Folder"/"All Files"): folder mode stays the
  in-memory filter (upstream's list-typing behaviour); all-files goes to
  the index. `in:`/scope-path support arrives via `scopePath` param when a
  saved search or Phase 4 popover needs it.

### Open questions (decide during Phase 0/1, record here)

1. Trigram index size at 1M entries vs the 200 B/entry budget — if exceeded,
   keep trigram (correctness) and accept size, or restrict FTS to names
   ≥4 chars with `LIKE` below? (Data first.)
2. macOS FDA-equivalent: is "stat succeeded" an acceptable known-accessible
   test for the guarded list, or do we ship those folders excluded until a
   settings/FDA surface exists (the stricter upstream default)?
3. Windows hidden-attribute cost: `file_attributes()` per entry is free via
   existing metadata; confirm no extra syscall in practice.
4. Linux watch limits: document `sysctl` bump in README, or ship
   reconcile-only-when-degraded silently? (Recommend: surface in status.)

---

*Sources: upstream `strata-files` @ `docs/index-maintenance.md`,
`docs/search-filters.md`, `docs/settings-search.md`, `AGENTS.md`
§Index storage, `Sources/Strata/Index/*`, `Model/SecureStorage.swift`,
`Model/SavedSearches.swift`, `AI/QueryInterpreter.swift`/`SearchFilter.swift`;
this repo `docs/QA_GATES.md` PG-4/§5, `docs/PORTING_PLAN.md` parity matrix,
`src-tauri/src/fs_engine.rs` `search_names`, `src-tauri/src/lib.rs`,
`ui/app.js` search section.*
