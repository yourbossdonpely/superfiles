// Super Files by Don PELY — New Window (#37 / IMP-096) headless asserts.
// Copyright (C) 2026 Don PELY — GPL-3.0, see NOTICE.md / LICENSE.
// Extracts the pure start-location decision from ui/app.js and exercises
// it with stubbed localStorage. (The ⌘N Rust-side handoff map is covered
// by the Rust unit test in lib.rs.)
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const appJs = fs.readFileSync(path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "ui", "app.js"), "utf8");
function sliceBetween(a, b) {
  const s = appJs.indexOf(a), e = appJs.indexOf(b, s);
  if (s < 0 || e < 0) { console.error(`markers not found: ${a} .. ${b}`); process.exit(1); }
  return appJs.slice(s, e);
}
const decisionSnippet = sliceBetween('const LS_NEWWIN_LOC = "sf-new-window-location";', "async function newWindowStartFolder()");

const store = new Map();
const localStorageStub = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
  removeItem: (k) => store.delete(k),
};
const { newWindowLocationSetting, newWindowCustomFolder, resolveNewWindowStart } = new Function(
  "localStorage",
  `${decisionSnippet}; return { newWindowLocationSetting, newWindowCustomFolder, resolveNewWindowStart };`
)(localStorageStub);

let fails = 0;
const eq = (name, got, want) => {
  const a = JSON.stringify(got), b = JSON.stringify(want);
  if (a !== b) { console.error(`FAIL ${name}: got ${a}, want ${b}`); fails++; }
  else console.log(`ok ${name}`);
};

// Setting reads: default lastVisited, junk values normalized, custom trimmed.
eq("default setting lastVisited", newWindowLocationSetting(), "lastVisited");
store.set("sf-new-window-location", "home");
eq("home setting", newWindowLocationSetting(), "home");
store.set("sf-new-window-location", "bogus");
eq("junk setting -> lastVisited", newWindowLocationSetting(), "lastVisited");
store.set("sf-new-window-folder", "  /opt/start  ");
eq("custom folder trimmed", newWindowCustomFolder(), "/opt/start");
store.clear();

// Upstream NewWindowLocation.folder decision (before availability check).
const H = "/home/don";
eq("home -> home", resolveNewWindowStart("home", "/custom", "/current", "/last", H), H);
eq("lastVisited prefers current (front window)", resolveNewWindowStart("lastVisited", "/custom", "/current", "/last", H), "/current");
eq("lastVisited falls back to last saved", resolveNewWindowStart("lastVisited", "/custom", "", "/last", H), "/last");
eq("lastVisited falls back to home", resolveNewWindowStart("lastVisited", "/custom", "", "", H), H);
eq("custom -> custom folder", resolveNewWindowStart("custom", "/custom", "/current", "/last", H), "/custom");
eq("custom missing -> home", resolveNewWindowStart("custom", "  ", "/current", "/last", H), H);
eq("remote current kept for lastVisited", resolveNewWindowStart("lastVisited", "", "ftp://srv/dir", "", H), "ftp://srv/dir");
eq("whitespace candidate -> home", resolveNewWindowStart("lastVisited", "", "   ", null, H), H);
eq("no home and no candidate -> empty", resolveNewWindowStart("home", "", "", "", ""), "");

if (fails) { console.error(`new-window.test: ${fails} failure(s)`); process.exit(1); }
console.log("new-window.test: all asserts passed");
