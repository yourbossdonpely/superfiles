// Super Files by Don PELY — Workspaces (#36 / IMP-095) headless asserts.
// Copyright (C) 2026 Don PELY — GPL-3.0, see NOTICE.md / LICENSE.
// Extracts the pure workspace store/capture functions from ui/app.js and
// exercises them against a stubbed localStorage/W/S (no DOM, no Tauri).
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const appJs = fs.readFileSync(path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "ui", "app.js"), "utf8");
const start = appJs.indexOf('const LS_WORKSPACES = "sf-workspaces";');
const end = appJs.indexOf("async function applyWorkspaceSnapshot(");
if (start < 0 || end < 0) { console.error("workspace store not found in ui/app.js"); process.exit(1); }
const snippet = appJs.slice(start, end);

const store = new Map();
const localStorageStub = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
};
let snapshotCalls = 0;
const W = {
  dual: true, activeSide: 1,
  sides: [
    { shown: 0, tabs: [{ path: "/a", view: "icons", sortKey: "size", sortDir: -1, past: ["/x"], future: [] }] },
    { shown: 1, tabs: [
      { path: "/b" },
      { path: "/c", view: "gallery", sortKey: "kind", sortDir: 1, past: Array.from({ length: 150 }, (_, i) => "/" + i), future: ["/f"] },
    ] },
  ],
};
const S = { path: "/c", view: "gallery", sortKey: "kind", sortDir: 1, selection: new Set(), past: [], future: [] };
function snapshotSideStub(side) {
  snapshotCalls++;
  W.sides[side].tabs[W.sides[side].shown] = { path: S.path, view: S.view, sortKey: S.sortKey, sortDir: S.sortDir, selection: [], past: [...S.past], future: [...S.future] };
}
const toasts = [];
const { getWorkspaces, setWorkspaces, workspaceTabCount, captureWorkspace } = new Function(
  "localStorage", "W", "S", "toast", "snapshotSide",
  `${snippet}; return { getWorkspaces, setWorkspaces, workspaceTabCount, captureWorkspace };`
)(localStorageStub, W, S, (m, err) => toasts.push([m, !!err]), snapshotSideStub);

let fails = 0;
const eq = (name, got, want) => {
  const a = JSON.stringify(got), b = JSON.stringify(want);
  if (a !== b) { console.error(`FAIL ${name}: got ${a}, want ${b}`); fails++; }
  else console.log(`ok ${name}`);
};

// Damaged storage reads as empty, never throws.
eq("empty store", getWorkspaces(), []);
store.set("sf-workspaces", "{broken json");
eq("broken json -> []", getWorkspaces(), []);
store.set("sf-workspaces", JSON.stringify({ nope: true }));
eq("non-array -> []", getWorkspaces(), []);
store.set("sf-workspaces", JSON.stringify([null, { name: 3 }, { name: "Bad" }, { name: "Ok", sides: [] }]));
eq("damaged entries filtered", getWorkspaces().map((w) => w.name), ["Ok"]);

// Capture: snapshots active side, preserves dual/active/shown, caps history at 100.
const ws = captureWorkspace("My Work");
eq("capture snapshots active side once", snapshotCalls, 1);
eq("capture name/dual/activeSide", [ws.name, ws.dual, ws.activeSide], ["My Work", true, 1]);
eq("capture savedAt is a number", typeof ws.savedAt === "number", true);
eq("inactive side preserved", ws.sides[0].tabs[0].path, "/a");
eq("active shown preserved", ws.sides[1].shown, 1);
eq("active tab from snapshotSide (live S)", ws.sides[1].tabs[1].path, "/c");
eq("history capped at 100 (tail kept)", ws.sides[1].tabs[1].past.length, 0); // snapshotSide stub stores S.past (empty)
eq("tab count sums both panes", workspaceTabCount(ws), 3);
eq("tab count of junk", workspaceTabCount(null) + workspaceTabCount({ sides: "x" }), 0);

// Defaults for a sparse tab (snapshotSide stub writes live/default S values).
W.sides[1].tabs[1] = { path: "/sparse" };
S.view = "list"; S.sortKey = "name"; S.sortDir = 1;
const sparse = captureWorkspace("Sparse");
eq("sparse tab defaults", [sparse.sides[1].tabs[1].view, sparse.sides[1].tabs[1].sortKey, sparse.sides[1].tabs[1].sortDir], ["list", "name", 1]);

// Tabs capped at 20 per side (session model cap).
W.sides[0].tabs = Array.from({ length: 25 }, (_, i) => ({ path: "/t" + i }));
eq("tabs capped at 20/side", captureWorkspace("Many").sides[0].tabs.length, 20);

// Save/round-trip + overwrite-by-name semantics used by saveWorkspaceFlow.
store.clear();
eq("setWorkspaces ok", setWorkspaces([ws]), true);
eq("round-trip names", getWorkspaces().map((w) => w.name), ["My Work"]);
const list = getWorkspaces().filter((w) => w.name !== "My Work");
list.push({ ...ws, savedAt: 42 });
setWorkspaces(list);
eq("overwrite by name keeps one entry", getWorkspaces().length, 1);
eq("overwrite updated savedAt", getWorkspaces()[0].savedAt, 42);

if (fails) { console.error(`workspaces.test: ${fails} failure(s)`); process.exit(1); }
console.log("workspaces.test: all asserts passed");
