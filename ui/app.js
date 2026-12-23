/* Super Files by Don PELY — renderer.
   One UI for Windows, macOS and Linux. All filesystem work goes to the Rust
   backend (src-tauri) through Tauri commands; this file only draws and reacts. */
(() => {
"use strict";

const core = window.__TAURI__ && window.__TAURI__.core;
const $ = (id) => document.getElementById(id);
if (!core || !core.invoke) {
  document.body.innerHTML =
    '<div style="font-family:sans-serif;padding:40px;text-align:center">' +
    "<h2>Super Files by Don PELY</h2><p>This page is the app window. Run it with <b>npm run dev</b> (Tauri) — opening the file directly in a browser has no Rust backend to talk to.</p></div>";
  return;
}
const invoke = (cmd, args) => core.invoke(cmd, args || {});
const convertFileSrc = (p) => core.convertFileSrc(p);

const IS_MAC = /Mac|iPhone|iPad/i.test(navigator.platform || "");
const MOD = IS_MAC ? "⌘" : "Ctrl";
const ROW_H = 26;
const LS_VIEW = "sf-view", LS_THEME = "sf-theme", LS_FAVS = "sf-favs", LS_RECENTS = "sf-recents", LS_DENSITY = "sf-density", LS_ICON = "sf-icon-size", LS_TEXT = "sf-text-size", LS_ALTERNATE = "sf-alternate-rows", LS_EXT = "sf-name-extensions", LS_FOLDER = "sf-folder-settings";
// Upstream view modes (raw values): list0 grid1 columns2 treemap3 gallery4.
const VIEW_IDX = { icons: 1, list: 0, columns: 2, gallery: 4, disk: 3 };
const IDX_VIEW = ["list", "icons", "columns", "disk", "gallery"];
const VIEW_KEYS = ["icons", "list", "columns", "gallery", "disk"];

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
  density: 1, iconSize: 72, textSize: 13,
  alternateRows: false, showExtensions: true,
  columns: [], activeCol: 0, colSel: new Map(),
  galleryIdx: 0, gallerySeq: 0,
  diskSeq: 0, diskData: null, diskState: null,
  paletteOpen: false, paletteIdx: 0, paletteItems: [],
  leadPath: null,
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
function splitPath(rawP) {
  let p = String(rawP);
  if (p.startsWith("\\\\?\\UNC\\")) p = "\\\\" + p.slice(8);
  else if (p.startsWith("\\\\?\\") || p.startsWith("\\\\.\\")) p = p.slice(4);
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
function initPrefsLoad() {
  const gi = (k, d) => { const v = parseInt(localStorage.getItem(k) || "", 10); return Number.isFinite(v) ? v : d; };
  S.density = Math.min(2, Math.max(0, gi(LS_DENSITY, 1)));
  S.iconSize = Math.min(256, Math.max(32, gi(LS_ICON, 72)));
  S.textSize = Math.min(20, Math.max(11, gi(LS_TEXT, 13)));
  S.alternateRows = localStorage.getItem(LS_ALTERNATE) === "1";
  S.showExtensions = localStorage.getItem(LS_EXT) !== "0";
  const fv = localStorage.getItem(LS_VIEW);
  if (fv && VIEW_KEYS.includes(fv)) S.view = fv;
  else if (fv === "grid" || fv === "list") S.view = fv === "grid" ? "icons" : "list";
}
function rowHeight() { return [22, 26, 32][S.density] + Math.ceil(S.textSize - 13); }
function paneFiles() {
  if (S.view === "columns") {
    const col = S.columns[S.activeCol];
    return col ? col.entries : [];
  }
  return baseEntries();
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
const _folderGradId = (() => { let n = 0; return () => "fg" + (++n); })();
function svgFolder(size) {
  // macOS folder: back tab + body, blue gradient (upstream screenshots).
  const gid = _folderGradId();
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><defs><linearGradient id="${gid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#7cc4fc"/><stop offset="1" stop-color="#3a9bf0"/></linearGradient></defs><path d="M2.6 6.3A1.6 1.6 0 0 1 4.2 4.7h3.9c.5 0 1 .2 1.4.6l1.6 1.8h8.3a1.6 1.6 0 0 1 1.6 1.7v1H2.6Z" fill="url(#${gid})"/><path d="M2.6 9.4a1.6 1.6 0 0 1 1.6-1.5h15.6a1.6 1.6 0 0 1 1.6 1.9l-1.1 7.4A1.6 1.6 0 0 1 18.7 18.6H5.3a1.6 1.6 0 0 1-1.6-1.9Z" fill="url(#${gid})"/></svg>`;
}
function svgDoc(size, band) {
  // Minimal page outline like the upstream generic-document glyph (no text lines).
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><path d="M6.8 3h6.9l4.1 4.3V20a1.4 1.4 0 0 1-1.4 1.4H6.8A1.4 1.4 0 0 1 5.4 20V4.4A1.4 1.4 0 0 1 6.8 3Z" fill="#ffffff" stroke="#aeb6c2" stroke-width="0.9"/><path d="M13.7 3v4.3h4.1" fill="none" stroke="#aeb6c2" stroke-width="0.9"/><rect x="7.4" y="10.6" width="9.2" height="2.3" rx="1.1" fill="${band}"/></svg>`;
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
  syncActiveTabPath();
  if (S.view === "columns") {
    S.columns = [{ path, entries, width: 230 }];
    S.activeCol = 0;
    if (!S.colSel.has(0)) S.colSel.set(0, new Set());
  }
  if (S.view === "disk") startDisk();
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
  const prevPath = S.path;
  if (prevPath && prevPath !== path) saveFolderPrefs();
  S.path = path;
  applyFolderPrefs();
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
  for (const id of ["list-view", "grid-view", "columns-view", "gallery-view", "disk-view"]) { const el = $(id); if (el) el.hidden = true; }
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
function hideState() { $("state-view").hidden = true; renderAll(); }

/* ---------------- rendering: list (virtualised) ---------------- */
const ALL_VIEWS = ["list-view", "grid-view", "columns-view", "gallery-view", "disk-view", "state-view"];
const VIEW_EL = { list: "list-view", icons: "grid-view", columns: "columns-view", gallery: "gallery-view", disk: "disk-view" };
function folderKey(p) {
  try { return "folder:" + btoa(unescape(encodeURIComponent(p))); }
  catch (e) { return "folder:" + p; }
}
function readFolderSettings() {
  try { return JSON.parse(localStorage.getItem(LS_FOLDER) || "{}"); } catch (e) { return {}; }
}
function writeFolderSettings(all) {
  try { localStorage.setItem(LS_FOLDER, JSON.stringify(all)); } catch (e) { /* storage full/unavailable: settings just don't persist */ }
}
function applyFolderPrefs() {
  const rec = readFolderSettings()[folderKey(S.path)];
  if (rec && VIEW_KEYS.includes(rec.mode)) S.view = rec.mode;
  if (rec && rec.sort && ["name", "date", "size", "kind"].includes(rec.sort)) S.sortKey = rec.sort;
  if (rec) S.sortDir = rec.ascending === false ? -1 : 1;
}
function saveFolderPrefs() {
  if (!S.path || S.searchMode === "all" || S.searchResults) return;
  const all = readFolderSettings();
  const k = folderKey(S.path);
  const rec = { mode: VIEW_KEYS.includes(S.view) ? S.view : "list", sort: S.sortKey, ascending: S.sortDir > 0, iconSize: S.iconSize };
  if (JSON.stringify(all[k]) === JSON.stringify(rec)) return;
  all[k] = rec;
  writeFolderSettings(all);
}
async function setView(mode, recordPref) {
  S.view = VIEW_KEYS.includes(mode) ? mode : "list";
  localStorage.setItem(LS_VIEW, S.view);
  if (recordPref !== false) saveFolderPrefs();
  if (S.view === "columns") await initColumns();
  if (S.view === "gallery") { S.galleryIdx = Math.max(0, (S.rows || []).findIndex((r) => S.selection.has(r.entry.path))); }
  if (S.view === "disk") startDisk();
  renderAll();
}
function kindGroup(e) {
  if (e.is_dir) return "Folders";
  const c = category(e);
  if (c === "image") return "Images";
  if (c === "video") return "Video";
  if (c === "audio") return "Audio";
  if (c === "archive") return "Archives";
  if (c === "pdf") return "PDFs";
  if (c === "text" || c === "markdown") return "Documents";
  const x = extOf(e);
  if (["swift","js","ts","jsx","tsx","py","rs","go","java","c","h","cpp","hpp","cs","rb","php","sh","json","yml","yaml","toml"].includes(x)) return "Code";
  if (["app","exe","dmg","pkg"].includes(x)) return "Apps";
  return "Other";
}
function renderAll() {
  S.rows = visibleRows();
  const stateShown = $("state-view") ? !$("state-view").hidden : false;
  for (const id of ALL_VIEWS) {
    const el = $(id);
    if (!el) continue;
    if (id === "state-view") continue;
    el.hidden = stateShown ? true : (VIEW_EL[S.view] !== id);
  }
  if (!stateShown) {
    if (S.view === "list") {
      const h = rowHeight();
      $("list-spacer").style.height = S.rows.length * h + "px";
      renderListWindow();
    }
    try {
      if (S.view === "icons") renderGrid();
      if (S.view === "columns") renderColumns();
      if (S.view === "gallery") renderGallery();
      if (S.view === "disk") renderDisk();
    } catch (e) {
      // A new-view render error must never blank the whole window behind the list.
      console.error("view render failed", e);
      toast("View failed to render: " + e, true);
      S.view = "list";
    }
  }
  updateChrome();
  renderStatus();
  renderSidebarActive();
  document.querySelectorAll("[data-sort-arrow]").forEach((el) => {
    el.textContent = el.dataset.sortArrow === S.sortKey ? (S.sortDir > 0 ? "⌃" : "⌄") : "";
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
  div.style.top = i * rowHeight() + "px";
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
  const nm = document.createElement("span"); nm.className = "fname"; nm.textContent = displayName(entry);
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
function displayName(e) {
  if (S.showExtensions || e.is_dir) return e.name;
  const x = (e.extension || "").toLowerCase();
  if (!x || e.name.toLowerCase().endsWith("." + x) === false) return e.name;
  return e.name.slice(0, e.name.length - x.length - 1) || e.name;
}
function renderListWindow() {
  const sc = $("list-scroll"), spacer = $("list-spacer");
  const rh = rowHeight();
  const st = sc.scrollTop, h = sc.clientHeight || 600;
  const start = Math.max(0, Math.floor(st / rh) - 5);
  const end = Math.min(S.rows.length, Math.ceil((st + h) / rh) + 5);
  spacer.replaceChildren();
  const frag = document.createDocumentFragment();
  for (let i = start; i < end; i++) frag.appendChild(buildListRow(S.rows[i], i));
  spacer.appendChild(frag);
}
function renderGrid() {
  const grid = $("grid-view");
  grid.innerHTML = "";
  const items = baseEntries();
  const iconPx = Math.max(32, S.iconSize);
  const pad = Math.round(Math.min(10, Math.max(3, iconPx * 0.07)));
  const box = iconPx + 2 * pad;
  const labelW = Math.max(iconPx + 34, Math.round(94 * Math.max(1, S.textSize / 16)));
  const minCell = labelW + 16;
  const inner = document.createElement("div"); inner.className = "grid-inner";
  inner.style.gridTemplateColumns = `repeat(auto-fill, minmax(${minCell}px, 1fr))`;
  const cap = 1500;
  for (const entry of items.slice(0, cap)) {
    const tile = document.createElement("div");
    tile.className = "grow" + (S.selection.has(entry.path) ? " selected" : "");
    tile.dataset.path = entry.path;
    const ic = document.createElement("div"); ic.className = "gicon";
    ic.style.width = box + "px"; ic.style.height = box + "px";
    if (category(entry) === "image") {
      const img = document.createElement("img"); img.alt = ""; img.loading = "lazy"; img.draggable = false;
      img.style.width = iconPx + "px"; img.style.height = iconPx + "px"; img.style.objectFit = "contain";
      img.src = convertFileSrc(entry.path);
      img.onerror = () => { ic.innerHTML = svgKind(entry, iconPx); };
      ic.appendChild(img);
    } else ic.innerHTML = svgKind(entry, iconPx);
    const nm = document.createElement("div"); nm.className = "gname"; nm.textContent = displayName(entry); nm.title = entry.name;
    const det = document.createElement("div"); det.className = "gdetail";
    if (entry.is_dir) det.textContent = entry.child_count != null ? entry.child_count + (entry.child_count === 1 ? " item" : " items") : (S.sizes.has(entry.path) && S.sizes.get(entry.path) !== null ? formatSize(S.sizes.get(entry.path)) : "Folder");
    else if (entry.width && entry.height) det.textContent = `${entry.width} × ${entry.height}`;
    else det.textContent = formatSize(entry.size);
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
async function initColumns() {
  if (!S.entries.length) return;
  S.columns = [{ path: S.path, entries: S.entries, width: 230 }];
  S.activeCol = 0;
  S.colSel = new Map();
  const first = S.entries.find((e) => e.is_dir) || S.entries[0];
  if (first) {
    S.colSel.set(0, new Set([first.path]));
    S.selection = new Set([first.path]);
    if (first.is_dir && !first.is_symlink) {
      try {
        const kids = await invoke("list_dir", { path: first.path, includeHidden: S.includeHidden });
        if (S.view === "columns") S.columns.push({ path: first.path, entries: kids, width: 230 });
      } catch (e) { /* preview pane covers it */ }
    }
  }
}
function renderColumns() {
  const scroller = $("columns-scroll");
  if (!scroller) return;
  const rh = [20, 24, 30][S.density] + Math.ceil(S.textSize - 13);
  scroller.innerHTML = "";
  S.columns.forEach((col, ci) => {
    const pane = document.createElement("div");
    pane.className = "colpane" + (ci === S.activeCol ? " active" : "");
    pane.dataset.col = String(ci);
    pane.style.width = (col.width || 230) + "px";
    const head = document.createElement("div"); head.className = "col-head";
    head.textContent = ci === 0 ? baseName(S.path) : baseName(col.path);
    const body = document.createElement("div"); body.className = "col-body";
    body.style.fontSize = S.textSize + "px";
    const sel = S.colSel.get(ci) || new Set();
    const isActive = ci === S.activeCol;
    for (const entry of col.entries) {
      const row = document.createElement("div");
      row.className = "colrow" + (sel.has(entry.path) && isActive ? " selected" : sel.has(entry.path) ? " selected" : "");
      row.style.height = rh + "px";
      row.dataset.path = entry.path; row.dataset.col = String(ci);
      const ic = document.createElement("span"); ic.className = "cicon";
      if (category(entry) === "image") {
        const img = document.createElement("img"); img.alt = ""; img.loading = "lazy"; img.draggable = false;
        img.style.width = "16px"; img.style.height = "16px"; img.style.objectFit = "cover"; img.style.borderRadius = "3px";
        img.src = convertFileSrc(entry.path);
        img.onerror = () => { ic.innerHTML = svgKind(entry, 16); };
        ic.appendChild(img);
      } else ic.innerHTML = svgKind(entry, 16);
      const nm = document.createElement("span"); nm.className = "fname"; nm.textContent = displayName(entry); nm.title = entry.name;
      row.append(ic, nm);
      if (entry.is_dir) { const ch = document.createElement("span"); ch.className = "chev"; ch.textContent = "›"; row.appendChild(ch); }
      body.appendChild(row);
    }
    pane.append(head, body);
    scroller.appendChild(pane);
    if (ci < S.columns.length - 1) {
      const div = document.createElement("div"); div.className = "col-div"; div.dataset.col = String(ci);
      scroller.appendChild(div);
    }
  });
  const selEntry = currentColumnEntry();
  const preview = $("col-preview");
  if (selEntry && !selEntry.is_dir) {
    preview.hidden = false;
    preview.innerHTML = "";
    const pv = document.createElement("div"); pv.className = "insp-preview";
    pv.appendChild(previewContent(selEntry, false));
    const t = document.createElement("div"); t.className = "insp-title"; t.style.textAlign = "center"; t.textContent = selEntry.name;
    const sub = document.createElement("div"); sub.className = "insp-kind"; sub.style.textAlign = "center";
    sub.textContent = kindLabel(selEntry) + (selEntry.size != null ? " · " + formatSize(selEntry.size) : "");
    const rows = document.createElement("div"); rows.className = "insp-rows";
    const add = (k, v) => { const r = document.createElement("div"); r.className = "insp-row"; const a = document.createElement("span"); a.className = "k"; a.textContent = k; const b = document.createElement("span"); b.className = "v"; b.textContent = v; r.append(a, b); rows.appendChild(r); };
    if (selEntry.created_ms) add("Created", formatDate(selEntry.created_ms));
    add("Modified", formatDate(selEntry.modified_ms));
    if (selEntry.width) add("Dimensions", `${selEntry.width} × ${selEntry.height}`);
    preview.append(pv, t, sub, rows);
  } else if (selEntry && selEntry.is_dir) {
    preview.hidden = false;
    preview.innerHTML = `<div class="insp-empty">Folder<br>${esc(selEntry.name)}<br><span style="font-size:12px">${esc(selEntry.child_count != null ? selEntry.child_count + " items" : "")}</span></div>`;
  } else {
    preview.hidden = true;
    preview.innerHTML = "";
  }
  requestAnimationFrame(() => { scroller.scrollLeft = scroller.scrollWidth; });
}
function currentColumnEntry() {
  const col = S.columns[S.activeCol];
  if (!col) return null;
  const sel = S.colSel.get(S.activeCol);
  if (!sel || sel.size !== 1) return null;
  return col.entries.find((e) => e.path === [...sel][0]) || null;
}
async function activateColumn(ci, path) {
  S.activeCol = ci;
  const col = S.columns[ci];
  if (!col) return;
  const entry = col.entries.find((e) => e.path === path);
  if (!entry) return;
  S.colSel.set(ci, new Set([entry.path]));
  S.selection = new Set([entry.path]);
  S.anchor = entry.path;
  const wasFolder = entry.is_dir && !entry.is_symlink;
  if (wasFolder) {
    const nextExists = S.columns[ci + 1] && S.columns[ci + 1].path === entry.path;
    S.columns = S.columns.slice(0, ci + 1);
    if (!nextExists) {
      try {
        const kids = await invoke("list_dir", { path: entry.path, includeHidden: S.includeHidden });
        S.columns.push({ path: entry.path, entries: kids, width: 230 });
        S.colSel.set(ci + 1, new Set());
      } catch (e) { toast(String(e), true); }
    }
  } else {
    S.columns = S.columns.slice(0, ci + 1);
  }
  S.focusIndex = (S.rows || []).findIndex((r) => r.entry.path === entry.path);
  renderAll(); renderInspector();
}
function moveColumn(dir) {
  const target = S.activeCol + dir;
  if (target < 0) return;
  if (target >= S.columns.length) return;
  S.activeCol = target;
  const col = S.columns[target];
  const sel = S.colSel.get(target);
  if (!sel || sel.size === 0) {
    const first = col.entries.find((e) => !e.is_dir) || col.entries[0];
    if (first) { S.colSel.set(target, new Set([first.path])); S.selection = new Set([first.path]); }
  } else {
    S.selection = new Set(sel);
  }
  renderAll(); renderInspector();
}
function renderGallery() {
  const items = paneFiles();
  const strip = $("gal-strip");
  if (!items.length) {
    $("gal-preview").innerHTML = "";
    $("gal-name").textContent = "No items";
    $("gal-detail").textContent = "";
    if (strip) strip.innerHTML = "";
    return;
  }
  if (S.galleryIdx < 0 || S.galleryIdx >= items.length) S.galleryIdx = 0;
  const entry = items[S.galleryIdx];
  S.leadPath = entry.path;
  const pv = $("gal-preview");
  pv.innerHTML = "";
  if (category(entry) === "image") {
    const img = document.createElement("img"); img.alt = entry.name;
    img.src = convertFileSrc(entry.path);
    img.onerror = () => { pv.innerHTML = `<div style="display:grid;place-items:center">${svgKind(entry, 160)}</div>`; };
    pv.appendChild(img);
  } else if (category(entry) === "video") {
    const v = document.createElement("video"); v.controls = true; v.preload = "metadata"; v.src = convertFileSrc(entry.path);
    v.style.maxHeight = "100%"; pv.appendChild(v);
  } else if (category(entry) === "audio") {
    const a = document.createElement("audio"); a.controls = true; a.src = convertFileSrc(entry.path);
    pv.appendChild(a);
  } else {
    const d = document.createElement("div");
    d.innerHTML = `<div style="display:grid;place-items:center;padding:10px">${svgKind(entry, 160)}</div>`;
    pv.appendChild(d);
  }
  $("gal-name").textContent = entry.name;
  const parts = [kindLabel(entry)];
  if (!entry.is_dir && entry.size != null) parts.push(formatSize(entry.size));
  if (entry.modified_ms) parts.push(formatDate(entry.modified_ms));
  if (entry.width) parts.push(`${entry.width} × ${entry.height}`);
  $("gal-detail").textContent = parts.join(" · ");
  if (strip) {
    strip.innerHTML = "";
    items.forEach((it, i) => {
      const tile = document.createElement("div");
      tile.className = "gal-tile" + (i === S.galleryIdx ? " selected" : "");
      tile.dataset.path = it.path; tile.dataset.idx = String(i);
      tile.title = it.name;
      if (category(it) === "image") {
        const img = document.createElement("img"); img.alt = ""; img.loading = "lazy"; img.draggable = false;
        img.src = convertFileSrc(it.path);
        img.onerror = () => { tile.innerHTML = svgKind(it, 44); };
        tile.appendChild(img);
      } else tile.innerHTML = svgKind(it, 44);
      strip.appendChild(tile);
    });
    const selTile = strip.querySelector(".gal-tile.selected");
    if (selTile) selTile.scrollIntoView({ block: "nearest", inline: "center" });
  }
}
const TREEMAP_COLORS = {
  image: "#bf5af2", video: "#ff9500", audio: "#ff375f", code: "#30d158",
  archive: "#ac8e68", pdf: "#64d2ff", text: "#64d2ff", markdown: "#64d2ff",
  folder: "#409cff", generic: "#8e8e93",
};
function fnv1a(str) {
  let h = 1469598103934665603n;
  const prime = 1099511628211n;
  for (const ch of str) { h ^= BigInt(ch.codePointAt(0)); h = (h * prime) & ((1n << 64n) - 1n); }
  return Number(h % 9007199254740991n);
}
const FOLDER_SHADES = [[.585,.78],[.62,.62],[.55,.70],[.66,.55],[.60,.48],[.53,.60],[.635,.72]];
function folderShade(path, dark) {
  const [h, s] = FOLDER_SHADES[fnv1a(path) % FOLDER_SHADES.length];
  const b = dark ? 0.95 : 0.85;
  const c = (x) => Math.max(0, Math.min(255, Math.round(x * 255)));
  const chroma = (1 - Math.abs(2 * b - 1)) * s;
  const x = chroma * (1 - Math.abs(((h * 6) % 2) - 1));
  const m = b - chroma / 2;
  const seg = Math.floor(h * 6) % 6;
  const rgb = [[chroma,x,0],[x,chroma,0],[0,chroma,x],[0,x,chroma],[x,0,chroma],[chroma,0,x]][seg];
  return `rgb(${c(rgb[0]+m)},${c(rgb[1]+m)},${c(rgb[2]+m)})`;
}
async function measureTree(root, token) {
  // Breadth-out parallel dir_size over children; each folder sized by the Rust engine.
  const top = await invoke("list_dir", { path: root, includeHidden: S.includeHidden }).catch(() => []);
  const folders = top.filter((e) => e.is_dir && !e.is_symlink);
  const sizes = new Map();
  let idx = 0;
  const workers = Array.from({ length: Math.min(4, folders.length) }, async () => {
    while (idx < folders.length) {
      if (token !== S.diskSeq) return;
      const f = folders[idx++];
      try {
        const r = await invoke("dir_size", { path: f.path, maxEntries: 100000 });
        if (token !== S.diskSeq) return;
        sizes.set(f.path, r.complete ? r.size : null);
        if (S.view === "disk") renderDisk(true);
      } catch (e) { /* tile stays unmeasured */ }
    }
  });
  await Promise.all(workers);
  if (token !== S.diskSeq) return null;
  return { items: top, sizes };
}
async function startDisk() {
  const token = ++S.diskSeq;
  S.diskState = "measuring";
  renderDisk();
  const data = await measureTree(S.path, token);
  if (!data || token !== S.diskSeq) return;
  S.diskData = data;
  S.diskState = "done";
  renderDisk();
}
function squarify(items, x, y, w, h) {
  // Classic squarified treemap (Bruls et al.): items sorted desc by size.
  const total = items.reduce((a, b) => a + b.size, 0);
  if (!total || w <= 0 || h <= 0) return [];
  const out = [];
  let rx = x, ry = y, rw = w, rh = h;
  let row = [];
  const worst = (rowItems, side) => {
    const s = rowItems.reduce((a, b) => a + b.size, 0);
    let mx = 0;
    for (const it of rowItems) {
      const v = Math.max((side * side * it.size) / (s * s), (s * s) / (side * side * it.size));
      if (v > mx) mx = v;
    }
    return mx;
  };
  const flush = (rowItems) => {
    if (!rowItems.length) return;
    const s = rowItems.reduce((a, b) => a + b.size, 0);
    if (rw >= rh) {
      const stripW = s / total * (rw >= rh ? rw : rh) * (rh / (rw >= rh ? rw : rh)) * 0 + (s / (rw * rh)) * rw;
      const sw = (s / total) * rw;
      let cy = ry;
      const totalH = rh;
      const areaScale = totalH / s;
      for (const it of rowItems) {
        const hh = it.size * areaScale;
        out.push({ item: it, x: rx, y: cy, w: sw, h: hh });
        cy += hh;
      }
      rx += sw;
      rw -= sw;
    } else {
      const sh = (s / total) * rh;
      let cx = rx;
      const areaScale = rw / s;
      for (const it of rowItems) {
        const ww = it.size * areaScale;
        out.push({ item: it, x: cx, y: ry, w: ww, h: sh });
        cx += ww;
      }
      ry += sh;
      rh -= sh;
    }
  };
  for (const it of items) {
    if (!row.length) { row.push(it); continue; }
    const side = Math.min(rw, rh);
    if (worst([...row, it], side) <= worst(row, side)) row.push(it);
    else { flush(row); row = [it]; }
  }
  flush(row);
  return out;
}
function renderDisk(skipStatus) {
  const map = $("disk-map"), legend = $("disk-legend");
  if (!map) return;
  map.innerHTML = ""; legend.innerHTML = "";
  if (S.diskState === "measuring" && !S.diskData) {
    const d = document.createElement("div"); d.className = "disk-empty";
    d.textContent = "Calculating sizes…";
    map.appendChild(d);
    return;
  }
  const data = S.diskData;
  if (!data) return;
  const dark = document.body.dataset.mode === "dark";
  const vals = [];
  for (const e of data.items) {
    let sz = null;
    if (e.is_dir) sz = data.sizes.has(e.path) ? data.sizes.get(e.path) : null;
    else sz = e.size;
    if (sz && sz > 0) vals.push({ entry: e, size: sz });
  }
  vals.sort((a, b) => b.size - a.size);
  const total = vals.reduce((a, b) => a + b.size, 0);
  if (!total) {
    const d = document.createElement("div"); d.className = "disk-empty";
    d.textContent = "Nothing here takes up space";
    map.appendChild(d);
    return;
  }
  const W = Math.max(10, map.clientWidth || 800), H = Math.max(10, map.clientHeight || 500);
  const MIN_AREA = 884, MAX_TILES = 300;
  const totalArea = W * H;
  const kept = [];
  let keptSum = 0;
  for (const v of vals) {
    const shareArea = totalArea * (v.size / total);
    if (kept.length >= MAX_TILES - 1) break;
    if (shareArea < MIN_AREA && kept.length > 0) break;
    kept.push(v); keptSum += v.size;
  }
  const rest = vals.slice(kept.length);
  const tilesInput = kept.map((v) => ({ size: v.size, entry: v.entry }));
  let otherSize = 0;
  if (rest.length) {
    otherSize = rest.reduce((a, b) => a + b.size, 0);
    tilesInput.push({ size: otherSize, entry: null, count: rest.length });
  }
  tilesInput.sort((a, b) => b.size - a.size);
  const pad = 8;
  const rects = squarify(tilesInput, pad, pad, Math.max(1, W - pad * 2), Math.max(1, H - pad * 2));
  let visibleCount = 0;
  for (const r of rects) {
    visibleCount++;
    const tile = document.createElement("div");
    tile.className = "tile";
    tile.style.left = (r.x + 1) + "px"; tile.style.top = (r.y + 1) + "px";
    tile.style.width = Math.max(2, r.w - 2) + "px"; tile.style.height = Math.max(2, r.h - 2) + "px";
    const isOther = !r.item.entry;
    const e = r.item.entry;
    let color;
    if (isOther) color = dark ? "#3a3a3c" : "#c7c7cc";
    else if (e.is_dir) color = folderShade(e.path, dark);
    else color = TREEMAP_COLORS[category(e)] || TREEMAP_COLORS.generic;
    tile.style.background = color;
    tile.style.opacity = dark ? 0.85 : 0.82;
    tile.title = isOther ? `${r.item.count} smaller items\n${formatSize(r.item.size)} — ${((r.item.size / total) * 100).toFixed(1)}% of this folder` : `${e.name}\n${formatSize(r.item.size)} — ${((r.item.size / total) * 100).toFixed(1)}% of this folder\n${kindLabel(e)}`;
    if (e) tile.dataset.path = e.path;
    const labelW = r.w - 2, labelH = r.h - 2;
    if (labelW >= 56 && labelH >= 26) {
      const lab = document.createElement("div"); lab.className = "tlabel";
      const nm = document.createElement("div"); nm.className = "tname";
      nm.textContent = isOther ? `${r.item.count} smaller items` : e.name;
      const sz = document.createElement("div"); sz.className = "tsize";
      const pct = (r.item.size / total) * 100;
      sz.textContent = formatSize(r.item.size) + (labelW >= 150 && labelH >= 64 ? "  ·  " + (pct < 10 ? pct.toFixed(1) : Math.round(pct)) + "%" : "");
      lab.append(nm, sz);
      tile.appendChild(lab);
    }
    tile.addEventListener("click", () => {
      if (r.item.entry) { selectOnly(r.item.entry.path); S.focusIndex = (S.rows || []).findIndex((x) => x.entry.path === r.item.entry.path); renderAll(); renderInspector(); }
    });
    tile.addEventListener("dblclick", () => { if (r.item.entry) openEntry(r.item.entry); });
    map.appendChild(tile);
  }
  const present = new Map();
  for (const v of kept) {
    const key = v.entry.is_dir ? "Folders" : ({ image: "Images", video: "Video", audio: "Audio", archive: "Archives", pdf: "Documents", text: "Documents", markdown: "Documents" }[category(v.entry)] || "Other");
    present.set(key, (present.get(key) || 0) + v.size);
  }
  const legendOrder = [...present.entries()].sort((a, b) => b[1] - a[1]);
  for (const [name, bytes] of legendOrder) {
    const span = document.createElement("span");
    const sw = document.createElement("span"); sw.className = "sw";
    sw.style.background = name === "Folders" ? TREEMAP_COLORS.folder : (TREEMAP_COLORS[{ Images: "image", Video: "video", Audio: "audio", Archives: "archive", Documents: "pdf", Other: "generic" }[name]] || TREEMAP_COLORS.generic);
    span.append(sw, document.createTextNode(`${name} ${formatSize(bytes)}`));
    legend.appendChild(span);
  }
  const tot = document.createElement("span"); tot.className = "total";
  const unmeasured = data.items.filter((e) => e.is_dir && data.sizes.get(e.path) == null).length;
  tot.textContent = `${visibleCount} visible items · ${formatSize(total)} file size` + (unmeasured ? " + (some folders not yet measured)" : "");
  legend.appendChild(tot);
  if (!skipStatus) renderStatus();
}
function ensureVisible(index) {
  if (S.view !== "list") return;
  const sc = $("list-scroll");
  const rh = rowHeight();
  const top = index * rh;
  if (top < sc.scrollTop) sc.scrollTop = top;
  else if (top + rh > sc.scrollTop + sc.clientHeight) sc.scrollTop = top + rh - sc.clientHeight;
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
  document.querySelectorAll("[data-view]").forEach((b) => b.classList.toggle("active", b.dataset.view === S.view));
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
  txt += " · Super Files by Don PELY";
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
    const base = indexState === "ready" ? "indexed search" : "filename search (index building — walk fallback)";
    const chips = (S.searchChips && S.searchChips.length) ? " · " + S.searchChips.join(" · ") : "";
    note.textContent = `Search results for “${S.searchQuery}”${chips} — ${base} (${S.searchResults.length} shown).${S.searchResults.length >= 500 ? " Showing the first 500 (cap) — refine your search." : ""} Press Esc to return to ${baseName(S.path)}.`;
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
function renderMarkdown(src) {
  const lines = src.split(/\r?\n/);
  let html = "", inList = false, inCode = false, codeBuf = [], inQuote = false;
  const inline = (s) => esc(s)
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^*])\*([^*\n]+)\*/g, "$1<em>$2</em>")
    .replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, '<a href="#" onclick="return false">$1</a>');
  const closeList = () => { if (inList) { html += "</ul>"; inList = false; } };
  const closeQuote = () => { if (inQuote) { html += "</blockquote>"; inQuote = false; } };
  for (const line of lines) {
    if (/^```/.test(line)) {
      if (inCode) { html += `<pre class="pv-code">${esc(codeBuf.join("\n"))}</pre>`; codeBuf = []; inCode = false; }
      else { closeList(); closeQuote(); inCode = true; }
      continue;
    }
    if (inCode) { codeBuf.push(line); continue; }
    const h = line.match(/^(#{1,6})\s+(.*)$/);
    if (h) { closeList(); closeQuote(); const n = h[1].length; html += `<h${n}>${inline(h[2])}</h${n}>`; continue; }
    if (/^\s*([-*_])(\s*\1\s*){2,}$/.test(line)) { closeList(); closeQuote(); html += "<hr>"; continue; }
    const li = line.match(/^\s*[-*+]\s+(.*)$/) || line.match(/^\s*\d+[.)]\s+(.*)$/);
    if (li) { closeQuote(); if (!inList) { html += "<ul>"; inList = true; } html += `<li>${inline(li[1])}</li>`; continue; }
    const q = line.match(/^>\s?(.*)$/);
    if (q) { closeList(); if (!inQuote) { html += "<blockquote>"; inQuote = true; } html += `<p>${inline(q[1])}</p>`; continue; }
    closeList(); closeQuote();
    if (line.trim() === "") continue;
    const cell = line.split("|").filter((c, idx, arr) => !(idx === 0 && c.trim() === "") && !(idx === arr.length - 1 && c.trim() === ""));
    if (cell.length >= 2 && !/^\s*[-:\s|]+$/.test(line)) html += `<p>${cell.map((c) => inline(c.trim())).join(" · ")}</p>`;
    else html += `<p>${inline(line)}</p>`;
  }
  if (inCode) html += `<pre class="pv-code">${esc(codeBuf.join("\n"))}</pre>`;
  closeList(); closeQuote();
  return html || "<p>(empty)</p>";
}
function previewContent(entry, big) {
  const wrap = document.createElement("div");
  wrap.style.width = "100%";
  const cat = category(entry);
  const note = (t) => { const d = document.createElement("div"); d.className = "pv-note"; d.textContent = t; wrap.appendChild(d); };
  if (cat === "folder") {
    const list = document.createElement("div");
    list.style.cssText = "width:100%;text-align:left;user-select:text;font-size:13px;line-height:1.5";
    list.textContent = "Loading folder…";
    wrap.appendChild(list);
    invoke("list_dir", { path: entry.path, includeHidden: S.includeHidden })
      .then((kids) => {
        list.innerHTML = "";
        if (!kids.length) { list.textContent = "(empty folder)"; return; }
        const ul = document.createElement("ul");
        ul.style.cssText = "list-style:none";
        for (const k of kids.slice(0, 120)) {
          const li = document.createElement("li");
          li.textContent = (k.is_dir ? "📁 " : "") + k.name + (k.is_dir ? "" : "  ·  " + formatSize(k.size));
          ul.appendChild(li);
        }
        if (kids.length > 120) { const li = document.createElement("li"); li.textContent = `… and ${kids.length - 120} more`; ul.appendChild(li); }
        list.appendChild(ul);
      })
      .catch((e) => { list.textContent = "Could not list folder: " + e; });
    return wrap;
  }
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
  if (cat === "markdown") {
    const div = document.createElement("div");
    div.className = "pv-md";
    div.textContent = "Loading…";
    wrap.appendChild(div);
    invoke("read_text", { path: entry.path, maxBytes: 262144 })
      .then((t) => { div.innerHTML = renderMarkdown(t || ""); })
      .catch((e) => { div.textContent = "Preview unavailable: " + e; });
    return wrap;
  }
  if (cat === "text") {
    const pre = document.createElement("pre"); pre.textContent = "Loading preview…"; wrap.appendChild(pre);
    invoke("read_text", { path: entry.path, maxBytes: 262144 })
      .then((t) => { pre.textContent = t || "(empty file)"; if (t.length >= 262144) pre.textContent += "\n\n… (preview truncated)"; })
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
let indexState = "idle"; // idle | building | ready | error (from search_index_status)
let indexEntries = 0;
async function refreshIndexStatus() {
  try {
    const st = await invoke("search_index_status");
    indexState = st.state;
    indexEntries = st.entries || 0;
  } catch (e) { indexState = "idle"; }
  return indexState;
}
async function ensureIndex() {
  await refreshIndexStatus();
  if (indexState === "ready" && indexEntries > 0) return true;
  if (indexState === "building") return false;
  try {
    const st = await invoke("build_search_index", { exclusions: [] });
    indexState = st.state;
    indexEntries = st.entries || 0;
    return indexState === "ready";
  } catch (e) {
    return false;
  }
}
function onSearchInput() {
  clearTimeout(searchTimer);
  const q = $("search").value.trim();
  S.searchQuery = q;
  searchTimer = setTimeout(async () => {
    const seq = ++searchSeq;
    if (S.searchMode === "all") {
      if (q.length < 1 || !S.home) { S.searchResults = null; renderAll(); return; }
      try {
        const useIndex = await ensureIndex();
        if (seq !== searchSeq) return;
        if (useIndex) {
          const res = await invoke("search_index", { query: q, limit: 500 });
          if (seq !== searchSeq) return;
          S.searchResults = (res.hits || []).map((h) => h.entry);
          S.searchResults.forEach((e) => { if (e.is_dir && e.size != null) S.sizes.set(e.path, e.size); });
          S.searchChips = res.chips || [];
        } else {
          const res = await invoke("search_names", { root: S.home, query: q, limit: 500 });
          if (seq !== searchSeq) return;
          S.searchResults = res;
          S.searchChips = [];
        }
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
  const content = ev.target.closest("#content, #content-2");
  if (!content || ev.target.closest("#inspector")) return;
  const paneSide = content.dataset?.pane === "1" ? 1 : 0;
  if (W.dual && paneSide !== W.activeSide) { activateSide(paneSide); return; }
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
document.querySelectorAll("[data-view]").forEach((b) => b.addEventListener("click", () => setView(b.dataset.view)));
$("columns-scroll")?.addEventListener("click", (ev) => {
  const row = ev.target.closest(".colrow");
  if (!row) return;
  const ci = parseInt(row.dataset.col, 10);
  const entry = S.columns[ci]?.entries.find((e) => e.path === row.dataset.path);
  if (entry) activateColumn(ci, entry.path);
  S.activeCol = ci;
  renderAll(); renderInspector();
});
$("columns-scroll")?.addEventListener("dblclick", (ev) => {
  const row = ev.target.closest(".colrow");
  if (!row) return;
  const ci = parseInt(row.dataset.col, 10);
  const entry = S.columns[ci]?.entries.find((e) => e.path === row.dataset.path);
  if (entry && !entry.is_dir) openEntry(entry);
});
$("columns-scroll")?.addEventListener("mousedown", (ev) => {
  const div = ev.target.closest(".col-div");
  if (!div || ev.button !== 0) return;
  ev.preventDefault();
  const ci = parseInt(div.dataset.col, 10);
  const pane = div.previousElementSibling;
  if (!pane) return;
  const startX = ev.clientX, startW = pane.offsetWidth;
  const move = (e2) => {
    const w = Math.min(640, Math.max(140, startW + (e2.clientX - startX)));
    if (S.columns[ci]) S.columns[ci].width = w;
    pane.style.width = w + "px";
  };
  const up = () => { document.removeEventListener("mousemove", move); document.removeEventListener("mouseup", up); };
  document.addEventListener("mousemove", move);
  document.addEventListener("mouseup", up);
});
$("gal-strip")?.addEventListener("click", (ev) => {
  const tile = ev.target.closest(".gal-tile");
  if (!tile) return;
  S.galleryIdx = parseInt(tile.dataset.idx, 10);
  const items = paneFiles();
  const entry = items[S.galleryIdx];
  if (entry) { selectOnly(entry.path); S.focusIndex = S.galleryIdx; }
  renderAll(); renderInspector();
});
$("gal-strip")?.addEventListener("dblclick", (ev) => {
  const tile = ev.target.closest(".gal-tile");
  if (!tile) return;
  const items = paneFiles();
  const entry = items[parseInt(tile.dataset.idx, 10)];
  if (entry) openEntry(entry);
});
window.addEventListener("resize", () => { if (S.view === "disk") renderDisk(); if (S.view === "list") renderListWindow(); });
$("btn-dual")?.addEventListener("click", () => toggleDualPane());
$("content")?.addEventListener("mousedown", () => { if (W.dual && W.activeSide !== 0) activateSide(0); });
$("content-2")?.addEventListener("mousedown", () => { if (W.dual && W.activeSide !== 1) activateSide(1); });
$("btn-back").addEventListener("click", goBack);
$("btn-forward").addEventListener("click", goForward);
// View buttons use [data-view] wiring (see setView listeners above).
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
$("pal-input")?.addEventListener("input", (ev) => buildPaletteItems(ev.target.value));
$("pal-backdrop")?.addEventListener("mousedown", closePalette);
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
  if (S.view !== "icons") return;
  const el = document.querySelector(`.grow[data-path="${CSS.escape(path)}"]`);
  if (el) el.scrollIntoView({ block: "nearest" });
}
function bumpSize(dir) {
  if (S.view === "icons") {
    S.iconSize = Math.min(256, Math.max(32, Math.round(S.iconSize * (dir > 0 ? 1.25 : 0.8))));
    localStorage.setItem(LS_ICON, String(S.iconSize));
  } else {
    S.textSize = Math.min(20, Math.max(11, S.textSize + dir));
    localStorage.setItem(LS_TEXT, String(S.textSize));
  }
  saveFolderPrefs();
  renderAll();
}
function stepGallery(dir) {
  const items = paneFiles();
  if (!items.length) return;
  S.galleryIdx = Math.max(0, Math.min(items.length - 1, S.galleryIdx + dir));
  const entry = items[S.galleryIdx];
  selectOnly(entry.path);
  S.focusIndex = S.galleryIdx;
  renderAll(); renderInspector();
}
function openPalette() {
  S.paletteOpen = true;
  $("palette").hidden = false;
  const input = $("pal-input");
  input.value = "";
  $("pal-hint").textContent = baseName(S.path) + "/subfolder";
  buildPaletteItems("");
  setTimeout(() => input.focus(), 30);
}
function closePalette() {
  S.paletteOpen = false;
  $("palette").hidden = true;
}
function paletteCommands() {
  const go = (label, hint, fn) => ({ kind: "cmd", label, hint, run: fn });
  return [
    go("Go to Home", MOD + "+Shift+H", () => { if (S.home) navigate(S.home); }),
    go("Go to Desktop", MOD + "+Shift+D", () => { const p = S.places.find((x) => x.name === "Desktop"); if (p) navigate(p.path); }),
    go("Go to Documents", MOD + "+Shift+O", () => { const p = S.places.find((x) => x.name === "Documents"); if (p) navigate(p.path); }),
    go("Go to Downloads", MOD + "+Alt+L", () => { const p = S.places.find((x) => x.name === "Downloads"); if (p) navigate(p.path); }),
    go("Go to Parent Folder", MOD + "↑", () => goParent()),
    go("Show View Options", MOD + "J", () => viewOptionsModal()),
    go("Toggle Hidden Files", MOD + "Shift+.", () => $("btn-hidden").click()),
    go("Search All Files", MOD + "K", () => openPalette()),
    go("New Folder", MOD + "+Shift+N", () => newItem("dir")),
    go("New File", "", () => newItem("file")),
    go("Keyboard Shortcuts", MOD + "/", () => shortcutsModal()),
    go("Toggle Inspector", MOD + "I", () => $("btn-inspector").click()),
    ...VIEW_KEYS.map((v, i) => go(`View: ${v[0].toUpperCase() + v.slice(1)}`, `${MOD}+${i + 1}`, () => setView(v))),
    go("Appearance", "", () => toggleThemeMenu($("btn-theme"))),
  ];
}
function buildPaletteItems(q) {
  const list = $("pal-list");
  const query = (q || "").trim();
  S.paletteItems = [];
  const add = (it) => S.paletteItems.push(it);
  // Folder jumps from recent + favorites + places.
  const seen = new Set();
  const addPlace = (name, path, hint) => {
    if (seen.has(path)) return;
    seen.add(path);
    add({ kind: "folder", label: name, hint: hint || path, path });
  };
  for (const p of getRecents()) addPlace(baseName(p), p, p);
  for (const f of getFavs()) addPlace(f.name, f.path, f.path);
  for (const p of S.places) addPlace(p.name, p.path, p.path);
  for (const e of S.entries) if (e.is_dir) addPlace(e.name, e.path, e.path);
  const hasSlash = /[\\/]/.test(query);
  const needleParts = query.split(/[\\\\/]+/).filter(Boolean);
  let results = S.paletteItems.filter((it) => !query || it.label.toLowerCase().includes(query.toLowerCase()) || it.path.toLowerCase().includes(query.toLowerCase()));
  if (hasSlash && needleParts.length >= 2) {
    // "acme-web/src" — keep only paths containing the typed tail as suffix-ish match.
    const tail = needleParts[needleParts.length - 1].toLowerCase();
    results = results.filter((it) => it.path.toLowerCase().includes(tail));
  }
  for (const c of paletteCommands()) {
    if (!query || c.label.toLowerCase().includes(query.toLowerCase())) results.push(c);
  }
  for (const e of S.entries) {
    if (!query || e.name.toLowerCase().includes(query.toLowerCase())) {
      results.push({ kind: "file", label: e.name, hint: e.is_dir ? "Folder" : kindLabel(e), path: e.path });
    }
  }
  S.paletteItems = results.slice(0, 40);
  S.paletteIdx = 0;
  list.innerHTML = "";
  if (!S.paletteItems.length) {
    const d = document.createElement("div"); d.className = "pal-empty";
    d.textContent = query ? `No matches for “${query}” — type a folder path like “Projects/acme” then Enter.` : "Type to jump to a folder, file, or command.";
    list.appendChild(d);
    return;
  }
  S.paletteItems.forEach((it, i) => {
    const b = document.createElement("button");
    b.className = "pal-item" + (i === S.paletteIdx ? " sel" : "");
    const ic = document.createElement("span");
    ic.innerHTML = it.kind === "cmd" ? `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M5 12h14M13 6l6 6-6 6"/></svg>` : svgKind({ is_dir: it.kind === "folder", extension: (it.path.split(".").pop() || "").toLowerCase(), name: it.label }, 16);
    const lb = document.createElement("span"); lb.textContent = it.label;
    const ht = document.createElement("span"); ht.className = "hint"; ht.textContent = it.hint || "";
    b.append(ic, lb, ht);
    b.addEventListener("click", () => { S.paletteIdx = i; runPaletteSelection(); });
    b.addEventListener("mouseenter", () => { S.paletteIdx = i; paintPaletteSel(); });
    list.appendChild(b);
  });
}
function paintPaletteSel() {
  document.querySelectorAll(".pal-item").forEach((el, i) => el.classList.toggle("sel", i === S.paletteIdx));
  const sel = document.querySelector(".pal-item.sel");
  if (sel) sel.scrollIntoView({ block: "nearest" });
}
function movePalette(dir) {
  if (!S.paletteItems.length) return;
  S.paletteIdx = Math.max(0, Math.min(S.paletteItems.length - 1, S.paletteIdx + dir));
  paintPaletteSel();
}
async function runPaletteSelection() {
  const it = S.paletteItems[S.paletteIdx];
  closePalette();
  if (!it) return;
  if (it.kind === "cmd") { it.run(); return; }
  if (it.kind === "folder") { await navigate(it.path); return; }
  if (it.path) {
    let entry = findEntry(it.path);
    if (!entry) {
      try { entry = await invoke("entry_info", { path: it.path }); } catch (e) { toast(String(e), true); return; }
    }
    if (entry.is_dir && !entry.is_symlink) await navigate(entry.path);
    else openEntry(entry);
  }
}
function cycleTab(dir) {
  const s = W.sides[W.activeSide];
  if (s.tabs.length <= 1) return;
  const next = (s.shown + dir + s.tabs.length) % s.tabs.length;
  focusTab(W.activeSide, next);
}
async function transferToOtherPane(mode, presetSel, presetDest) {
  const sel = presetSel || selectedEntries();
  if (!sel.length) { toast("Select items first."); return; }
  snapshotSide(W.activeSide);
  const other = W.sides[1 - W.activeSide].tabs[W.sides[1 - W.activeSide].shown] || {};
  const destDir = presetDest || other.path || S.path;
  if (destDir === S.path) { toast("Both panes show the same folder."); return; }
  const label = mode === "copy" ? "Copy" : "Move";
  const ok = await confirmModal({
    title: `${label} ${sel.length === 1 ? "“" + sel[0].name + "”" : sel.length + " items"}?`,
    message: `To: ${destDir}\nNothing is overwritten — if a name already exists there, the whole operation stops before anything changes.`,
    names: sel.map((e) => e.name),
    confirmLabel: label,
  });
  if (!ok) return;
  try {
    const plan = await invoke("copy_paths", { sources: sel.map((e) => e.path), destDir, mode, verify: true });
    toast(`${label === "Copy" ? "Copied" : "Moved"} ${plan.items.length} item${plan.items.length === 1 ? "" : "s"} to ${baseName(destDir)}`);
    await loadCurrent();
    renderSecondPane();
  } catch (e) {
    const msg = String(e);
    if (msg.startsWith("PARTIAL::")) {
      toast("Partially done — see details. Reloading both panes.", true);
      await loadCurrent();
      renderSecondPane();
    } else toast(msg, true);
  }
}
function viewOptionsModal() {
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell("View Options");
    const folder = document.createElement("div");
    folder.style.cssText = "font-size:12px;color:var(--secondary);margin-bottom:12px;word-break:break-all";
    folder.textContent = S.path;
    const mkLabel = (t) => { const l = document.createElement("label"); l.className = "modal-label"; l.textContent = t; return l; };
    const mkSelect = (opts, val) => {
      const s = document.createElement("select"); s.className = "modal-input";
      for (const [v, t] of opts) { const o = document.createElement("option"); o.value = v; o.textContent = t; if (v === val) o.selected = true; s.appendChild(o); }
      return s;
    };
    const viewSel = mkSelect(VIEW_KEYS.map((v) => [v, v[0].toUpperCase() + v.slice(1)]), S.view);
    const sortSel = mkSelect([["name", "Name"], ["date", "Date Modified"], ["size", "Size"], ["kind", "Kind"]], S.sortKey);
    const ascSel = mkSelect([["1", "Ascending"], ["0", "Descending"]], S.sortDir > 0 ? "1" : "0");
    const iconSel = mkSelect([[32, "32"], [48, "48"], [64, "64"], [72, "72"], [96, "96"], [128, "128"], [192, "192"], [256, "256"]].map((p) => [String(p[0]), p[0] + " px"]), String(S.iconSize));
    const densSel = mkSelect([["0", "Compact (22)"], ["1", "Regular (26)"], ["2", "Roomy (32)"]], String(S.density));
    const altSel = mkSelect([["0", "Off"], ["1", "On"]], S.alternateRows ? "1" : "0");
    const btns = document.createElement("div"); btns.className = "modal-btns"; btns.style.marginTop = "14px";
    const resetB = document.createElement("button"); resetB.className = "modal-btn"; resetB.textContent = "Reset for This Folder";
    resetB.addEventListener("click", () => {
      const all = readFolderSettings();
      delete all[folderKey(S.path)];
      writeFolderSettings(all);
      closeModal(true);
      toast("Folder view reset to defaults.");
    });
    const ok = document.createElement("button"); ok.className = "modal-btn primary"; ok.textContent = "Done";
    ok.addEventListener("click", async () => {
      S.sortKey = sortSel.value;
      S.sortDir = ascSel.value === "1" ? 1 : -1;
      S.iconSize = parseInt(iconSel.value, 10) || 72;
      S.density = parseInt(densSel.value, 10);
      S.alternateRows = altSel.value === "1";
      localStorage.setItem(LS_ICON, String(S.iconSize));
      localStorage.setItem(LS_DENSITY, String(S.density));
      localStorage.setItem(LS_ALTERNATE, S.alternateRows ? "1" : "0");
      const mode = viewSel.value;
      closeModal(true);
      await setView(mode, true);
      toast("View options saved for this folder.");
    });
    btns.append(resetB, ok);
    card.append(folder, mkLabel("View"), viewSel, mkLabel("Sort By"), sortSel, mkLabel("Order"), ascSel, mkLabel("Icon size (Icons view)"), iconSel, mkLabel("Row density (List view)"), densSel, mkLabel("Alternating rows"), altSel, btns);
    setTimeout(() => ok.focus(), 30);
  });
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
  const inPal = ev.target === $("pal-input");
  const inInput = ev.target.tagName === "INPUT" || ev.target.tagName === "TEXTAREA";
  const mod = ev.metaKey || ev.ctrlKey;
  if (S.paletteOpen) {
    const input = $("pal-input");
    if (ev.key === "Escape") { ev.preventDefault(); closePalette(); $("pal-input").blur(); return; }
    if (ev.key === "ArrowDown") { ev.preventDefault(); movePalette(1); return; }
    if (ev.key === "ArrowUp") { ev.preventDefault(); movePalette(-1); return; }
    if (ev.key === "Enter") { ev.preventDefault(); runPaletteSelection(); return; }
    return;
  }
  if (mod && ev.key.toLowerCase() === "k") {
    ev.preventDefault();
    openPalette();
    return;
  }
  if (mod && ev.key.toLowerCase() === "f") { ev.preventDefault(); $("search").focus(); $("search").select(); return; }
  if (mod && (ev.key === "i" || ev.key === "I")) { ev.preventDefault(); $("btn-inspector").click(); return; }
  if (mod && (ev.key === "+" || ev.key === "=")) { ev.preventDefault(); bumpSize(1); return; }
  if (mod && ev.key === "-") { ev.preventDefault(); bumpSize(-1); return; }
  if (mod && ev.key === ".") { ev.preventDefault(); $("btn-hidden").click(); return; }
  if (mod && ev.key === "/") { ev.preventDefault(); shortcutsModal(); return; }
  if (inSearch) return;
  if (inPal) return;
  if (inInput) return;
  if (mod && !ev.shiftKey && !ev.altKey && VIEW_KEYS.includes("x")) { /* placeholder no-op */ }
  if (mod && !ev.shiftKey && !ev.altKey) {
    const vi = VIEW_KEYS.indexOf({ "1": "icons", "2": "list", "3": "columns", "4": "gallery", "5": "disk" }[ev.key] || "");
    if (vi >= 0) { ev.preventDefault(); setView(VIEW_KEYS[vi]); return; }
  }
  if (mod && ev.key.toLowerCase() === "a") { ev.preventDefault(); selectAll(); return; }
  if (mod && ev.shiftKey && ev.key.toLowerCase() === "n") { ev.preventDefault(); newItem("dir"); return; }
  if (mod && ev.key === "ArrowUp") { ev.preventDefault(); goParent(); return; }
  if (mod && ev.key === "[") { ev.preventDefault(); goBack(); return; }
  if (mod && ev.key === "]") { ev.preventDefault(); goForward(); return; }
  if (mod && ev.key.toLowerCase() === "o") {
    ev.preventDefault();
    const sel = selectedEntries();
    if (sel.length === 1) openEntry(sel[0]); else if (sel.length > 1) openEntries(sel);
    return;
  }
  if (mod && ev.key === "j") { ev.preventDefault(); viewOptionsModal(); return; }
  if (mod && ev.key === "\\") { ev.preventDefault(); toggleDualPane(); return; }
  if (mod && ev.altKey && ev.key === "\\") { ev.preventDefault(); if (W.dual) activateSide(1 - W.activeSide); return; }
  if (mod && ev.key.toLowerCase() === "t") { ev.preventDefault(); newTab(W.activeSide); return; }
  if (mod && ev.key.toLowerCase() === "w") {
    ev.preventDefault();
    if (ev.shiftKey) { invoke("win_close").catch(() => {}); return; }
    const s = W.sides[W.activeSide];
    if (s.tabs.length > 1) closeTab(W.activeSide, s.shown);
    else toast("Close the window with the traffic-light button.");
    return;
  }
  if (mod && ev.shiftKey && ev.key === "]") { ev.preventDefault(); cycleTab(1); return; }
  if (mod && ev.shiftKey && ev.key === "[") { ev.preventDefault(); cycleTab(-1); return; }
  if (ev.ctrlKey && ev.key === "Tab") { ev.preventDefault(); cycleTab(ev.shiftKey ? -1 : 1); return; }
  if (ev.altKey && ev.key === "ArrowLeft") { ev.preventDefault(); goBack(); return; }
  if (ev.altKey && ev.key === "ArrowRight") { ev.preventDefault(); goForward(); return; }
  if (ev.altKey && ev.key === "ArrowUp") { ev.preventDefault(); goParent(); return; }
  if (ev.key === "F5") {
    ev.preventDefault();
    if (W.dual) transferSelection("copy");
    else loadCurrent();
    return;
  }
  if (ev.key === "F6") { ev.preventDefault(); if (W.dual) transferSelection("move"); else toast("Dual Pane is off — press " + MOD + "\\ first."); return; }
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
  if (S.view === "icons" && ev.key === "ArrowRight") { ev.preventDefault(); moveSelection(1, ev.shiftKey); return; }
  if (S.view === "icons" && ev.key === "ArrowLeft") { ev.preventDefault(); moveSelection(-1, ev.shiftKey); return; }
  if (S.view === "columns" && ev.key === "ArrowLeft") { ev.preventDefault(); moveColumn(-1); return; }
  if (S.view === "columns" && ev.key === "ArrowRight") {
    ev.preventDefault();
    const cur = currentColumnEntry();
    if (cur && cur.is_dir && S.columns[S.activeCol + 1]) {
      activateColumn(S.activeCol, cur.path).then(() => moveColumn(1));
    } else moveColumn(1);
    return;
  }
  if (S.view === "columns" && ev.key === "ArrowDown") {
    ev.preventDefault();
    const col = S.columns[S.activeCol];
    if (col) {
      const sel = [...(S.colSel.get(S.activeCol) || [])][0];
      const i = Math.max(0, col.entries.findIndex((e) => e.path === sel));
      const nxt = col.entries[Math.min(col.entries.length - 1, i + 1)];
      if (nxt) activateColumn(S.activeCol, nxt.path);
    }
    return;
  }
  if (S.view === "columns" && ev.key === "ArrowUp") {
    ev.preventDefault();
    const col = S.columns[S.activeCol];
    if (col) {
      const sel = [...(S.colSel.get(S.activeCol) || [])][0];
      const i = Math.max(0, col.entries.findIndex((e) => e.path === sel));
      const prv = col.entries[Math.max(0, i - 1)];
      if (prv) activateColumn(S.activeCol, prv.path);
    }
    return;
  }
  if (S.view === "gallery" && ev.key === "ArrowRight") { ev.preventDefault(); stepGallery(1); return; }
  if (S.view === "gallery" && ev.key === "ArrowLeft") { ev.preventDefault(); stepGallery(-1); return; }
  if (S.view === "gallery" && ev.key === "ArrowDown") { ev.preventDefault(); stepGallery(1); return; }
  if (S.view === "gallery" && ev.key === "ArrowUp") { ev.preventDefault(); stepGallery(-1); return; }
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

/* ---------------- dual pane + tabs (pane-level snapshot model) ----------------
   The live browsing state stays in the global S (active pane). Each side stores a
   snapshot {path, view, sortKey, sortDir, selection, past, future} so switching
   panes/tabs is exact without duplicating the whole render tree. Tab strips show
   when any side has >1 tab (upstream showsTabStrips). */
const LS_SESSION = "sf-session-v1";
const W = {
  dual: false,
  activeSide: 0,
  sides: [
    { tabs: [], shown: 0 },
    { tabs: [], shown: 0 },
  ],
};
function sideSnap(side) {
  const t = W.sides[side].tabs[W.sides[side].shown];
  return t || { path: S.path };
}
function snapshotSide(side) {
  W.sides[side].tabs[W.sides[side].shown] = {
    path: S.path, view: S.view, sortKey: S.sortKey, sortDir: S.sortDir,
    selection: [...S.selection], past: [...S.past], future: [...S.future],
    snap: snapPaneState(),
  };
}
function ensureTab(side) {
  if (!W.sides[side].tabs.length) W.sides[side].tabs.push({ path: S.home || S.path });
  if (W.sides[side].shown >= W.sides[side].tabs.length) W.sides[side].shown = 0;
}
function saveSession() {
  try {
    snapshotSide(W.activeSide);
    const data = {
      v: 1, dual: W.dual, activeSide: W.activeSide,
      sides: W.sides.map((s) => ({ shown: s.shown, tabs: s.tabs.slice(0, 20).map((t) => ({ path: t.path, view: t.view || "list", sortKey: t.sortKey || "name", sortDir: t.sortDir || 1, past: (t.past || []).slice(-100), future: (t.future || []).slice(-100) })) })),
    };
    localStorage.setItem(LS_SESSION, JSON.stringify(data));
  } catch (e) { /* session just doesn't persist */ }
}
let sessionTimer = null;
function scheduleSaveSession() {
  clearTimeout(sessionTimer);
  sessionTimer = setTimeout(saveSession, 300);
}
window.addEventListener("beforeunload", saveSession);
function restoreSession() {
  const raw = localStorage.getItem(LS_SESSION);
  if (!raw) return;
  const data = JSON.parse(raw);
  if (!data || data.v !== 1 || !Array.isArray(data.sides)) return;
  W.dual = !!data.dual;
  W.activeSide = data.activeSide === 1 ? 1 : 0;
  data.sides.forEach((s, i) => {
    if (i > 1) return;
    W.sides[i].tabs = (s.tabs || []).filter((t) => t && typeof t.path === "string" && t.path).slice(0, 20);
    W.sides[i].shown = Math.max(0, Math.min(Math.max(0, W.sides[i].tabs.length - 1), s.shown || 0));
  });
  // Seed the active pane from its saved tab (path adopted at init navigation below).
  const active = W.sides[W.activeSide].tabs[W.sides[W.activeSide].shown];
  if (active && active.path) { S._sessionPath = active.path; S.sessionTab = active; }
}
function showsTabStrips() {
  return W.sides.some((s) => s.tabs.length > 1);
}
function renderTabStrips() {
  const show = showsTabStrips();
  [0, 1].forEach((side) => {
    const el = $("tabstrip-" + side);
    if (!el) return;
    el.hidden = !show || (side === 1 && !W.dual);
    if (el.hidden) return;
    el.innerHTML = "";
    W.sides[side].tabs.forEach((t, i) => {
      const b = document.createElement("button");
      b.className = "tab-item" + (i === W.sides[side].shown ? " active" : "");
      const nm = document.createElement("span"); nm.className = "tab-name"; nm.textContent = baseName(t.path || S.path);
      b.appendChild(nm);
      if (W.sides[side].tabs.length > 1) {
        const x = document.createElement("span"); x.className = "tab-x"; x.textContent = "×"; x.title = "Close tab";
        x.addEventListener("click", (ev) => { ev.stopPropagation(); closeTab(side, i); });
        b.appendChild(x);
      }
      b.addEventListener("click", () => focusTab(side, i));
      b.addEventListener("contextmenu", (ev) => {
        ev.preventDefault();
        showContextMenu(ev.clientX, ev.clientY, [
          { label: "Close Tab", action: () => closeTab(side, i) },
          { label: "Close Other Tabs", action: () => closeOtherTabs(side, i) },
          { label: "Move Tab to Other Pane", action: () => moveTabToOtherPane(side, i) },
        ]);
      });
      el.appendChild(b);
    });
    const plus = document.createElement("button");
    plus.className = "tab-plus"; plus.textContent = "+"; plus.title = "New Tab (" + MOD + "+T)";
    plus.addEventListener("click", () => newTab(side));
    el.appendChild(plus);
  });
  document.body.classList.toggle("dual-on", W.dual);
  document.body.classList.toggle("tabs-on", show);
  const splitter = $("pane-splitter");
  if (splitter) splitter.hidden = !W.dual;
  const second = $("content-2");
  if (second) second.hidden = !W.dual;
  $("btn-dual")?.setAttribute("aria-pressed", String(W.dual));
}
async function activateSide(side) {
  if (!W.dual && side !== 0) return;
  if (side === W.activeSide) { renderTabStrips(); return; }
  snapshotSide(W.activeSide);
  W.activeSide = side;
  ensureTab(side);
  const tab = W.sides[side].tabs[W.sides[side].shown];
  if (tab.snap) restorePaneState(tab.snap);
  S.past = [...(tab.past || [])];
  S.future = [...(tab.future || [])];
  if (tab.path && tab.path !== S.path) {
    await navigate(tab.path, false);
  } else {
    S.view = tab.view || S.view;
    S.sortKey = tab.sortKey || S.sortKey;
    S.sortDir = tab.sortDir || S.sortDir;
    renderAll(); renderInspector();
  }
  if (tab.view && tab.view !== S.view) await setView(tab.view, false);
  else renderAll();
  renderTabStrips();
  renderSecondPane();
  updateChrome();
  scheduleSaveSession();
}
function focusTab(side, idx) {
  if (idx < 0 || idx >= W.sides[side].tabs.length) return;
  if (side !== W.activeSide) {
    snapshotSide(W.activeSide);
    W.activeSide = side;
  } else {
    snapshotSide(side);
  }
  W.sides[side].shown = idx;
  const tab = W.sides[side].tabs[idx];
  S.past = [...(tab.past || [])];
  S.future = [...(tab.future || [])];
  if (tab.path && tab.path !== S.path) navigate(tab.path, false).then(() => renderTabStrips());
  else { S.selection = new Set(tab.selection || []); renderAll(); renderInspector(); renderTabStrips(); }
  scheduleSaveSession();
}
async function showTabPath(side, idx) {
  snapshotSide(W.activeSide);
  W.activeSide = side;
  W.sides[side].shown = idx;
  const tab = W.sides[side].tabs[idx];
  S.past = [...(tab.past || [])];
  S.future = [...(tab.future || [])];
  if (tab.path && tab.path !== S.path) await navigate(tab.path, false);
  renderTabStrips();
  scheduleSaveSession();
}
function newTab(side, atPath) {
  ensureTab(side);
  const idx = W.sides[side].shown + 1;
  const path = atPath || S.path;
  W.sides[side].tabs.splice(idx, 0, { path, view: S.view, sortKey: S.sortKey, sortDir: S.sortDir, selection: [], past: [...S.past], future: [] });
  showTabPath(side, idx);
}
function closeTab(side, idx) {
  const s = W.sides[side];
  if (s.tabs.length <= 1) { toast("Can't close the last tab."); return; }
  const wasActive = side === W.activeSide && idx === s.shown;
  s.tabs.splice(idx, 1);
  if (idx < s.shown) s.shown -= 1;
  else if (idx === s.shown) s.shown = Math.min(idx, s.tabs.length - 1);
  if (wasActive) showTabPath(side, s.shown);
  else { renderTabStrips(); scheduleSaveSession(); }
}
function closeOtherTabs(side, keepIdx) {
  const s = W.sides[side];
  const keep = s.tabs[keepIdx];
  s.tabs = [keep];
  s.shown = 0;
  if (side === W.activeSide) showTabPath(side, 0);
  else { renderTabStrips(); scheduleSaveSession(); }
}
async function moveTabToOtherPane(side, idx) {
  const other = 1 - side;
  if (!W.dual) { toast("Dual Pane is off — press " + MOD + "\\ first."); return; }
  const s = W.sides[side];
  if (s.tabs.length <= 1) { toast("Can't move the only tab."); return; }
  const [moved] = s.tabs.splice(idx, 1);
  if (idx < s.shown) s.shown -= 1;
  else if (idx === s.shown) s.shown = Math.min(idx, s.tabs.length - 1);
  const dest = W.sides[other];
  dest.tabs.push(moved);
  if (idx === (W.sides[side].shown + 1) || side === W.activeSide) {
    await showTabPath(other, dest.tabs.length - 1);
  } else {
    renderTabStrips();
    scheduleSaveSession();
  }
}
async function toggleDualPane() {
  if (!W.dual) {
    snapshotSide(W.activeSide);
    ensureTab(1);
    if (!W.sides[1].tabs.length || !W.sides[1].tabs[0].path) {
      W.sides[1].tabs[0] = { path: S.path, view: S.view, sortKey: S.sortKey, sortDir: S.sortDir, past: [], future: [] };
    }
    W.dual = true;
    document.body.classList.add("dual-on");
    renderTabStrips();
    renderSecondPanePlaceholder();
    toast("Dual Pane on — click the other side to activate it.");
  } else {
    await activateSide(0);
    W.dual = false;
    document.body.classList.remove("dual-on");
    renderTabStrips();
    const second = $("content-2");
    if (second) second.innerHTML = "";
  }
  scheduleSaveSession();
}
const PANE_SNAP_KEYS = ["path","entries","rows","selection","anchor","focusIndex","past","future","view","sortKey","sortDir","expanded","children","sizes","columns","activeCol","colSel","galleryIdx","leadPath","diskData","diskState","diskSeq","filter","searchMode","searchResults","searchQuery","searchChips","navId","includeHidden"];
function snapPaneState() {
  const snap = {};
  for (const k of PANE_SNAP_KEYS) {
    const v = S[k];
    if (v instanceof Set) snap[k] = new Set(v);
    else if (v instanceof Map) snap[k] = new Map(v);
    else if (Array.isArray(v)) snap[k] = [...v];
    else snap[k] = v;
  }
  return snap;
}
function restorePaneState(snap) {
  if (!snap) return;
  for (const k of PANE_SNAP_KEYS) {
    if (k in snap) S[k] = snap[k] instanceof Set ? new Set(snap[k]) : snap[k] instanceof Map ? new Map(snap[k]) : Array.isArray(snap[k]) ? [...snap[k]] : snap[k];
  }
}
async function transferSelection(mode) {
  const sel = selectedEntries();
  if (!sel.length) { toast("Select items first."); return; }
  const destDir = W.dual ? (W.sides[1 - W.activeSide].tabs[W.sides[1 - W.activeSide].shown]?.path || S.path) : S.path;
  if (!W.dual || destDir === S.path) { toast("Open Dual Pane (⌘\\) and show a different folder on the other side first."); return; }
  return transferToOtherPane(mode, sel, destDir);
}
async function renderSecondPane() {
  const second = $("content-2");
  if (!second || !W.dual) return;
  const tab = sidesTab(1);
  const path = tab.path || S.path;
  // Save active pane state, swap in side-1 snapshot, render into pane 2 host, swap back.
  const activeSnap = snapPaneState();
  const savedTab = { ...tab };
  try {
    if (savedTab.snap) restorePaneState(savedTab.snap);
    else { S.path = path; S.entries = []; S.selection = new Set(); S.view = tab.view || "list"; }
    second.innerHTML = "";
    const head = document.createElement("div"); head.className = "pane2-head";
    head.textContent = baseName(S.path);
    const body = document.createElement("div"); body.className = "pane2-body";
    body.textContent = "Loading…";
    second.append(head, body);
    let kids = S.entries && S.entries.length ? S.entries : null;
    if (!kids) {
      kids = await invoke("list_dir", { path: S.path, includeHidden: S.includeHidden });
      S.entries = kids;
    }
    W.sides[1].tabs[W.sides[1].shown] = { ...savedTab, path: S.path, view: S.view, snap: snapPaneState() };
    body.innerHTML = "";
    const ordered = sortEntries(kids);
    const isActiveSide = W.activeSide === 1;
    for (const entry of ordered.slice(0, 400)) {
      const row = document.createElement("div");
      row.className = "colrow pane2-row" + (S.selection.has(entry.path) ? " selected" : "") + (isActiveSide ? "" : " inactive-row");
      row.style.height = "26px";
      row.dataset.path = entry.path;
      const ic = document.createElement("span"); ic.className = "cicon";
      if (category(entry) === "image") {
        const img = document.createElement("img"); img.alt = ""; img.loading = "lazy"; img.draggable = false;
        img.style.width = "16px"; img.style.height = "16px"; img.style.objectFit = "cover"; img.style.borderRadius = "3px";
        img.src = convertFileSrc(entry.path);
        img.onerror = () => { ic.innerHTML = svgKind(entry, 16); };
        ic.appendChild(img);
      } else ic.innerHTML = svgKind(entry, 16);
      const nm = document.createElement("span"); nm.className = "fname"; nm.textContent = displayName(entry); nm.title = entry.name;
      const sz = document.createElement("span"); sz.className = "pane2-size";
      sz.textContent = entry.is_dir ? (entry.child_count != null ? entry.child_count + " items" : (S.sizes.has(entry.path) ? formatSize(S.sizes.get(entry.path)) : "")) : formatSize(entry.size);
      row.append(ic, nm, sz);
      row.addEventListener("click", async () => {
        if (W.activeSide !== 1) await activateSide(1);
        selectOnly(entry.path);
        renderAll(); renderInspector();
        renderSecondPane();
      });
      row.addEventListener("dblclick", async () => {
        if (W.activeSide !== 1) await activateSide(1);
        openEntry(entry);
      });
      body.appendChild(row);
    }
    const foot = document.createElement("div"); foot.className = "pane2-foot";
    foot.textContent = `${ordered.length} items · ${isActiveSide ? "active pane" : "click to activate"}`;
    body.appendChild(foot);
  } catch (e) {
    const body = second.querySelector(".pane2-body");
    if (body) body.textContent = String(e);
  } finally {
    restorePaneState(activeSnap);
  }
}
function paintSecondPaneList(kids) { this?.renderSecondPane?.(); }
function sidesTab(side) {
  const s = W.sides[side];
  return (s.tabs[s.shown] || s.tabs[0] || {});
}
function paintSecondPaneList(kids) {
  const second = $("content-2");
  if (!second) return;
  const body = second.querySelector(".pane2-body");
  if (!body) return;
  body.innerHTML = "";
  const ordered = [...kids].sort((a, b) => (a.is_dir === b.is_dir ? a.name.toLowerCase().localeCompare(b.name.toLowerCase()) : a.is_dir ? -1 : 1));
  const isActiveSide = W.activeSide === 1;
  for (const entry of ordered) {
    const row = document.createElement("div");
    row.className = "colrow pane2-row" + (isActiveSide ? "" : " inactive-row");
    row.style.height = "26px";
    row.dataset.path = entry.path;
    const ic = document.createElement("span"); ic.className = "cicon";
    if (category(entry) === "image") {
      const img = document.createElement("img"); img.alt = ""; img.loading = "lazy"; img.draggable = false;
      img.style.width = "16px"; img.style.height = "16px"; img.style.objectFit = "cover"; img.style.borderRadius = "3px";
      img.src = convertFileSrc(entry.path);
      img.onerror = () => { ic.innerHTML = svgKind(entry, 16); };
      ic.appendChild(img);
    } else ic.innerHTML = svgKind(entry, 16);
    const nm = document.createElement("span"); nm.className = "fname"; nm.textContent = displayName(entry); nm.title = entry.name;
    const sz = document.createElement("span"); sz.className = "pane2-size";
    sz.textContent = entry.is_dir ? (entry.child_count != null ? entry.child_count + " items" : "") : formatSize(entry.size);
    row.append(ic, nm, sz);
    row.addEventListener("click", async () => {
      if (W.activeSide !== 1) await activateSide(1);
      selectOnly(entry.path);
      S.focusIndex = (S.rows || []).findIndex((r) => r.entry.path === entry.path);
      renderAll(); renderInspector();
      renderSecondPane();
    });
    row.addEventListener("dblclick", async () => {
      if (W.activeSide !== 1) await activateSide(1);
      openEntry(entry);
    });
    body.appendChild(row);
  }
  const foot = document.createElement("div"); foot.className = "pane2-foot";
  foot.textContent = `${ordered.length} items · ${W.activeSide === 1 ? "active pane" : "click to activate"}`;
  body.appendChild(foot);
}
function renderSecondPanePlaceholder() { renderSecondPane(); }
function syncActiveTabPath() {
  ensureTab(W.activeSide);
  W.sides[W.activeSide].tabs[W.sides[W.activeSide].shown] = {
    ...(W.sides[W.activeSide].tabs[W.sides[W.activeSide].shown] || {}),
    path: S.path, view: S.view,
  };
  renderTabStrips();
  scheduleSaveSession();
}
/* Tab index math helpers (pure, unit-testable in spirit) */
function shownAfterClosing(shown, closed, newCount) {
  if (newCount <= 0) return 0;
  if (closed < shown) return shown - 1;
  if (closed === shown) return Math.min(closed, newCount - 1);
  return shown;
}

/* ---------------- init ---------------- */
(async function init() {
  initPrefsLoad();
  document.body.style.setProperty("--row-alt-alpha", S.alternateRows ? "1" : "0");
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
  refreshIndexStatus();
  // Dual pane session restore (sf-session-v1): restore saved layout/paths if present.
  try { restoreSession(); } catch (e) { /* fresh session */ }
  // Windows drives arrive separately so a dead network drive can't stall first paint.
  invoke("get_drives").then((drives) => {
    if (drives && drives.length) {
      S.places = S.places.concat(drives.filter((d) => !S.places.some((p) => p.path === d.path)));
      renderSidebar();
    }
  }).catch(() => {});
  let start = null;
  try { start = await invoke("initial_folder"); } catch (e) { /* ignore */ }
  if (!start) { try { start = await invoke("initial_path"); } catch (e) { /* ignore */ } }
  let startView = null;
  try { startView = await invoke("initial_view"); } catch (e) { /* ignore */ }
  if (startView && VIEW_KEYS.includes(startView)) S.view = startView;
  updateMaximized();
  ensureTab(W.activeSide);
  W.sides[W.activeSide].tabs[W.sides[W.activeSide].shown] = { path: (S._sessionPath || S.home || S.path || ""), view: S.view, sortKey: S.sortKey, sortDir: S.sortDir, past: [], future: [] };
  if (start) await navigate(start, false);
  else if (S._sessionPath) await navigate(S._sessionPath, false);
  else if (S.home) await navigate(S.home, false);
  else showState("error", "No home folder found", "Super Files could not determine your home directory.", true);
  renderTabStrips();
  if (W.dual) renderSecondPanePlaceholder();
  if (S.view === "columns") await setView("columns", false);
  else if (S.view === "disk") await setView("disk", false);
  else if (S.view === "gallery") await setView("gallery", false);
  else if (S.view === "icons") await setView("icons", false);
  else renderAll();
  setTimeout(() => renderListWindow(), 60);
})();
})();
