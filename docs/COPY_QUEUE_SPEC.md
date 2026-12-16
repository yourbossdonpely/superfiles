# Copy queue, transfer engine, journal and History — design spec

Status: design only. This spec defines the Phase 3 safety-critical core
(copy/move queue, streaming engine, conflict planning, append-only
journal, undo/redo after restart) for a one-to-one behavioural port of
upstream Strata Files into Rust. No code is described as existing unless
it is already in `src-tauri/src/fs_engine.rs`.

Sources read for this spec:

- Upstream `AGENTS.md`: "Changes that touch files", "Undo, History and
  file identity", "Writing tests".
- Upstream `docs/destructive-actions.md` (the map + mutation proof),
  `docs/queue-ordering.md`, `docs/session-history.md` (bounded,
  skip-invalid, never-rewrite-on-load session records — the same
  reading rules applied to our journal in §4).
- Upstream `Sources/Strata/Queue/` (`TransferQueue`, `TransferJob`,
  `TransferJournal`, `QueueJob`), `Sources/Strata/Transfers/`
  (`TransferTypes`, `TransferSession`, `TransferEngine`,
  `TransferEngine+Copying`, `TransferEngine+Operations`), and
  `Sources/Strata/Model/OperationLog.swift` + `HistoryEntry.swift` +
  `FileIdentity.swift` + `CreatedFolders.swift` (names/key types skimmed).
- This repo: `docs/QA_GATES.md` PG-5 and §3 safety rules;
  `src-tauri/src/fs_engine.rs` (`plan_trash`, `rename_path`,
  `ensure_not_exists`, `validate_new_name`, `symlink_metadata`
  everywhere, exclusive `create_new`).

## 0. Safety invariants (non-negotiable)

These restate upstream's rules in Rust terms. Every later section is an
application of them; a design or PR that violates one is wrong even if
the happy path works.

- **S1 Only the chosen items change.** Never a sibling, a look-alike
  name (`a` next to `ab`, `a.txt`), the same name in another folder, a
  parent, or what a link points to. Nested selections (`a` and `a/b`)
  are handled once.
- **S2 Refusals happen up front**, before anything changes: whole
  disks/roots, folders you cannot change, read-only destinations, a
  folder into itself, missing sources/destinations.
- **S3 Nothing is replaced without an explicit decision, and a
  replacement happens only once a complete copy exists** in a staging
  (temporary) name. Two items of one operation never replace each other.
- **S4 Undo/Redo (in-session and from persisted History) restores
  exactly those items, and never touches something that took their
  place.** Missing ownership always refuses undo.
- **S5 Decisions are plain functions.** Planning, validation, conflict
  resolution and undo compilation are pure data-in/data-out functions
  the UI only renders and asks about. No UI code does filesystem
  mutation; no engine code decides policy inline.
- **S6 Cleanup only ever removes what this operation provably created**
  (ownership record matches), non-recursively. A folder without
  captured ownership is never removed; a failed directory listing is
  not an empty folder.
- **S7 The journal/load path never rewrites its input to make it
  readable.** Invalid records are skipped, valid neighbours kept,
  unsupported records ignored without migration.

Upstream also keeps a destructive-action map plus a mutation test per
rule (`docs/destructive-actions.md`, `Tests/mutations.json`): break the
rule in one line and watch the named test fail. §6 maps our tests the
same way; §7 keeps a starter map.

## 1. Upstream behaviour summary (what we are porting)

### 1.1 Queue and jobs

`TransferQueue` owns every copy/move job in a window environment
(preferences, History, copy providers) — a job never falls back to a
global queue. Jobs start *measuring and asking about conflicts right
away*, then copy **one at a time per destination disk** (`busyDisks` by
device, FIFO waiters); same-volume moves are renames and never wait for
a disk slot. Archive (compress/extract) jobs have their own single-wide
lane with a browse bypass; provider fetches and uploads bypass lanes.
Ordering (see `docs/queue-ordering.md`): a waiting job on a busy disk
offers Run Next / Move Up / Move Down within its lane; running and
paused work is never interrupted or reordered; reordering revalidates
ownership/state at dispatch; cancelled/started/finished/removed jobs
are not reorderable. Display order is running first, waiting in
priority order, finished last. Clear removes only finished jobs. The
queue does not persist ordering across launches.

Progress: the worker bumps lock-held counters (`TransferProgress`:
bytes, files, verified bytes, current name, is-verifying); the job
samples a few times a second. Queue notifications are coalesced
(one per run-loop pass) plus a ~250 ms ticker for throughput samples
(3-second sliding window). Per-file overhead counts as 64 KiB of
progress "work" so thousands of tiny files do not look finished, and
verification doubles the byte weight. A new UI event per chunk/file is
explicitly forbidden upstream ("LatestUpdate"/newest-value coalescing).

Quit behaviour: quitting with active transfers asks first; stopping
removes the partially-written item and keeps finished items.

### 1.2 Job lifecycle, pause/resume/cancel/retry

`TransferJob` is one copy or move. Its state enum is
`queued / scanning / running / paused / finished / failed / cancelled`
(active = queued, scanning, running, paused) with an orthogonal
"awaiting a conflict decision" flag. The pass is:

1. **Plan** every top-level item off the main thread: source exists?
   destination folder exists? destination folder inside the source?
   same disk (for moves)? Pick the per-item operation:
   `rename` (same-volume move), `copy`, or `copyThenDelete`
   (cross-volume move). A move onto itself in the same folder is
   already done. A same-folder copy gets Finder-style copy naming
   ("name copy.ext") and no conflict question.
2. **Measure** (scan bytes/file counts; renames weigh 1 file, 0 bytes).
3. **Resolve conflicts up front** (§1.3) — every clash in the job is
   decided before any byte moves, so a long copy never stalls halfway.
4. **Space check** on the destination volume for the bytes that will
   really land; failure is a whole-job error, retryable.
5. **Execute** items one at a time on the job's serial worker,
   acquiring the destination-disk lane only if bytes need copying.
   Errors on one file never stop the rest; they are recorded as
   `TransferFailure{ item, stage: item|copy|verify|removeSource,
   source, destination?, message, retryTarget? }` and the job can
   retry just those afterwards.

`TransferControl` is the pause/cancel switch shared with the worker:
`checkpoint()` blocks while paused and returns false once cancelled.
Copy callbacks and the SHA-256 verify both call it **per block/chunk**,
so pause stops after the current block and resume continues the same
call — **no restart, no re-read of finished chunks**. Pause also
releases the disk lane so other transfers to that disk proceed; resume
re-acquires it (exactly one resume waiter; a cancelled resume wait is
dropped). Cancel is per-job: it cancels the decision task, container
fetch and resume wait, stops waiting for a disk, and a queued
(never-started) job finishes immediately as cancelled. Retry is only
available from a completed pass (`finished`/`failed` with failures or
a job error): it installs a fresh control, replans whole-item
failures, and re-runs copy/verify/remove-source failures against
**retained destination and parent identities** — a replacement file,
directory or redirected parent is not the incomplete copy and is never
adopted or deleted. A repaired copy updates its captured identity; a
finished move replaces its copy classification (see §1.6). A cancel of
an unstarted transfer cannot be started again.

### 1.3 Conflict decisions (up front, side-by-side, merge)

`ConflictDecision` = `replace` (preserve the existing item for Undo —
Trash/recovery — and put the incoming one in its place) /
`replaceWithoutUndo` (only offered where the volume supports an atomic
swap, else `keepBothOrSkip` choices) / `keepBoth` (write beside it as
`name 2.ext`) / `skip` / `merge` / `stop` (cancel whole job), wrapped
in `ConflictResolution{ decision, applyToAll }`. The sheet shows the
incoming and existing items (mode, both paths, merge availability,
remaining-conflict count). `applyToAll` is remembered for the rest of
the job except `stop`; a `merge` applied to all that meets two files
settles them newer-wins. Preset resolvers never ask: `.keepBoth`,
`.skip`, `.replace` answer every conflict the same way.

Merge is offered only for copy folder→plain-folder (`canMerge`:
not a symlink, not a package/bundle — bundles are replaced, never
merged into). `TransferEngine.mergePlan` expands it **before any byte
moves**: every missing child is copied; subfolder pairs recurse;
a type mismatch (file vs folder) is `keepBoth`; same-kind files are
`replace` only where the incoming mtime (seconds) is newer, otherwise
dropped (`.DS_Store` skipped). The parent item is marked done
(the folder is already there) and the merge children are appended as
their own items with the parent's totals adjusted. If a "merge" meets
non-folders, newer wins replace, else skip.

Late conflicts are re-decided at prepare-time: a destination that
appeared since planning asks again (remaining = 1); a `replace` whose
target vanished clears the decision; and **a destination this same job
already placed forces `keepBoth`** — the later item goes beside the
earlier one whatever was decided, so two items of one operation never
replace each other.

Replacement mechanics ("only once a complete copy exists"): at decide
time the job captures a `ReplacementRevision` of the existing item and
the destination parent's identity. The copy is written to a hidden
temporary name in the destination folder (`.<name>.strata-<token>`,
name-length fitted), verified if asked, and only then swapped: the
old item is parked (Trash/recovery, its identity captured *before*
parking) or atomically exchanged where supported, then the staging
name is renamed into place. Identity of source, destination and
parent are re-checked at each handoff; a mismatch fails the item
("changed since") and the owned staging copy is removed. On rename
failure after parking, the parked item is restored; if that fails the
result is reported *uncertain* with both paths named, never silently
successful.

### 1.4 Verify copies

`Options.verify` (default from the `verifyCopies` preference) reads
every copied regular file back and compares SHA-256 against the
source, streamed in 1 MiB chunks with pause/cancel checkpoints;
symlinks must point at the same place; the copy is read only while it
is still the identity the copy created (a swapped-in replacement is a
mismatch, not a source of truth). Paths that already failed to copy
are skipped. Mismatches become stage-`verify` failures and the bad
owned parts are removed so a retry starts clean. Verified bytes feed
progress separately so the user sees the verify pass.

### 1.5 Cross-disk move semantics

Same-volume move = one `rename(2)` (identity preserved). Cross-volume
move = `copyThenDelete`: copy, verify if asked, and only then remove
the original. If the rename fails with `EXDEV` it falls back to
copy-then-delete. If removing the original then fails
(stage `removeSource`), the destination copy is kept but is **not**
classified as ownership for undo-trashing — `originalKept` — because
until the move finishes, neither the old partial-copy action nor a new
one may trash the only complete copy. Finishing the move on retry
reclassifies it as a move. Copy itself uses exclusive creation
(`COPYFILE_EXCL | NOFOLLOW_SRC`, recursive, all metadata, APFS clone
where allowed with whole-tree-clone then plain-copy fallbacks for
read-only folders); per-entry errors are recorded and skipped;
anything claiming a destination that appeared meanwhile is left alone
as not ours.

### 1.6 Operation journal and persisted History

Two layers share one receipt (`TransferJournal.Receipt`):

- **In-session**: results are journalled *after each completed pass*
  (`pending` updates applied only at `finish`), so a live Undo action
  never sees a half-updated record while a worker runs. The receipt
  classifies each landing as `created(path)` or `moved(from→to)`,
  lists displaced `replaced` items, and holds `LandedFiles` — live
  identities captured **as each item lands, before callbacks can
  replace it**. A retry extends the same receipt only if it
  `canExtend` (not undone, not retired by an undo in flight, not
  cleared from History); otherwise its results start a new record.
  History row buttons re-resolve the current saved entry by ID before
  acting, because a captured row can predate a retry.
- **Persisted** (`OperationLog`, sealed/encrypted file, max 500
  entries FIFO): one `Entry` per whole job —
  `{ id, date, name, kind: move|create, moves[], created[],
  replacements[], containers[], ownership[path → HistoryIdentity],
  undone, recoveryDeadline?, changed? }` where `HistoryMove{from,to}`
  requires both non-empty, and `HistoryIdentity` is
  `recorded(key)` or `unavailable`. A retry `recordTransfer` updates
  the original entry in place (same id, original date/changed kept)
  iff `canUpdateTransfer`. Writes are coalesced on a serial queue.
  Loading is strict-but-forgiving per record: the current format
  only, a bad record is dropped without hiding valid neighbours,
  unreadable/undecodable input yields no entries, the input file is
  **never migrated or rewritten on load**. `session-history.md`
  applies the same reading discipline to session data (bounded input,
  invalid entries skipped, valid ones kept, decoding never rewrites).

### 1.7 Undo/redo after restart; identity checks before touching replacements

File identity upstream comes in two flavours. Live: `FileIdentity
{ device, inode, birthTimespec }` read via `lstat` (never following
links), captured when items land (`LandedFiles`); converting to
saved History identities must still match that captured ownership —
a failed match records explicit `unavailable`, and **missing
ownership always refuses undo**. Saved: `volumeUUID/inode` (device
number fallback for volumes without UUIDs), so remounting does not
change identity; the volume lookup is bracketed by re-reads so a
mid-lookup replacement is not adopted.

Undo eligibility is re-checked against the *current* saved entry at
action time: entry not undone and not being undone; every moved item
still `holdsOriginal` (the file at `to` still matches the recorded
ownership) and every place it would return to is free (nothing there,
or the item itself for a case-only rename, or vacated first by a
sibling move in the same entry). Execution re-checks ownership **as
each item goes**: created items go to Trash only where still owned;
moves go back in reverse order, moves then replacements; folders the
operation created are removed only once empty. Any failure partway
registers a redo for exactly the subset that did move, then rethrows.
Undo/redo steps are serialised (⌘Z then ⇧⌘Z pressed together happen in
order) and the History undo itself is undoable (redo recreates its
containers, captures their fresh identities, and updates the saved
entry's container identities — only for paths already in the entry).

`CreatedFolders` ownership: folders an operation creates capture
identity at creation, before alerts or async work, shared by live
undo, History and cancellation cleanup. Cleanup verifies the recorded
identity and removes the folder **non-recursively and only if empty**;
a failed listing is not empty; a folder without captured ownership is
never removed; reads/removals are relative to an owned opened
directory and never follow a cleanup symlink (cover replacement
files/folders/symlinks and anything at a link's target).

Refusals upstream that we port: trashing/operating on a whole disk is
refused as a whole selection before anything moves (checked via the
selected name's parent, never a symlink target); read-only volumes
refuse the whole batch before connecting/changing anything
(`RemovalVolume`); archive/read-only copies and server/bucket tops
refuse; a folder into itself refuses at plan time. Decisions that
need a window fall back to changing nothing if the window closed
(e.g. `uploadChoice`, a resolver answering `.stop`/`.skip`).

## 2. Our Rust design

Scope for Phase 3 (local disk only): copy and move jobs, conflict
planning, streaming engine, queue with per-disk lanes and reordering,
pause/resume/cancel/retry, verify, append-only journal, in-session
undo/redo and persisted History undo/redo after restart. Explicitly
**out of scope** (reserved lanes/hooks, not built): remote/SFTP/S3
transfers, archive compress/extract jobs, cloud placeholders,
clipboard staging, drag promises, server/container copies. Those
destinations are refused up front in Phase 3 (read-only copy) rather
than silently written through.

### 2.1 Module layout (proposed, `src-tauri/src/`)

| Module | Responsibility |
| --- | --- |
| `identity.rs` | `IdentityRecord`, platform file-id reads (§2.7). Pure reads, no mutation. |
| `selection.rs` | Generalised outermost-selection dedupe extracted from `fs_engine::plan_trash` (§2.9). |
| `transfer_plan.rs` | Pure planning: `plan_transfer(...) -> Result<TransferPlan, Vec<Refusal>>`, conflict enumeration, `available_name`, merge expansion (§2.4, §2.5). No mutation. |
| `transfer_engine.rs` | One synchronous pass over planned items on a worker thread: rename/copy/copy-then-delete, staging, verify, pause checkpoints, owned cleanup (§2.6). |
| `transfer_queue.rs` | Queue actor: jobs, disk lanes, priority reorder, ticker/progress coalescing, command dispatch (pause/resume/cancel/retry/clear) (§2.3). |
| `journal.rs` | Append-only JSONL journal: fold, append, compaction (§4). |
| `history.rs` | Entry folding to undoable entries, `compile_undo`/`compile_redo` to operation data, execution via engine primitives (§2.8). |
| `fs_engine.rs` | Existing listing/rename/trash primitives; gains only shared helpers (e.g. platform rename-no-replace) — it does not grow queue logic. |

Tauri commands stay thin: validate shape, hand data to the queue
actor, return snapshots. The UI never touches files or workers.

### 2.2 Job model

```rust
enum Mode { Copy, Move }
enum ItemOp { Rename, Copy, CopyThenDelete }

struct TransferJob {
    id: Uuid,                       // job id (not the journal entry id)
    mode: Mode,
    destination_root: PathBuf,      // folder items go into
    items: Vec<PlanItem>,           // planned; merge appends children
    state: JobState,
    awaiting_decision: bool,        // orthogonal, like upstream
    totals: Totals,                 // bytes/files planned (work-weighted)
    progress: ProgressCounters,     // atomics bumped by the worker
    failures: Vec<TransferFailure>,
    error_message: Option<String>,  // whole-job error (e.g. no space)
    control: Arc<Control>,          // pause/cancel condvar (§2.6)
    disk_key: Option<VolumeKey>,    // lane, once known
    created_folders: Vec<RecordedFolder>, // identity captured at creation
    receipt: Receipt,               // pass results (§4), applied at finish
    logs_history: bool,
    action_name: String,            // "Copy" | "Move" | "Duplicate" | ...
    skipped_count: usize,
}
```

`PlanItem` (the executable unit; also the journal's intent payload):

```rust
struct PlanItem {
    index: usize,
    source: PathBuf,
    source_identity: Option<IdentityRecord>, // captured at plan time
    kind: NodeKind,                 // file | dir | symlink
    tree_bytes: u64, tree_files: u64,
    target: PathBuf,                // intended final path
    operation: ItemOp,
    staging: Option<PathBuf>,       // §2.5, for Copy/CopyThenDelete
    decision: Option<Decision>,     // None = no conflict
    expected_existing: Option<IdentityRecord>, // at decision time
    expected_parent: Option<IdentityRecord>,   // destination parent
    copy_style_name: bool,          // same-folder copy naming
    outcome: ItemOutcome,           // pending|done|partial|failed|skipped|cancelled
    expected: Option<IdentityRecord>, // undo/redo items only (§2.8)
}
```

`TransferFailure` mirrors upstream
`{ item_index, stage: Item|Copy|Verify|RemoveSource, source,
destination: Option<PathBuf>, message, retry_target: Option<RetryTarget> }`
where `RetryTarget` pins the destination/parent identities and the
source identity snapshot of the failed attempt (§1.2). One file's
failure never stops the job.

### 2.3 State machine

Upstream states with one explicit sub-state surfaced for the UI
(transition rules otherwise identical):

```
                 enqueue
                    │
                    ▼
                ┌────────┐  plan+measure    ┌───────────┐
     ┌─────────►│ queued │─────────────────►│ scanning  │
     │          └────────┘                  └───────────┘
     │ cancel         │ disk busy               │ conflicts?
     │ (finish now)   ▼                         ▼
     │          (waits in lane,          ┌────────────────┐
     │           state stays             │awaiting        │
     │           queued)                 │decision*       │
     │                                   └────────────────┘
     │                                      │ all decided
     │                                      ▼
     │          pause                ┌───────────┐  pass done  ┌──────────┐
     │        ┌──────────────────────│ running   │────────────►│ finished │
     ▼        ▼                      └───────────┘             └──────────┘
  ┌──────────┐  resume (re-acquire       │ pass done with       ┌──────────┐
  │cancelled │◄─ lane first)             │ failures / job error►│ failed   │
  └──────────┘                           └───────────┘             └──────────┘
        ▲ cancel (any active state)            ▲ retry (fresh control,
        └──────────────────────────────────────┘  replan item-failures only)
```

`*` `awaiting_decision` is a flag on `scanning` upstream; we surface it
as a display sub-state so the transfers panel can show "waiting for
your decision" without a fifth persisted state. Rules:

- `queued → scanning` on start (measuring/conflict questions begin
  immediately, before any disk wait).
- `scanning → running` after plan, measure, conflict resolution and
  space check; the disk lane is acquired only if any pending item
  copies bytes (pure renames skip the lane entirely).
- `running → paused`: set the control flag; the worker stops after its
  current chunk; the lane is released. `paused → queued → running` on
  resume: re-acquire the lane, then clear the pause flag; only one
  resume may wait, and cancelling it drops the wait, not the job.
- `running|paused|queued|scanning → cancelled`: worker stops at the
  next checkpoint; a queued job finishes immediately. Cancelled is
  terminal and `start` after cancel is a no-op (upstream test:
  "a cancelled un-started transfer cannot be started again").
- `running → finished` (no failures and no job error) or `failed`
  (failures remain or a whole-job error). `retry` is legal only from
  `finished|failed` with failures/error and a completed pass; it
  returns the job to `scanning` with a fresh `Control`.
- Reorder (`run_next`/`move_up`/`move_down`) is legal only from
  `queued` while waiting in a lane, and is revalidated under the queue
  lock at dispatch. Running, paused, finished, failed and cancelled
  jobs are never reorderable.
- `clear_finished` removes only non-active jobs (`finished`, `failed`
  without a live retry target… upstream clears finished/failed/
  cancelled rows but keeps failures retryable until cleared; we keep
  upstream: clearable = not active). Quit with active jobs: the app
  asks; on confirm, cancel active jobs, join workers (owned staging
  and partials are removed; finished items stay), journal the pass
  results, then exit.

### 2.4 Planning and up-front refusals (pure, no mutation)

`plan_transfer(selection, destination, mode, options)` is a pure
function over filesystem *reads* only. It returns either a
`TransferPlan` (items + conflicts + space estimate) or whole-job
refusals. It is the Rust counterpart of upstream's plain decision
functions (`Deletion.plan`, `PlanValidator.validate`,
`TransferEngine.mergePlan`, `FileDrop.operation`).

Whole-job hard refusals (nothing is enqueued, nothing changes):

- empty selection after dedupe;
- destination missing, not a folder, or a symlink (we never write
  through a symlinked destination root in Phase 3);
- any source is a filesystem/disk root (no parent component — the
  `plan_trash` root check generalised), or a source is the destination
  root's ancestor volume itself;
- destination folder is read-only by best-effort preflight
  (Windows directory read-only attribute; Unix owner-write bit absent
  for the effective uid; volume read-only where the OS reports it).
  Preflight is advisory — the definitive staging `create_new` failure
  is a per-item stage-`Item` failure before any final rename, so no
  partial state can result either way.

Per-item plan failures (item recorded `failed` at plan time with a
reason; other items proceed — upstream behaviour):

- source does not exist (`symlink_metadata`, no follow);
- **folder into itself**: the destination folder is the source or a
  descendant of it (component-wise `starts_with` on lexically
  normalised absolute paths, plus a check-only canonical comparison
  so a symlinked destination inside the source is also caught —
  canonicalisation is used for the *comparison only*, never as a
  write path);
- source is an ancestor of the destination folder (same rule for
  moves: "can't be moved into itself");
- `replace` would target an item that is inside the source
  ("can't be replaced by an item inside it").

Non-refusals with special handling:

- move onto itself in the same folder → item `done` (already there);
- same-folder copy → `copy_style_name` (Finder-style "name copy.ext",
  then "name copy 2.ext", …), no conflict entry;
- two sources landing on the same target name (from different
  folders): not a refusal — the later item is forced `keep_both` at
  prepare time (§2.5), whatever the user decided for the external
  existing item. This is S3's "two items of one operation never
  replace each other";
- a symlink source (including symlink-to-folder) is copied/moved *as
  a link*; its target is never read as content and never modified.

Name availability (`available_name`): deterministic probe with
`symlink_metadata` — keep-both appends ` 2`, ` 3`, … before the final
extension (`name 2.ext`); copy-style uses `name copy.ext`,
`name copy 2.ext`, …. Probing is racy by nature; exclusivity is
enforced at write time by `create_new` on the staging name and a
no-replace rename into the final name (§2.5), so a race downgrades to
a stage-`Item` failure, never to a silent overwrite.

Nested-selection dedupe reuses `plan_trash`'s approach, factored into
`selection::outermost(paths)` (§2.9): exact duplicates removed, any
path component-wise under another selected path dropped (handled
once, by its ancestor). For copy/move the surviving order is the
user's selection order; deepest-first ordering stays a trash-only
concern.

Path comparison keys: component-wise, on lexically normalised
absolute paths. On Windows the comparison key is case-folded
(volumes are case-insensitive by default); on Unix it is exact.
`Path::starts_with` is component-aware, so `a` never matches `ab` or
`a.txt` — the look-alike rule S1 is structural, not string-prefix.

### 2.5 Conflict plan data structure and replacement protocol

```rust
struct ConflictItem {
    item_index: usize,
    source: ConflictFacts,    // name, kind, size(tree), mtime, identity
    existing: ConflictFacts,  // what is there now + its identity
    existing_parent: IdentityRecord,
    remaining: usize,         // conflicts left incl. this one (sheet copy)
    can_merge: bool,          // copy + both plain folders (not links)
}
enum Decision { Replace, KeepBoth, Skip, Merge, Stop }
struct Resolution { decision: Decision, apply_to_all: bool }
```

The engine enumerates **all** conflicts for the job during scanning
(pending, non-copy-style items whose target exists) and asks
sequentially with `remaining` counts; `apply_to_all` is remembered
for subsequent conflicts except `Stop` (which cancels the whole job
**before any byte moves** — all questions are up front, upstream's
core guarantee). A "merge for all" that meets two files falls back to
newer-wins. The UI sheet is side-by-side: incoming vs existing name,
kind, size, modified time, and (for folders) a "merge folders" choice
offering replacement of newer/older collision summaries. If the
window/owner is gone when a decision is needed, the resolver falls
back to `Skip`/`Stop` (changes nothing), mirroring upstream's
closed-window fallback.

Merge expansion happens at plan time (pure): `merge_plan(source,
existing) -> Vec<MergeStep>` exactly as upstream §1.3 — missing
children copied (decision `None`), folder pairs recurse, file-vs-
folder mismatches `KeepBoth`, same-kind newer-incoming `Replace`,
older/equal dropped and reported as skipped-by-merge. `.DS_Store`-style
platform junk is *not* special-cased on Windows/Linux (upstream skips
it because Finder metadata is noise there; document the divergence —
harmless, and simpler to explain).

Resolved names are finalised at prepare time, right before writing:
`KeepBoth` (user or forced) picks `available_name` then; a `Replace`
whose target vanished clears to a plain copy; a target that appeared
since planning re-enters conflict resolution (remaining = 1) instead
of being overwritten.

**Replacement protocol (the safety core), per replacing item:**

1. Record `expected_existing` + `expected_parent` identities at
   decision time. Write the incoming item to
   `staging = .<name>.superfiles-<8hex>` in the destination folder
   (truncated at a char boundary to stay within 255-byte component
   limits), created exclusively. **Non-replacing copies use staging
   too** — this is a deliberate, QA_GATES-driven deviation from
   upstream (which writes final names directly): PG-5 requires a
   partial destination never to be presented as a finished file, and
   staging-everything gives that structurally, plus trivial cancel
   cleanup (delete the owned staging tree) and TX-03 eject safety
   (no complete-looking file on a vanished volume).
2. Copy (+ verify if enabled, §2.6) fully into staging.
3. Recheck: source identity unchanged, destination identity ==
   `expected_existing`, parent identity == `expected_parent`. Any
   mismatch → discard owned staging, item fails stage `Item`
   ("changed since"), the existing item is untouched.
4. Park the existing item: capture its identity, then move it to the
   OS Trash (via the existing `trash` crate path), recording
   `{ original_path, parked_path, parked_identity }` in the receipt.
   If parking fails, discard staging and fail the item — nothing was
   replaced. (`ReplaceWithoutUndo` is **not offered in Phase 3**: it
   requires a platform atomic-exchange primitive; Windows/Linux
   `rename` over an existing file is not that primitive. Offering it
   later is gated on an atomic exchange/write-replace API per-volume,
   mirroring upstream's `volumeSupportsSwapRenaming` gate.)
5. Rename staging → target with a no-replace rename. If that fails
   after parking, attempt to restore the parked item to its path; if
   restore also fails, report the item failed as *uncertain* naming
   both the parked path and the staging path for manual recovery —
   never success.
6. Capture the landed identity at the final path immediately
   (before any callback/event can replace it, §2.7) into the receipt.

Same-volume `rename` items with `Replace` follow upstream: park
first (identity captured before parking), rename, restore on failure.
Cross-volume moves never rename: create/copy in staging on the
destination volume, rename into place, and only then remove the
source (§2.6).

### 2.6 Streaming engine, progress coalescing, pause without restart

Worker model: one dedicated `std::thread` per running pass (upstream's
serial `TransferWorker` off the cooperative pool — blocking file work
must never occupy the async runtime; we use `std::thread` for the copy
loop and the queue's ticker task only for sampling). The worker owns
`File` handles for the current entry; pause leaves the thread blocked
in `Control::checkpoint()` (mutex + condvar) **with handles open and
file offsets retained**, so resume continues the same loop — the
PG-5 "resume never restarts from 0 / transferred bytes < 2× file size"
property is structural, not counterfitted.

```rust
struct Control { inner: Mutex<{ paused: bool, cancelled: bool }>, cvar: Condvar }
impl Control {
    fn checkpoint(&self) -> bool; // blocks while paused; false if cancelled
}
```

Copy loop per regular file: open source with `symlink_metadata`
pre-check (never follow; a swapped-in link/folder aborts the entry),
create staging with `create_new`, then loop:

```
loop {
    if !control.checkpoint() { return Cancelled }
    n = read(src, &mut buf[..1 MiB]);  if n == 0 break;
    write_all(dst, &buf[..n])?;
    progress.bytes += n;             // atomic, then coalesced (§ below)
}
```

- 1 MiB buffer (upstream's verify chunk size; fast on SSD, and pause
  latency is at most one chunk write — PG-5 wants ≤ 1 s, comfortably
  met; no per-chunk `fsync` — `sync_all` once at entry completion
  before verify/rename; per-chunk journaling/hashing is explicitly
  banned by PG-5's rationale as the hot-path killer).
- `Interrupted` reads retry; short writes loop until complete;
  read/write errors become stage-`Copy` entry errors and the rest of
  the tree continues (upstream per-entry error recording).
- Directories: create staging dirs as walked (explicit stack, no
  symlink descent — a symlink entry is copied as a link:
  `read_link` + `symlink` creation; on Windows symlink creation may
  fail without Developer Mode/elevation, which is a stage-`Copy`
  failure for that entry only, recorded with the OS error).
- Metadata: preserve mtime (`set_modified` from source
  `symlink_metadata`), Unix mode bits where applicable, Windows
  read-only attribute applied **last** (after contents) so writes
  never fight it; directory mtimes set after children complete.
  Hard links are copied as independent files in Phase 3 (documented
  divergence from `copyfile`; contents stay correct). ACLs/xattrs are
  not copied in Phase 3 (documented divergence; upstream copies all
  metadata).
- Every created path (file or dir) is recorded with its identity in
  the pass session, in creation order. Cancel/fatal cleanup removes
  **only** paths whose current identity still matches, in reverse
  creation order, with `remove_file`/`remove_dir` only — never
  recursive removal (S6). A foreign file squatting on a staging path
  has a different identity and is left strictly alone.

Verify pass (when `options.verify`, default from a `verify_copies`
preference mirroring upstream): stream source and copy in 1 MiB
chunks through SHA-256 (checkpoint between chunks), compare digests;
symlinks compare targets; the copy is hashed only while its identity
still equals the created identity (checked on the opened handle where
the platform allows, else by path re-read before open). Mismatches →
stage-`Verify` failures; owned bad entries are removed (identity-
checked) so retry starts clean; `verified_bytes` progress advances
separately. Verify never runs on the copy hot path when disabled.

Move execution per item:

- `Rename`: identity-read the source just before (undo/redo items and
  renames always re-read: "never take what has taken its place");
  `fs::rename` (same volume by plan). `EXDEV` ⇒ downgrade to
  `CopyThenDelete`.
- `CopyThenDelete`: copy to staging (→ final rename as §2.5), verify
  if asked, **then** remove the source — and remove it only if its
  identity is still the planned source identity (a swapped source is
  reported, not deleted). Removal failure ⇒ stage `RemoveSource`,
  item outcome `partial`, destination kept but classified
  `original_kept = true` in the receipt (undo must not trash it,
  §1.5) until a retry finishes the move and reclassifies it.

Progress coalescing: workers bump only atomics
(`bytes_done`, `files_done`, `verified_bytes`) and a mutex-held
`current_name`. A single ticker in the queue actor samples every
250 ms, computes per-job throughput over a 3 s sliding window, and
emits **one** Tauri event (`transfer://progress`) carrying a snapshot
array for all active jobs — only when something changed (dirty check
per job). Terminal transitions emit immediately. No event per chunk,
per file, or per byte range is ever generated (PG-5 + upstream
coalescing rule). Work weighting mirrors upstream: total work =
bytes × (verify ? 2 : 1) + files × 64 KiB; fraction is `None` until
measured.

Space check: after conflicts are resolved, sum bytes of pending
copy operations (post-skip/merge totals) against the destination
volume's free space (best-effort platform query; unknown ⇒ proceed,
staging creation errors surface per-item). Failure is a whole-job
error message and a retryable `failed` job, before any byte moves.

Retry: legal only per §2.3. Stage-`Item` failures are replanned
(fresh facts/decisions); stage-`Copy`/`Verify`/`RemoveSource`
failures retry against their `RetryTarget` (destination + parent +
source identities from the failed attempt): an identity mismatch is a
safe refusal per entry; a retained owned partial may be repaired in
place or discarded-and-recopied only where identity proves ownership.
Nested folder retries repair each failed entry once (dedupe by
destination path) — upstream's "repairs nested failures only once".

### 2.7 Identity record

```rust
struct IdentityRecord {
    path: PathBuf,
    kind: NodeKind,                    // file | dir | symlink
    size: Option<u64>,                 // files; None for dirs
    mtime_ms: Option<i128>,            // symlink_metadata mtime
    volume: Option<String>,            // volume serial / UUID-ish key
    file_id: Option<String>,           // platform file identifier
    link_target: Option<PathBuf>,      // symlinks only
}
```

Read via `symlink_metadata` (never follows links) plus, where the
platform offers it, a no-follow handle query bound to the *same*
object: Windows `GetFileInformationByHandleEx(FileIdInfo)` on a
handle opened with `FILE_FLAG_OPEN_REPARSE_POINT` (volume serial +
128-bit file id — inherently immune to the path-replacement race
upstream brackets with double reads); Unix `MetadataExt::{dev, ino}`
(and `btime` where available, mirroring upstream birth-time inclusion
for live undo). Where no file id exists, `volume`/`file_id` are
`None` and the record is **descriptive only**: such a record never
authorises undo (S4, upstream "missing ownership always refuses"),
it can only fail a match — it must never be promoted by re-reading
later (never replace a same-disk expectation with a later read).

Matching (`record.matches(identity_at_path)`): both sides must have
`volume` + `file_id` (when the record claims ownership) and they must
equal; `kind` must equal; for symlinks `link_target` must equal.
`size` and `mtime_ms` are a secondary sanity gate per the task spec:
a mismatch also refuses (stricter than upstream, which ignores edits;
fail-safe direction — a touched file simply becomes un-undoable, and
the UI says why). The landed identity is read **after** final
metadata is applied and immediately at landing, before events fire.

Live (in-session) identity and persisted identity are the same
record type; the journal stores it verbatim (§4). The in-session
receipt keeps the runtime map `path → IdentityRecord` for undo
compilation before the journal commit has been folded.

### 2.8 Undo/redo as data

Undo and redo are compiled to explicit operation data first
(`compile_undo(entry, fs_facts) -> Result<Vec<UndoStep>, Refusal>`),
then executed step-wise with per-step identity rechecks. Nothing
executes during compilation; preflight covers **every** step before
the first mutation (a refusal changes nothing).

```rust
enum UndoStep {
    TrashCreated   { path, expected: IdentityRecord },                    // undo of Create
    MoveBack       { from, to, expected: IdentityRecord,                  // undo of Move
                     expected_destination_parent: IdentityRecord },
    RestoreReplaced{ parked_path, parked_expected: IdentityRecord,        // undo of Replace
                     to, expected_occupant: IdentityRecord },
    RemoveCreatedFolder { path, expected: IdentityRecord },               // owned + empty only
}
```

Forward operations stored in an entry are the mirror image
(`Create{path, landed}`, `Move{from, to, landed}`, `Replace{path,
parked_path, parked_identity, landed_new}`, `ContainerFolder{path,
landed}`), so `compile_redo` is the same generator over the forward
list, recreating container folders first and capturing their *new*
identities into a journal `container_ids` update event (§4).

Eligibility mirrors upstream `canUndo`/`holdsOriginal`/`movesBack`:

- Entry resolution: the acting code re-resolves the **current** entry
  by id at click time and compares its item set with what was
  checked; a stale (cleared/superseded/retried-differently) row
  refuses with "its items have moved or changed since".
- Move-kind entries: every move must still hold its original
  (identity match at `to`) and every return path must be free
  (absent, the item itself for case-only renames, or vacated by a
  sibling move in the same entry); else refuse whole.
- Create-kind entries: created items are trashed only where still
  owned at execution; refuse whole only if nothing is owned any more
  and no move-back applies (upstream's "at least one holds" rule).
- `RestoreReplaced` preflight: the parked item must still exist at
  `parked_path` with its recorded identity, *before* the occupant is
  trashed/moved — a cleared Trash refuses the step up front instead
  of destroying the new occupant first. Execution order for a replace
  undo: trash/move-back the landed occupant (identity-checked),
  then move the parked original home (rename if same volume; else
  copy+verify+remove-parked, removal identity-checked), then
  container cleanup.
- `RemoveCreatedFolder`: identity must match, must be a real
  directory (not a symlink), `read_dir` must succeed **and** be
  empty, then `remove_dir` (non-recursive by construction — `remove_dir`
  fails on non-empty; never `remove_dir_all`). Symlink at the path,
  replacement folder/file, or unreadable listing ⇒ keep, no error
  raised to the user (cleanup is best-effort, ownership is not).
- Partial execution failure: steps already done are journalled as a
  redoable subset (upstream `registerRedo(done + wentBack)`), the
  error surfaces, and one in-session undo/redo swaps the subsets.
  In-session undo/redo steps are serialised in the queue (no two undo
  passes overlap; "pressed at once happen in order").
- After a successful undo: journal `undone` event; after redo:
  `redone` event; the entry becomes live again. A transfer receipt
  whose entry was undone/cleared can never be extended by a late
  retry (§1.6) — the retry journals a **new** entry instead.

In-session ⌘Z/redo and persisted History share the same receipt and
the same compiler (upstream's single-receipt rule), so behaviour
cannot drift between the two surfaces.

### 2.9 Nested-selection dedupe (reuse of `plan_trash`)

`fs_engine::plan_trash` already implements: empty-list refusal,
root refusal (`parent().is_none()`), existence check per path via
`symlink_metadata`, exact-duplicate removal (`HashSet`), dropping any
path nested component-wise under another selected path, deepest-first
sort. Phase 3 factors the dedupe core (everything except the sort and
the trash-specific messages) into
`selection::outermost(paths: &[PathBuf]) -> Result<Vec<PathBuf>, Refusal>`
used by copy/move planning and by `plan_trash` itself, so the
look-alike/nesting semantics exist in exactly one place. Known
limitation carried over and documented: dedupe is lexical on the
paths as handed in — callers must hand in normalised absolute paths
(the browser layer does; the planner re-normalises defensively).

### 2.10 Queue actor, lanes, ordering

Single queue actor (one `std::sync::Mutex` state + ticker task is
sufficient; no async executor needed in the engine): jobs map,
priority list (`Vec<JobId>` mirroring upstream `priority`), busy-lane
map, waiter list. Lane key: destination **volume** —
Windows volume serial of the destination ancestor, Unix `st_dev` of
the destination folder (fallback: normalised drive/root string).
One running copy-writer per lane; waiters are dispatched by current
priority (not insertion order) at release time, revalidating
job-still-queued-and-not-cancelled. Pause releases the lane
immediately; resume re-queues at the job's existing priority
position. Archive/provider lanes are reserved enum variants
(`Lane::Archive`) with no Phase 3 jobs. Display order: running
(non-queued active) first, then queued in priority order, then
finished newest-first — computed by a pure `display_order()` over the
same data (upstream `displayJobs`).

Commands (Tauri): `enqueue_transfer`, `transfer_pause/resume/cancel/
retry/reorder/clear_finished`, `transfer_snapshot` (pull) +
`transfer://progress` events (push, coalesced), `history_list`,
`history_undo(id)`, `history_redo(id)`, `history_clear`. Every command
validates ids/state under the lock and returns a typed refusal —
stale UI rows can never act on a changed job/entry.

## 3. Journal file format (append-only JSONL)

### 3.1 Location and writer discipline

- One file: `<app-data>/history.jsonl` via the `dirs` crate (same
  injected-storage discipline upstream enforces with
  `SecureStorage.Context`: tests inject a root under `.100x/qa-*`,
  §6; there is no global fallback path).
- **Append-only in normal operation.** A single writer lock serialises
  appends. Each record is one JSON object on one `\n`-terminated line,
  written with a single `write_all` of the complete line, then
  `flush` + `sync_all` **before** the triggering mutation (intent) or
  before reporting success (commit). Appends happen per pass/event —
  never per chunk or per file (PG-5 hot-path rule).
- Load path is read-only (S7): opening/folding never writes,
  truncates, migrates or "repairs" the file.

### 3.2 Record types

```jsonc
// Intent: written + synced BEFORE the first mutation of a pass.
{"v":1,"type":"intent","id":"<entry-uuid>","ts":1718000000000,
 "name":"Move","mode":"move",
 "items":[{"kind":"move","from":"C:\\qa\\a.txt","to":"C:\\qa\\dest\\a.txt",
           "staging":null,"source_identity":{...},"expected_existing":null}],
 "sum":"9f2c…e41"}
// Commit: written when the pass finishes; the ONLY record undo reads.
{"v":1,"type":"commit","id":"<entry-uuid>","ts":1718000001234,
 "name":"Move","mode":"move",
 "created":[{"path":"…","landed":{…}}],
 "moved":[{"from":"…","to":"…","landed":{…}}],
 "replaced":[{"path":"…","parked_path":"…","parked_identity":{…}}],
 "containers":[{"path":"…","landed":{…}}],
 "original_kept":["<dest-path>", …],
 "sum":"…"}
{"v":1,"type":"undone","id":"<entry-uuid>","ts":…,"sum":"…"}
{"v":1,"type":"redone","id":"<entry-uuid>","ts":…,"sum":"…"}
{"v":1,"type":"retry_commit","id":"<entry-uuid>", …commit fields…}  // supersedes items, same id/date
{"v":1,"type":"container_ids","id":"<entry-uuid>",
 "folders":[{"path":"…","landed":{…}}],"sum":"…"}
{"v":1,"type":"clear","ts":…,"sum":"…"}   // folds ALL prior entries away
```

`sum` = first 16 hex chars of SHA-256 over the canonical JSON of the
record without the `sum` field (serde_json with sorted keys via
`Map` — or, simpler and still sound: over the exact payload string
the writer serialised before appending `,"sum":…`; the reader
recomputes over its received bytes minus the sum field). This makes a
torn-but-parseable line detectable, not just a torn-unparseable one.

Fold semantics (events applied in file order): `intent` alone ⇒
entry **not undoable** (crashed/stopped mid-pass; surfaced as
"incomplete — not undoable" if shown at all, never acted on);
`commit` creates the live entry; `retry_commit` replaces the item
lists of the same id iff the folded entry is live (not undone, not
cleared, not retired by an undo in flight — the `canExtend` rule);
`undone`/`redone` flip the flag; `container_ids` updates only paths
already in the entry; `clear` empties the fold. Entries are capped
at 500 live (`limit`, upstream parity): folding past the cap drops
the oldest.

### 3.3 Complete-record rules and corrupt-tail handling

- **CR1** A line counts only if it is `\n`-terminated. A final
  unterminated fragment is a torn write: ignored, reported as
  `journal_warning = TornTail`, callers keep all complete records.
- **CR2** A terminated line that fails JSON parse, checksum, schema
  (`v` != 1), or shape validation (empty `from`/`to`, oversized
  record > 1 MiB, > 10 000 paths) is skipped; neighbouring valid
  records still fold (upstream `compactMap` parity). Counted in the
  warning, never fatal.
- **CR3** Unknown `v` ⇒ record skipped safely. No migration, no
  rewrite, ever (one strict current format, upstream parity).
- **CR4** Load never modifies the file (byte-identical after load —
  test CQ-33 asserts this).
- **CR5** First append after a torn tail: under the writer lock,
  truncate the file to the last complete-record offset (`valid_len`
  remembered at load), then append. This is the **only** load-related
  mutation and it touches only the provably-incomplete tail, never a
  complete record. If the tail bytes changed since load, re-scan
  before truncating; on any doubt, refuse to append and surface the
  journal as read-only-broken rather than guess.
- **CR6** Compaction (the only rewrite path): when folded live
  entries exceed 500 or the file exceeds a size budget, rewrite via
  temp-file + fsync + atomic rename containing one `commit` per live
  entry (original ids/dates preserved), under the writer lock.
  Triggered at append time, never at load.
- **CR7** A missing journal file is an empty History (normal first
  run). An unreadable file (permissions) ⇒ History unavailable with a
  warning; the app still runs; no fallback to unauthenticated data.
- **CR8** Bounds: fold streaming line-by-line (`BufRead`), never load
  the whole file as one allocation; per-record and total-entry caps
  above apply before allocation (session-history.md discipline).

QA_GATES §3 requires "a journal entry written before/with each
mutating operation; undo after restart …; a corrupt/truncated journal
tail makes the app start with a warning and no partial undo". The
intent/commit pair satisfies "before" for the mutation and "no
partial undo" because undo only ever reads `commit`-folded entries —
a torn intent or torn commit simply never becomes undoable. This is
*stronger* than upstream (whose sealed rewrite is async/coalesced);
the cost is one fsync per pass, which PG-5 tolerates (per-pass, not
per-chunk).

## 4. (Reserved numbering note)

Sections 4.x above are the journal spec; §5–§7 continue below.

## 5. Cross-cutting behaviour

- **Throughput/ETA**: 3 s sliding window over sampled (bytes, time)
  pairs, upstream's `fileWeight = 64 KiB`. Display only; never gates.
- **Identify-by-path views**: every view hands commands exactly its
  selection (upstream's per-view selection tests). Phase 3 engine
  contract: the queue receives explicit path lists; the browser layer
  owns selection fidelity. Engine tests pin the contract with
  look-alike fixtures (CQ-01…04).
- **No global state**: the queue instance is injected into commands;
  tests construct isolated queues+journals (§6). Fallback-to-global
  anywhere is a review blocker (upstream audit rule).
- **Late results never win**: worker results carry the pass token;
  a result for a superseded pass (cancelled-then-retried, resumed
  twice) is dropped at the queue lock, mirroring upstream
  `Execution.owns(pass)`.
- **Shutdown**: §2.3 quit protocol. A worker blocked in `checkpoint`
  is unblocked by cancel; joins are bounded — a wedged removable
  volume surfaces as a failed job on next launch via its orphaned
  `intent` (not undoable, staging-named, identity-recorded), never as
  a hang at exit. (Best-effort: process exit cannot be made
  synchronous-safe against a vanished device; the journal records
  enough to report it honestly.)

## 6. Test plan

Mapping: upstream AGENTS.md "Changes that touch files" requires, for
every destructive path, headless tests in the same change proving
(a) only the chosen items change (look-alikes, same-name-elsewhere,
parents, link targets; nested selections once), (b) refusals up
front before anything changes, (c) nothing replaced without an
explicit decision and only after a complete copy exists, two items of
one operation never replacing each other, (d) undo restores exactly
those items and never touches a replacement. Decisions are plain
functions tested directly (§2.4/§2.5 are pure). Each test below
asserts a **whole-tree snapshot** (relative paths + sizes + SHA-256 of
every file, links listed not followed) of the fixture before/after,
so any unexpected change anywhere fails the test. Fault injection is
via engine hooks (pause-after-N-chunks, flip-byte-before-verify,
fail-remove-source, swap-destination-at-landing) threaded through
`Options` — the Rust `Hooks` counterpart, matched by full qa path,
never by basename.

**Location rule (QA_GATES §3, task constraint): every mutating test
runs only under `.100x/qa-*`.** A `qa_root(name)` test helper builds
`C:\dev\appbuilddev\superfiles\.100x\qa-copy\<unique>\` (unique =
process id + counter, like `fs_engine`'s `temp_root`), asserts the
canonicalised root starts with the repo's `.100x/qa-` prefix and
aborts otherwise, and cleans up only that subdir (restoring
permissions first where a test set them). Journal-path tests inject
the journal under the same qa root. Forged/corrupt journal fixtures
are copies under `.100x/qa-journal/…`. No test touches the fixture
tree itself, the repo tree, a real Trash beyond restoring exactly
what it parked (and asserting removal), or any path outside `.100x/`.
(PG-5's 500 MB manual gate runs under `.100x/qa-copy*` per QA_GATES;
CQ-20 is its scaled-down automated sibling.)

| ID | Rule | Scenario → assert |
| --- | --- | --- |
| CQ-01 | only chosen change | Copy `a` among `a`, `ab`, `a.txt`, and `a` with other content in another folder → only dest `a` added (hash = source `a`); whole snapshot otherwise identical. |
| CQ-02 | only chosen change | Move `ab` → neighbours `a`, `a.txt` and same-name elsewhere byte-identical; `ab` gone from source, hash-equal at dest. |
| CQ-03 | links not followed | Move and (separately) copy a symlink-to-file and symlink-to-folder → links re-created as links at dest, targets and target-folder contents unchanged; broken link copies as a link. |
| CQ-04 | nested once | Selection [`a`, `a/b`, `a` (dup), `a/b/c.txt`] copy → `a` tree appears exactly once at dest, hashes equal, counts exact; same for move. |
| CQ-05 | refusal up front | Copy folder `a` into `a/sub` → plan refusal "into itself"; snapshot byte-identical, no job items executed. |
| CQ-06 | refusal up front | Move `a` into `a/sub/deep` → refused; snapshot identical. Dest-through-symlink variant: dest symlink pointing inside `a` also refused. |
| CQ-07 | refusal up front | Validator-level: disk-root source, empty selection, missing source, missing dest folder → refusals before any write; mixed batch: valid item still copies, refused items create nothing (per-item failure reasons recorded). |
| CQ-08 | refusal up front | Destination folder read-only (attr/bits) → refused at plan (or first staging create) with zero final-name changes; snapshot identical; perms restored in cleanup. |
| CQ-09 | refusal up front | Destination path is an existing file → refused; that file hash-identical after. |
| CQ-10 | never replace each other | Two same-basename sources from different folders, user chose Replace for the external existing file → first lands by replace, second forced side-by-side (`name 2.ext`); both contents intact, neither trashed. |
| CQ-11 | explicit decision | KeepBoth via sheet and via preset resolver → `name 2.ext`, then `name 3.ext` on repeat; original and incoming hashes intact; undo trashes only the side-by-side copy. |
| CQ-12 | explicit decision | Skip (move mode) → existing intact, source stays put, dest absent, job finishes with skipped count. |
| CQ-13 | replace only after complete copy | Replace with a pause hook before swap: while staging incomplete, existing dest hash still = old; after resume+verify, dest = incoming hash, old item parked (recorded path/identity), staging name gone. |
| CQ-14 | identity at swap | Hook replaces the existing dest file after decision, before swap → item fails stage Item ("changed since"), staging discarded, replacement file intact, parked-nothing. |
| CQ-15 | copy-style naming | Same-folder copy → `name copy.ext` (no conflict asked), original intact; repeat → `name copy 2.ext`. |
| CQ-16 | merge plan | Folder→folder merge: missing child added, subfolder merged, newer collision replaced (parked), older collision skipped (reported), file-vs-folder mismatch side-by-side; snapshot + hashes exact. |
| CQ-17 | late conflict | Dest file created between plan and prepare (hook) → conflict re-asked; headless resolver fallback (owner gone) = skip: newcomer intact, no overwrite. |
| CQ-18 | stop = no changes | Stop at the first of several conflicts → whole job cancelled, snapshot identical to before (questions were all up front). |
| CQ-19 | copy integrity | Copy a tree (empty file, empty folder, deep nesting, unicode/spaces names, 3 MiB file) → dest snapshot hashes/structure equal source; source unchanged. |
| CQ-20 | pause/resume (PG-5 scaled) | 8 MiB file, pause after 3 chunks (hook): progress freezes monotonically, no final-name file exists (staging only, visibly incomplete); resume: finishes, hash equal, total-bytes counter < 2× size (never restarted); pause-latency via condition poll ≤ 1 s bound in-test. |
| CQ-21 | cancel cleanup ownership | Cancel mid-copy → owned staging removed, final name absent, source intact; a foreign file placed at the staging path mid-copy (different identity) survives untouched. |
| CQ-22 | verify catches damage | Hook flips a byte in staging before verify → stage-Verify failure, owned bad copy removed, source intact; retry with hook off succeeds, hashes equal. |
| CQ-23 | rename identity | Same-volume move → dest file-id == source file-id, mtime preserved, source gone. |
| CQ-24 | cross-volume move | Forced CopyThenDelete (and real second volume where available under `.100x/` on another drive): dest complete+verified before source removal; injected remove-source failure → stage RemoveSource, both copies present, undo refuses to trash the dest (`original_kept`); retry finishes move, undo now moves back. |
| CQ-25 | per-entry failure + nested retry | Unreadable entry inside a folder (hook) → failure stage Copy, siblings complete; retry repairs only that entry, second retry is a no-op success (repaired once). |
| CQ-26 | undo copy after restart | Copy job completes; queue+journal dropped and reopened from the qa journal file → undo trashes exactly the landed copies; look-alikes/neighbours identical. |
| CQ-27 | undo/redo move after restart | Move across restart: undo restores original paths+hashes; redo replays; container folder recreated on redo with fresh identity and a subsequent undo still works. |
| CQ-28 | undo vs replacement | After a move, swap the dest file for a different file → undo refused, newcomer intact, source location still absent. |
| CQ-29 | undo vs recreated origin | After a move A→B, recreate A with new content → undo refused; both A-new and B intact. |
| CQ-30 | missing ownership refuses | Hand-built journal entry with `unavailable`/absent identity (qa copy) → undo refused, file untouched (also: identity record with size/mtime mismatch refuses). |
| CQ-31 | undo of replace | Replace an existing file; clear the parked Trash entry (test-local) → undo preflight refuses **before** touching the occupant; then re-park scenario → undo restores original hash to the original path. |
| CQ-32 | created-folder cleanup | Undo a copy that created folders: owned+empty folders removed non-recursively; folder containing a user-added file kept; replacement folder (different identity) at the same path kept; symlink at the path kept and its target untouched; unreadable folder kept. |
| CQ-33 | torn journal tail | Truncate the last line mid-JSON (qa copy), load → warning, prior entries undoable, file bytes unchanged by load; first append truncates only the torn tail and the new record folds cleanly. |
| CQ-34 | corrupt middle/unknown version | Corrupt one middle record's checksum + insert a `v:99` record (qa copies) → both skipped, valid neighbours preserved and undoable, file unmodified by load. |
| CQ-35 | retry journal rules | Failed copy repaired by retry → same entry id survives (date preserved), undo works on repaired items; retry completing after the entry was undone/cleared journals a **new** entry and never revives the old one. |
| CQ-36 | stale History rows | Capture a panel row, then undo via fresh resolution → acting on the stale captured row refuses ("moved or changed"); cleared-history row likewise refuses. |
| CQ-37 | queue ordering | Three same-volume copy jobs queued behind a held lane: Run Next on the third → completion order 3,1,2 (observed via completion hooks, not sleeps); Move Up/Down swap neighbours; reorder attempts on running/finished/cancelled jobs rejected; lane held by job 1 is never interrupted. |
| CQ-38 | lanes + clear | Two jobs on one volume serialise; two jobs on different (injected) volume keys run concurrently; `clear_finished` removes finished only — clearing an active job is rejected and it still completes. |

**Mutation proof (upstream rule, adapted):** each safety behaviour
above ships with a one-line mutation that must make its test fail —
e.g. skip the into-itself check (CQ-05/06 fail), compare paths by
string prefix instead of components (CQ-01/04 fail), drop the
identity recheck at swap (CQ-14/28 fail), allow `remove_dir_all` in
container cleanup (CQ-32 fails), fold unterminated tails (CQ-33
fails), skip the `canExtend` gate (CQ-35 fails), dispatch waiters
FIFO instead of by priority (CQ-37 fails). The mutation is applied,
the named tests run and must go red, the change is reverted — never
run alongside another test pass that shares the qa tree. The starter
map lives in §7 and grows per destructive function added.

**Timing discipline:** poll conditions with bounded waits (never
fixed sleeps); after undo/redo, await the queue's completion signal,
not a delay; no wall-clock throughput assertions in unit tests —
PG-5's 500 MB budgets stay a manual gate (QA_GATES §1), CQ-20 checks
only the structural properties (no restart, < 2× bytes, hash equal).

## 7. Destructive-action starter map

(Upstream parity: every mutating function is named here with its
tests; new mutating functions add a row + mutation in the same change.)

| Action | Code (planned) | Tests |
| --- | --- | --- |
| Copy item (staging→final rename) | `transfer_engine::copy_entry` | CQ-01, 03, 11, 13, 19, 20, 22 |
| Move same-volume (rename) | `transfer_engine::rename_entry` | CQ-02, 23, 27 |
| Move cross-volume (copy+verify+remove source) | `transfer_engine::copy_then_delete` | CQ-24 |
| Replace (park existing to Trash, swap staging) | `transfer_engine::replace_existing` | CQ-10, 13, 14, 31 |
| Merge folders | `transfer_plan::merge_plan` expansion | CQ-16 |
| Cancel/failure cleanup of owned staging | `transfer_engine::remove_owned` | CQ-21, 22, 32 |
| Undo: trash created / move back / restore replaced | `history::compile_undo` + step executors | CQ-26–31, 35, 36 |
| Undo/redo: created-folder cleanup | `history::remove_created_folder` | CQ-32 |
| Journal append/fold/clear | `journal::append`, `journal::fold` | CQ-26, 33–36 |
| Trash (existing) | `fs_engine::plan_trash` (unchanged) | existing `plan_trash_*` + CQ-04 dedupe core |

## 8. Phased build order and crate choices

Crate baseline today (`src-tauri/Cargo.toml`): `tauri 2`, `serde`,
`serde_json`, `trash 5`, `dirs 6`. Additions are deliberately minimal:

- **`uuid`** (v4) — job/entry ids. (Or hand-roll from
  `getrandom`… no: `uuid` is the reviewed, boring choice upstream's
  `UUID()` parity wants.)
- **`sha2`** — verify pass only; never on the hot copy path when
  verify is off.
- **`windows-sys`** (`cfg(windows)`) — `GetFileInformationByHandleEx`
  file-id + volume serial for `identity.rs`. Already a transitive
  dependency of the Tauri/trash stack; pinning it directly is the
  honest move. No cross-platform file-id crate: Unix gets `dev+ino`
  from std `MetadataExt` for free, and a third-party abstraction
  would hide exactly the platform differences §2.7 needs explicit.
- **No `tokio` direct dep**: `tauri::async_runtime` hosts the ticker;
  workers are `std::thread`s; synchronisation is std `Mutex`/`Condvar`
  + atomics (upstream's `TransferControl` is literally that).
- **No walkdir**: `fs_engine` already walks with std `read_dir` +
  explicit stacks; keep one walking idiom, symlink-safe by
  construction (`symlink_metadata`, never descend a link).
- **No tempfile crate**: mutating tests use the `.100x/qa-*` helper
  (§6) — that is a safety feature, not a missing convenience.
- `serde_json` gains one non-obvious duty: canonical-enough
  serialisation for the journal checksum (§3.2) — the checksum input
  is the writer's own payload string, so no arbitrary-precision or
  ordering guarantees beyond writer/reader symmetry are needed.

Phases (each ends green **including its tests**; no phase starts
until the previous phase's gate passes):

1. **Foundations (pure).** `identity.rs` (Unix + Windows reads,
   match rules), `selection::outermost` factored out of `plan_trash`
   (behaviour-preserving; existing `fs_engine` tests stay green),
   `transfer_plan.rs`: `plan_transfer`, refusals, `available_name`,
   self-collision forcing, merge expansion — all pure. Tests:
   CQ-01…04 (plan-level), CQ-05…10 (refusals), CQ-16 (merge plan).
   *Exit: plan functions proven headless; zero mutation paths added.*
2. **Engine (single job, synchronous).** `Control`, streaming copy
   with staging+owned cleanup, rename/copy-then-delete, verify,
   failures + retry targets, hooks for tests. Tests: CQ-11…15,
   CQ-17…25. *Exit: one job runs end-to-end correctly with
   pause/cancel/verify; nothing wired to the queue yet.*
3. **Queue.** Queue actor, lanes, priority/reorder, ticker +
   coalesced progress events, Tauri commands + minimal Transfers
   panel (states, pause/resume/cancel/retry/clear). Tests: CQ-37,
   CQ-38 + CQ-20 pause timings against the live queue. *Exit: PG-5
   manual gate attempted on the reference machine (500 MB,
   `.100x/qa-copy*`); structural properties in CQ-20 green.*
4. **Journal + History.** `journal.rs` (§3 complete), intent/commit
   wiring into engine pass finish, `history.rs` compile/execute
   undo+redo, History panel (list, undo/redo by re-resolved id,
   clear-with-confirmation), restart persistence. Tests:
   CQ-26…36. *Exit: undo-after-restart proven; corrupt-journal
   fixtures behave per CR1–CR8.*
5. **Hardening.** Shutdown protocol, orphaned-intent reporting,
   compaction under the 500-entry cap, mutation pass over §7's map
   (break each rule once, watch its test fail), TX-03 eject-during-
   copy manual check, docs: update this spec where reality diverged
   and record any accepted divergence (staging-everything and
   size/mtime-in-identity are already recorded deviations; any new
   one gets the same treatment, in writing, before it ships).

Explicitly deferred beyond Phase 3, in upstream-parity order:
`ReplaceWithoutUndo` (needs an atomic exchange per volume), reflink/
clone acceleration (PG-5 budget is met with plain streaming;
clones are an optimisation, never a correctness input), full-metadata
copy (ACLs/xattrs), archive and remote lanes, hardlink preservation.
Each deferral is a named gap above, not a silent omission — the same
discipline upstream applies with its "Not mutated, and why" table.
