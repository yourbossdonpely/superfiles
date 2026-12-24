# Handoff — Super Files by Don PELY (session paused 2026-12-23)

This file is the complete continuation guide. If you are an agent picking up
tonight: read this file first, then `docs/guide/implementation.md` (the
ledger — the source of truth for what is built), then the sections below in
order. Do not guess what is done: everything below was true when the previous
session stopped, with the tree green (106/106 cargo tests, zero warnings).

## 1. Status snapshot

- **HEAD:** `058387b` (Phase 3 seam). **Everything since is UNCOMMITTED** in
  the working tree by standing owner rule (see §2). Do not commit unless the
  owner explicitly asks — this overrides the 100x skill's "commit often".
- **Uncommitted work (11 modified, 12 untracked):**
  - Modified: `docs/PARITY_CHECKLIST.md`, `docs/guide/implementation.md`,
    `src-tauri/Cargo.lock`, `src-tauri/Cargo.toml`, `src-tauri/src/fs_engine.rs`,
    `src-tauri/src/lib.rs`, `src-tauri/src/search_index.rs`,
    `src-tauri/src/transfer.rs`, `ui/app.js`, `ui/index.html`, `ui/styles.css`
  - New files: `src-tauri/src/{agent,archive,book_preview,font_preview,
    grid_preview,remote,remote_edit,sftp,ssh_config,terminal,track_preview}.rs`,
    `ui/vendor/xterm/` (xterm.js 6.0.0 + fit addon 0.11.0, MIT, LICENSE kept)
- **IMP-054 slices 1–9 DONE** (FTP/FTPS, SFTP, agent, ssh-config, ProxyJump,
  save-back, chains, hop passwords, hop keys). **Slice 10 (terminal) is
  BACKEND-DONE, UI-NOT-STARTED** — see §6 for the exact remaining steps.
- **Next queued feature:** IMP-055 Windows Quick Access import (new ledger
  row, Not started) — full spec in §7. The owner also asked that upcoming
  builds follow the **100x skill** workflow (loaded from
  `~/.agents/skills/100x/SKILL.md` on 2026-12-23; **no 100x pipeline has been
  run yet** — the first 100x build starts with you).
- **Parity:** 158 rows — Done 2, Partial 72, Not started 84 (recount command
  in §9; the ledger §5 rule 4 line matches).

## 2. Standing conventions (do not break these)

1. **Keep work uncommitted** unless the owner explicitly asks to commit/push.
   (Owner rule — wins over any skill default, including 100x's.)
2. **Ledger + parity in the same change:** every implementation change updates
   `docs/guide/implementation.md` (row + progress log) AND
   `docs/PARITY_CHECKLIST.md` (row notes) AND recounts the 158 rows. The
   verifier hard-fails if the ledger is missing.
3. **Verify with real evidence before reporting done:** `cargo test`
   (whole `--lib` suite), `node --check ui/app.js`, and
   `python tools/verify-foundation.py`. Zero warnings is the bar.
4. **Final chat replies** in this project end with exactly 3 lines in a
   `[SUGGEST]...[/SUGGEST]` block (chip label `|`, full follow-up message),
   are self-contained (never assume earlier answers were visible), and keep
   responses short with file links as descriptive Markdown links.
5. **Rust changes go through the editing tools**, never paste-only. New
   behavior gets committed tests next to the code it covers (toy servers in
   `remote.rs`/`sftp.rs` tests modules); throwaway probes live in `$env:TEMP`
   and stay out of the repo.
6. **No secrets in the repo.** Test keys are generated at runtime
   (seeded `StdRng`, never committed fixtures).

## 3. Doc map (where truth lives)

| File | Role |
|---|---|
| `docs/guide/HANDOFF.md` (this file) | Session continuation: state, specs, gotchas |
| `docs/guide/implementation.md` | **Ledger (hard gate):** every IMP row, code paths, evidence, progress log |
| `docs/PARITY_CHECKLIST.md` | 158-row upstream-parity matrix with per-row notes |
| `README.md` | Public entry: status, features, build/test, doc pointers |
| `NOTICE.md` | GPL + MIT attributions (Strata upstream + vendored xterm.js) |
| `docs/RUNBOOK.md` | Agent working rules incl. the sub-agent gate (§1) |
| `docs/PORTING_PLAN.md`, `docs/VIEWS_SPEC.md`, `docs/SEARCH_INDEX_SPEC.md`, `docs/COPY_QUEUE_SPEC.md` | Phase specs (reference; dated evidence rows are history) |
| `docs/QA_GATES.md`, `docs/JUDGE_PHASE1.md` | QA gates + old judge verdict (history; B1 still open) |
| `docs/DESIGN_SPEC.md`, `docs/ICON_INVENTORY.md` | Design + icon targets |
| `tools/README.md` | Every helper script (check-env, verify, smoke, bench…) |
| `ui/vendor/xterm/README.md` | What is vendored, versions, how to upgrade |
| `.100x/STATE.md`, `.100x/decisions.tsv` | 100x-suite state (refreshed this session; see §4) |

## 4. 100x state

- The owner chose **"Load the 100x skill"** for upcoming feature builds.
  The skill body was read from `~/.agents/skills/100x/SKILL.md` (v0.1.8).
  No 100x pipeline stages, judges, commits, or tags have been run — the
  first 100x-driven build is still ahead of you.
- The `100x` CLI exists at `~/.local/bin/100x.cmd` (Windows). It was NOT
  used this session.
- Conflict resolved: 100x says "commit locally and often"; the owner's
  standing rule says keep everything uncommitted. **Owner rule wins —
  do not commit** until the owner says so.
- `.100x/STATE.md` was refreshed by hand to true values (it was stale from
  2026-12-16). If you run the 100x pipeline, let the tool own it from there.
- `decisions.tsv` has the session's key decisions appended (xterm vendoring,
  poll-based shell). New decisions go there in the same 6-column shape.

## 5. Architecture map (what lives where)

Rust (`src-tauri/src/`, crate `superfiles_lib`, Tauri 2 commands in `lib.rs`,
all async commands use `spawn_blocking`):

| Module | Owns |
|---|---|
| `fs_engine.rs` | Local filesystem engine (list/sizes/search/create/rename/trash-plan) |
| `transfer.rs` | Copy queue + journal/undo + batch rename + plan/execute |
| `archive.rs` | zip/tar/tar.gz list/extract |
| `search_index.rs` | SQLite FTS index + notify watcher + large-files/duplicates |
| `grid_preview.rs` | Delimited/SQLite/XLSX/ODS parsing (+ `quick-xml 0.43`, `zip`) |
| `book_preview.rs` | EPUB/CBZ/CBT/subs/JSONL + STL/3MF part unpack |
| `font_preview.rs` | Font parsing (TTF/OTF/WOFF/WOFF2 shapes, TTC) |
| `track_preview.rs` | GPX/KML/GeoJSON tracks |
| `remote.rs` | Server profiles (`servers.json`, no secrets) + OS vault (keyring) + FTP/FTPS engine (suppaftp/rustls) + all `*_remote` dispatch by `kind` |
| `sftp.rs` | SFTP engine (russh 0.67 + ring backend, russh-sftp 4.0): `connect_ssh` legs, `SftpConn`/`SshConn`, known_hosts TOFU trust, toy SSH/SFTP test server |
| `agent.rs` | SSH-agent auth (russh agent client + `Signer` impl) + fake-agent tests |
| `ssh_config.rs` | `~/.ssh/config` parser (Host blocks, first-match-wins, wildcards, `%` tokens) |
| `remote_edit.rs` | Save-back sessions (stage → notify watcher → debounced upload + `remote-saved-back` event) |
| `terminal.rs` | **(slice 10, backend done)** pty shell sessions: open/write/poll/resize/close over `connect_ssh` (jump chains work); output drained as base64 |
| `lib.rs` | Tauri command surface + registration list (every command must be added in BOTH places) |

Key shared pieces: `TrustHandler` (known_hosts check/learn, `SUPERFILES_TEST_KNOWN_HOSTS`
seam for tests), `TEST_SERVERS_LOCK` + `with_saved_profile` (all tests touching
`servers.json` MUST hold it — FTP and SFTP suites share the real file with
backup/restore), memory vault under `#[cfg(test)]`, one global tokio runtime
(`sftp::runtime()`, `sftp::block_on`, both `pub(crate)`).

JS (`ui/app.js`, plain script, no bundler; `node --check` is the gate):

- Remotes section (~line 4280+): `isRemotePath`, `parseRemoteUrl` (ftp/sftp
  schemes), `remoteUrl/remoteParent/remoteJoin/buildRemoteCrumbs`,
  `listDirAny`, connect modal (protocol switch, key/agent/jump/ssh-config
  rows), `list_servers`/`save_server` flows, edit sessions
  (`openForEditing`/`finishEditing` + `remote-saved-back` listener).
- Tauri calls go through `invoke(cmd, args)` (`window.__TAURI__.core`);
  camelCase args map to snake_case Rust params. Events via guarded
  `window.__TAURI__.event.listen`.
- Headless harnesses live in `$env:TEMP` (`sftp-url-test.mjs`,
  `sftp-jump-test.mjs`, …): they extract pure functions from `app.js` source
  and assert. Re-run, don't rewrite, unless the function changed.

## 6. Slice 10 remaining work: terminal panel UI (backend DONE)

Backend state (all green, do not rebuild): `terminal.rs` with
`open_remote_shell(server_id, cols, rows)`,
`write_remote_shell(session_id, data: String)`,
`poll_remote_shell(session_id) -> {data_b64, alive}`,
`resize_remote_shell(session_id, cols, rows)`,
`close_remote_shell(session_id)`; commands registered in `lib.rs`.
Tests: `terminal::tests::{unknown_shell_ids, size_clamp}`,
`sftp::tests::{shell_roundtrip, shell_through_jump}`,
`remote::tests::shell_refuses_ftp` (FTP rightly refused).
Toy shell in `sftp.rs` tests answers every line with `got: <line>` after a
`toy-sh ready` banner. xterm 6.0.0 + fit 0.11.0 vendored at
`ui/vendor/xterm/` (UMD globals `Terminal`, `FitAddon`; CSS included).

What is NOT done (your job):

1. `ui/index.html`: add `<link rel="stylesheet" href="vendor/xterm/css/xterm.css">`
   in `<head>` and `<script src="vendor/xterm/lib/xterm.js">` +
   `<script src="vendor/xterm/lib/addon-fit.js">` before `app.js`.
   Add a terminal drawer container, e.g.
   `<div id="term-panel" hidden><div id="term-head">…title + close…</div><div id="term-body"></div></div>`
   near `#transfers-panel` (~line 191).
2. `ui/styles.css`: bottom-drawer styles (fixed height ~300px, dark bg,
   resizable is optional — skip it).
3. `ui/app.js`: `openTerminal(serverId)` — create `new Terminal({cols,rows,
   theme})`, `new FitAddon.FitAddon()`, open into `#term-body`, fit,
   `open_remote_shell`, `term.onData(d => write_remote_shell(...))`, and a
   ~120ms poll loop (`poll_remote_shell` → base64-decode →
   `term.write`; on `!alive` show "shell closed" + cleanup). Close button
   stops polling and calls `close_remote_shell`. Entry points: sidebar
   server context menu ("Open Terminal", SFTP only) and/or a remote toolbar
   button — pick one, keep it small.
4. Base64 decode in JS: `Uint8Array.from(atob(b64), c => c.charCodeAt(0))`
   then `term.write(bytes)`.
5. Resize: on drawer/window resize, `fit.proposeDimensions()` (guard nulls)
   → `term.resize` + `resize_remote_shell`.
6. Docs: close out slice 10 in the IMP-054 row + progress log + parity SFTP
   row (assert counts!), then full verify (§9).

Gotchas: xterm `Terminal` global exists only when the vendor scripts load —
guard with `typeof Terminal === "undefined"` + toast. Do NOT auto-open the
panel; only on user action. One shell per panel is fine (no tabs).

## 7. IMP-055 Quick Access spec (next feature, NOT started)

Owner request (2026-12-23, verbatim intent): when the app starts, automatically
import Windows File Explorer Quick Access pins so moving to this software is
smooth. Nothing is implemented; no code exists. Agreed approach (from the
pausing session — validate, don't blindly trust):

- **Source: pinned items only** (deliberate user pins, not auto frequent
  folders). Enumerate via PowerShell + Shell COM, no new Rust deps:
  `(New-Object -ComObject Shell.Application).Namespace("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}").Items()`,
  keep items whose verbs include "Unpin from Quick access", emit `.Path`
  lines. Filter to existing filesystem paths (skip virtual items).
- **Rust:** new `src-tauri/src/quickaccess.rs`:
  `quick_access_pins() -> Vec<String>` (spawns PowerShell, parses stdout;
  **best-effort: any failure yields empty vec, never an error** — startup
  must not break) + `#[tauri::command] import_quick_access()`.
  `#[cfg(windows)]` for the shell-out; other platforms return empty.
- **JS:** at startup (after places load), call `import_quick_access` once and
  merge new paths into sidebar Places idempotently (match by normalized path;
  additive only — never remove user entries). Mark imported entries so a
  future "unpin" can distinguish them (e.g. `source: "quickaccess"`).
- **Tests:** strict parser unit tests on fixture PowerShell output (pins,
  frequent-only items skipped, virtual items skipped, empty/garbage input);
  a lenient smoke test that the command runs without error. Headless test
  the JS merge if you make it a pure function (recommended).
- **Docs:** flip IMP-055 to Partial with evidence, note the sidebar parity
  row (no new parity row — not upstream parity), progress log line.
- Rejected alternative: parsing
  `Recent/AutomaticDestinations/f01b4d95cf55d32a.automaticDestinations-ms`
  (OLE compound + DestList forensics — hundreds of lines). Revisit only if
  the COM route proves unreliable.
- Read `ui/app.js` `renderSidebar` + Places persistence first (know where
  `S.places` lives and how it is saved) before writing the merge.

## 8. Backlog after that (ledger ID order)

1. Finish slice 10 terminal UI (§6), then IMP-055 (§7).
2. IMP-054 remainder: cloud/SMB/containers + connection pools +
   FTPS-live-handshake test (toy is plaintext; FTPS verify path untested).
3. IMP-052 leftovers: certs/OneNote/parquet/3D-models-beyond-STL-3MF/design/
   notebooks + WOFF2 + CBR + TTC face picker.
4. IMP-094 judge re-review (needs an external judge; cannot self-perform).
5. Blocked (IMP-090/091/092): GitHub remote + issues + release — owner action.

## 9. Commands cheat sheet (PowerShell syntax — this is Windows)

```powershell
cargo test --manifest-path src-tauri/Cargo.toml          # full Rust suite (106/106 green, zero warnings)
node --check ui/app.js                                   # JS syntax gate
python tools/verify-foundation.py                        # repo hard gates (ledger, names, license)
node $env:TEMP/sftp-url-test.mjs                         # headless URL asserts (24)
node $env:TEMP/sftp-jump-test.mjs                        # headless jump-field asserts (8)
npm test                                                 # node check + cargo test (package.json)
```

Parity recount (run after every checklist edit; must stay 158 rows):

```powershell
$rows = Get-Content docs/PARITY_CHECKLIST.md | Select-String "^\| .* \| (Done|Partial|Not started|Blocked) \|"
"total: $($rows.Count)"
$rows | ForEach-Object { if ($_ -match "\| (Done|Partial|Not started|Blocked) \|") { $matches[1] } } | Group-Object | Select-Object Name, Count
```

Current counts: Done 2, Partial 72, Not started 84.

## 10. Gotchas (hard-won, do not relearn)

- **PowerShell lies about failures:** cargo writes "Compiling/Finished" to
  stderr, which PowerShell surfaces as `NativeCommandError`/exit 1 even on
  success. Capture to a string and read `test result:` / `$LASTEXITCODE`
  instead of trusting the exit code. Same for `Select-String` finding nothing
  (exit 1 = no match, not an error).
- **PowerShell has no `Select-String -Recurse`**; recurse with
  `Get-ChildItem -Recurse -Filter *.rs | Select-String`. No `&&`/`||`
  (syntax errors on 5.1); no `grep`/`cat`/`head`/`ls` semantics.
- **`Set-Content` can corrupt Unicode:** always use `-Encoding UTF8` (and
  `-NoNewline` when round-tripping file bytes) or curly quotes/apostrophes
  in user-facing strings get mangled. Verify after every scripted rewrite.
- **Disk filled to zero mid-session** (C: hit 0 bytes, ENOSPC build errors,
  space freed itself later). If builds fail with "not enough space", check
  `Get-PSDrive` before touching code; never delete user files to fix it.
- **Vendored crates are the API truth:** `~/.cargo/registry/src/*/russh-0.67.1`,
  `russh-sftp-4.0.0`, `ssh-key-0.7.1` were read directly for every signature.
  Docs/age drift — always re-check the source, especially:
  - `russh_sftp::protocol::SftpString` is a **`pub type SftpString = String`**
    alias unless the `raw-string` feature is on (it is off here).
  - russh `Signer::auth_sign` must return `to_sign` + the **outer `string`**
    wrapped signature (missing wrapper = server EOF + disconnect; took hours
    to find — see `agent.rs` comment).
  - russh agent `authenticate_publickey_with` returns `Ok(Failure)` (not Err)
    when the driver dies — a dead session looks like a refusal.
- **`rand` 0.10:** `OsRng` is gone (use seeded `StdRng` for infallible
  `CryptoRng`; `SysRng` is fallible `TryRng` and does NOT satisfy
  `PrivateKey::random`).
- **tokio:** `tokio::io::split` returns Arc-based `ReadHalf`/`WriteHalf`
  (there is no `OwnedWriteHalf` in `tokio::io`); `server::Session` is NOT
  `Clone`; `Channel` is NOT `Clone`; `ChannelOpenHandle` must be
  accept()ed or the channel is auto-rejected.
- **Async + std Mutex:** never hold a `std::sync::MutexGuard` across `.await`
  (future becomes `!Send`). Clone an `Arc` out under a short lock, or use
  `tokio::sync::Mutex`. Same for guard temporaries in `if let` + tail
  expressions (bind to a variable first).
- **russh test seams (all intentional, keep them):**
  `SUPERFILES_TEST_KNOWN_HOSTS` (scratch known_hosts),
  `stash_test_agent` (pre-connected fake agent stream),
  `TEST_SERVERS_LOCK` + backup/restore of the REAL `servers.json`,
  memory vault under `#[cfg(test)]`.
- **Tauri:** camelCase JS args → snake_case Rust params automatically; every
  command needs the `#[tauri::command]` fn AND a registration-list entry;
  `AppHandle::emit` needs `use tauri::Emitter`.
- **`ui/vendor/xterm/` is 500KB of MIT code** — never "clean it up", never
  edit the bundles; upgrade by replacing files (see its README).
- **Known untested-by-design:** FTPS live TLS handshake (toy is plaintext),
  RSA agent path, cert identities, in-app visuals for ALL recent slices
  (browser verification was never performed — the owner checks visually).

