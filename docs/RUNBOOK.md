# Runbook — Super Files by Don PELY

How work is run on this project. The sub-agent gate in §1 is a **hardcoded gate**: it is checked before every substantial job, and `tools/verify-foundation.py` fails if this section is removed.

## 1. Sub-agent gate (hardcoded)

**Rule (owner, 2026-12-18):** the agent is allowed — and when a job is heavy/cumbersome, required — to spawn multiple sub-agents in parallel to make the work faster. A job that is not heavy is done one-by-one (sequentially) by the main thread.

### 1.1 Classify first

Before starting any job beyond a trivial one-line edit, classify it **Heavy** or **Light** (for large jobs, write the classification + reason into the 100x decision log):

**Heavy — sub-agents mandatory** if ANY of these is true:

- Estimated sequential wall time over ~30 minutes, or it spans more than one build/test cycle
- It touches ≥3 independent modules/areas whose outputs can be produced without editing the same files
- It requires reading/searching ≥10 upstream or repo source files (research, specs, audits, extractions)
- It decomposes into ≥2 independent subtasks with disjoint output files
- The owner asks for speed or parallel streams

**Light — sequential is correct** when ANY of these is true:

- Single file or single small edit; answerable/explorable in under ~15 minutes alone
- A strict dependency chain (B cannot start until A lands)
- Subtasks would edit the same files or shared state (conflict risk outweighs parallelism)
- The next step is a single build/test/smoke verification only the main thread can integrate

### 1.2 How heavy jobs run

1. Main thread splits the job into independent subtasks with **disjoint output files** and spawns sub-agents for them in parallel (up to the configured cap, `subagents.atOnce` — set to 5 for this run; raise it only by owner instruction). Past successful pattern: 4–5 parallel sub-agents (design spec, theme extraction, CI workflows, QA fixtures, Rust engine module).
2. Each sub-agent prompt states: working directory, exact output file(s) it owns, files it must not touch, and how to verify its output. Sub-agents never commit, push, or run destructive operations.
3. While sub-agents run, the main thread does its own non-overlapping work (core code, integration points) — never the same files a sub-agent owns.
4. Main thread integrates: re-reads every sub-agent output, resolves conflicts, then **centrally verifies** (`cargo test`, `node --check`, `tools/bench.ps1`, `tools/smoke.ps1`, `tools/verify-foundation.py` as applicable) before committing. Sub-agent claims are treated as unverified until re-run.
5. Safety override: file-mutating/safety-critical logic (trash, rename, copy, delete) is always reviewed and test-run by the main thread regardless of who drafted it; destructive tests run only on copies under `.100x/`.
6. If the sub-agent tool is unavailable or a sub-agent fails twice on the same subtask, the main thread proceeds sequentially and logs the reason in the decision log. Never block a job waiting for a helper.

### 1.3 Gate checklist (apply out loud at job start)

- [ ] Job classified Heavy or Light, with the triggering criterion named
- [ ] If Heavy: subtasks split by disjoint files; sub-agents spawned before sequential deep-work; main thread working concurrently on non-overlapping files
- [ ] If Light: done sequentially, no spawns (avoid overhead/conflicts)
- [ ] Integration + central verification before any commit

## 1b. Implementation ledger gate (hardcoded)

**Rule (owner, 2026-12-23):** `docs/guide/implementation.md` is the curated implementation ledger. Every implementation change updates its row(s) in the same commit (status, upstream source, our code, evidence). `tools/verify-foundation.py` fails if the ledger or gate text disappears. Every unimplemented feature (Status = Not started/Partial) must have a GitHub issue once the remote exists (IMP-092): title `IMP-### — <feature>`, linking the ledger row; append the issue link to the row, never delete rows. Work proceeds one issue/row at a time through the 100x pipeline in ledger ID order within each phase. Until the remote exists, ledger rows are the issue record.

## 1c. Commit and push gate (hardcoded)

**Rule (owner, 2026-12-24):** every major change is committed and pushed to GitHub (`origin master`) immediately after it is verified — this is a gate, not an option. No finished batch waits in the worktree for a later request. Commit message states what changed and how it was verified; run the smallest checks that cover the change first (`cargo test --manifest-path src-tauri/Cargo.toml`, `node --check ui/app.js`, `python tools/verify-foundation.py`), then commit and push in the same turn. If the push fails (auth/network), report the failure and leave the commit local; never skip verification to push faster.

## 2. Standing project structure

- `upstream/strata-files/` — cloned upstream macOS source (git-ignored reference; fetch with `tools/clone-upstream.ps1`). The port is one-to-one against it: same look, same features, tracked in `docs/PARITY_CHECKLIST.md` (158 features).
- `src-tauri/src/fs_engine.rs` — Rust filesystem core (list, sizes, search walk, create/rename/trash planning) with unit tests; `src-tauri/src/lib.rs` — Tauri commands. All file-mutating paths need headless tests in the same commit (upstream `AGENTS.md` rule, adopted here).
- `ui/` — the single HTML/CSS/JS UI drawn identically on Windows/macOS/Linux; `ui/themes.json` — 18 palettes extracted from upstream source.
- `tools/` — **every** working tool lives here (see `tools/README.md`): env check, upstream clone, GPL fetch, fixture generator, icon generator, benchmarks, Windows smoke/screenshot, foundation verifier.
- Specs before code for each phase: `docs/DESIGN_SPEC.md`, `docs/VIEWS_SPEC.md`, `docs/SEARCH_INDEX_SPEC.md`, `docs/COPY_QUEUE_SPEC.md`; gates in `docs/QA_GATES.md`; plan in `docs/PORTING_PLAN.md`; **implementation ledger (hard gate, updated in the same commit as code): `docs/guide/implementation.md`** — also update `docs/PARITY_CHECKLIST.md` counts/statuses when features move.

## 3. Standard commands

```powershell
.\tools\check-env.ps1                     # toolchain
python .\tools\verify-foundation.py       # license/attribution/runbook-gate/scaffold checks (must pass)
cargo test --manifest-path src-tauri/Cargo.toml   # Rust engine tests (9+)
node --check ui/app.js                    # UI syntax
python .\tools\make-fixture.py            # QA fixture (2,623 files) under .100x/fixture
.\tools\bench.ps1                         # engine component timings, median-of-3 with asserts
cargo build --manifest-path src-tauri/Cargo.toml  # debug app
.\tools\smoke.ps1                         # launch + screenshot + window-ready ms + memory (release exe preferred)
npm run build:win                         # NSIS .exe + MSI (Windows release)
npm run build:mac                         # .dmg (needs macOS/CI)
npm run build:linux                       # AppImage + .deb (needs Linux/CI)
```

Release = CI on a `v*` tag (`.github/workflows/release.yml`): Windows/macOS/Ubuntu matrix → installers + `SHA256SUMS.txt` GitHub Release. Unsigned v1: expect SmartScreen/Gatekeeper warnings (disclosed in README).

## 3b. Commit-immediately gate (hardcoded)

**Rule (owner, 2026-12-24): all work is committed immediately when it is done.** No finished slice may sit uncommitted while the next feature starts.

1. A slice is done only when: code + tests written, tests run green (`cargo test`, `node --check`), ledger row updated, relevant GitHub issue closed if Done.
2. Then, in the same turn: `git add -A` → commit (message states what + evidence) → `git push origin master`. Verify with `git status --porcelain` (must be empty except another agent’s claimed in-flight files, which are named in the ledger).
3. Never batch multiple finished slices into one later commit; never start the next IMP row with a dirty tree of your own work.
4. `tools/verify-foundation.py` checks this gate text exists. `tools/check-clean.ps1` enforces the clean tree.

## 4. Commit rules

- Commit per coherent slice; plain message stating what changed and how it was verified.
- Never commit `upstream/`, `node_modules/`, `src-tauri/target/`, `.100x/` (all git-ignored) or downloaded SDKs (those live in `tools/sdk/`, git-ignored).
- Standing owner instruction (2026-12-24, RUNBOOK §1c): commit and push every verified major change to `origin master` immediately. **Git identity (owner-confirmed 2026-12-25): `Don PELY <47954072+yourbossdonpely@users.noreply.github.com>`** — the account-linked noreply email; never commit with `@localhost`/placeholder/Gmail addresses or GitHub Contributors shows nobody. History rewritten to this identity 2026-12-25; verified via stats/contributors (52 commits, yourbossdonpely).
- New tools go in `tools/` with a row in `tools/README.md` in the same commit. New docs specs go in `docs/` and are linked from `docs/PORTING_PLAN.md`.
