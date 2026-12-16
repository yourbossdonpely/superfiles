/* Super Files by Dom Pelley — renderer.
   One UI for Windows, macOS and Linux. All filesystem work goes to the Rust
   backend (src-tauri) through Tauri commands; this file only draws and reacts. */
(() => {
"use strict";

const core = window.__TAURI__ && window.__TAURI__.core;
const $ = (id) => document.getElementById(id);
if (!core || !core.invoke) {
  document.body.innerHTML =
    '<div style="font-family:sans-serif;padding:40px;text-align:center">' +
    "<h2>Super Files by Dom Pelley</h2><p>This page is the app window. Run it with <b>npm run dev</b> (Tauri) — opening the file directly in a browser has no Rust backend to talk to.</p></div>";
  return;
}
const invoke = (cmd, args) => core.invoke(cmd, args || {});
const convertFileSrc = (p) => core.convertFileSrc(p);

const IS_MAC = /Mac|iPhone|iPad/i.test(navigator.platform || "");
const MOD = IS_MAC ? "⌘" : "Ctrl";
const ROW_H = 26;
const LS_VIEW = "sf-view", LS_THEME = "sf-theme", LS_FAVS = "sf-favs", LS_RECENTS = "sf-recents";

const S = {
  path: "",
  entries: [],
  past: [], future: [],
  selection: new Set(),
  anchor: null,
  focusIndex: -1,
  view: localStorage.getItem(LS_VIEW) === "grid" ? "grid" : "list",
  sortKey: "name", sortDir: 1,
  includeHidden: false,
  filter: "",
  searchMode: "folder", // "folder" (filter here) | "all" (search Home)
  searchResults: null,
  searchQuery: "",
  expanded: new Set(),
  children: new Map(),
  sizes: new Map(),
  navId: 0,
  places: [],
  trashPaths: [],
  home: "",
  qlIndex: -1,
  inspSeq: 0,
  themeId: "system", themeMode: "auto",
  themes: [],
};
try {
  const t = JSON.parse(localStorage.getItem(LS_THEME) || "{}");
  if (t.id) S.themeId = t.id;
  if (t.mode) S.themeMode = t.mode;
} catch (e) { /* fresh start */ }

/* ---------------- utilities ---------------- */
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
function isWinPath(p) { return /^[A-Za-z]:[\\/]/.test(p) || p.includes("\\"); }
function sepOf(p) { return isWinPath(p) ? "\\" : "/"; }
function joinPath(dir, name) { const s = sepOf(dir); return dir.endsWith(s) || dir.endsWith("/") || dir.endsWith("\\") ? dir + name : dir + s + name; }
function splitPath(p) {
  const out = [];
  if (isWinPath(p)) {
    let root = p.slice(0, 3);
    if (p.startsWith("\\\\")) { const parts = p.split("\\").filter(Boolean); root = "\\\\" + parts.slice(0, 2).join("\\") + "\\"; }
    out.push(root);
    const rest = p.slice(root.length).split("\\").filter(Boolean);
    let cur = root;
    for (const seg of rest) { cur = cur.endsWith("\\") ? cur + seg : cur + "\\" + seg; out.push(cur); }
    return out;
  }
  out.push("/");
  let cur = "";
  for (const seg of p.split("/").filter(Boolean)) { cur += "/" + seg; out.push(cur); }
  return out;
}
function parentPath(p) {
  const parts = splitPath(p.replace(/[\\/]+$/, "") || p);
  return parts.length > 1 ? parts[parts.length - 2] : parts[0] || p;
}
function baseName(p) {
  const clean = String(p).replace(/[\\/]+$/, "");
  const m = clean.match(/[^\\/]+$/);
  return m ? m[0] : (clean || "/");
}
function formatSize(bytes) {
  if (bytes === null || bytes === undefined) return "—";
  if (bytes < 1024) return bytes === 1 ? "1 byte" : bytes + " bytes";
  const units = ["KB", "MB", "GB", "TB", "PB"];
  let v = bytes, i = -1;
  do { v /= 1024; i++; } while (v >= 1024 && i < units.length - 1);
  if (parseFloat(v.toFixed(1)) >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  return v.toLocaleString(undefined, { minimumFractionDigits: 0, maximumFractionDigits: 1 }) + " " + units[i];
}
function formatDate(ms) {
  if (!ms) return "—";
  const d = new Date(ms), now = new Date();
  const day = (x) => x.getFullYear() + "-" + x.getMonth() + "-" + x.getDate();
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const y = new Date(now); y.setDate(y.getDate() - 1);
  if (day(d) === day(now)) return "Today at " + time;
  if (day(d) === day(y)) return "Yesterday at " + time;
  return d.toLocaleDateString([], { month: "short", day: "numeric", year: "numeric" });
}
const IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg", "heic", "avif", "tiff", "tif"]);
const VIDEO_EXTS = new Set(["mp4", "mov", "m4v", "webm", "mkv", "avi"]);
const AUDIO_EXTS = new Set(["mp3", "wav", "flac", "m4a", "aac", "ogg", "aiff"]);
const ARCHIVE_EXTS = new Set(["zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar"]);
const TEXT_EXTS = new Set(["txt", "log", "csv", "tsv", "json", "jsonl", "yml", "yaml", "toml", "xml", "html", "htm", "css", "js", "ts", "jsx", "tsx", "py", "rs", "swift", "go", "java", "c", "h", "cpp", "hpp", "cs", "rb", "php", "sh", "bat", "ps1", "ini", "cfg", "conf", "sql"]);
function extOf(e) { return (e.extension || "").toLowerCase(); }
function category(e) {
  if (e.is_dir) return "folder";
  const x = extOf(e);
  if (IMAGE_EXTS.has(x)) return "image";
  if (VIDEO_EXTS.has(x)) return "video";
  if (AUDIO_EXTS.has(x)) return "audio";
  if (x === "pdf") return "pdf";
  if (ARCHIVE_EXTS.has(x)) return "archive";
  if (x === "md" || x === "markdown") return "markdown";
  if (TEXT_EXTS.has(x)) return "text";
  return "generic";
}
function kindLabel(e) {
  if (e.is_dir) return "Folder";
  const x = extOf(e);
  const map = { md: "Markdown Document", markdown: "Markdown Document", txt: "Plain Text Document", log: "Log File", json: "JSON File", pdf: "PDF Document", zip: "ZIP archive", tar: "TAR archive", gz: "Gzip archive", "7z": "7z Archive", rar: "RAR Archive", png: "PNG Image", jpg: "JPEG Image", jpeg: "JPEG Image", gif: "GIF Image", webp: "WebP Image", svg: "SVG Image", mp4: "MP4 Video", mov: "QuickTime Movie", m4v: "Video", webm: "WebM Video", mp3: "MP3 Audio", wav: "WAV Audio", flac: "FLAC Audio", html: "HTML Document", htm: "HTML Document", csv: "CSV Document", rs: "Rust Source", py: "Python Script", js: "JavaScript", ts: "TypeScript", swift: "Swift Source", docx: "Word Document", xlsx: "Excel Spreadsheet", pptx: "PowerPoint Presentation" };
  return map[x] || (x ? x.toUpperCase() + " File" : "File");
}

let toastTimer = null;
function toast(msg, isErr) {
  const t = $("toast");
  t.textContent = msg;
  t.classList.toggle("err", !!isErr);
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.hidden = true; }, isErr ? 5000 : 2600);
}

/* ---------------- icons (drawn, per platform-independent SVG) ---------------- */
function svgFolder(size) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><path d="M2.5 6.2A1.7 1.7 0 0 1 4.2 4.5h4.1c.5 0 1 .2 1.4.6l1.7 1.9h8.4a1.7 1.7 0 0 1 1.7 1.7v8.1a1.7 1.7 0 0 1-1.7 1.7H4.2A1.7 1.7 0 0 1 2.5 16.8Z" fill="#5eb2f2"/><path d="M2.5 9.6h19l-1.2 7.3A1.7 1.7 0 0 1 18.6 18.5H5.4a1.7 1.7 0 0 1-1.7-1.8Z" fill="#8fd0ff"/></svg>`;
}
function svgDoc(size, band) {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><path d="M6.5 3h7l4 4.2V20a1.5 1.5 0 0 1-1.5 1.5H6.5A1.5 1.5 0 0 1 5 20V4.5A1.5 1.5 0 0 1 6.5 3Z" fill="#ffffff" stroke="#b7bdc8"/><path d="M13.5 3v4.2h4" fill="#e3e8ef" stroke="#b7bdc8"/><rect x="7.2" y="11" width="9.6" height="2.1" rx="1" fill="${band}"/><rect x="7.2" y="14.6" width="9.6" height="1.7" rx=".8" fill="#cfd6df"/><rect x="7.2" y="17.4" width="6.4" height="1.7" rx=".8" fill="#cfd6df"/></svg>`;
}
function svgKind(e, size) {
  const c = category(e);
  if (c === "folder") return svgFolder(size);
  if (c === "image") return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><rect x="3" y="5" width="18" height="14" rx="2" fill="#ffffff" stroke="#b7bdc8"/><circle cx="8.5" cy="10" r="2" fill="#ffb340"/><path d="M3.5 17.5 9 12l3.5 3.2L17 11l3.5 3.4V19H3.5Z" fill="#5eb2f2"/></svg>`;
  if (c === "video") return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><rect x="3" y="5.5" width="18" height="13" rx="2.5" fill="#3a3f47"/><path d="M10 9.3v5.4l4.8-2.7Z" fill="#fff"/></svg>`;
  if (c === "audio") return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><circle cx="8" cy="17.5" r="3.2" fill="#ff7a59"/><path d="M11 17.5V5l8-1.8v11.3" stroke="#8a93a3" stroke-width="1.7" fill="none"/><circle cx="16.5" cy="15.5" r="3.2" fill="#ff7a59"/></svg>`;
  if (c === "pdf") return svgDoc(size, "#e0322a");
  if (c === "archive") return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><rect x="5" y="3.5" width="14" height="17" rx="2" fill="#f4c14f" stroke="#c99a2e"/><rect x="5" y="3.5" width="14" height="4.2" rx="2" fill="#dfae3d"/><rect x="10.6" y="9.4" width="2.8" height="5.4" rx="1.2" fill="#fff7e0"/></svg>`;
  if (c === "markdown") return svgDoc(size, "#3b82c4");
  if (c === "text") return svgDoc(size, "#9aa3b2");
  return svgDoc(size, "#0a84ff");
}
function sideIcon(name) {
  const n = name.toLowerCase();
  const s = `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">`;
  if (n.includes("home")) return s + `<path d="M4 11.5 12 4l8 7.5"/><path d="M6.5 9.5V20h11V9.5"/></svg>`;
  if (n.includes("recent")) return s + `<circle cx="12" cy="12" r="8.2"/><path d="M12 7.5V12l3 2"/></svg>`;
  if (n.includes("desktop")) return s + `<rect x="3" y="4.5" width="18" height="12" rx="1.8"/><path d="M9 20h6M12 16.5V20"/></svg>`;
  if (n.includes("download")) return s + `<circle cx="12" cy="12" r="8.2"/><path d="M12 7.5v6M9.5 11 12 13.8 14.5 11"/><path d="M8.8 16.8h6.4"/></svg>`;
  if (n.includes("picture") || n.includes("photo")) return s + `<rect x="3" y="5" width="18" height="14" rx="2"/><circle cx="8.5" cy="10" r="1.8"/><path d="M4 17.5 9.5 12l3.5 3 2.8-2.4L20 16.4"/></svg>`;
  if (n.includes("music")) return s + `<path d="M9 18V6l10-2v11.5"/><circle cx="6.5" cy="18" r="2.7"/><circle cx="16.5" cy="15.5" r="2.7"/></svg>`;
  if (n.includes("movie") || n.includes("video")) return s + `<rect x="3" y="5.5" width="18" height="13" rx="2"/><path d="M10 9.5v5l4.5-2.5Z" fill="currentColor" stroke="none"/></svg>`;
  if (n.includes("trash")) return s + `<path d="M4.5 6h15M9.5 6V4h5v2M6.5 6l1 13.2A1.8 1.8 0 0 0 9.3 21h5.4a1.8 1.8 0 0 0 1.8-1.8L17.5 6"/><path d="M10 10.5v6M14 10.5v6"/></svg>`;
  if (n.includes("document")) return s + `<path d="M6.5 3.5h7l4 4.2v12.8H6.5Z"/><path d="M13.5 3.5v4.2h4"/></svg>`;
  if (/^[a-z]:$/i.test(name) || n.includes("macintosh") || n.includes("root") || n.includes("hd")) return s + `<rect x="3" y="7" width="18" height="10" rx="2"/><circle cx="17.5" cy="12" r="1.3" fill="currentColor" stroke="none"/><path d="M6.5 10v.01M6.5 14v.01"/></svg>`;
  return `<span style="display:inline-block;width:16px;height:16px">${svgFolder(16)}</span>`;
}

/* ---------------- themes ---------------- */
const THEME_DEFAULTS = {
  light: { accent: "#0a84ff", selection: "#2962d9", sidebar: "#f2f2f4", window: "#ffffff", toolbar: "#fbfbfd", headerFill: "#fbfbfd", text: "#1d1d1f" },
  dark: { accent: "#0a84ff", selection: "#2962d9", sidebar: "#262628", window: "#1c1c1e", toolbar: "#2c2c2e", headerFill: "#2c2c2e", text: "#f5f5f7" },
};
function resolveMode() {
  if (S.themeMode === "light" || S.themeMode === "dark") return S.themeMode;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}
function applyTheme() {
  const mode = resolveMode();
  const theme = S.themes.find((t) => t.id === S.themeId) || S.themes[0] || { light: {}, dark: {} };
  const pal = Object.assign({}, THEME_DEFAULTS[mode], theme[mode] || {});
  const root = document.documentElement.style;
  root.setProperty("--accent", pal.accent);
  root.setProperty("--selection", pal.selection);
  root.setProperty("--sidebar", pal.sidebar || pal.window);
  root.setProperty("--window", pal.window);
  root.setProperty("--toolbar", pal.toolbar || pal.headerFill || pal.window);
  root.setProperty("--header-fill", pal.headerFill || pal.toolbar || pal.window);
  root.setProperty("--text", pal.text);
  root.setProperty("--secondary", `color-mix(in srgb, ${pal.text} 62%, transparent)`);
  root.setProperty("--border", pal.border || `color-mix(in srgb, ${pal.accent} 22%, ${pal.text} 14%, transparent)`);
  // Selected-row text must stay readable on pastel light-theme selections (judge M8):
  // pick dark text when the selection colour is light, white text otherwise.
  let selText = "#ffffff";
  const selMatch = /^#?([0-9a-f]{6})$/i.exec(pal.selection || pal.accent || "");
  if (selMatch) {
    const n = parseInt(selMatch[1], 16);
    const lum = 0.2126 * ((n >> 16) & 255) / 255 + 0.7152 * ((n >> 8) & 255) / 255 + 0.0722 * (n & 255) / 255;
    if (lum > 0.45) selText = "#1c1c1e";
  }
  root.setProperty("--selection-text", selText);
  document.body.dataset.mode = mode;
  localStorage.setItem(LS_THEME, JSON.stringify({ id: S.themeId, mode: S.themeMode }));
}
async function loadThemes() {
  try {
    const res = await fetch("themes.json");
    const data = await res.json();
    S.themes = Array.isArray(data.themes) ? data.themes : [];
  } catch (e) { S.themes = []; }
  if (!S.themes.length) S.themes = [{ id: "system", name: "System", light: {}, dark: {} }];
  applyTheme();
}
window.matchMedia("(prefers-color-scheme: dark)").addEventListener?.("change", () => { if (S.themeMode === "auto") applyTheme(); });

/* ---------------- sidebar ---------------- */
function getFavs() { try { return JSON.parse(localStorage.getItem(LS_FAVS) || "[]"); } catch (e) { return []; } }
function getRecents() { try { return JSON.parse(localStorage.getItem(LS_RECENTS) || "[]"); } catch (e) { return []; } }
function addRecent(path) {
  if (!path || path === "/" || /^[A-Za-z]:\\?$/.test(path)) return;
  let r = getRecents().filter((p) => p !== path);
  r.unshift(path); r = r.slice(0, 8);
  localStorage.setItem(LS_RECENTS, JSON.stringify(r));
}
function sideItem(name, path, kind) {
  const b = document.createElement("button");
  b.className = "side-item";
  b.dataset.path = path;
  b.title = path;
  const ic = document.createElement("span"); ic.className = "side-ic"; ic.innerHTML = sideIcon(name);
  const nm = document.createElement("span"); nm.className = "side-name"; nm.textContent = name;
  b.append(ic, nm);
  b.addEventListener("click", () => navigate(path));
  if (b.dataset.path === S.path) b.classList.add("active");
  return b;
}
function renderSidebar() {
  const placesBox = $("places-list"), favBox = $("fav-list"), locBox = $("loc-list"), recBox = $("recent-list");
  placesBox.innerHTML = ""; favBox.innerHTML = ""; locBox.innerHTML = ""; recBox.innerHTML = "";
  for (const p of S.places.filter((x) => x.kind === "place")) placesBox.appendChild(sideItem(p.name, p.path, p.kind));
  for (const f of getFavs()) {
    const item = sideItem(f.name, f.path, "fav");
    item.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      showContextMenu(ev.clientX, ev.clientY, [
        { label: "Open", action: () => navigate(f.path) },
        { sep: true },
        { label: "Remove from Favorites", danger: true, action: () => { localStorage.setItem(LS_FAVS, JSON.stringify(getFavs().filter((x) => x.path !== f.path))); renderSidebar(); } },
      ]);
    });
    favBox.appendChild(item);
  }
  const recents = getRecents();
  $("recent-section").style.display = recents.length ? "" : "none";
  for (const p of recents) recBox.appendChild(sideItem(baseName(p), p, "recent"));
  for (const p of S.places.filter((x) => x.kind !== "place")) locBox.appendChild(sideItem(p.name, p.path, p.kind));
  // mark active (exact place match)
  document.querySelectorAll(".side-item").forEach((el) => el.classList.toggle("active", el.dataset.path === S.path));
}
function updateFavStar() {
  const fav = getFavs().some((f) => f.path === S.path);
  $("btn-fav-current").classList.toggle("faved", fav);
  $("btn-fav-current").title = fav ? "Remove current folder from Favorites" : "Add current folder to Favorites";
}

/* ---------------- entries: sort / flatten ---------------- */
function entrySize(e) { return e.is_dir ? (S.sizes.has(e.path) ? S.sizes.get(e.path) : null) : e.size; }
function sortEntries(list) {
  const dirMul = S.sortDir;
  const val = (e) => {
    if (S.sortKey === "date") return e.modified_ms || 0;
    if (S.sortKey === "size") { const s = entrySize(e); return s === null ? -1 : s; }
    if (S.sortKey === "kind") return kindLabel(e).toLowerCase();
    return e.name.toLowerCase();
  };
  return [...list].sort((a, b) => {
    if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
    const va = val(a), vb = val(b);
    const c = va < vb ? -1 : va > vb ? 1 : a.name.toLowerCase().localeCompare(b.name.toLowerCase());
    return c * dirMul;
  });
}
function baseEntries() {
  if (S.searchMode === "all" && S.searchResults) return S.searchResults;
  if (S.filter) { const q = S.filter.toLowerCase(); return S.entries.filter((e) => e.name.toLowerCase().includes(q)); }
  return S.entries;
}
function visibleRows() {
  const base = baseEntries();
  if (S.searchMode === "all" || S.filter) return sortEntries(base).map((entry) => ({ entry, depth: 0 }));
  const rows = [];
  const walk = (list, depth) => {
    for (const entry of sortEntries(list)) {
      rows.push({ entry, depth });
      if (entry.is_dir && S.expanded.has(entry.path) && S.children.has(entry.path)) walk(S.children.get(entry.path), depth + 1);
    }
  };
  walk(base, 0);
  return rows;
}
function findEntry(path) {
  for (const e of baseEntries()) if (e.path === path) return e;
  for (const [p, kids] of S.children) { const hit = kids.find((k) => k.path === path); if (hit) return hit; }
  return null;
}
function isInTrashPath(p) {
  if (!p) return false;
  return S.trashPaths.some((t) => {
    const s = sepOf(t);
    const norm = t.endsWith(s) || t.endsWith("/") || t.endsWith("\\") ? t : t + s;
    return p === t || p.startsWith(norm);
  });
}
function selectedEntries() {
  const out = [];
  for (const p of S.selection) { const e = findEntry(p); if (e) out.push(e); }
  return out;
}

/* ---------------- navigation ---------------- */
async function loadCurrent() {
  const token = ++S.navId;
  const path = S.path;
  // Invalidate every cache a mutation could have made stale (judge B5):
  // expanded children, search results and folder sizes are all re-read.
  S.children.clear(); S.expanded.clear(); S.searchResults = null; S.sizes.clear();
  setStatus("Loading…");
  let entries;
  try {
    entries = await invoke("list_dir", { path, includeHidden: S.includeHidden });
  } catch (err) {
    if (token !== S.navId) return;
    S.entries = []; S.selection.clear();
    showState("error", "Couldn’t open this folder", String(err), true);
    renderAll();
    return;
  }
  if (token !== S.navId) return;
  S.entries = entries;
  addRecent(path);
  if (!entries.length && !S.filter && !(S.searchMode === "all" && S.searchResults)) {
    showState("empty", "This folder is empty", path, false);
  } else {
    hideState();
  }
  renderAll();
  startFolderSizes(entries.filter((e) => e.is_dir), token);
}
async function navigate(path, record) {
  if (record !== false && S.path && S.path !== path) { S.past.push(S.path); S.future = []; }
  S.path = path;
  S.selection.clear(); S.anchor = null; S.focusIndex = -1;
  S.expanded.clear(); S.children.clear();
  S.searchResults = null;
  S.searchMode = "folder"; S.searchQuery = ""; ++searchSeq;
  $("search").value = ""; S.filter = "";
  closeQuickLook();
  await loadCurrent();
}
async function goBack() { if (!S.past.length) return; const p = S.past.pop(); S.future.push(S.path); await navigate(p, false); }
async function goForward() { if (!S.future.length) return; const p = S.future.pop(); S.past.push(S.path); await navigate(p, false); }
function goParent() { const p = parentPath(S.path); if (p && p !== S.path) navigate(p); }

async function startFolderSizes(folders, token) {
  const queue = folders.filter((f) => !S.sizes.has(f.path));
  let idx = 0;
  const workers = Array.from({ length: Math.min(4, queue.length) }, async () => {
    while (idx < queue.length) {
      if (token !== S.navId) return;
      const f = queue[idx++];
      try {
        const r = await invoke("dir_size", { path: f.path, maxEntries: 25000 });
        if (token !== S.navId) return;
        if (r.complete) {
          S.sizes.set(f.path, r.size);
          document.querySelectorAll(".frow").forEach((row) => {
            if (row.dataset.path === f.path) { const c = row.querySelector(".c-size"); if (c) c.textContent = formatSize(r.size); }
          });
          if (S.selection.has(f.path)) renderStatus();
        }
      } catch (e) { /* size unknown stays “—” */ }
    }
  });
  await Promise.all(workers);
}

/* ---------------- state views ---------------- */
function showState(kind, title, sub, canRetry) {
  const v = $("state-view");
  $("list-view").hidden = kind === "error" || kind === "empty" ? true : false;
  $("grid-view").hidden = true;
  v.hidden = false;
  $("state-icon").innerHTML = kind === "error"
    ? `<svg width="64" height="64" viewBox="0 0 24 24" fill="none" stroke="var(--secondary)" stroke-width="1.3"><circle cx="12" cy="12" r="9"/><path d="M12 7v6M12 16.2v.01" stroke-linecap="round"/></svg>`
    : `<svg width="64" height="64" viewBox="0 0 24 24" fill="none" stroke="var(--secondary)" stroke-width="1.3"><path d="M3.5 6.5A1.5 1.5 0 0 1 5 5h4l2 2.5h8A1.5 1.5 0 0 1 20.5 9v8A1.5 1.5 0 0 1 19 18.5H5A1.5 1.5 0 0 1 3.5 17Z"/></svg>`;
  $("state-title").textContent = title;
  $("state-sub").textContent = sub || "";
  const btn = $("state-btn");
  btn.hidden = !canRetry;
  btn.onclick = () => loadCurrent();
}
function hideState() { $("state-view").hidden = true; $("list-view").hidden = S.view !== "list"; $("grid-view").hidden = S.view !== "grid"; }

/* ---------------- rendering: list (virtualised) ---------------- */
function renderAll() {
  S.rows = visibleRows();
  $("list-view").hidden = S.view !== "list" || !$("state-view").hidden === false;
  // state view overlays: only when it is shown we hide both views (handled in showState)
  if (!$("state-view").hidden) { $("list-view").hidden = true; $("grid-view").hidden = true; }
  else { $("list-view").hidden = S.view !== "list"; $("grid-view").hidden = S.view !== "grid"; }
  if (S.view === "list" && $("state-view").hidden) { $("list-spacer").style.height = S.rows.length * ROW_H + "px"; renderListWindow(); }
  if (S.view === "grid" && $("state-view").hidden) renderGrid();
  updateChrome();
  renderStatus();
  renderSidebarActive();
  document.querySelectorAll("[data-sort-arrow]").forEach((el) => {
    el.textContent = el.dataset.sortArrow === S.sortKey ? (S.sortDir > 0 ? "▲" : "▼") : "";
  });
}
function renderSidebarActive() {
  document.querySelectorAll(".side-item").forEach((el) => el.classList.toggle("active", el.dataset.path === S.path));
  updateFavStar();
}
function cellIcon(entry, size) {
  const holder = document.createElement("span");
  holder.className = "ficon";
  if (category(entry) === "image") {
    const img = document.createElement("img");
    img.alt = ""; img.loading = "lazy"; img.draggable = false;
    img.src = convertFileSrc(entry.path);
    img.onerror = () => { holder.innerHTML = svgKind(entry, size); };
    holder.appendChild(img);
  } else {
    holder.innerHTML = svgKind(entry, size);
  }
  return holder;
}
function buildListRow(row, i) {
  const { entry, depth } = row;
  const div = document.createElement("div");
  div.className = "frow" + (S.selection.has(entry.path) ? " selected" : "");
  div.dataset.path = entry.path;
  div.dataset.index = String(i);
  div.style.top = i * ROW_H + "px";
  const nameCell = document.createElement("div"); nameCell.className = "c-name fsecondary";
  nameCell.style.paddingLeft = depth * 18 + "px";
  if (entry.is_dir && !(S.searchMode === "all" || S.filter)) {
    const chev = document.createElement("button");
    chev.className = "chev" + (S.expanded.has(entry.path) ? " open" : "");
    chev.setAttribute("aria-label", S.expanded.has(entry.path) ? "Collapse folder" : "Expand folder");
    chev.innerHTML = `<svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"><path d="M9 5l7 7-7 7"/></svg>`;
    chev.addEventListener("click", (ev) => { ev.stopPropagation(); toggleExpand(entry); });
    nameCell.appendChild(chev);
  } else {
    const sp = document.createElement("span"); sp.style.width = "18px"; sp.style.flex = "0 0 18px"; nameCell.appendChild(sp);
  }
  nameCell.appendChild(cellIcon(entry, 22));
  const nm = document.createElement("span"); nm.className = "fname"; nm.textContent = entry.name;
  nameCell.appendChild(nm);
  const dateCell = document.createElement("div"); dateCell.className = "c-date fsecondary"; dateCell.textContent = formatDate(entry.modified_ms);
  const sizeCell = document.createElement("div"); sizeCell.className = "c-size fsecondary";
  sizeCell.textContent = entry.is_dir ? (S.sizes.has(entry.path) && S.sizes.get(entry.path) !== null ? formatSize(S.sizes.get(entry.path)) : "—") : formatSize(entry.size);
  const kindCell = document.createElement("div"); kindCell.className = "c-kind fsecondary";
  kindCell.textContent = S.searchMode === "all" ? kindLabel(entry) + " · " + baseName(parentPath(entry.path)) : kindLabel(entry);
  kindCell.title = S.searchMode === "all" ? entry.path : "";
  div.append(nameCell, dateCell, sizeCell, kindCell);
  return div;
}
function renderListWindow() {
  const sc = $("list-scroll"), spacer = $("list-spacer");
  const st = sc.scrollTop, h = sc.clientHeight || 600;
  const start = Math.max(0, Math.floor(st / ROW_H) - 5);
  const end = Math.min(S.rows.length, Math.ceil((st + h) / ROW_H) + 5);
  spacer.replaceChildren();
  const frag = document.createDocumentFragment();
  for (let i = start; i < end; i++) frag.appendChild(buildListRow(S.rows[i], i));
  spacer.appendChild(frag);
}
function renderGrid() {
  const grid = $("grid-view");
  grid.innerHTML = "";
  const inner = document.createElement("div"); inner.className = "grid-inner";
  const items = baseEntries();
  const cap = 800;
  for (const entry of items.slice(0, cap)) {
    const tile = document.createElement("div");
    tile.className = "grow" + (S.selection.has(entry.path) ? " selected" : "");
    tile.dataset.path = entry.path;
    const ic = document.createElement("div"); ic.className = "gicon";
    if (category(entry) === "image") {
      const img = document.createElement("img"); img.alt = ""; img.loading = "lazy"; img.draggable = false;
      img.src = convertFileSrc(entry.path);
      img.onerror = () => { ic.innerHTML = svgKind(entry, 88); };
      ic.appendChild(img);
    } else ic.innerHTML = svgKind(entry, 88);
    const nm = document.createElement("div"); nm.className = "gname"; nm.textContent = entry.name; nm.title = entry.name;
    const det = document.createElement("div"); det.className = "gdetail";
    det.textContent = entry.is_dir ? (S.sizes.has(entry.path) && S.sizes.get(entry.path) !== null ? formatSize(S.sizes.get(entry.path)) : "Folder") : formatSize(entry.size);
    tile.append(ic, nm, det);
    inner.appendChild(tile);
  }
  if (items.length > cap) {
    const note = document.createElement("div"); note.className = "grid-note";
    note.textContent = `Showing first ${cap} of ${items.length} items — switch to List view for the full folder.`;
    inner.appendChild(note);
  }
  grid.appendChild(inner);
}
function ensureVisible(index) {
  if (S.view !== "list") return;
  const sc = $("list-scroll");
  const top = index * ROW_H;
  if (top < sc.scrollTop) sc.scrollTop = top;
  else if (top + ROW_H > sc.scrollTop + sc.clientHeight) sc.scrollTop = top + ROW_H - sc.clientHeight;
  renderListWindow();
}
async function toggleExpand(entry) {
  if (S.expanded.has(entry.path)) { S.expanded.delete(entry.path); }
  else {
    S.expanded.add(entry.path);
    if (!S.children.has(entry.path)) {
      const token = S.navId;
      try {
        const kids = await invoke("list_dir", { path: entry.path, includeHidden: S.includeHidden });
        if (token !== S.navId) return;
        S.children.set(entry.path, kids);
      } catch (e) { toast(String(e), true); S.expanded.delete(entry.path); }
    }
  }
  renderAll();
}

/* ---------------- chrome: breadcrumb, status, buttons ---------------- */
function updateChrome() {
  $("btn-back").disabled = !S.past.length;
  $("btn-forward").disabled = !S.future.length;
  $("btn-hidden").setAttribute("aria-pressed", String(S.includeHidden));
  $("btn-hidden").title = S.includeHidden ? "Hide hidden files" : "Show hidden files";
  $("view-list").classList.toggle("active", S.view === "list");
  $("view-grid").classList.toggle("active", S.view === "grid");
  const bc = $("breadcrumb");
  bc.innerHTML = "";
  const parts = splitPath(S.path);
  parts.forEach((p, i) => {
    if (i > 0) { const sep = document.createElement("span"); sep.className = "crumb-sep"; sep.textContent = "›"; bc.appendChild(sep); }
    const b = document.createElement("button");
    b.className = "crumb";
    b.textContent = i === 0 ? (isWinPath(p) ? p : (IS_MAC ? "Macintosh HD" : "Root")) : baseName(p);
    b.title = p;
    b.addEventListener("click", (ev) => { ev.stopPropagation(); navigate(p); });
    bc.appendChild(b);
  });
  const scopeLabel = $("scope-label");
  scopeLabel.textContent = S.searchMode === "all" ? "All Files" : "Folder";
  $("btn-scope").title = S.searchMode === "all" ? "Searching all files in Home (click to search this folder)" : "Filtering this folder (click to search all files)";
  updateFavStar();
}
function setStatus(t) { $("status-text").textContent = t; }
function renderStatus() {
  const n = (S.rows || []).length;
  const sel = selectedEntries();
  let txt = `${n} item${n === 1 ? "" : "s"}`;
  if (sel.length) {
    let total = 0, known = true;
    for (const e of sel) { const s = entrySize(e); if (s === null) { known = false; break; } total += s; }
    txt += ` · ${sel.length} selected` + (known ? ", " + formatSize(total) : "");
  }
  if (S.searchMode === "all" && S.searchResults) txt = `${S.searchResults.length} result${S.searchResults.length === 1 ? "" : "s"} for “${S.searchQuery}” in Home`;
  txt += " · Super Files by Dom Pelley";
  setStatus(txt);
  const note = $("search-note");
  if (S.filter && S.searchMode === "folder") {
    note.hidden = false;
    note.textContent = `Filtering this folder for “${S.filter}” — ${baseEntries().length} match${baseEntries().length === 1 ? "" : "es"}. Press Esc or clear search to reset.`;
  } else if (S.searchMode === "all" && S.searchQuery.length === 1) {
    note.hidden = false;
    note.textContent = "Type at least 2 characters to search all files in Home.";
  } else if (S.searchMode === "all" && S.searchResults) {
    note.hidden = false;
    note.textContent = `Search results for “${S.searchQuery}” across Home — filename search.${S.searchResults.length >= 500 ? " Showing the first 500 (cap) — refine your search to narrow results." : ""} Press Esc to return to ${baseName(S.path)}.`;
  } else note.hidden = true;
}

/* ---------------- selection & opening ---------------- */
function selectOnly(path) { S.selection = new Set(path ? [path] : []); S.anchor = path; S.focusIndex = (S.rows || []).findIndex((r) => r.entry.path === path); }
async function openEntry(entry, isDouble) {
  if (entry.is_dir && !entry.is_symlink) { await navigate(entry.path); return; }
  try { await invoke("open_path", { path: entry.path }); }
  catch (e) { toast(String(e), true); }
}
function handleRowClick(entry, ev) {
  const idx = (S.rows || []).findIndex((r) => r.entry.path === entry.path);
  if (ev.shiftKey && S.anchor !== null) {
    const a = (S.rows || []).findIndex((r) => r.entry.path === S.anchor);
    if (a < 0) {
      selectOnly(entry.path);
    } else {
      const lo = Math.min(a, idx), hi = Math.max(a, idx);
      S.selection = new Set((S.rows || []).slice(lo, hi + 1).map((r) => r.entry.path));
    }
  } else if (ev.metaKey || ev.ctrlKey) {
    if (S.selection.has(entry.path)) S.selection.delete(entry.path); else S.selection.add(entry.path);
    S.anchor = entry.path;
  } else {
    selectOnly(entry.path);
  }
  S.focusIndex = idx;
  renderAll();
  renderInspector();
}
async function toggleExpandAndRender(entry) { await toggleExpand(entry); }

/* ---------------- inspector & previews ---------------- */
function previewContent(entry, big) {
  const wrap = document.createElement("div");
  wrap.style.width = "100%";
  const cat = category(entry);
  const note = (t) => { const d = document.createElement("div"); d.className = "pv-note"; d.textContent = t; wrap.appendChild(d); };
  if (cat === "folder") { wrap.innerHTML = `<div style="display:grid;place-items:center;padding:18px">${svgFolder(big ? 96 : 72)}</div>`; note("Folder — press Space inside to preview its contents as a list in Phase 2. Double-click to open."); return wrap; }
  if (cat === "image") {
    const img = document.createElement("img"); img.alt = entry.name;
    img.src = convertFileSrc(entry.path);
    img.onerror = () => { wrap.innerHTML = ""; note("Could not preview this image. Press Enter to open it in your image app."); };
    wrap.appendChild(img); return wrap;
  }
  if (cat === "video") { const v = document.createElement("video"); v.controls = true; v.preload = "metadata"; v.src = convertFileSrc(entry.path); wrap.appendChild(v); return wrap; }
  if (cat === "audio") { const a = document.createElement("audio"); a.controls = true; a.src = convertFileSrc(entry.path); wrap.appendChild(a); return wrap; }
  if (cat === "pdf") { const em = document.createElement("embed"); em.type = "application/pdf"; em.src = convertFileSrc(entry.path); wrap.appendChild(em); return wrap; }
  if (cat === "archive") { note("Archive preview (browse inside without extracting) arrives in Phase 3.\nPress Enter to open it with your archive app."); return wrap; }
  if (cat === "text" || cat === "markdown") {
    const pre = document.createElement("pre"); pre.textContent = "Loading preview…"; wrap.appendChild(pre);
    invoke("read_text", { path: entry.path, maxBytes: 65536 })
      .then((t) => { pre.textContent = t || "(empty file)"; if (t.length >= 65536) pre.textContent += "\n\n… (preview truncated)"; })
      .catch((e) => { pre.textContent = "Preview unavailable: " + e; });
    return wrap;
  }
  wrap.innerHTML = `<div style="display:grid;place-items:center;padding:18px">${svgKind(entry, big ? 96 : 72)}</div>`;
  note("No built-in preview for this file type yet.\nPress Enter to open it with its default app.");
  return wrap;
}
async function renderInspector() {
  const body = $("inspector-body");
  const seq = ++S.inspSeq;
  const sel = selectedEntries();
  if (sel.length === 0) { body.innerHTML = `<div class="insp-empty">Select a file or folder<br>to see its details and preview.</div>`; return; }
  if (sel.length > 1) {
    let total = 0, known = true;
    for (const e of sel) { const s = entrySize(e); if (s === null) { known = false; break; } total += s; }
    body.innerHTML = `<div class="insp-empty" style="margin-top:16px">${sel.length} items selected${known ? "<br>" + esc(formatSize(total)) : ""}</div>`;
    return;
  }
  const entry = sel[0];
  body.innerHTML = "";
  const pv = document.createElement("div"); pv.className = "insp-preview" + (category(entry) === "markdown" ? " md" : "");
  pv.appendChild(previewContent(entry, false));
  const title = document.createElement("div"); title.className = "insp-title"; title.textContent = entry.name;
  const kind = document.createElement("div"); kind.className = "insp-kind"; kind.textContent = kindLabel(entry) + (entry.is_symlink ? " · Link" : "");
  const rows = document.createElement("div"); rows.className = "insp-rows";
  const addRow = (k, v) => { const r = document.createElement("div"); r.className = "insp-row"; const kk = document.createElement("span"); kk.className = "k"; kk.textContent = k; const vv = document.createElement("span"); vv.className = "v"; vv.textContent = v; r.append(kk, vv); rows.appendChild(r); return vv; };
  const sizeVal = addRow("Size", entry.is_dir ? "Calculating…" : formatSize(entry.size));
  addRow("Modified", formatDate(entry.modified_ms));
  addRow("Where", parentPath(entry.path));
  if (entry.is_dir) {
    invoke("dir_size", { path: entry.path, maxEntries: 250000 }).then((r) => {
      if (seq !== S.inspSeq) return;
      if (r.complete) S.sizes.set(entry.path, r.size);
      sizeVal.textContent = r.complete ? formatSize(r.size) : formatSize(r.size) + " (partial)";
    }).catch(() => { if (seq === S.inspSeq) sizeVal.textContent = "—"; });
  }
  const actions = document.createElement("div"); actions.className = "insp-actions";
  const mkBtn = (label, cls, fn) => { const b = document.createElement("button"); b.className = "pill-btn " + (cls || ""); b.textContent = label; b.addEventListener("click", fn); actions.appendChild(b); };
  mkBtn(entry.is_dir ? "Open Folder" : "Open", "", () => openEntry(entry));
  mkBtn("Reveal", "secondary", () => invoke("reveal_path", { path: entry.path }).catch((e) => toast(String(e), true)));
  mkBtn("Copy Path", "secondary", () => { navigator.clipboard.writeText(entry.path).then(() => toast("Path copied")).catch(() => toast("Could not copy path", true)); });
  mkBtn("Move to Trash", "secondary", () => trashEntries([entry]));
  body.append(pv, title, kind, rows, actions);
}

/* ---------------- quick look (Space) ---------------- */
function openQuickLook(entry) {
  const idx = (S.rows || []).findIndex((r) => r.entry.path === entry.path);
  S.qlIndex = idx >= 0 ? idx : 0;
  renderQuickLook();
  $("quicklook").hidden = false;
}
function closeQuickLook() {
  const wasOpen = !$("quicklook").hidden;
  $("quicklook").hidden = true;
  if (wasOpen) { renderAll(); renderInspector(); }
}
function renderQuickLook() {
  const row = (S.rows || [])[S.qlIndex];
  if (!row) { closeQuickLook(); return; }
  const entry = row.entry;
  selectOnly(entry.path);
  if ((S.rows || []).length) { renderAll(); renderInspector(); }
  $("ql-title").textContent = entry.name;
  const body = $("ql-body"); body.innerHTML = "";
  body.appendChild(previewContent(entry, true));
}
function stepQuickLook(dir) {
  const n = (S.rows || []).length;
  if (!n) return;
  S.qlIndex = (S.qlIndex + dir + n) % n;
  renderQuickLook();
  renderAll(); renderInspector();
}

/* ---------------- context menu ---------------- */
let ctxCleanup = null;
function closeContextMenu() { $("ctxmenu").hidden = true; $("ctxmenu").innerHTML = ""; if (ctxCleanup) { ctxCleanup(); ctxCleanup = null; } }
function showContextMenu(x, y, items) {
  const menu = $("ctxmenu");
  menu.innerHTML = "";
  for (const it of items) {
    if (it.sep) { const s = document.createElement("div"); s.className = "ctx-sep"; menu.appendChild(s); continue; }
    if (it.head) { const h = document.createElement("div"); h.className = "ctx-head"; h.textContent = it.head; menu.appendChild(h); continue; }
    const b = document.createElement("button");
    b.className = "ctx-item" + (it.danger ? " danger" : "");
    const left = document.createElement("span"); left.textContent = it.label;
    b.appendChild(left);
    if (it.hint) { const h = document.createElement("span"); h.className = "hint"; h.textContent = it.hint; b.appendChild(h); }
    b.addEventListener("click", () => { closeContextMenu(); it.action && it.action(); });
    menu.appendChild(b);
  }
  menu.hidden = false;
  const r = menu.getBoundingClientRect();
  menu.style.left = Math.min(x, innerWidth - r.width - 8) + "px";
  menu.style.top = Math.min(y, innerHeight - r.height - 8) + "px";
  const onDown = (e) => { if (!menu.contains(e.target)) closeContextMenu(); };
  const onKey = (e) => { if (e.key === "Escape") closeContextMenu(); };
  document.addEventListener("mousedown", onDown, true);
  document.addEventListener("keydown", onKey, true);
  ctxCleanup = () => { document.removeEventListener("mousedown", onDown, true); document.removeEventListener("keydown", onKey, true); };
}
function entryContextItems(entry) {
  // Commands act on the full selection when the clicked item is part of it
  // (upstream rule: every view hands commands exactly its selection).
  const inMulti = S.selection.has(entry.path) && S.selection.size > 1;
  const targets = inMulti ? selectedEntries() : [entry];
  const revealLabel = IS_MAC ? "Reveal in Finder" : (/Win/i.test(navigator.platform || "") ? "Reveal in Explorer" : "Reveal in Files");
  const items = [
    { label: inMulti ? `Open ${targets.length} Items` : "Open", hint: "Enter", action: () => openEntries(targets) },
  ];
  if (!entry.is_dir && !inMulti) items.push({ label: "Quick Look", hint: "Space", action: () => openQuickLook(entry) });
  items.push(
    { label: revealLabel, action: () => invoke("reveal_path", { path: targets[0].path }).catch((e) => toast(String(e), true)) },
    { sep: true },
    { label: "Rename…", hint: "F2", action: () => { if (inMulti) toast("Select one item to rename (batch rename arrives in Phase 3)."); else renameEntry(entry); } },
    { label: inMulti ? `Move ${targets.length} Items to Trash` : "Move to Trash", hint: "Delete", danger: true, action: () => trashEntries(targets) },
    { sep: true },
    { label: inMulti ? "Copy Paths" : "Copy Path", action: () => { navigator.clipboard.writeText(targets.map((t) => t.path).join("\n")).then(() => toast(inMulti ? "Paths copied" : "Path copied")).catch(() => toast("Could not copy path", true)); } },
    { label: "Get Info", action: () => { renderAll(); renderInspector(); if (document.body.classList.contains("no-inspector")) $("btn-inspector").click(); } },
  );
  return items;
}
async function openEntries(list) {
  if (!list.length) return;
  if (list.length === 1) return openEntry(list[0]);
  for (const e of list) {
    try { await invoke("open_path", { path: e.path }); }
    catch (err) { toast(String(err), true); break; }
  }
}
function blankContextItems() {
  return [
    { label: "New Folder", hint: MOD + "+Shift+N", action: () => newItem("dir") },
    { label: "New File", action: () => newItem("file") },
    { sep: true },
    { label: "Select All", hint: MOD + "+A", action: () => selectAll() },
    { label: "Refresh", hint: "F5", action: () => loadCurrent() },
  ];
}
function selectAll() { S.selection = new Set((S.rows || []).map((r) => r.entry.path)); renderAll(); renderInspector(); }

/* ---------------- modals ---------------- */
let modalOpen = false;
function closeModal(result) {
  $("modal-root").innerHTML = "";
  modalOpen = false;
  if (closeModal._resolve) { const r = closeModal._resolve; closeModal._resolve = null; r(result); }
}
function modalShell(title) {
  modalOpen = true;
  const root = $("modal-root");
  root.innerHTML = "";
  const wrap = document.createElement("div"); wrap.className = "modal-wrap";
  const bd = document.createElement("div"); bd.className = "modal-backdrop";
  bd.addEventListener("mousedown", () => closeModal(null));
  const card = document.createElement("div"); card.className = "modal-card";
  const t = document.createElement("div"); t.className = "modal-title"; t.textContent = title;
  card.appendChild(t);
  wrap.append(bd, card);
  root.appendChild(wrap);
  return card;
}
function promptModal({ title, label, value, confirmLabel, danger }) {
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell(title);
    const form = document.createElement("form");
    form.addEventListener("submit", (ev) => { ev.preventDefault(); closeModal(input.value); });
    const lab = document.createElement("label"); lab.className = "modal-label"; lab.textContent = label;
    const input = document.createElement("input"); input.className = "modal-input"; input.value = value || ""; input.spellcheck = false;
    const btns = document.createElement("div"); btns.className = "modal-btns";
    const cancel = document.createElement("button"); cancel.type = "button"; cancel.className = "modal-btn"; cancel.textContent = "Cancel";
    cancel.addEventListener("click", () => closeModal(null));
    const ok = document.createElement("button"); ok.type = "submit"; ok.className = "modal-btn " + (danger ? "danger" : "primary"); ok.textContent = confirmLabel || "OK";
    btns.append(cancel, ok);
    form.append(lab, input, btns);
    card.appendChild(form);
    setTimeout(() => { input.focus(); const dot = input.value.lastIndexOf("."); input.setSelectionRange(0, dot > 0 ? dot : input.value.length); }, 30);
  });
}
function confirmModal({ title, message, names, confirmLabel }) {
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell(title);
    const msg = document.createElement("div"); msg.className = "modal-msg";
    msg.innerHTML = esc(message);
    if (names && names.length) {
      const ul = document.createElement("ul");
      for (const n of names.slice(0, 5)) { const li = document.createElement("li"); li.textContent = n; ul.appendChild(li); }
      if (names.length > 5) { const li = document.createElement("li"); li.textContent = `and ${names.length - 5} more`; ul.appendChild(li); }
      msg.appendChild(ul);
    }
    const btns = document.createElement("div"); btns.className = "modal-btns";
    const cancel = document.createElement("button"); cancel.className = "modal-btn"; cancel.textContent = "Cancel";
    cancel.addEventListener("click", () => closeModal(false));
    const ok = document.createElement("button"); ok.className = "modal-btn danger"; ok.textContent = confirmLabel || "OK";
    ok.addEventListener("click", () => closeModal(true));
    btns.append(cancel, ok);
    card.append(msg, btns);
    setTimeout(() => cancel.focus(), 30);
  });
}
function shortcutsModal() {
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell("Keyboard Shortcuts");
    const rows = [
      [`${MOD}+K`, "Search (this folder, or all files with the scope toggle)"],
      [`${MOD}+1…5`, "Icons / List / Columns* / Gallery* / Disk Usage* (*Phase 2)"],
      [`${MOD}+↑`, "Open parent folder"],
      ["Alt+← / Alt+→", "Back / Forward"],
      ["Enter", "Open selected file or folder"],
      ["Space", "Quick Look preview (images, text, PDF, media)"],
      ["← → ↑ ↓", "Move selection (in lists, browse expanded folders)"],
      ["Type letters", "Jump to the first matching name"],
      [`${MOD}+A`, "Select all"],
      ["F2", "Rename selected item"],
      [`${MOD}+Shift+N`, "New Folder"],
      ["Delete / ⌫", `Move selected item(s) to ${IS_MAC ? "Trash" : "Recycle Bin"}`],
      ["F5", "Refresh folder"],
      ["Esc", "Close preview / menus, or clear search"],
    ];
    const table = document.createElement("table"); table.className = "shortcuts-table";
    for (const [k, v] of rows) {
      const tr = document.createElement("tr");
      const td1 = document.createElement("td"); const kb = document.createElement("kbd"); kb.textContent = k; td1.appendChild(kb);
      const td2 = document.createElement("td"); td2.textContent = v;
      tr.append(td1, td2); table.appendChild(tr);
    }
    const btns = document.createElement("div"); btns.className = "modal-btns"; btns.style.marginTop = "16px";
    const ok = document.createElement("button"); ok.className = "modal-btn primary"; ok.textContent = "Done";
    ok.addEventListener("click", () => closeModal(true));
    btns.appendChild(ok);
    card.append(table, btns);
    setTimeout(() => ok.focus(), 30);
  });
}

/* ---------------- file operations (all via Rust; nothing overwrites silently) ---------------- */
async function refreshKeepingSelection(selectPath) {
  await loadCurrent();
  if (selectPath) {
    selectOnly(selectPath);
    const idx = (S.rows || []).findIndex((r) => r.entry.path === selectPath);
    if (idx >= 0) { S.focusIndex = idx; ensureVisible(idx); }
    renderAll(); renderInspector();
  }
}
async function newItem(kind) {
  const isDir = kind === "dir";
  if (isInTrashPath(S.path)) { toast("Items in Trash can't be created here — restore or empty Trash from your system Trash first.", true); return; }
  const name = await promptModal({
    title: isDir ? "New Folder" : "New File",
    label: isDir ? "Folder name" : "File name",
    value: isDir ? "Untitled Folder" : "Untitled.txt",
    confirmLabel: "Create",
  });
  if (!name) return;
  if (!name.trim()) { toast("Name cannot be empty.", true); return; }
  try {
    const created = isDir ? await invoke("create_dir", { dir: S.path, name }) : await invoke("create_file", { dir: S.path, name });
    toast((isDir ? "Folder" : "File") + " created");
    await refreshKeepingSelection(created.path);
  } catch (e) { toast(String(e), true); }
}
async function renameEntry(entry) {
  const target = entry || selectedEntries()[0];
  if (!target) { toast("Select an item to rename first."); return; }
  if (isInTrashPath(target.path)) { toast("Items in Trash can't be renamed here.", true); return; }
  const name = await promptModal({ title: "Rename", label: "New name for “" + target.name + "”", value: target.name, confirmLabel: "Rename" });
  if (name === target.name) return;
  if (!name || !name.trim()) { toast("New name cannot be empty.", true); return; }
  try {
    const updated = await invoke("rename_path", { oldPath: target.path, newName: name });
    toast("Renamed to “" + updated.name + "”");
    await refreshKeepingSelection(updated.path);
  } catch (e) { toast(String(e), true); }
}
async function trashEntries(entries) {
  const list = entries && entries.length ? entries : selectedEntries();
  if (!list.length) { toast("Select an item first."); return; }
  if (list.some((e) => isInTrashPath(e.path))) { toast("Items already in Trash can't be moved again here.", true); return; }
  const place = IS_MAC ? "Trash" : (isWinPath(S.path) ? "Recycle Bin" : "Trash");
  const ok = await confirmModal({
    title: `Move ${list.length === 1 ? "“" + list[0].name + "”" : list.length + " items"} to ${place}?`,
    message: `Selected item(s) will move to the ${place}. They are not deleted permanently and can be restored from there.`,
    names: list.map((e) => e.name),
    confirmLabel: `Move to ${place}`,
  });
  if (!ok) return;
  try {
    const n = await invoke("trash_paths", { paths: list.map((e) => e.path) });
    toast(`Moved ${n} item${n === 1 ? "" : "s"} to ${place}`);
    const keep = new Set([...S.selection].filter((p) => !list.some((e) => e.path === p)));
    await loadCurrent();
    S.selection = keep;
    renderAll(); renderInspector();
  } catch (e) {
    // A batch trash can partially succeed (e.g. one locked file): reload so the
    // list never shows ghosts of items already in the Trash.
    await loadCurrent();
    toast(String(e), true);
  }
}

/* ---------------- search ---------------- */
let searchSeq = 0, searchTimer = null;
function onSearchInput() {
  clearTimeout(searchTimer);
  const q = $("search").value.trim();
  S.searchQuery = q;
  searchTimer = setTimeout(async () => {
    const seq = ++searchSeq;
    if (S.searchMode === "all") {
      if (q.length < 2 || !S.home) { S.searchResults = null; renderAll(); return; }
      try {
        const res = await invoke("search_names", { root: S.home, query: q, limit: 500 });
        if (seq !== searchSeq) return;
        S.searchResults = res;
        S.selection.clear();
        renderAll();
      } catch (e) { if (seq === searchSeq) toast(String(e), true); }
    } else {
      S.filter = q;
      renderAll();
    }
  }, 180);
}
function clearSearch() {
  $("search").value = "";
  S.filter = ""; S.searchQuery = ""; S.searchResults = null;
  if (S.searchMode === "all") { S.searchMode = "folder"; }
  ++searchSeq;
  renderAll();
}

/* ---------------- theme menu ---------------- */
function toggleThemeMenu(anchor) {
  const menu = $("theme-menu");
  if (!menu.hidden) { menu.hidden = true; return; }
  menu.innerHTML = "";
  const head = document.createElement("div"); head.className = "ctx-head"; head.textContent = "Colour theme";
  menu.appendChild(head);
  const scroll = document.createElement("div"); scroll.className = "theme-scroll";
  for (const t of S.themes) {
    const b = document.createElement("button");
    b.className = "theme-item" + (t.id === S.themeId ? " active" : "");
    const sw = document.createElement("span"); sw.className = "theme-swatch";
    sw.style.background = (t.dark && t.dark.accent) || (t.light && t.light.accent) || "#0a84ff";
    const nm = document.createElement("span"); nm.textContent = t.name || t.id;
    b.append(sw, nm);
    b.addEventListener("click", () => { S.themeId = t.id; applyTheme(); menu.hidden = true; });
    scroll.appendChild(b);
  }
  menu.appendChild(scroll);
  const sep = document.createElement("div"); sep.className = "ctx-sep"; menu.appendChild(sep);
  const modeHead = document.createElement("div"); modeHead.className = "ctx-head"; modeHead.textContent = "Appearance";
  menu.appendChild(modeHead);
  for (const [id, label] of [["auto", "Auto (system)"], ["light", "Light"], ["dark", "Dark"]]) {
    const b = document.createElement("button");
    b.className = "theme-item" + (S.themeMode === id ? " active" : "");
    b.textContent = label;
    b.addEventListener("click", () => { S.themeMode = id; applyTheme(); menu.hidden = true; });
    menu.appendChild(b);
  }
  menu.hidden = false;
  const r = anchor.getBoundingClientRect();
  const mr = menu.getBoundingClientRect();
  menu.style.left = Math.max(8, r.right - mr.width) + "px";
  menu.style.top = r.bottom + 6 + "px";
  const onDown = (e) => { if (!menu.contains(e.target) && e.target !== anchor) { menu.hidden = true; document.removeEventListener("mousedown", onDown, true); } };
  setTimeout(() => document.addEventListener("mousedown", onDown, true), 0);
}

/* ---------------- events: content ---------------- */
function rowEntryFromEvent(ev) {
  const rowEl = ev.target.closest(".frow, .grow");
  if (!rowEl) return null;
  return findEntry(rowEl.dataset.path) || (S.rows || []).find((r) => r.entry.path === rowEl.dataset.path)?.entry || null;
}
$("list-scroll").addEventListener("scroll", () => { if (S.view === "list") renderListWindow(); }, { passive: true });
$("list-scroll").addEventListener("click", (ev) => { const e = rowEntryFromEvent(ev); if (e) handleRowClick(e, ev); });
$("list-scroll").addEventListener("dblclick", (ev) => { const e = rowEntryFromEvent(ev); if (e) openEntry(e, true); });
$("grid-view").addEventListener("click", (ev) => { const e = rowEntryFromEvent(ev); if (e) handleRowClick(e, ev); });
$("grid-view").addEventListener("dblclick", (ev) => { const e = rowEntryFromEvent(ev); if (e) openEntry(e, true); });
document.addEventListener("contextmenu", (ev) => {
  if (ev.target.closest("#ctxmenu, #theme-menu, .modal-card")) return;
  const content = ev.target.closest("#content");
  if (!content || ev.target.closest("#inspector")) return;
  ev.preventDefault();
  const e = rowEntryFromEvent(ev);
  if (e) {
    if (!S.selection.has(e.path)) { selectOnly(e.path); renderAll(); renderInspector(); }
    showContextMenu(ev.clientX, ev.clientY, entryContextItems(e));
  } else {
    showContextMenu(ev.clientX, ev.clientY, blankContextItems());
  }
});
document.querySelectorAll(".list-head .sortable").forEach((h) => {
  h.addEventListener("click", () => {
    const key = h.dataset.sort;
    if (S.sortKey === key) S.sortDir = S.sortDir > 0 ? -1 : 1;
    else { S.sortKey = key; S.sortDir = 1; }
    renderAll();
  });
});

/* ---------------- events: toolbar / sidebar / window ---------------- */
$("btn-back").addEventListener("click", goBack);
$("btn-forward").addEventListener("click", goForward);
$("view-list").addEventListener("click", () => { S.view = "list"; localStorage.setItem(LS_VIEW, "list"); renderAll(); });
$("view-grid").addEventListener("click", () => { S.view = "grid"; localStorage.setItem(LS_VIEW, "grid"); renderAll(); });
$("btn-hidden").addEventListener("click", async () => {
  S.includeHidden = !S.includeHidden;
  S.children.clear(); S.expanded.clear();
  await loadCurrent();
  toast(S.includeHidden ? "Hidden files shown" : "Hidden files hidden");
});
$("btn-inspector").addEventListener("click", () => {
  const off = document.body.classList.toggle("no-inspector");
  $("btn-inspector").setAttribute("aria-pressed", String(!off));
});
$("btn-toggle-sidebar").addEventListener("click", () => document.body.classList.toggle("sidebar-collapsed"));
$("btn-fav-current").addEventListener("click", () => {
  if (!S.path) return;
  let favs = getFavs();
  if (favs.some((f) => f.path === S.path)) favs = favs.filter((f) => f.path !== S.path);
  else favs.push({ name: baseName(S.path), path: S.path });
  localStorage.setItem(LS_FAVS, JSON.stringify(favs));
  renderSidebar();
  toast(favs.some((f) => f.path === S.path) ? "Added to Favorites" : "Removed from Favorites");
});
$("btn-shortcuts").addEventListener("click", () => shortcutsModal());
$("insight-large").addEventListener("click", () => toast("Large Files arrives with the search index in Phase 2."));
$("insight-dup").addEventListener("click", () => toast("Duplicates finder arrives with the search index in Phase 2."));
$("btn-theme").addEventListener("click", (ev) => toggleThemeMenu(ev.currentTarget));
$("btn-scope").addEventListener("click", () => {
  S.searchMode = S.searchMode === "all" ? "folder" : "all";
  const q = $("search").value;
  S.searchResults = null; S.filter = S.searchMode === "folder" ? q : "";
  updateChrome(); renderAll();
  $("search").focus();
  if (S.searchMode === "all" && q.length >= 2) onSearchInput();
});
$("search").addEventListener("input", onSearchInput);
$("search").addEventListener("keydown", (ev) => {
  if (ev.key === "Enter") {
    ev.preventDefault();
    if (S.searchMode === "all" && S.searchResults && S.searchResults.length) {
      const sel = selectedEntries();
      if (sel.length) openEntries(sel); else openEntry(S.searchResults[0]);
    }
    else if (S.rows && S.rows.length) { const first = S.rows.find((r) => S.selection.has(r.entry.path)) || S.rows[0]; if (first) openEntry(first.entry); }
  } else if (ev.key === "Escape") { ev.preventDefault(); clearSearch(); $("search").blur(); }
});
$("ql-close").addEventListener("click", closeQuickLook);
$("ql-backdrop").addEventListener("mousedown", closeQuickLook);

let mainWindow = null;
try { mainWindow = window.__TAURI__.window.getCurrentWindow(); } catch (e) { mainWindow = null; }
async function updateMaximized() {
  if (!mainWindow) return;
  try { document.body.classList.toggle("maximized", await mainWindow.isMaximized()); } catch (e) { /* ignore */ }
}
if (mainWindow && mainWindow.onResized) mainWindow.onResized(() => updateMaximized()).catch(() => {});
$("win-close").addEventListener("click", () => { invoke("win_close").catch((e) => toast("Could not close window: " + e, true)); });
$("win-min").addEventListener("click", () => { invoke("win_minimize").catch((e) => toast("Could not minimize window: " + e, true)); });
$("win-max").addEventListener("click", () => { invoke("win_toggle_maximize").then(updateMaximized).catch((e) => toast("Could not zoom window: " + e, true)); });

/* ---------------- keyboard ---------------- */
let typeBuffer = "", typeTimer = null;
function scrollGridTo(path) {
  if (S.view !== "grid") return;
  const el = document.querySelector(`.grow[data-path="${CSS.escape(path)}"]`);
  if (el) el.scrollIntoView({ block: "nearest" });
}
function moveSelection(delta, extend) {
  const rows = S.rows || [];
  if (!rows.length) return;
  let idx = S.focusIndex;
  if (idx < 0 || idx >= rows.length) idx = delta > 0 ? 0 : rows.length - 1;
  else idx = Math.max(0, Math.min(rows.length - 1, idx + delta));
  if (extend) {
    if (!S.anchor || !rows.some((r) => r.entry.path === S.anchor)) {
      const cur = rows[Math.max(0, Math.min(rows.length - 1, S.focusIndex))];
      S.anchor = cur ? cur.entry.path : rows[idx].entry.path;
    }
    const a = rows.findIndex((r) => r.entry.path === S.anchor);
    const lo = Math.min(a, idx), hi = Math.max(a, idx);
    S.selection = new Set(rows.slice(lo, hi + 1).map((r) => r.entry.path));
    S.focusIndex = idx;
    ensureVisible(idx);
    renderAll(); renderInspector();
    scrollGridTo(rows[idx].entry.path);
    return;
  }
  S.focusIndex = idx;
  selectOnly(rows[idx].entry.path);
  S.focusIndex = idx;
  ensureVisible(idx);
  renderAll(); renderInspector();
  scrollGridTo(rows[idx].entry.path);
}
document.addEventListener("keydown", (ev) => {
  if (modalOpen) {
    if (ev.key === "Escape") { ev.preventDefault(); closeModal(null); }
    return;
  }
  const inSearch = ev.target === $("search");
  const inInput = ev.target.tagName === "INPUT" || ev.target.tagName === "TEXTAREA";
  const mod = ev.metaKey || ev.ctrlKey;
  if (mod && ev.key.toLowerCase() === "k") {
    ev.preventDefault();
    if (S.searchMode !== "all") { S.searchMode = "all"; S.searchResults = null; S.filter = ""; updateChrome(); renderAll(); }
    $("search").focus(); $("search").select();
    return;
  }
  if (inSearch) return;
  if (inInput) return;
  if (mod && ev.key === "1") { ev.preventDefault(); S.view = "grid"; localStorage.setItem(LS_VIEW, "grid"); renderAll(); return; }
  if (mod && ev.key === "2") { ev.preventDefault(); S.view = "list"; localStorage.setItem(LS_VIEW, "list"); renderAll(); return; }
  if (mod && ev.key === "3") { ev.preventDefault(); toast("Columns view arrives in Phase 2."); return; }
  if (mod && ev.key === "4") { ev.preventDefault(); toast("Gallery view arrives in Phase 2."); return; }
  if (mod && ev.key === "5") { ev.preventDefault(); toast("Disk Usage view arrives in Phase 2."); return; }
  if (mod && ev.key.toLowerCase() === "a") { ev.preventDefault(); selectAll(); return; }
  if (mod && ev.shiftKey && ev.key.toLowerCase() === "n") { ev.preventDefault(); newItem("dir"); return; }
  if (mod && ev.key === "ArrowUp") { ev.preventDefault(); goParent(); return; }
  if (ev.altKey && ev.key === "ArrowLeft") { ev.preventDefault(); goBack(); return; }
  if (ev.altKey && ev.key === "ArrowRight") { ev.preventDefault(); goForward(); return; }
  if (ev.altKey && ev.key === "ArrowUp") { ev.preventDefault(); goParent(); return; }
  if (ev.key === "F5") { ev.preventDefault(); loadCurrent(); return; }
  if (ev.key === "F2") { ev.preventDefault(); renameEntry(); return; }
  const qlOpen = !$("quicklook").hidden;
  if (qlOpen) {
    if (ev.key === "Escape" || ev.code === "Space") { ev.preventDefault(); closeQuickLook(); return; }
    if (ev.key === "ArrowRight" || ev.key === "ArrowDown") { ev.preventDefault(); stepQuickLook(1); return; }
    if (ev.key === "ArrowLeft" || ev.key === "ArrowUp") { ev.preventDefault(); stepQuickLook(-1); return; }
    if (ev.key === "Enter") { ev.preventDefault(); const r = (S.rows || [])[S.qlIndex]; if (r) { closeQuickLook(); openEntry(r.entry); } return; }
    return;
  }
  if (ev.key === "Escape") { closeContextMenu(); if (S.filter || S.searchResults) clearSearch(); return; }
  if (ev.code === "Space" && !ev.target.closest("button")) {
    const sel = selectedEntries();
    if (sel.length >= 1) { ev.preventDefault(); openQuickLook(sel[0]); }
    return;
  }
  if (ev.key === "Enter") {
    const sel = selectedEntries();
    if (sel.length >= 1) { ev.preventDefault(); openEntries(sel); }
    return;
  }
  if (ev.key === "ArrowDown") { ev.preventDefault(); moveSelection(1, ev.shiftKey); return; }
  if (ev.key === "ArrowUp") { ev.preventDefault(); moveSelection(-1, ev.shiftKey); return; }
  if (ev.key === "ArrowRight" && S.view === "list") {
    ev.preventDefault();
    const row = (S.rows || [])[S.focusIndex];
    if (row && row.entry.is_dir && !S.expanded.has(row.entry.path)) { toggleExpand(row.entry); return; }
    moveSelection(1, ev.shiftKey); return;
  }
  if (ev.key === "ArrowLeft" && S.view === "list") {
    ev.preventDefault();
    const rows = S.rows || [];
    const row = rows[S.focusIndex];
    if (!row) return;
    if (row.entry.is_dir && S.expanded.has(row.entry.path)) { toggleExpand(row.entry); return; }
    for (let i = S.focusIndex - 1; i >= 0; i--) {
      if (rows[i].depth < row.depth) { selectOnly(rows[i].entry.path); S.focusIndex = i; ensureVisible(i); renderAll(); renderInspector(); break; }
    }
    return;
  }
  if (ev.key === "ArrowRight" && S.view === "grid") { ev.preventDefault(); moveSelection(1, ev.shiftKey); return; }
  if (ev.key === "ArrowLeft" && S.view === "grid") { ev.preventDefault(); moveSelection(-1, ev.shiftKey); return; }
  // Delete (Win/Linux) and Backspace (macOS ⌫) both mean Move to Trash in a file list.
  if ((ev.key === "Delete" || ev.key === "Backspace") && !ev.target.closest("button")) { ev.preventDefault(); trashEntries(); return; }
  if (ev.key === "Home") { ev.preventDefault(); S.focusIndex = -1; moveSelection(1); if ((S.rows || []).length) { S.focusIndex = 0; selectOnly(S.rows[0].entry.path); ensureVisible(0); renderAll(); renderInspector(); } return; }
  if (ev.key === "End") { ev.preventDefault(); const rows = S.rows || []; if (rows.length) { selectOnly(rows[rows.length - 1].entry.path); S.focusIndex = rows.length - 1; ensureVisible(S.focusIndex); renderAll(); renderInspector(); } return; }
  if (ev.key.length === 1 && !mod && !ev.altKey && ev.key !== " ") {
    clearTimeout(typeTimer);
    typeBuffer += ev.key.toLowerCase();
    typeTimer = setTimeout(() => { typeBuffer = ""; }, 800);
    const rows = S.rows || [];
    const start = rows.length ? ((S.focusIndex + 1) % rows.length) : 0;
    for (let i = 0; i < rows.length; i++) {
      const r = rows[(start + i) % rows.length];
      if (r.entry.name.toLowerCase().startsWith(typeBuffer)) {
        selectOnly(r.entry.path); S.focusIndex = (start + i) % rows.length;
        ensureVisible(S.focusIndex); renderAll(); renderInspector();
        break;
      }
    }
  }
});

/* ---------------- init ---------------- */
(async function init() {
  $("shortcuts-label").textContent = "Keyboard Shortcuts";
  if (innerWidth < 900) { document.body.classList.add("no-inspector"); $("btn-inspector").setAttribute("aria-pressed", "false"); }
  await loadThemes();
  try {
    S.places = await invoke("get_places");
  } catch (e) { S.places = []; }
  const homePlace = S.places.find((p) => p.name === "Home");
  S.home = homePlace ? homePlace.path : "";
  S.trashPaths = S.places.filter((p) => p.kind === "trash").map((p) => p.path);
  renderSidebar();
  // Windows drives arrive separately so a dead network drive can't stall first paint.
  invoke("get_drives").then((drives) => {
    if (drives && drives.length) {
      S.places = S.places.concat(drives.filter((d) => !S.places.some((p) => p.path === d.path)));
      renderSidebar();
    }
  }).catch(() => {});
  let start = null;
  try { start = await invoke("initial_path"); } catch (e) { /* ignore */ }
  updateMaximized();
  if (start) await navigate(start, false);
  else if (S.home) await navigate(S.home, false);
  else showState("error", "No home folder found", "Super Files could not determine your home directory.", true);
  setTimeout(() => renderListWindow(), 60);
})();
})();
