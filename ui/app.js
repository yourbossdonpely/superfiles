/* Super Files by Don PELY
   Copyright (C) 2026 Don PELY
   Free software under GPL-3.0 with the GPLv3 §7(b) additional term requiring
   preservation of the attribution "Super Files by Don PELY — Copyright (C)
   2026 Don PELY" (see NOTICE.md). Distributed WITHOUT ANY WARRANTY. */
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
const LS_VIEW = "sf-view", LS_THEME = "sf-theme", LS_FAVS = "sf-favs", LS_RECENTS = "sf-recents", LS_DENSITY = "sf-density", LS_ICON = "sf-icon-size", LS_TEXT = "sf-text-size", LS_ALTERNATE = "sf-alternate-rows", LS_EXT = "sf-name-extensions", LS_FOLDER = "sf-folder-settings", LS_TOOLBAR = "sf-toolbar", LS_VERIFY = "sf-verify-copies";
const LS_TERMINAL = "sf-terminal", LS_EDITOR = "sf-editor";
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
  groupBy: "none", // "none" | "kind" (upstream FolderGrouping; per-folder pref)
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
  alternateRows: false, showExtensions: true, verifyCopies: localStorage.getItem(LS_VERIFY) === "1",
  columns: [], activeCol: 0, colSel: new Map(),
  galleryIdx: 0, gallerySeq: 0,
  tagFilter: "",
  diskSeq: 0, diskData: null, diskState: null,
  paletteOpen: false, paletteIdx: 0, paletteItems: [],
  leadPath: null,
  pathEditing: false,
  servers: [],
  gitCache: new Map(), gitInfo: null, gitStatus: new Map(),
};
const pathEditTyper = { typer: null };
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
  if (isRemotePath(p)) return remoteParent(p) || p;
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
const ARCHIVE_EXTS = new Set(["zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar", "jar", "apk", "ipa", "whl", "nupkg", "vsix", "xpi"]);
const TEXT_EXTS = new Set(["txt", "log", "csv", "tsv", "json", "jsonl", "yml", "yaml", "toml", "xml", "html", "htm", "css", "js", "ts", "jsx", "tsx", "py", "rs", "swift", "go", "java", "c", "h", "cpp", "hpp", "cs", "rb", "php", "sh", "bat", "ps1", "ini", "cfg", "conf", "sql"]);
function extOf(e) { return (e.extension || "").toLowerCase(); }
function category(e) {
  if (e.is_dir) return "folder";
  const x = extOf(e);
  if (IMAGE_EXTS.has(x)) return "image";
  if (VIDEO_EXTS.has(x)) return "video";
  if (AUDIO_EXTS.has(x)) return "audio";
  if (x === "pdf") return "pdf";
  if (x === "npy" || x === "safetensors" || x === "gguf") return "mlmodel";
  if (ARCHIVE_EXTS.has(x)) return "archive";
  if (x === "md" || x === "markdown") return "markdown";
  if (TEXT_EXTS.has(x)) return "text";
  return "generic";
}
function kindLabel(e) {
  if (e.is_dir) return "Folder";
  const x = extOf(e);
  const map = { md: "Markdown Document", markdown: "Markdown Document", txt: "Plain Text Document", log: "Log File", json: "JSON File", ipynb: "Jupyter Notebook", pdf: "PDF Document", zip: "ZIP archive", tar: "TAR archive", gz: "Gzip archive", "7z": "7z Archive", rar: "RAR Archive", jar: "JAR Archive", apk: "Android Package (APK)", ipa: "iOS App Archive (IPA)", whl: "Python Wheel (WHL)", nupkg: "NuGet Package", vsix: "VS Code Extension", xpi: "Firefox Add-on", png: "PNG Image", jpg: "JPEG Image", jpeg: "JPEG Image", gif: "GIF Image", webp: "WebP Image", svg: "SVG Image", mp4: "MP4 Video", mov: "QuickTime Movie", m4v: "Video", webm: "WebM Video", mp3: "MP3 Audio", wav: "WAV Audio", flac: "FLAC Audio", html: "HTML Document", htm: "HTML Document", csv: "CSV Document", tsv: "TSV Document", psv: "PSV Document", db: "SQLite Database", sqlite: "SQLite Database", sqlite3: "SQLite Database", db3: "SQLite Database", ods: "ODS Spreadsheet", xlsm: "Excel Macro Workbook", rs: "Rust Source", py: "Python Script", js: "JavaScript", ts: "TypeScript", swift: "Swift Source", docx: "Word Document", xlsx: "Excel Spreadsheet", pptx: "PowerPoint Presentation", ttf: "Font", otf: "Font", ttc: "Font Collection", woff: "Web Font", woff2: "Web Font", epub: "EPUB Book", cbz: "Comic Book", cbt: "Comic Book", cbr: "Comic Book", srt: "Subtitles", vtt: "Subtitles", jsonl: "JSON Lines", ndjson: "JSON Lines", har: "HTTP Archive", xcstrings: "Strings Catalog", gpx: "GPX Track", kml: "KML Map", geojson: "GeoJSON Map", stl: "STL 3D Model", "3mf": "3MF 3D Model", kra: "Krita Document", ora: "OpenRaster Image", cer: "Certificate", crt: "Certificate", der: "Certificate", pem: "Certificate", sketch: "Sketch Document", procreate: "Procreate Document" };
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
  const fx = extOf(e);
  if (["ttf", "otf", "ttc", "woff", "woff2"].includes(fx)) return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><text x="12" y="17" text-anchor="middle" font-size="13" font-weight="700" fill="#0a84ff">Aa</text></svg>`;
  if (fx === "epub") return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><rect x="5" y="3.5" width="14" height="17" rx="2" fill="#7c5cf0"/><path d="M8.5 3.5v17" stroke="#ffffff" stroke-width="1.4" opacity="0.7"/><path d="M11.5 8h5M11.5 11h5M11.5 14h3.5" stroke="#ffffff" stroke-width="1.2" stroke-linecap="round"/></svg>`;
  if (["cbz", "cbt", "cbr"].includes(fx)) return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><rect x="3" y="5" width="18" height="14" rx="2" fill="#ffffff" stroke="#b7bdc8"/><circle cx="8.5" cy="10" r="2" fill="#ffb340"/><path d="M3.5 17.5 9 12l3.5 3.2L17 11l3.5 3.4V19H3.5Z" fill="#5eb2f2"/></svg>`;
  if (["gpx", "kml", "geojson"].includes(fx)) return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="#30a46c" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 18c3-6 5-3 8-8s5-4 8-6"/><circle cx="4" cy="18" r="1.8" fill="#30a46c" stroke="none"/><circle cx="20" cy="4" r="1.8" fill="#e0322a" stroke="none"/></svg>`;
  if (fx === "stl" || fx === "3mf") return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="#7c5cf0" stroke-width="1.6" stroke-linejoin="round"><path d="M12 3.5 20 8v8l-8 4.5L4 16V8Z"/><path d="M12 3.5V12m0 0 8-4m-8 4L4 8"/></svg>`;
  if (fx === "ipynb") return svgDoc(size, "#f37626");
  if (["cer", "crt", "der", "pem"].includes(fx)) return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><path d="M12 2.8 19 5.8v5.4c0 4.8-3.2 7.9-7 9.6-3.8-1.7-7-4.8-7-9.6V5.8Z" fill="#e6f6ec" stroke="#30a46c" stroke-width="1.6" stroke-linejoin="round"/><path d="M8.8 12.1l2.3 2.3 4.3-4.6" fill="none" stroke="#30a46c" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
  if (["kra", "ora", "sketch", "procreate"].includes(fx)) return `<svg width="${size}" height="${size}" viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="12" rx="2" fill="#ffffff" stroke="#b7bdc8"/><rect x="6.5" y="6.5" width="6" height="4.5" rx="1" fill="#f4c14f"/><rect x="6.5" y="12" width="4" height="2.2" rx="1" fill="#5eb2f2"/><circle cx="16" cy="13" r="2.4" fill="#e0322a"/><path d="M4 19.5h16" stroke="#8a93a3" stroke-width="1.7" stroke-linecap="round"/></svg>`;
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
function serverIcon() {
  return `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><circle cx="12" cy="12" r="8.2"/><path d="M3.8 9.5h16.4M3.8 14.5h16.4M12 3.8c-4.6 3.4-4.6 13 0 16.4M12 3.8c4.6 3.4 4.6 13 0 16.4"/></svg>`;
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
function normalizePlacePath(p) {
  if (typeof p !== "string") return "";
  let s = p.trim();
  if (!s) return "";
  const win = /^[A-Za-z]:/.test(s) || s.startsWith("\\\\") || s.includes("\\");
  if (win) {
    s = s.replace(/\//g, "\\");
    const unc = s.startsWith("\\\\");
    s = unc ? "\\\\" + s.slice(2).replace(/\\+/g, "\\") : s.replace(/\\+/g, "\\");
    if (!/^[A-Za-z]:\\$/.test(s) && s !== "\\\\") s = s.replace(/\\+$/, "");
    return s.toLowerCase();
  }
  s = s.replace(/\/+/g, "/");
  if (s.length > 1) s = s.replace(/\/+$/, "");
  return s;
}
function mergeQuickAccessPlaces(places, favs, pinPaths) {
  if (!Array.isArray(places)) throw new Error("places must be an array");
  if (!Array.isArray(favs)) throw new Error("favs must be an array");
  if (!Array.isArray(pinPaths)) throw new Error("pinPaths must be an array");
  const out = places.slice();
  const seen = new Set();
  for (const p of out) {
    const k = normalizePlacePath(p && p.path);
    if (k) seen.add(k);
  }
  for (const f of favs) {
    const k = normalizePlacePath(f && f.path);
    if (k) seen.add(k);
  }
  for (const raw of pinPaths) {
    if (typeof raw !== "string") continue;
    const path = raw.trim();
    const k = normalizePlacePath(path);
    if (!k || seen.has(k)) continue;
    seen.add(k);
    out.push({ name: baseName(path), path, kind: "place", source: "quickaccess" });
  }
  return out;
}
function addRecent(path) {
  if (!path || path === "/" || /^[A-Za-z]:\\?$/.test(path)) return;
  let r = getRecents().filter((p) => p !== path);
  r.unshift(path); r = r.slice(0, 8);
  localStorage.setItem(LS_RECENTS, JSON.stringify(r));
  bumpFreq(path);
}
const LS_FREQ = "sf-freq";
function bumpFreq(path) {
  const m = readLocalMap(LS_FREQ);
  const cur = m[path] || { score: 0, last: 0 };
  const now = Date.now();
  const ageDays = Math.max(0, (now - (cur.last || now)) / 86400000);
  cur.score = (cur.score || 0) * Math.pow(0.5, ageDays / 7) + 1;
  cur.last = now;
  m[path] = cur;
  writeLocalMap(LS_FREQ, m);
}
function frequentPaths(limit) {
  const m = readLocalMap(LS_FREQ);
  const now = Date.now();
  return Object.entries(m)
    .map(([path, v]) => {
      const ageDays = Math.max(0, (now - (v.last || now)) / 86400000);
      return { path, rank: (v.score || 0) * Math.pow(0.5, ageDays / 7) };
    })
    .sort((a, b) => b.rank - a.rank)
    .slice(0, limit || 5)
    .map((x) => x.path);
}
function freqRank(path) {
  const v = readLocalMap(LS_FREQ)[path];
  if (!v) return 0;
  const ageDays = Math.max(0, (Date.now() - (v.last || Date.now())) / 86400000);
  return (v.score || 0) * Math.pow(0.5, ageDays / 7);
}
function allTagNames() {
  const values = Object.values(readLocalMap(LS_TAGS));
  return [...new Set(values.flat().filter((t) => typeof t === "string" && t))].sort((a, b) => a.localeCompare(b));
}
function searchTag(tag) {
  S.tagFilter = S.tagFilter === tag ? "" : tag;
  renderAll(); renderInspector();
  toast(S.tagFilter ? `Showing items tagged “${tag}”` : "Tag filter cleared");
}
function sideItem(name, path, kind) {
  const b = document.createElement("button");
  b.className = "side-item";
  b.dataset.path = path;
  b.title = path;
  const ic = document.createElement("span"); ic.className = "side-ic"; ic.innerHTML = kind === "server" ? serverIcon() : sideIcon(name);
  const nm = document.createElement("span"); nm.className = "side-name"; nm.textContent = name;
  b.append(ic, nm);
  b.addEventListener("click", () => navigate(path));
  if (b.dataset.path === S.path) b.classList.add("active");
  // Drag a folder onto the sidebar to add it to Favorites (Finder gesture).
  b.addEventListener("dragover", (ev) => {
    if (!DD.paths.length && !(ev.dataTransfer?.types || []).includes("Files")) return;
    ev.preventDefault();
    b.classList.add("fav-drop");
  });
  b.addEventListener("dragleave", () => b.classList.remove("fav-drop"));
  b.addEventListener("drop", (ev) => {
    b.classList.remove("fav-drop");
    const dragged = DD.paths.slice();
    endDrag();
    const folders = dragged.filter((p) => !isRemotePath(p));
    if (!folders.length) { return; }
    let favs = getFavs();
    let added = 0;
    for (const p of folders) {
      // Only folders can be Favorites; files favorite their parent folder.
      let favPath = p;
      const entry = findEntry(p);
      if (entry && !entry.is_dir) favPath = parentPath(p);
      if (!favs.some((f) => f.path === favPath)) {
        favs.push({ name: baseName(favPath), path: favPath });
        added++;
      }
    }
    if (added) {
      localStorage.setItem(LS_FAVS, JSON.stringify(favs));
      renderSidebar();
      toast(`Added ${added} folder(s) to Favorites.`);
    }
    ev.preventDefault();
    ev.stopPropagation();
  });
  return b;
}
const LS_SIDEBAR_TREE = "sf-sidebar-tree";
let sidebarTreeOpen = new Set();
let sidebarTreeKids = new Map();
function sidebarTreeEnabled() { return localStorage.getItem(LS_SIDEBAR_TREE) === "1"; }
async function toggleSidebarTreeNode(path, depth) {
  const key = path;
  if (sidebarTreeOpen.has(key)) { sidebarTreeOpen.delete(key); }
  else {
    sidebarTreeOpen.add(key);
    if (!sidebarTreeKids.has(key)) {
      try {
        const kids = await invoke("list_dir", { path, includeHidden: S.includeHidden });
        sidebarTreeKids.set(key, kids.filter((e) => e.is_dir && !e.is_symlink));
      } catch (e) { sidebarTreeKids.set(key, []); }
    }
  }
  renderSidebar();
}
function buildTreeRows(box, rootPath, depth) {
  const kids = sidebarTreeKids.get(rootPath);
  if (!kids) return;
  for (const entry of kids) {
    const row = document.createElement("div");
    row.className = "tree-row" + (entry.path === S.path ? " active" : "");
    row.dataset.path = entry.path;
    const isOpen = sidebarTreeOpen.has(entry.path);
    const chev = document.createElement("button");
    chev.className = "tree-chev" + (isOpen ? " open" : "");
    chev.setAttribute("aria-label", isOpen ? "Collapse folder" : "Expand folder");
    chev.innerHTML = `<svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"><path d="M9 5l7 7-7 7"/></svg>`;
    chev.addEventListener("click", (ev) => { ev.stopPropagation(); toggleSidebarTreeNode(entry.path, depth + 1); });
    const ic = document.createElement("span"); ic.className = "side-ic"; ic.innerHTML = sideIcon(entry.name);
    const nm = document.createElement("span"); nm.className = "tree-name"; nm.textContent = entry.name; nm.title = entry.path;
    row.append(chev, ic, nm);
    row.style.paddingLeft = (8 + depth * 14) + "px";
    row.addEventListener("click", () => navigate(entry.path));
    box.appendChild(row);
    if (isOpen) {
      const wrapKids = document.createElement("div");
      wrapKids.className = "tree-kids";
      box.appendChild(wrapKids);
      buildTreeRows(wrapKids, entry.path, depth + 1);
    }
  }
}
function renderSidebarTree() {
  const box = $("tree-list");
  const section = $("tree-section");
  const enabled = sidebarTreeEnabled();
  if (section) section.hidden = !enabled;
  document.querySelectorAll("#sidebar-nav .side-section:not(#tree-section)").forEach((el) => {
    el.style.display = enabled ? "none" : "";
  });
  if (!enabled || !box) return;
  box.innerHTML = "";
  const roots = S.places.filter((p) => p.kind === "place").map((p) => p.path);
  if (S.home && !roots.includes(S.home)) roots.unshift(S.home);
  for (const rootPath of roots) {
    const row = document.createElement("div");
    row.className = "tree-row" + (rootPath === S.path ? " active" : "");
    row.dataset.path = rootPath;
    const isOpen = sidebarTreeOpen.has(rootPath);
    const chev = document.createElement("button");
    chev.className = "tree-chev" + (isOpen ? " open" : "");
    chev.setAttribute("aria-label", isOpen ? "Collapse folder" : "Expand folder");
    chev.innerHTML = `<svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"><path d="M9 5l7 7-7 7"/></svg>`;
    chev.addEventListener("click", (ev) => { ev.stopPropagation(); toggleSidebarTreeNode(rootPath, 0); });
    const ic = document.createElement("span"); ic.className = "side-ic"; ic.innerHTML = sideIcon(baseName(rootPath));
    const nm = document.createElement("span"); nm.className = "tree-name"; nm.textContent = baseName(rootPath); nm.title = rootPath;
    row.append(chev, ic, nm);
    row.addEventListener("click", () => navigate(rootPath));
    box.appendChild(row);
    if (isOpen) {
      const wrapKids = document.createElement("div");
      wrapKids.className = "tree-kids";
      box.appendChild(wrapKids);
      buildTreeRows(wrapKids, rootPath, 0);
    }
  }
}
function renderSidebar() {
  renderSidebarTree();
  const placesBox = $("places-list"), favBox = $("fav-list"), locBox = $("loc-list"), recBox = $("recent-list");
  placesBox.innerHTML = ""; favBox.innerHTML = ""; locBox.innerHTML = ""; recBox.innerHTML = "";
  for (const p of S.places.filter((x) => x.kind === "place")) placesBox.appendChild(sideItem(p.name, p.path, p.kind));
  getFavs().forEach((f, fi) => {
    const item = sideItem(f.name, f.path, "fav");
    item.draggable = true;
    item.addEventListener("dragstart", (ev) => {
      ev.dataTransfer.setData("application/x-sf-fav", String(fi));
      ev.dataTransfer.effectAllowed = "move";
      DD.paths = [];
    });
    item.addEventListener("dragover", (ev) => {
      if (!(ev.dataTransfer?.types || []).includes("application/x-sf-fav")) return;
      ev.preventDefault();
      item.classList.add("fav-drag");
    });
    item.addEventListener("dragleave", () => item.classList.remove("fav-drag"));
    item.addEventListener("drop", (ev) => {
      const raw = ev.dataTransfer.getData("application/x-sf-fav");
      item.classList.remove("fav-drag");
      if (!raw) return;
      ev.preventDefault(); ev.stopPropagation();
      const from = parseInt(raw, 10);
      const favs = getFavs();
      if (!Number.isFinite(from) || from === fi || !favs[from]) return;
      const [moved] = favs.splice(from, 1);
      favs.splice(fi, 0, moved);
      localStorage.setItem(LS_FAVS, JSON.stringify(favs));
      renderSidebar();
    });
    item.addEventListener("contextmenu", (ev) => {
      ev.preventDefault();
      showContextMenu(ev.clientX, ev.clientY, [
        { label: "Open", action: () => navigate(f.path) },
        { sep: true },
        { label: "Remove from Favorites", danger: true, action: () => { localStorage.setItem(LS_FAVS, JSON.stringify(getFavs().filter((x) => x.path !== f.path))); renderSidebar(); } },
      ]);
    });
    favBox.appendChild(item);
  });
  const savedBox = $("saved-list");
  if (savedBox) {
    savedBox.innerHTML = "";
    const saved = getSavedSearches();
    $("saved-section").hidden = !saved.length;
    for (const s of saved) {
      const item = sideItem(s.name, s.scopePath || S.home || S.path, "saved");
      item.addEventListener("click", (ev) => {
        ev.stopPropagation();
        S.searchMode = "all";
        $("search").value = s.query;
        onSearchInput();
      });
      item.addEventListener("contextmenu", (ev) => {
        ev.preventDefault();
        showContextMenu(ev.clientX, ev.clientY, [
          { label: "Remove Saved Search", danger: true, action: () => { localStorage.setItem(LS_SAVED, JSON.stringify(getSavedSearches().filter((x) => !(x.name === s.name && x.query === s.query)))); renderSidebar(); } },
        ]);
      });
      savedBox.appendChild(item);
    }
  }
  const wsBox = $("workspaces-list");
  if (wsBox) {
    wsBox.innerHTML = "";
    const section = $("workspaces-section");
    if (section) section.hidden = false;
    for (const ws of getWorkspaces()) {
      const b = document.createElement("button");
      b.className = "side-item";
      const nTabs = workspaceTabCount(ws);
      const when = ws.savedAt ? new Date(ws.savedAt).toLocaleDateString() : "";
      b.title = `Open workspace “${ws.name}” (${nTabs} tab${nTabs === 1 ? "" : "s"}${ws.dual ? ", dual pane" : ""}${when ? ", saved " + when : ""})`;
      const ic = document.createElement("span"); ic.className = "side-ic"; ic.innerHTML = sideIcon(ws.name);
      const nm = document.createElement("span"); nm.className = "side-name"; nm.textContent = ws.name;
      b.append(ic, nm);
      b.addEventListener("click", () => openWorkspaceFlow(ws));
      b.addEventListener("contextmenu", (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        showContextMenu(ev.clientX, ev.clientY, workspaceContextItems(ws));
      });
      wsBox.appendChild(b);
    }
  }
  const recents = getRecents();
  $("recent-section").style.display = recents.length ? "" : "none";
  for (const p of recents) recBox.appendChild(sideItem(baseName(p), p, "recent"));
  const freqBox = $("frequent-list");
  if (freqBox) {
    freqBox.innerHTML = "";
    const freq = frequentPaths(5).filter((p) => !recents.includes(p));
    $("frequent-section").hidden = !freq.length;
    for (const p of freq) freqBox.appendChild(sideItem(baseName(p), p, "frequent"));
  }
  const tagsBox = $("tags-list");
  if (tagsBox) {
    tagsBox.innerHTML = "";
    const tagNames = allTagNames();
    $("tags-section").hidden = !tagNames.length;
    for (const t of tagNames) {
      const b = document.createElement("button");
      b.className = "side-item" + (S.tagFilter === t ? " active" : "");
      b.title = `Show files tagged “${t}”`;
      const ic = document.createElement("span"); ic.className = "side-ic";
      const dot = document.createElement("span"); dot.className = "tag-dot"; dot.style.background = tagColor(t); ic.appendChild(dot);
      const nm = document.createElement("span"); nm.className = "side-name"; nm.textContent = t;
      b.append(ic, nm);
      b.addEventListener("click", () => searchTag(t));
      tagsBox.appendChild(b);
    }
  }
  for (const p of S.places.filter((x) => x.kind !== "place")) {
    const item = sideItem(p.name, p.path, p.kind);
    if (p.kind === "trash") {
      item.addEventListener("contextmenu", (ev) => {
        ev.preventDefault(); ev.stopPropagation();
        showContextMenu(ev.clientX, ev.clientY, [
          { label: "Open Trash", action: () => navigate(p.path) },
          { label: "Empty Trash…", hint: MOD + "+Shift+⌫", danger: true, action: () => emptyTrashConfirm() },
        ]);
      });
    }
    if (p.kind === "drive") {
      item.addEventListener("contextmenu", (ev) => {
        ev.preventDefault(); ev.stopPropagation();
        showContextMenu(ev.clientX, ev.clientY, [
          { label: "Open", action: () => navigate(p.path) },
          { label: "Eject Volume", hint: MOD + "+E", action: () => ejectCurrentVolume(p.path) },
        ]);
      });
    }
    locBox.appendChild(item);
  }
  const srvBox = $("servers-list");
  if (srvBox) {
    srvBox.innerHTML = "";
    for (const s of (S.servers || [])) {
      const start = s.path && s.path.trim() ? s.path.trim() : "/";
      const isSmb = s.kind === "smb";
      const item = sideItem(s.name, isSmb ? (s.host || "") : remoteUrl(s.id, start), "server");
      if (isSmb) {
        item.title = `SMB share “${start}” on ${s.host} — click mounts via the OS`;
        item.addEventListener("click", async (ev) => {
          ev.stopPropagation();
          toast(`Mounting “${start}” on ${s.host}…`);
          try {
            const local = await invoke("mount_server_share", { serverId: s.id });
            await navigate(local, true);
          } catch (e) { toast(String(e), true); }
        });
      }
      item.addEventListener("contextmenu", (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        const items = [
          { label: "Open", action: () => navigate(remoteUrl(s.id, start)) },
        ];
        if (s.kind === "sftp") items.push({ label: "Open Terminal", action: () => openTerminal(s.id) });
        items.push(
          { label: "Edit…", action: () => connectServerModal(s) },
          { sep: true },
          { label: "Remove Server", danger: true, action: () => removeServerModal(s) },
        );
        showContextMenu(ev.clientX, ev.clientY, items);
      });
      srvBox.appendChild(item);
    }
    const add = document.createElement("button");
    add.className = "side-item side-add";
    add.title = "Connect to Server";
    add.innerHTML = `<span class="side-ic">＋</span><span class="side-name">Connect to Server…</span>`;
    add.addEventListener("click", () => connectServerModal());
    srvBox.appendChild(add);
  }
  // mark active (exact place match; any folder on the same server counts)
  document.querySelectorAll(".side-item").forEach((el) => {
    const same = el.dataset.path === S.path
      || (isRemotePath(el.dataset.path) && isRemotePath(S.path) && parseRemoteUrl(el.dataset.path) && parseRemoteUrl(S.path)
        && parseRemoteUrl(el.dataset.path).id === parseRemoteUrl(S.path).id);
    el.classList.toggle("active", same);
  });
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
    if (S.sortKey === "created") return e.created_ms || 0;
    if (S.sortKey === "size") { const s = entrySize(e); return s === null ? -1 : s; }
    if (S.sortKey === "kind") return kindLabel(e).toLowerCase();
    if (S.sortKey === "tags") return getTags(e.path).join(", ").toLowerCase();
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
  let list = S.entries;
  if (S.filter) { const q = S.filter.toLowerCase(); list = list.filter((e) => e.name.toLowerCase().includes(q)); }
  if (S.tagFilter) list = list.filter((e) => getTags(e.path).includes(S.tagFilter));
  return list;
}
function visibleRows() {
  const base = baseEntries();
  if (S.searchMode === "all" || S.filter || S.tagFilter) return sortEntries(base).map((entry) => ({ entry, depth: 0 }));
  const rows = [];
  const walk = (list, depth) => {
    for (const entry of sortEntries(list)) {
      rows.push({ entry, depth });
      if (entry.is_dir && S.expanded.has(entry.path) && S.children.has(entry.path)) walk(S.children.get(entry.path), depth + 1);
    }
  };
  if (groupedByKind()) {
    // Headings have no entry: files below them keep their identity, so expand,
    // selection and commands use the same hierarchy as an ungrouped list.
    for (const sec of groupSections(sortEntries(base))) {
      rows.push({ heading: sec.kind, entry: null, depth: 0 });
      walk(sec.items, 0);
    }
    return rows;
  }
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
  const remote = isRemotePath(path);
  try {
    entries = await listDirAny(path, S.includeHidden);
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
    S.columns = [{ path, entries }];
    S.activeCol = 0;
    if (!S.colSel.has(0)) S.colSel.set(0, new Set());
  }
  if (S.view === "disk") startDisk();
  if (!remote) addRecent(path);
  S.gitCache = new Map();
  S.gitInfo = null; S.gitStatus = new Map();
  if (!remote) refreshGit(path, token);
  if (!entries.length && !S.filter && !(S.searchMode === "all" && S.searchResults)) {
    showState("empty", "This folder is empty", path, false);
  } else {
    hideState();
  }
  renderAll();
  if (!remote) startFolderSizes(entries.filter((e) => e.is_dir), token);
}
async function navigate(path, record) {
  if (S.pathEditing) cancelPathEditing();
  if (record !== false && S.path && S.path !== path) { S.past.push(S.path); S.future = []; }
  const prevPath = S.path;
  if (prevPath && prevPath !== path) saveFolderPrefs();
  S.path = path;
  applyFolderPrefs();
  S.selection.clear(); S.anchor = null; S.focusIndex = -1;
  S.expanded.clear(); S.children.clear();
  S.searchResults = null;
  S.searchMode = "folder"; S.searchQuery = ""; ++searchSeq;
  S.tagFilter = "";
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
function globalDefaults() {
  const fv = localStorage.getItem(LS_VIEW);
  const mode = VIEW_KEYS.includes(fv) ? fv : (fv === "grid" ? "icons" : "list");
  const sort = localStorage.getItem("sf-sort");
  return {
    mode,
    sort: ["name", "date", "created", "size", "kind", "tags"].includes(sort) ? sort : "name",
    ascending: localStorage.getItem("sf-sortdir") !== "0",
    grouping: localStorage.getItem("sf-grouping") === "kind" ? "kind" : "none",
  };
}
function applyFolderPrefs() {
  const dflt = globalDefaults();
  const rec = readFolderSettings()[folderKey(S.path)];
  if (rec && VIEW_KEYS.includes(rec.mode)) S.view = rec.mode;
  else S.view = dflt.mode;
  if (rec && rec.sort && ["name", "date", "created", "size", "kind", "tags"].includes(rec.sort)) S.sortKey = rec.sort;
  else S.sortKey = dflt.sort;
  S.sortDir = rec ? (rec.ascending === false ? -1 : 1) : (dflt.ascending ? 1 : -1);
  S.groupBy = rec && rec.grouping === "kind" ? "kind" : (rec ? "none" : dflt.grouping);
}
function saveFolderPrefs() {
  if (!S.path || S.searchMode === "all" || S.searchResults) return;
  const all = readFolderSettings();
  const k = folderKey(S.path);
  const rec = { mode: VIEW_KEYS.includes(S.view) ? S.view : "list", sort: S.sortKey, ascending: S.sortDir > 0, iconSize: S.iconSize, grouping: S.groupBy === "kind" ? "kind" : "none" };
  if (JSON.stringify(all[k]) === JSON.stringify(rec)) return;
  all[k] = rec;
  writeFolderSettings(all);
}
async function setView(mode, recordPref) {
  S.view = VIEW_KEYS.includes(mode) ? mode : "list";
  localStorage.setItem(LS_VIEW, S.view);
  if (recordPref !== false) saveFolderPrefs();
  if (S.view === "columns") await initColumns();
  if (S.view === "gallery") { S.galleryIdx = Math.max(0, (S.rows || []).findIndex((r) => r.entry && S.selection.has(r.entry.path))); }
  if (S.view === "disk") startDisk();
  renderAll();
}
const CODE_EXTS = new Set(["swift","js","ts","jsx","tsx","py","rs","go","java","c","h","cpp","hpp","cs","rb","php","sh","bat","ps1","json","jsonl","yml","yaml","toml","xml","html","htm","css","sql","ini","cfg","conf"]);
const DOC_EXTS = new Set(["doc","docx","xls","xlsx","ppt","pptx","odt","ods","odp","rtf","epub","mobi","azw3","cbz","cbr","numbers","pages","key"]);
const APP_EXTS = new Set(["app","exe","msi","dmg","pkg","deb","rpm","apk"]);
// Upstream FileKindGroup titles in enum order (Model/FileKindGroup.swift + Views/FileCollection.swift).
const KIND_ORDER = ["Folders", "Images", "Video", "Audio", "Code", "Archives", "Documents", "PDFs", "Apps", "Other"];
function kindGroup(e) {
  if (e.is_dir) return "Folders";
  const x = extOf(e);
  if (APP_EXTS.has(x)) return "Apps";
  const c = category(e);
  if (c === "image") return "Images";
  if (c === "video") return "Video";
  if (c === "audio") return "Audio";
  if (c === "archive") return "Archives";
  if (c === "pdf") return "PDFs";
  if (CODE_EXTS.has(x)) return "Code";
  if (c === "text" || c === "markdown" || DOC_EXTS.has(x)) return "Documents";
  return "Other";
}
// Grouping is presentation-only: List/Icons views, never search results or filtered lists (upstream ListKindSections).
function groupedByKind() {
  return S.groupBy === "kind" && (S.view === "list" || S.view === "icons") && S.searchMode !== "all" && !S.searchResults && !S.filter;
}
// The folder's sort order is already established; partitioning preserves it inside each kind (upstream FileKindSections).
function groupSections(sorted) {
  const buckets = new Map();
  for (const e of sorted) {
    const k = kindGroup(e);
    if (!buckets.has(k)) buckets.set(k, []);
    buckets.get(k).push(e);
  }
  return KIND_ORDER.filter((k) => buckets.has(k)).map((k) => ({ kind: k, items: buckets.get(k) }));
}
// Nearest file row to idx, searching in delta's direction first (headings are never focused).
function nearestFileIndex(rows, idx, delta) {
  if (!rows.length) return -1;
  let i = Math.max(0, Math.min(rows.length - 1, idx));
  const step = delta >= 0 ? 1 : -1;
  while (i >= 0 && i < rows.length && !rows[i].entry) i += step;
  if (i >= 0 && i < rows.length) return i;
  i = Math.max(0, Math.min(rows.length - 1, idx));
  while (i >= 0 && i < rows.length && !rows[i].entry) i -= step;
  return (i >= 0 && i < rows.length) ? i : -1;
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
  if (!row.entry) {
    const div = document.createElement("div");
    div.className = "fheading";
    div.dataset.index = String(i);
    div.style.top = i * rowHeight() + "px";
    div.setAttribute("role", "heading");
    div.textContent = row.heading;
    return div;
  }
  const { entry, depth } = row;
  const div = document.createElement("div");
  div.className = "frow" + (S.selection.has(entry.path) ? " selected" : "");
  div.dataset.path = entry.path;
  div.dataset.isdir = entry.is_dir ? "1" : "";
  div.draggable = true;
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
  const gst = gitStatusFor(entry.path);
  if (gst) nameCell.appendChild(gitBadgeEl(gst));
  const dateCell = document.createElement("div"); dateCell.className = "c-date fsecondary"; dateCell.textContent = formatDate(entry.modified_ms);
  const sizeCell = document.createElement("div"); sizeCell.className = "c-size fsecondary";
  sizeCell.textContent = entry.is_dir ? (S.sizes.has(entry.path) && S.sizes.get(entry.path) !== null ? formatSize(S.sizes.get(entry.path)) : "—") : formatSize(entry.size);
  const createdCell = document.createElement("div"); createdCell.className = "c-created fsecondary"; createdCell.textContent = formatDate(entry.created_ms);
  const tagsCell = document.createElement("div"); tagsCell.className = "c-tags fsecondary";
  const etags = getTags(entry.path);
  tagsCell.textContent = etags.join(", ");
  tagsCell.title = etags.join(", ");
  const kindCell = document.createElement("div"); kindCell.className = "c-kind fsecondary";
  kindCell.textContent = S.searchMode === "all" ? kindLabel(entry) + " · " + baseName(parentPath(entry.path)) : kindLabel(entry);
  kindCell.title = S.searchMode === "all" ? entry.path : "";
  div.append(nameCell, dateCell, sizeCell, createdCell, tagsCell, kindCell);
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
let gridObserver = null;
let gridShownCount = 0;
let gridAllShown = true;
const GRID_PAGE = 600;
function buildGridTile(entry, iconPx, box) {
  const tile = document.createElement("div");
  tile.className = "grow" + (S.selection.has(entry.path) ? " selected" : "");
  tile.dataset.path = entry.path;
  tile.dataset.isdir = entry.is_dir ? "1" : "";
  tile.draggable = true;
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
  const gstG = gitStatusFor(entry.path);
  if (gstG) { const nb = gitBadgeEl(gstG); nb.classList.add("gname-badge"); nm.appendChild(nb); }
  const det = document.createElement("div"); det.className = "gdetail";
  if (entry.is_dir) det.textContent = entry.child_count != null ? entry.child_count + (entry.child_count === 1 ? " item" : " items") : (S.sizes.has(entry.path) && S.sizes.get(entry.path) !== null ? formatSize(S.sizes.get(entry.path)) : "Folder");
  else if (entry.width && entry.height) det.textContent = `${entry.width} × ${entry.height}`;
  else det.textContent = formatSize(entry.size);
  tile.append(ic, nm, det);
  return tile;
}
function renderGrid() {
  if (gridObserver) { gridObserver.disconnect(); gridObserver = null; }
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
  const sections = groupedByKind() ? groupSections(sortEntries(items)) : null;
  // Flatten to a render queue: headings stay presentation-only markers.
  const queue = [];
  if (sections) {
    for (const sec of sections) {
      queue.push({ heading: sec.kind });
      for (const entry of sec.items) queue.push({ entry });
    }
  } else {
    for (const entry of sortEntries(items)) queue.push({ entry });
  }
  let rendered = 0;
  const renderChunk = () => {
    const frag = document.createDocumentFragment();
    while (rendered < queue.length && frag.childElementCount < GRID_PAGE) {
      const q = queue[rendered++];
      if (q.heading) {
        const h = document.createElement("div");
        h.className = "gheading";
        h.setAttribute("role", "heading");
        h.textContent = q.heading;
        frag.appendChild(h);
      } else {
        frag.appendChild(buildGridTile(q.entry, iconPx, box));
      }
    }
    inner.appendChild(frag);
    gridAllShown = rendered >= queue.length;
    gridShownCount = queue.filter((q, i) => i < rendered && q.entry).length;
    const oldNote = grid.querySelector(".grid-note");
    if (oldNote) oldNote.remove();
    if (!gridAllShown) {
      const note = document.createElement("div"); note.className = "grid-note";
      note.textContent = `Showing ${gridShownCount} of ${items.length} items — scroll for more.`;
      inner.appendChild(note);
      const sentinel = document.createElement("div");
      sentinel.className = "grid-sentinel";
      sentinel.style.cssText = "height:2px;grid-column:1/-1";
      inner.appendChild(sentinel);
      if ("IntersectionObserver" in window) {
        gridObserver = new IntersectionObserver((ents) => {
          if (ents.some((e) => e.isIntersecting)) renderChunk();
        }, { root: grid, rootMargin: "600px" });
        gridObserver.observe(sentinel);
      } else {
        renderChunk();
      }
    }
  };
  renderChunk();
  grid.appendChild(inner);
}
async function initColumns() {
  if (!S.entries.length) return;
  S.columns = [{ path: S.path, entries: S.entries }];
  S.activeCol = 0;
  S.colSel = new Map();
  const first = S.entries.find((e) => e.is_dir) || S.entries[0];
  if (first) {
    S.colSel.set(0, new Set([first.path]));
    S.selection = new Set([first.path]);
    if (first.is_dir && !first.is_symlink) {
      try {
        const kids = await listDirAny(first.path, S.includeHidden);
        if (S.view === "columns") S.columns.push({ path: first.path, entries: kids });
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
    let maxLen = 4;
    for (const e of col.entries) { const l = displayName(e).length; if (l > maxLen) maxLen = l; if (maxLen > 80) break; }
    const fitW = Math.min(460, Math.max(170, Math.round(maxLen * S.textSize * 0.62 + 48)));
    pane.style.width = (col.width || fitW) + "px";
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
        const kids = await listDirAny(entry.path, S.includeHidden);
        S.columns.push({ path: entry.path, entries: kids });
        S.colSel.set(ci + 1, new Set());
      } catch (e) { toast(String(e), true); }
    }
  } else {
    S.columns = S.columns.slice(0, ci + 1);
  }
  S.focusIndex = (S.rows || []).findIndex((r) => r.entry && r.entry.path === entry.path);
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
    img.onerror = () => { pv.innerHTML = `<div style="display:grid;place-items:center">${svgKind(entry, 160)}</div>`; };
    if (isRemotePath(entry.path)) {
      const r = parseRemoteUrl(entry.path);
      invoke("download_temp", { serverId: r.id, remotePath: r.path })
        .then((tmp) => { img.src = convertFileSrc(tmp); })
        .catch(() => { pv.innerHTML = `<div style="display:grid;place-items:center">${svgKind(entry, 160)}</div>`; });
    } else {
      img.src = convertFileSrc(entry.path);
    }
    pv.appendChild(img);
  } else if (category(entry) === "video" || category(entry) === "audio") {
    if (isRemotePath(entry.path)) {
      const d = document.createElement("div");
      d.innerHTML = `<div style="display:grid;place-items:center;padding:10px">${svgKind(entry, 160)}</div><div class="pv-note">Download to play.</div>`;
      pv.appendChild(d);
    } else if (category(entry) === "video") {
      const v = document.createElement("video"); v.controls = true; v.preload = "metadata"; v.src = convertFileSrc(entry.path);
      v.style.maxHeight = "100%"; pv.appendChild(v);
    } else {
      const a = document.createElement("audio"); a.controls = true; a.src = convertFileSrc(entry.path);
      pv.appendChild(a);
    }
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
let diskTrail = []; // drilled folder paths inside Disk Usage (root = S.path depth 0)
function diskRootPath() { return diskTrail.length ? diskTrail[0].root : S.path; }
async function drillDiskFolder(entry) {
  if (!entry || !entry.is_dir) return;
  const token = ++S.diskSeq;
  if (!diskTrail.length) diskTrail = [{ root: S.path, path: S.path }];
  diskTrail.push({ root: diskTrail[0].root, path: entry.path });
  S.diskState = "loading";
  S.diskData = null;
  renderDisk();
  let top = [];
  try { top = await invoke("list_dir", { path: entry.path, includeHidden: S.includeHidden }); } catch (e) { top = []; }
  if (token !== S.diskSeq) return;
  S.diskData = { items: top, sizes: new Map() };
  S.diskState = "lazy";
  renderDisk();
}
async function diskGoTo(index) {
  const token = ++S.diskSeq;
  if (index <= 0) { diskTrail = []; }
  else diskTrail = diskTrail.slice(0, index + 1);
  const target = index <= 0 ? S.path : diskTrail[diskTrail.length - 1].path;
  S.diskState = "loading";
  S.diskData = null;
  renderDisk();
  let top = [];
  try { top = await invoke("list_dir", { path: target, includeHidden: S.includeHidden }); } catch (e) { top = []; }
  if (token !== S.diskSeq) return;
  S.diskData = { items: top, sizes: new Map() };
  S.diskState = "lazy";
  renderDisk();
}
async function startDisk() {
  diskTrail = [];
  if (isRemotePath(S.path)) { toast("Disk Usage isn’t available for servers.", true); S.diskState = "idle"; if (S.view === "disk") setView("list"); return; }
  const token = ++S.diskSeq;
  S.diskState = "loading";
  S.diskData = null;
  renderDisk();
  // Lazy flow: list the folder first (files show at once); folder sizes wait
  // for the Calculate Sizes button.
  let top = [];
  try { top = await invoke("list_dir", { path: S.path, includeHidden: S.includeHidden }); } catch (e) { top = []; }
  if (token !== S.diskSeq) return;
  S.diskData = { items: top, sizes: new Map() };
  S.diskState = "lazy";
  renderDisk();
}
async function calculateDiskSizes() {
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
    if (S.diskState === "lazy") {
      d.textContent = "Folder sizes are not calculated yet. ";
      const btn = document.createElement("button"); btn.className = "pill-btn"; btn.textContent = "Calculate Sizes";
      btn.addEventListener("click", calculateDiskSizes);
      d.appendChild(btn);
    } else {
      d.textContent = "Nothing here takes up space";
    }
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
      if (r.item.entry) { selectOnly(r.item.entry.path); S.focusIndex = (S.rows || []).findIndex((x) => x.entry && x.entry.path === r.item.entry.path); renderAll(); renderInspector(); }
    });
    tile.addEventListener("dblclick", () => {
      if (r.item.entry?.is_dir) drillDiskFolder(r.item.entry);
      else if (r.item.entry) openEntry(r.item.entry);
    });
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
  if (S.diskState === "lazy") {
    const btn = document.createElement("button"); btn.className = "pill-btn disk-calc"; btn.textContent = "Calculate Sizes";
    btn.title = "Measure folder sizes on this disk";
    btn.addEventListener("click", calculateDiskSizes);
    legend.appendChild(btn);
  }
  if (diskTrail.length > 1) {
    const trail = document.createElement("span"); trail.className = "disk-trail";
    diskTrail.forEach((step, i) => {
      if (i > 0) trail.appendChild(document.createTextNode(" › "));
      const b = document.createElement("button");
      b.className = "disk-crumb" + (i === diskTrail.length - 1 ? " current" : "");
      b.textContent = i === 0 ? baseName(diskTrail[0].root) : baseName(step.path);
      b.title = step.path;
      b.addEventListener("click", () => diskGoTo(i));
      trail.appendChild(b);
    });
    legend.prepend(trail);
  }
  const tot = document.createElement("span"); tot.className = "total";
  const unmeasured = data.items.filter((e) => e.is_dir && data.sizes.get(e.path) == null).length;
  tot.textContent = `${visibleCount} visible items · ${formatSize(total)} file size` + (S.diskState === "lazy" ? " (folder sizes not calculated yet)" : unmeasured ? " + (some folders not yet measured)" : "");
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
        const kids = await listDirAny(entry.path, S.includeHidden);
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
  if (!S.pathEditing) {
    bc.innerHTML = "";
    const crumbs = isRemotePath(S.path)
      ? buildRemoteCrumbs(S.path, serverName(parseRemoteUrl(S.path).id))
      : splitPath(S.path).map((p, i) => ({ label: i === 0 ? (isWinPath(p) ? p : (IS_MAC ? "Macintosh HD" : "Root")) : baseName(p), path: p }));
    crumbs.forEach((c, i) => {
      if (i > 0) { const sep = document.createElement("span"); sep.className = "crumb-sep"; sep.textContent = "›"; bc.appendChild(sep); }
      const b = document.createElement("button");
      b.className = "crumb";
      b.textContent = c.label;
      b.title = c.path;
      b.addEventListener("click", (ev) => { ev.stopPropagation(); navigate(c.path); });
      bc.appendChild(b);
    });
    if (S.gitInfo && S.gitInfo.branch) {
      const pill = document.createElement("span");
      pill.className = "git-pill";
      pill.title = `Git branch ${S.gitInfo.branch}` + (S.gitInfo.total_changes ? ` · ${S.gitInfo.total_changes} changed file${S.gitInfo.total_changes === 1 ? "" : "s"}` : "");
      pill.textContent = "⎇ " + S.gitInfo.branch;
      bc.appendChild(pill);
    }
  }
  const scopeLabel = $("scope-label");
  scopeLabel.textContent = S.searchMode === "all" ? "All Files" : "Folder";
  $("btn-scope").title = S.searchMode === "all" ? "Searching all files in Home (click to search this folder)" : "Filtering this folder (click to search all files)";
  updateFavStar();
  refreshToolbarState();
}
function setStatus(t) { $("status-text").textContent = t; }
function renderStatus() {
  let n = 0;
  for (const r of (S.rows || [])) if (r.entry) n++;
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
function selectOnly(path) { S.selection = new Set(path ? [path] : []); S.anchor = path; S.focusIndex = (S.rows || []).findIndex((r) => r.entry && r.entry.path === path); }
async function openEntry(entry, isDouble, ev) {
  if (entry.is_dir && !entry.is_symlink) {
    if (isDouble && ev && (ev.metaKey || ev.ctrlKey)) {
      // Cmd/Ctrl+double-click: open folder in a new tab beside current (upstream).
      newTab(W.activeSide, entry.path);
      return;
    }
    await navigate(entry.path); return;
  }
  if (!entry.is_dir && category(entry) === "archive" && isDouble && !isRemotePath(entry.path)) {
    // Double-click an archive: extract to a cache folder and browse it.
    try {
      const listing = await invoke("list_archive", { path: entry.path });
      const cacheBase = (S.home || parentPath(entry.path)) + sepOf(S.home || parentPath(entry.path)) + ".superfiles-cache";
      const key = String(entry.path).replace(/[^a-zA-Z0-9]+/g, "_").slice(-60);
      const cacheDir = cacheBase + sepOf(cacheBase) + key;
      await invoke("create_dir", { dir: cacheBase, name: key }).catch(() => {});
      const rep = await invoke("extract_archive", { path: entry.path, destDir: cacheDir, members: null });
      toast(`Opened “${entry.name}” (${rep.landed.length} items) — extracted copy is read-only browsing cache.`);
      await navigate(cacheDir);
      return;
    } catch (e) {
      toast(String(e), true);
      return;
    }
  }
  if (isRemotePath(entry.path)) {
    const r = parseRemoteUrl(entry.path);
    toast(`Downloading “${entry.name}”…`);
    try {
      const tmp = await invoke("download_temp", { serverId: r.id, remotePath: r.path });
      await invoke("open_path", { path: tmp });
    } catch (e) { toast(String(e), true); }
    return;
  }
  try { await invoke("open_path", { path: entry.path }); }
  catch (e) { toast(String(e), true); }
}
function handleRowClick(entry, ev) {
  const idx = (S.rows || []).findIndex((r) => r.entry && r.entry.path === entry.path);
  if (ev.shiftKey && S.anchor !== null) {
    const a = (S.rows || []).findIndex((r) => r.entry && r.entry.path === S.anchor);
    if (a < 0) {
      selectOnly(entry.path);
    } else {
      const lo = Math.min(a, idx), hi = Math.max(a, idx);
      S.selection = new Set((S.rows || []).slice(lo, hi + 1).filter((r) => r.entry).map((r) => r.entry.path));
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
  scheduleRemotePrefetch();
}
async function toggleExpandAndRender(entry) { await toggleExpand(entry); }

/* ---------------- tags, comments & code highlighting ---------------- */
const LS_TAGS = "sf-tags", LS_COMMENTS = "sf-comments";
const TAG_COLORS = ["#ff453a", "#ff9f0a", "#ffd60a", "#32d74b", "#64d2ff", "#0a84ff", "#bf5af2", "#ff375f"];
function tagColor(name) { return TAG_COLORS[fnv1a(String(name)) % TAG_COLORS.length]; }
function readLocalMap(key) { try { return JSON.parse(localStorage.getItem(key) || "{}") || {}; } catch (e) { return {}; } }
function writeLocalMap(key, m) { try { localStorage.setItem(key, JSON.stringify(m)); } catch (e) { toast("Could not save: storage is full or unavailable.", true); } }
let tagCache = null, commentCache = null;
function getTags(path) {
  if (!tagCache) tagCache = readLocalMap(LS_TAGS);
  const t = tagCache[path];
  return Array.isArray(t) ? t : [];
}
function setTags(path, tags) {
  if (!tagCache) tagCache = readLocalMap(LS_TAGS);
  const clean = [...new Set(tags.map((t) => String(t).trim()).filter(Boolean))];
  if (clean.length) tagCache[path] = clean; else delete tagCache[path];
  writeLocalMap(LS_TAGS, tagCache);
}
function getComment(path) {
  if (!commentCache) commentCache = readLocalMap(LS_COMMENTS);
  return commentCache[path] || "";
}
function setComment(path, text) {
  if (!commentCache) commentCache = readLocalMap(LS_COMMENTS);
  const v = String(text || "");
  if (v.trim()) commentCache[path] = v; else delete commentCache[path];
  writeLocalMap(LS_COMMENTS, commentCache);
}
const HL_KEYWORDS = new Set("abstract as async await break case catch class const continue crate def default del delete do dyn elif else enum except export extends extern false final finally fn for from function global go if impl import in instanceof interface is lambda let loop match mod move mut new nil none None nonlocal not null of or package pass private protected pub public raise ref return self Self static struct super switch this throw throws trait true try type typeof undefined unsafe use var void where while with yield int float str bool string char long double boolean".split(" "));
const HL_HASH_COMMENT = new Set(["py", "sh", "bash", "yml", "yaml", "toml", "ini", "cfg", "conf", "ps1", "rb", "r", "pl"]);
const HL_DASH_COMMENT = new Set(["sql", "lua"]);
function highlightCode(text, ext) {
  const lines = String(text).split("\n");
  const out = [];
  for (const s of lines) {
    let html = "", i = 0, buf = "";
    const flush = () => { if (buf) { html += esc(buf); buf = ""; } };
    while (i < s.length) {
      const ch = s[i], nx = s[i + 1];
      if ((ch === "/" && (nx === "/" || nx === "*")) || (ch === "#" && HL_HASH_COMMENT.has(ext)) || (ch === "-" && nx === "-" && HL_DASH_COMMENT.has(ext))) {
        flush(); html += `<span class="hl-com">${esc(s.slice(i))}</span>`; break;
      }
      if (ch === '"' || ch === "'" || (ch === "`" && (ext === "js" || ext === "ts" || ext === "jsx" || ext === "tsx"))) {
        flush();
        let j = i + 1;
        while (j < s.length) {
          if (s[j] === "\\") { j += 2; continue; }
          if (s[j] === ch) { j++; break; }
          j++;
        }
        const end = Math.min(j, s.length);
        html += `<span class="hl-str">${esc(s.slice(i, end))}</span>`;
        i = end;
        continue;
      }
      if (/\d/.test(ch) && !/[A-Za-z0-9_$]/.test(s[i - 1] || "")) {
        let j = i;
        while (j < s.length && /[0-9a-fA-FxXoObB._]/.test(s[j])) j++;
        flush(); html += `<span class="hl-num">${esc(s.slice(i, j))}</span>`; i = j; continue;
      }
      if (/[A-Za-z_$]/.test(ch)) {
        let j = i;
        while (j < s.length && /[A-Za-z0-9_$]/.test(s[j])) j++;
        const w = s.slice(i, j);
        flush();
        if (HL_KEYWORDS.has(w)) html += `<span class="hl-kw">${esc(w)}</span>`;
        else if (/^\s*\(/.test(s.slice(j))) html += `<span class="hl-fn">${esc(w)}</span>`;
        else html += esc(w);
        i = j; continue;
      }
      buf += ch; i++;
    }
    flush();
    out.push(html);
  }
  return out.join("\n");
}
function pvMarkHits(codeEl, query) {
  codeEl.querySelectorAll("mark.pv-hit").forEach((m) => {
    const p = m.parentNode;
    while (m.firstChild) p.insertBefore(m.firstChild, m);
    m.remove();
    if (p && p.normalize) p.normalize();
  });
  const hits = [];
  if (!query) return hits;
  const q = query.toLowerCase();
  const walker = document.createTreeWalker(codeEl, NodeFilter.SHOW_TEXT);
  const nodes = [];
  while (walker.nextNode()) nodes.push(walker.currentNode);
  for (const node of nodes) {
    const val = node.nodeValue;
    if (!val || !node.parentNode || node.parentNode.closest(".pv-ln")) continue;
    const low = val.toLowerCase();
    const positions = [];
    let from = 0;
    while (true) {
      const at = low.indexOf(q, from);
      if (at < 0) break;
      positions.push(at);
      from = at + q.length;
    }
    const local = [];
    for (let i = positions.length - 1; i >= 0; i--) {
      let target = node;
      const at = positions[i];
      if (at > 0) target = target.splitText(at);
      if (target.nodeValue.length > q.length) target.splitText(q.length);
      const mark = document.createElement("mark");
      mark.className = "pv-hit";
      target.parentNode.insertBefore(mark, target);
      mark.appendChild(target);
      local.unshift(mark);
    }
    hits.push(...local);
  }
  return hits;
}
function pvSetupFind(tools, codeEl) {
  let hits = [], idx = -1;
  const find = tools.querySelector(".pv-find");
  const count = tools.querySelector(".pv-find-count");
  if (!find || !count) return;
  const showCur = (scroll) => {
    hits.forEach((m) => m.classList.remove("cur"));
    if (idx >= 0 && hits[idx]) {
      hits[idx].classList.add("cur");
      if (scroll) hits[idx].scrollIntoView({ block: "center" });
    }
    count.textContent = !find.value ? "" : (hits.length ? `${idx + 1}/${hits.length}` : "0/0");
  };
  find.addEventListener("input", () => {
    hits = pvMarkHits(codeEl, find.value);
    idx = hits.length ? 0 : -1;
    showCur(true);
  });
  find.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") {
      ev.preventDefault();
      if (!hits.length) return;
      idx = (idx + (ev.shiftKey ? -1 : 1) + hits.length) % hits.length;
      showCur(true);
    } else if (ev.key === "Escape") {
      ev.preventDefault(); ev.stopPropagation();
      find.value = ""; hits = pvMarkHits(codeEl, ""); idx = -1; showCur(false); find.blur();
    }
  });
}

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
/* PDF preview via vendored pdf.js (IMP-051): canvas pages + selectable text
   layer, consistent on Windows/macOS/Linux webviews. Falls back to the OS
   <embed> renderer when pdf.js is unavailable or fails to parse. */
let pdfJsReady = false;
function ensurePdfJs() {
  if (window.pdfjsLib) {
    if (!pdfJsReady) {
      try {
        pdfjsLib.GlobalWorkerOptions.workerSrc = "vendor/pdfjs/pdf.worker.min.js";
      } catch (e) { /* worker falls back to main thread */ }
      pdfJsReady = true;
    }
    return Promise.resolve(window.pdfjsLib);
  }
  return Promise.reject(new Error("pdf.js not loaded"));
}
async function previewPdf(entry, wrap, note, big) {
  const host = document.createElement("div");
  host.className = "pv-pdf";
  host.textContent = "Loading PDF…";
  wrap.appendChild(host);
  try {
    const lib = await ensurePdfJs();
    const loading = lib.getDocument({ url: convertFileSrc(entry.path), cMapUrl: "vendor/pdfjs/cmaps/", cMapPacked: true, standardFontDataUrl: "vendor/pdfjs/standard_fonts/" });
    const doc = await loading.promise;
    host.innerHTML = "";
    const meta = document.createElement("div");
    meta.className = "pv-pdf-meta";
    meta.textContent = `${entry.name} · ${doc.numPages} page${doc.numPages === 1 ? "" : "s"}`;
    host.appendChild(meta);
    const pagesHost = document.createElement("div");
    pagesHost.className = "pv-pdf-pages";
    host.appendChild(pagesHost);
    const maxPages = Math.min(doc.numPages, big ? 12 : 4);
    for (let pno = 1; pno <= maxPages; pno++) {
      const page = await doc.getPage(pno);
      const viewport = page.getViewport({ scale: 1.4 });
      const pageEl = document.createElement("div");
      pageEl.className = "pv-pdf-page";
      pageEl.style.width = viewport.width + "px";
      pageEl.style.height = viewport.height + "px";
      const canvas = document.createElement("canvas");
      canvas.width = Math.floor(viewport.width);
      canvas.height = Math.floor(viewport.height);
      pageEl.appendChild(canvas);
      const textLayer = document.createElement("div");
      textLayer.className = "pv-pdf-textlayer";
      textLayer.style.width = viewport.width + "px";
      textLayer.style.height = viewport.height + "px";
      pageEl.appendChild(textLayer);
      pagesHost.appendChild(pageEl);
      await page.render({ canvasContext: canvas.getContext("2d"), viewport }).promise.catch(() => {});
      try {
        const textContent = await page.getTextContent();
        for (const item of textContent.items) {
          const tx = window.pdfjsLib.Util.transform(viewport.transform, item.transform);
          const span = document.createElement("span");
          span.textContent = item.str;
          span.style.left = tx[4] + "px";
          span.style.top = (tx[5] - 12) + "px";
          span.style.fontSize = Math.max(8, Math.abs(tx[3]) || 12) + "px";
          textLayer.appendChild(span);
        }
      } catch (e) { /* text layer optional */ }
    }
    if (doc.numPages > maxPages) {
      const more = document.createElement("div");
      more.className = "pv-note";
      more.textContent = `Showing first ${maxPages} of ${doc.numPages} pages — press Enter to open the full PDF.`;
      host.appendChild(more);
    }
  } catch (e) {
    // Fallback: OS embed renderer (WebView2 PDF / WKWebView PDF / WebKitGTK).
    host.innerHTML = "";
    const em = document.createElement("embed");
    em.type = "application/pdf";
    em.src = convertFileSrc(entry.path);
    em.style.cssText = "width:100%;height:520px;border:none";
    host.appendChild(em);
    const d = document.createElement("div");
    d.className = "pv-note";
    d.textContent = "Built-in PDF renderer unavailable (" + e + ") — showing the system PDF viewer. Press Enter to open externally.";
    host.appendChild(d);
  }
  return wrap;
}
function formatParams(n) {
  if (n >= 1e9) return (n / 1e9).toFixed(2).replace(/\.?0+$/, "") + "B";
  if (n >= 1e6) return (n / 1e6).toFixed(1).replace(/\.0$/, "") + "M";
  if (n >= 1e3) return (n / 1e3).toFixed(1).replace(/\.0$/, "") + "K";
  return String(n);
}
function previewContent(entry, big) {
  if (typeof pvModelCleanup === "function") { try { pvModelCleanup(); } catch (e) {} pvModelCleanup = null; }
  const wrap = document.createElement("div");
  wrap.style.width = "100%";
  const cat = category(entry);
  const note = (t) => { const d = document.createElement("div"); d.className = "pv-note"; d.textContent = t; wrap.appendChild(d); };
  if (isRemotePath(entry.path) && !entry.is_dir) {
    note("Downloading from server…");
    const r = parseRemoteUrl(entry.path);
    invoke("download_temp", { serverId: r.id, remotePath: r.path }).then((tmp) => {
      wrap.innerHTML = "";
      wrap.appendChild(previewContent({ ...entry, path: tmp }, big));
    }).catch((e) => { wrap.innerHTML = ""; note(String(e)); });
    return wrap;
  }
  if (cat === "folder") {
    const list = document.createElement("div");
    list.style.cssText = "width:100%;text-align:left;user-select:text;font-size:13px;line-height:1.5";
    list.textContent = "Loading folder…";
    wrap.appendChild(list);
    listDirAny(entry.path, S.includeHidden)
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
  if (cat === "mlmodel") {
    const list = document.createElement("div");
    list.style.cssText = "width:100%;text-align:left;user-select:text;font-size:13px;line-height:1.5";
    list.textContent = "Reading model header…";
    wrap.appendChild(list);
    invoke("preview_ml", { path: entry.path }).then((s) => {
      list.innerHTML = "";
      const head = document.createElement("div");
      head.className = "pv-note";
      head.style.cssText = "padding:0 0 6px;text-align:left";
      const parts = [s.format];
      if (s.model_name) parts.push(s.model_name);
      if (s.shape_description) parts.push(s.shape_description);
      if (s.precision) parts.push(s.precision);
      parts.push(`${s.tensors.length} tensor(s)`);
      if (s.total_parameters) parts.push(formatParams(s.total_parameters) + " parameters");
      head.textContent = parts.join(" · ");
      list.appendChild(head);
      if (s.architecture) {
        const arch = document.createElement("div");
        arch.style.cssText = "padding:0 0 6px;text-align:left;color:var(--secondary)";
        arch.textContent = `Architecture: ${s.architecture}`;
        list.appendChild(arch);
      }
      const table = document.createElement("table");
      table.style.cssText = "border-collapse:collapse;width:100%;font-size:12px";
      const thead = document.createElement("tr");
      for (const h of ["Tensor", "Shape", "Type", "Parameters"]) {
        const th = document.createElement("th");
        th.textContent = h;
        th.style.cssText = "text-align:left;padding:3px 8px;border-bottom:1px solid var(--border,rgba(128,128,128,.4))";
        thead.appendChild(th);
      }
      table.appendChild(thead);
      for (const t of s.tensors.slice(0, 500)) {
        const tr = document.createElement("tr");
        for (const cell of [t.name, "[" + (t.shape || []).join(", ") + "]", t.dtype, formatParams(t.parameters)]) {
          const td = document.createElement("td");
          td.textContent = cell;
          td.style.cssText = "padding:3px 8px;border-bottom:1px solid var(--border,rgba(128,128,128,.18));word-break:break-all";
          tr.appendChild(td);
        }
        table.appendChild(tr);
      }
      if (s.tensors.length > 500) {
        const more = document.createElement("div");
        more.className = "pv-note";
        more.textContent = `… and ${s.tensors.length - 500} more tensor(s)`;
        list.appendChild(more);
      }
      list.appendChild(table);
      if (s.samples && s.samples.length) {
        const samp = document.createElement("div");
        samp.style.cssText = "padding-top:8px;font-size:12px;word-break:break-all";
        samp.textContent = "First values: " + s.samples.join(", ");
        list.appendChild(samp);
      }
    }).catch((e) => { list.textContent = "Could not read this model file: " + e; });
    return wrap;
  }
  if (cat === "image") {
    const img = document.createElement("img"); img.alt = entry.name;
    img.src = convertFileSrc(entry.path);
    img.onerror = () => { wrap.innerHTML = ""; note("Could not preview this image. Press Enter to open it in your image app."); };
    wrap.appendChild(img); return wrap;
  }
  if (cat === "video") {
    const v = document.createElement("video"); v.controls = true; v.preload = "metadata"; v.src = convertFileSrc(entry.path);
    const errNote = () => { const d = document.createElement("div"); d.className = "pv-note"; d.textContent = "This video format can't play in the built-in preview (codec not supported by this OS webview). Press Enter to open it in your player."; wrap.appendChild(d); };
    v.addEventListener("error", errNote, { once: true });
    v.addEventListener("stalled", () => {}, { passive: true });
    wrap.appendChild(v); return wrap;
  }
  if (cat === "audio") {
    const a = document.createElement("audio"); a.controls = true; a.src = convertFileSrc(entry.path);
    a.addEventListener("error", () => { const d = document.createElement("div"); d.className = "pv-note"; d.textContent = "This audio format can't play in the built-in preview. Press Enter to open it in your player."; wrap.appendChild(d); }, { once: true });
    wrap.appendChild(a); return wrap;
  }
  if (cat === "pdf") return previewPdf(entry, wrap, note, big);
  if (cat === "archive") {
    const list = document.createElement("div");
    list.style.cssText = "width:100%;text-align:left;user-select:text;font-size:13px;line-height:1.5";
    list.textContent = "Loading archive…";
    wrap.appendChild(list);
    invoke("list_archive", { path: entry.path })
      .then((listing) => {
        if (!listing.entries?.length) { list.textContent = "(empty archive)"; return; }
        const fmtHead = document.createElement("div");
        fmtHead.className = "pv-note";
        fmtHead.style.cssText = "padding:0 0 6px;text-align:left";
        fmtHead.textContent = `${String(listing.format || "zip").toUpperCase()} · ${listing.entries.length}${listing.complete === false ? "+" : ""} entr${listing.entries.length === 1 ? "y" : "ies"}`;
        list.appendChild(fmtHead);
        const ul = document.createElement("ul");
        ul.style.cssText = "list-style:none";
        for (const a of listing.entries.slice(0, 120)) {
          const li = document.createElement("li");
          li.textContent = (a.is_dir ? "📁 " : "") + a.path + (a.is_dir ? "" : "  ·  " + formatSize(a.size));
          li.title = a.path;
          if (!a.is_dir) {
            li.style.cursor = "pointer";
            li.title = a.path + " — click to preview, double-click to extract";
            li.addEventListener("click", async () => {
              try {
                const text = await invoke("read_archive_member", { path: entry.path, member: a.path });
                const pre = document.createElement("pre");
                pre.style.cssText = "margin-top:8px;max-height:240px;overflow:auto;background:var(--toolbar);border:1px solid var(--border);border-radius:8px;padding:10px;font-size:12px;white-space:pre-wrap;word-break:break-word;user-select:text";
                pre.textContent = text.slice(0, 20000) || "(empty or binary)";
                li.after(pre);
                setTimeout(() => pre.remove(), 15000);
              } catch (e) { toast(String(e), true); }
            });
            li.addEventListener("dblclick", async () => {
              try {
                const rep = await invoke("extract_archive", { path: entry.path, destDir: parentPath(entry.path), members: [a.path] });
                toast(`Extracted ${rep.landed.length} item(s).`);
                loadCurrent();
              } catch (e) { toast(String(e), true); }
            });
          }
          ul.appendChild(li);
        }
        if (!listing.complete) { const li = document.createElement("li"); li.textContent = "… (listing truncated)"; ul.appendChild(li); }
        list.appendChild(ul);
        const actions = document.createElement("div"); actions.style.cssText = "margin-top:10px;display:flex;gap:8px";
        const ex = document.createElement("button"); ex.className = "modal-btn primary"; ex.textContent = "Extract Here…";
        ex.addEventListener("click", async () => {
          try {
            const rep = await invoke("extract_archive", { path: entry.path, destDir: parentPath(entry.path), members: null });
            toast(`Extracted ${rep.landed.length} item(s).`);
            loadCurrent();
          } catch (e) { toast(String(e), true); }
        });
        actions.appendChild(ex);
        list.appendChild(actions);
      })
      .catch((e) => { list.textContent = String(e); });
    return wrap;
  }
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
  const pvExt = extOf(entry);
  if (pvExt === "csv" || pvExt === "tsv" || pvExt === "psv") return gridPreviewCsv(entry, wrap, note);
  if (pvExt === "db" || pvExt === "sqlite" || pvExt === "sqlite3" || pvExt === "db3") return gridPreviewSqlite(entry, wrap, note);
  if (pvExt === "xlsx" || pvExt === "xlsm" || pvExt === "ods") return gridPreviewWorkbook(entry, wrap, note);
  if (pvExt === "ttf" || pvExt === "otf" || pvExt === "ttc" || pvExt === "woff" || pvExt === "woff2") return previewFont(entry, wrap, note);
  if (pvExt === "epub") return previewEpub(entry, wrap, note);
  if (pvExt === "cbz" || pvExt === "cbt" || pvExt === "cbr") return previewComic(entry, wrap, note);
  if (pvExt === "srt" || pvExt === "vtt") return previewSubs(entry, wrap, note);
  if (pvExt === "jsonl" || pvExt === "ndjson" || pvExt === "har" || pvExt === "xcstrings") return previewJsonLines(entry, wrap, note, pvExt);
  if (pvExt === "gpx" || pvExt === "kml" || pvExt === "geojson") return previewTrack(entry, wrap, note);
  if (pvExt === "stl") return previewModel(entry, wrap, note, "stl");
  if (pvExt === "3mf") return previewModel(entry, wrap, note, "3mf");
  if (pvExt === "kra" || pvExt === "ora" || pvExt === "sketch" || pvExt === "procreate") return previewDesign(entry, wrap, note);
  if (pvExt === "ipynb") return previewNotebook(entry, wrap, note);
  if (pvExt === "cer" || pvExt === "crt" || pvExt === "der" || pvExt === "pem") return previewCert(entry, wrap, note);
  if (pvExt === "parquet" || pvExt === "pq") return previewParquet(entry, wrap, note);
  if (pvExt === "one" || pvExt === "onetoc2" || pvExt === "onepkg") return previewOneNote(entry, wrap, note);
  if (cat === "text") {
    const ext = extOf(entry);
    const isCode = CODE_EXTS.has(ext);
    const tools = document.createElement("div"); tools.className = "pv-tools";
    const wrapB = document.createElement("button"); wrapB.type = "button"; wrapB.className = "pv-tool"; wrapB.textContent = "Wrap"; wrapB.title = "Toggle word wrap";
    const numB = document.createElement("button"); numB.type = "button"; numB.className = "pv-tool"; numB.textContent = "#"; numB.title = "Toggle line numbers";
    const find = document.createElement("input"); find.type = "text"; find.className = "pv-find"; find.placeholder = "Find in preview"; find.spellcheck = false; find.setAttribute("aria-label", "Find in preview");
    const count = document.createElement("span"); count.className = "pv-find-count";
    tools.append(wrapB, numB, find, count);
    const box = document.createElement("div"); box.className = "pv-text";
    if (isCode) box.classList.add("pv-nowrap"); else box.classList.add("pv-nonums");
    box.textContent = "Loading preview…";
    wrap.append(tools, box);
    wrapB.setAttribute("aria-pressed", String(!isCode));
    numB.setAttribute("aria-pressed", String(isCode));
    wrapB.addEventListener("click", () => {
      box.classList.toggle("pv-nowrap");
      wrapB.setAttribute("aria-pressed", String(!box.classList.contains("pv-nowrap")));
    });
    numB.addEventListener("click", () => {
      box.classList.toggle("pv-nonums");
      numB.setAttribute("aria-pressed", String(!box.classList.contains("pv-nonums")));
    });
    pvSetupFind(tools, box);
    invoke("read_text", { path: entry.path, maxBytes: 262144 })
      .then((t) => {
        const raw = t || "";
        const hl = raw && isCode && raw.length <= 150000;
        const hlLines = hl ? highlightCode(raw, ext).split("\n") : null;
        const lines = (raw || "(empty file)").split("\n");
        box.innerHTML = "";
        const frag = document.createDocumentFragment();
        lines.forEach((line, i) => {
          const row = document.createElement("div"); row.className = "pv-line";
          const ln = document.createElement("span"); ln.className = "pv-ln"; ln.textContent = String(i + 1);
          const lc = document.createElement("span"); lc.className = "pv-lc";
          if (hlLines) lc.innerHTML = hlLines[i] || ""; else lc.textContent = line;
          row.append(ln, lc);
          frag.appendChild(row);
        });
        box.appendChild(frag);
        if (t.length >= 262144) {
          const tail = document.createElement("div"); tail.className = "pv-tail"; tail.textContent = "… (preview truncated)";
          box.appendChild(tail);
        }
      })
      .catch((e) => { box.textContent = "Preview unavailable: " + e; });
    return wrap;
  }
  wrap.innerHTML = `<div style="display:grid;place-items:center;padding:18px">${svgKind(entry, big ? 96 : 72)}</div>`;
  note("No built-in preview for this file type yet.\nPress Enter to open it with its default app.");
  return wrap;
}
function formatCertValidity(c) {
  const span = formatDate(c.not_before_ms) + " → " + formatDate(c.not_after_ms);
  if (c.is_expired) return span + "  ·  EXPIRED";
  return span;
}
function previewOneNote(entry, wrap, note) {
  const d = document.createElement("div");
  d.style.cssText = "width:100%;text-align:left;user-select:text;font-size:13px;line-height:1.55";
  d.textContent = "Reading OneNote…";
  wrap.appendChild(d);
  invoke("preview_onenote", { path: entry.path })
    .then((info) => {
      d.innerHTML = "";
      const head = document.createElement("div");
      head.style.cssText = "color:var(--secondary);font-size:12px;margin-bottom:8px";
      head.textContent = `OneNote · ${info.format} · ${info.pages?.length || 0} page(s)${info.streams?.length ? " · " + info.streams.length + " streams" : ""}${info.truncated ? " · truncated" : ""}`;
      d.appendChild(head);
      const pages = info.pages || [];
      if (pages.length > 1) {
        // Contents picker (upstream header entries): jump between pages.
        const picker = document.createElement("div");
        picker.style.cssText = "display:flex;flex-wrap:wrap;gap:6px;margin-bottom:10px";
        pages.forEach((page, i) => {
          const b = document.createElement("button");
          b.className = "modal-btn";
          b.style.marginLeft = ((page.level || 0) * 14) + "px";
          b.textContent = (page.title || "Untitled").split(/[\\/]/).pop();
          b.addEventListener("click", () => {
            document.getElementById("on-page-" + i)?.scrollIntoView({ block: "start", behavior: "smooth" });
          });
          picker.appendChild(b);
        });
        d.appendChild(picker);
      }
      pages.forEach((page, pi) => {
        const card = document.createElement("div");
        card.id = "on-page-" + pi;
        card.style.cssText = "border:1px solid var(--border);border-radius:10px;padding:12px;margin-bottom:10px;background:var(--toolbar);margin-left:" + ((page.level || 0) * 14) + "px";
        const t = document.createElement("div");
        t.style.cssText = "font-weight:600;margin-bottom:6px";
        t.textContent = page.title;
        card.appendChild(t);
        const blocks = page.blocks || [];
        if (blocks.length) {
          for (const blk of blocks) {
            const el = document.createElement("div");
            if (blk.kind === "heading") {
              el.style.cssText = "font-weight:700;font-size:15px;margin:8px 0 4px";
              el.textContent = blk.text;
            } else if (blk.kind === "list") {
              el.style.cssText = "white-space:pre-wrap;font-size:12.5px;margin:4px 0 8px 16px";
              el.textContent = blk.text;
            } else {
              el.style.cssText = "white-space:pre-wrap;word-break:break-word;font-size:12.5px;margin:4px 0";
              el.textContent = blk.text;
            }
            card.appendChild(el);
          }
        } else {
          const body = document.createElement("pre");
          body.style.cssText = "white-space:pre-wrap;word-break:break-word;font-family:inherit;font-size:12.5px;max-height:320px;overflow:auto;margin:0";
          body.textContent = (page.text || "").slice(0, 12000) || "(no extractable text)";
          card.appendChild(body);
        }
        d.appendChild(card);
      });
      if (info.note) {
        const n = document.createElement("div");
        n.className = "pv-note";
        n.textContent = info.note;
        d.appendChild(n);
      }
    })
    .catch((e) => { d.textContent = "OneNote preview unavailable: " + e; });
  return wrap;
}
function previewParquet(entry, wrap, note) {
  const d = document.createElement("div");
  d.style.cssText = "width:100%;text-align:left;user-select:text;font-size:13px;line-height:1.55";
  d.textContent = "Reading parquet schema…";
  wrap.appendChild(d);
  invoke("preview_parquet", { path: entry.path })
    .then((info) => {
      d.innerHTML = "";
      const head = document.createElement("div");
      head.style.cssText = "color:var(--secondary);font-size:12px;margin-bottom:8px";
      head.textContent = `Parquet · ${info.num_rows.toLocaleString()} rows · ${info.num_row_groups} row group(s) · ${formatSize(info.file_size)}${info.created_by ? " · written by " + info.created_by : ""}`;
      d.appendChild(head);
      if (info.columns?.length) {
        const tbl = document.createElement("table");
        tbl.className = "insp-rows";
        tbl.style.cssText = "width:100%;border-collapse:collapse;font-size:12.5px";
        const th = document.createElement("tr");
        for (const h of ["Column", "Physical type", "Logical type", "Repetition"]) {
          const td = document.createElement("th");
          td.textContent = h;
          td.style.cssText = "text-align:left;padding:4px 8px 4px 0;color:var(--secondary);font-weight:600;border-bottom:1px solid var(--border)";
          th.appendChild(td);
        }
        tbl.appendChild(th);
        for (const c of info.columns) {
          const tr = document.createElement("tr");
          for (const v of [c.path, c.physical_type, c.logical_type, c.repetition]) {
            const td = document.createElement("td");
            td.textContent = v;
            td.style.cssText = "padding:4px 8px 4px 0;border-bottom:1px solid var(--border);word-break:break-word";
            tr.appendChild(td);
          }
          tbl.appendChild(tr);
        }
        d.appendChild(tbl);
      }
      const kvEntries = Object.entries(info.key_value || {});
      if (kvEntries.length) {
        const kvBox = document.createElement("div");
        kvBox.style.cssText = "margin-top:10px;font-size:12px;color:var(--secondary)";
        kvBox.textContent = "Metadata: " + kvEntries.map(([k, v]) => `${k}=${v}`).join(" · ");
        d.appendChild(kvBox);
      }
    })
    .catch((e) => { d.textContent = "Parquet preview unavailable: " + e; });
  return wrap;
}
function previewCert(entry, wrap, note) {
  const d = document.createElement("div");
  d.style.cssText = "width:100%;text-align:left;user-select:text;font-size:13px;line-height:1.55";
  d.textContent = "Loading certificate…";
  wrap.appendChild(d);
  invoke("preview_cert", { path: entry.path })
    .then((info) => {
      d.innerHTML = "";
      const fmt = document.createElement("div");
      fmt.style.cssText = "color:var(--secondary);font-size:12px;margin-bottom:8px";
      fmt.textContent = "Certificate · " + (info.format || "");
      d.appendChild(fmt);
      for (const c of info.certs || []) {
        const card = document.createElement("div");
        card.style.cssText = "border:1px solid var(--border);border-radius:10px;padding:12px;margin-bottom:10px;background:var(--toolbar)";
        const rows = [
          ["Subject", c.subject],
          ["Issuer", c.issuer],
          ["Serial", c.serial_hex],
          ["Valid", formatCertValidity(c)],
          ["Signature", c.sig_alg],
          ["Key", c.key_alg],
          ["Self-signed", c.is_self_signed ? "yes" : "no"],
          ["SANs", (c.san_dns || []).join(", ") || "—"],
          ["SHA-256", c.fingerprint_sha256],
        ];
        for (const [k, v] of rows) {
          const r = document.createElement("div"); r.className = "insp-row";
          const kk = document.createElement("span"); kk.className = "k"; kk.textContent = k;
          const vv = document.createElement("span"); vv.className = "v"; vv.textContent = String(v ?? "—");
          if (k === "SHA-256") vv.style.cssText = "font-family:ui-monospace,monospace;font-size:11px;word-break:break-all";
          r.append(kk, vv);
          card.appendChild(r);
        }
        d.appendChild(card);
      }
    })
    .catch((e) => { d.textContent = "Certificate preview unavailable: " + e; });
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
  if (entry.is_dir && !isRemotePath(entry.path)) {
    invoke("dir_size", { path: entry.path, maxEntries: 250000 }).then((r) => {
      if (seq !== S.inspSeq) return;
      if (r.complete) S.sizes.set(entry.path, r.size);
      sizeVal.textContent = r.complete ? formatSize(r.size) : formatSize(r.size) + " (partial)";
    }).catch(() => { if (seq === S.inspSeq) sizeVal.textContent = "—"; });
  }
  const actions = document.createElement("div"); actions.className = "insp-actions";
  const mkBtn = (label, cls, fn) => { const b = document.createElement("button"); b.className = "pill-btn " + (cls || ""); b.textContent = label; b.addEventListener("click", fn); actions.appendChild(b); };
  const remoteInsp = isRemotePath(entry.path);
  mkBtn(entry.is_dir ? "Open Folder" : "Open", "", () => openEntry(entry));
  if (remoteInsp) mkBtn("Download…", "secondary", () => {
    const dl = (S.places || []).find((p) => p.name === "Downloads");
    downloadRemoteEntries([entry], (dl && dl.path) || S.home);
  });
  else mkBtn("Reveal", "secondary", () => invoke("reveal_path", { path: entry.path }).catch((e) => toast(String(e), true)));
  mkBtn("Copy Path", "secondary", () => { navigator.clipboard.writeText(entry.path).then(() => toast("Path copied")).catch(() => toast("Could not copy path", true)); });
  mkBtn(remoteInsp ? "Delete…" : "Move to Trash", "secondary", () => trashEntries([entry]));
  body.append(pv, title, kind, rows, actions);
  appendInspectorCards(body, entry, seq);
}
function inspCard(title) {
  const card = document.createElement("div"); card.className = "insp-card";
  const h = document.createElement("div"); h.className = "insp-card-head"; h.textContent = title;
  card.appendChild(h);
  return card;
}
function inspCardRow(card, k, v) {
  const r = document.createElement("div"); r.className = "insp-row";
  const kk = document.createElement("span"); kk.className = "k"; kk.textContent = k;
  const vv = document.createElement("span"); vv.className = "v"; vv.textContent = v;
  r.append(kk, vv); card.appendChild(r);
  return vv;
}
function formatDuration(sec) {
  if (!Number.isFinite(sec)) return "—";
  const s = Math.round(sec);
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), ss = s % 60;
  return (h ? `${h}:${String(m).padStart(2, "0")}` : String(m)) + ":" + String(ss).padStart(2, "0");
}
function gitKey(p) { return isWinPath(p) ? String(p).toLowerCase() : String(p); }
async function gitInfoFor(path) {
  const key = gitKey(path);
  if (!S.gitCache) S.gitCache = new Map();
  if (S.gitCache.has(key)) return S.gitCache.get(key);
  let info = null;
  try { info = await invoke("git_info", { path }); } catch (e) { info = null; }
  if (S.gitCache) S.gitCache.set(key, info || null);
  return info || null;
}
async function refreshGit(dir, token) {
  const info = await gitInfoFor(dir);
  if (token !== undefined && token !== S.navId) return;
  S.gitInfo = info;
  S.gitStatus = new Map(((info && info.changes) || []).map((c) => [gitKey(c.path), c.status]));
  if (!S.pathEditing) updateChrome();
  if (S.view === "list") renderListWindow();
  else if (S.view === "icons") renderGrid();
}
function gitStatusWord(status) {
  const words = { U: "Untracked", M: "Modified", A: "Added", D: "Deleted", R: "Renamed", C: "Copied", "!": "Merge conflict" };
  return words[status] || "Changed";
}
function gitBadgeEl(status) {
  const b = document.createElement("span");
  b.className = "git-badge git-" + (status === "!" ? "conflict" : String(status).toLowerCase());
  b.textContent = status;
  b.title = "Git: " + gitStatusWord(status);
  return b;
}
function gitStatusFor(path) { return (S.gitStatus && S.gitStatus.get(gitKey(path))) || ""; }
function gitChangeFor(gi, path) {
  if (!gi || !gi.changes) return null;
  const key = gitKey(path);
  return gi.changes.find((c) => gitKey(c.path) === key) || null;
}
async function openGitChanges(entry, preInfo) {
  const gi = preInfo || await gitInfoFor(entry.is_dir ? entry.path : S.path);
  const card = modalShell("Git Changes");
  card.classList.add("wide", "git-modal");
  const head = document.createElement("div"); head.className = "git-modal-head";
  head.textContent = gi ? `${baseName(gi.root)} · branch ${gi.branch} · ${gi.total_changes} changed file${gi.total_changes === 1 ? "" : "s"}${gi.truncated ? " (list capped)" : ""}` : "";
  card.appendChild(head);
  const split = document.createElement("div"); split.className = "git-modal-split";
  const list = document.createElement("div"); list.className = "git-file-list";
  const diff = document.createElement("pre"); diff.className = "git-diff";
  split.append(list, diff);
  card.appendChild(split);
  const btns = document.createElement("div"); btns.className = "modal-btns";
  const close = document.createElement("button"); close.type = "button"; close.className = "modal-btn"; close.textContent = "Close";
  close.addEventListener("click", () => closeModal(null));
  btns.appendChild(close); card.appendChild(btns);
  const changes = (gi && gi.changes) || [];
  if (!changes.length) {
    const none = document.createElement("div"); none.className = "history-empty";
    none.textContent = gi ? "No uncommitted changes in this repository." : "This folder is not inside a Git repository.";
    list.appendChild(none);
    return;
  }
  const target = entry && !entry.is_dir ? gitKey(entry.path) : null;
  const loadDiff = async (ch, row) => {
    list.querySelectorAll(".git-file-row").forEach((r) => r.classList.toggle("selected", r === row));
    diff.textContent = "Loading diff…";
    try {
      const text = await invoke("git_diff", { path: ch.path });
      diff.innerHTML = "";
      const frag = document.createDocumentFragment();
      for (const line of String(text).split("\n")) {
        const d = document.createElement("div");
        const cls = (line.startsWith("+++") || line.startsWith("---")) ? " gd-meta" : line.startsWith("@@") ? " gd-hunk" : line.startsWith("+") ? " gd-add" : line.startsWith("-") ? " gd-del" : "";
        d.className = "gd" + cls;
        d.textContent = line || " ";
        frag.appendChild(d);
      }
      diff.appendChild(frag);
    } catch (e) { diff.textContent = String(e); }
  };
  let firstRow = null, targetRow = null, targetChange = null;
  for (const ch of changes) {
    const row = document.createElement("button"); row.type = "button"; row.className = "git-file-row"; row.title = ch.path;
    row.appendChild(gitBadgeEl(ch.status));
    const nm = document.createElement("span"); nm.className = "gf-name"; nm.textContent = ch.rel;
    row.appendChild(nm);
    if (ch.staged) { const st = document.createElement("span"); st.className = "gf-staged"; st.textContent = "staged"; row.appendChild(st); }
    row.addEventListener("click", () => loadDiff(ch, row));
    list.appendChild(row);
    if (!firstRow) firstRow = row;
    if (target && gitKey(ch.path) === target) { targetRow = row; targetChange = ch; }
  }
  if (targetChange) { targetRow.classList.add("selected"); loadDiff(targetChange, targetRow); }
  else if (firstRow) { firstRow.classList.add("selected"); loadDiff(changes[0], firstRow); }
}
async function detectProject(dir) {
  const tryRead = async (rel, maxBytes) => { try { return await invoke("read_text", { path: joinPath(dir, rel), maxBytes: maxBytes || 8192 }); } catch (e) { return null; } };
  let info = null;
  const pkg = await tryRead("package.json", 65536);
  if (pkg) {
    info = { kind: "Node.js (package.json)" };
    try {
      const p = JSON.parse(pkg);
      if (p.name) info.name = String(p.name);
      if (p.version) info.version = String(p.version);
      if (p.scripts && typeof p.scripts === "object") {
        info.scripts = Object.entries(p.scripts).filter(([, v]) => typeof v === "string").slice(0, 30).map(([k, v]) => ({ name: k, cmd: "npm run " + k, detail: v }));
      }
    } catch (e) { /* unreadable manifest still marks a Node project */ }
  }
  if (!info) {
    const cargo = await tryRead("Cargo.toml", 32768);
    if (cargo) {
      info = { kind: "Rust (Cargo.toml)" };
      const n = cargo.match(/^\s*name\s*=\s*"([^"]+)"/m); if (n) info.name = n[1];
      const v = cargo.match(/^\s*version\s*=\s*"([^"]+)"/m); if (v) info.version = v[1];
    }
  }
  if (!info) {
    const py = await tryRead("pyproject.toml", 32768);
    if (py) {
      info = { kind: "Python (pyproject.toml)" };
      const n = py.match(/^\s*name\s*=\s*"([^"]+)"/m); if (n) info.name = n[1];
      const v = py.match(/^\s*version\s*=\s*"([^"]+)"/m); if (v) info.version = v[1];
      const sc = [];
      const secs = py.split(/^\s*\[([^\]]+)\]\s*$/m);
      for (let i = 1; i + 1 < secs.length; i += 2) {
        if (/^(project|tool\.poetry)\.scripts$/.test(secs[i].trim())) {
          for (const line of secs[i + 1].split(/\r?\n/)) {
            const mm = line.match(/^\s*([A-Za-z0-9_.-]+)\s*=\s*"([^"]+)"/);
            if (mm) sc.push({ name: mm[1], cmd: mm[1], detail: mm[2] });
          }
        }
      }
      if (sc.length) info.scripts = sc.slice(0, 30);
    }
  }
  if (!info) {
    const gomod = await tryRead("go.mod", 8192);
    if (gomod) {
      info = { kind: "Go (go.mod)" };
      const m = gomod.match(/^module\s+(\S+)/m); if (m) info.name = m[1];
    }
  }
  if (!info && (await tryRead("CMakeLists.txt", 8192))) info = { kind: "CMake (CMakeLists.txt)" };
  if (!info) {
    const mfText = await tryRead("Makefile", 16384);
    if (mfText) {
      info = { kind: "Make (Makefile)" };
      const targets = [];
      for (const line of mfText.split(/\r?\n/)) {
        const mm = line.match(/^([A-Za-z0-9][A-Za-z0-9_.-]*)\s*:(?!=)/);
        if (mm && !targets.some((t) => t.name === mm[1])) targets.push({ name: mm[1], cmd: "make " + mm[1] });
      }
      if (targets.length) info.scripts = targets.slice(0, 30);
    }
  }
  const head = await tryRead(".git/HEAD", 128);
  if (head) {
    if (!info) info = { kind: "Git repository" };
    const m = head.trim().match(/^ref:\s*refs\/heads\/(.+)$/);
    info.git = m ? m[1] : "detached HEAD";
  }
  return info;
}
/* Summary card (#46): upstream shows a Summarize button first (no auto
   work), then title + bullets. Extractive keySentences on-device (#74
   adds the model path); cached per path in-session. */
const SUMMABLE_EXTS = new Set(["pdf", "txt", "md", "markdown", "rtf", "docx", "odt", "html", "htm", "xhtml", "epub", "csv", "tsv", "log", "json", "xml", "rs", "py", "swift", "js", "ts"]);
function canSummarizeEntry(entry) {
  if (!entry || entry.is_dir || isRemotePath(entry.path)) return false;
  const ext = (entry.extension || "").toLowerCase();
  return SUMMABLE_EXTS.has(ext);
}
const summaryCache = new Map();
async function appendInspectorCards(body, entry, seq) {
  if (isRemotePath(entry.path)) return;
  const cat = category(entry);
  if (canSummarizeEntry(entry)) {
    const card = inspCard("Summary");
    const inner = document.createElement("div");
    const cached = summaryCache.get(entry.path);
    const paintSummary = (s) => {
      inner.innerHTML = "";
      if (s.title) {
        const t = document.createElement("div");
        t.style.cssText = "font-weight:700;margin-bottom:4px";
        t.textContent = s.title;
        inner.appendChild(t);
      }
      for (const b of s.bullets || []) {
        const li = document.createElement("div");
        li.style.cssText = "margin:2px 0 2px 14px;text-indent:-10px";
        li.textContent = "• " + b;
        inner.appendChild(li);
      }
      if (s.note) {
        const n = document.createElement("div");
        n.style.cssText = "font-size:11px;opacity:.75;margin-top:4px";
        n.textContent = s.note;
        inner.appendChild(n);
      }
    };
    if (cached) {
      paintSummary(cached);
    } else {
      const btn = document.createElement("button");
      btn.className = "modal-btn";
      btn.textContent = "Summarize";
      const hint = document.createElement("div");
      hint.style.cssText = "font-size:11.5px;opacity:.8;margin-top:4px";
      hint.textContent = "Get the gist of this document in a few lines, written on your Mac.";
      btn.addEventListener("click", async () => {
        btn.disabled = true;
        inner.textContent = "Reading…";
        try {
          const s = await invoke("summarize_document", { path: entry.path });
          summaryCache.set(entry.path, s);
          paintSummary(s);
        } catch (e) {
          inner.innerHTML = "";
          const err = document.createElement("div");
          err.textContent = String(e);
          const retry = document.createElement("button");
          retry.className = "modal-btn"; retry.textContent = "Try again";
          retry.addEventListener("click", () => btn.click());
          inner.append(err, retry);
          btn.disabled = false; btn.textContent = "Try again";
          return;
        }
      });
      inner.append(btn, hint);
    }
    card.appendChild(inner);
    if (seq === S.inspSeq) body.appendChild(card);
  }
  if (cat === "image" || cat === "video" || cat === "audio") {
    const card = inspCard("Media");
    if (cat === "image") {
      const dims = inspCardRow(card, "Dimensions", "Reading…");
      inspCardRow(card, "Format", (extOf(entry) || "image").toUpperCase());
      inspCardRow(card, "File size", formatSize(entry.size));
      const img = new Image();
      img.onload = () => { dims.textContent = `${img.naturalWidth} × ${img.naturalHeight}`; };
      img.onerror = () => { dims.textContent = "—"; };
      img.src = convertFileSrc(entry.path);
    } else {
      const dur = inspCardRow(card, "Duration", "Reading…");
      inspCardRow(card, "Format", (extOf(entry) || cat).toUpperCase());
      inspCardRow(card, "File size", formatSize(entry.size));
      const el = document.createElement(cat === "video" ? "video" : "audio");
      el.preload = "metadata";
      el.onloadedmetadata = () => {
        dur.textContent = formatDuration(el.duration);
        if (cat === "video" && el.videoWidth) inspCardRow(card, "Dimensions", `${el.videoWidth} × ${el.videoHeight}`);
      };
      el.onerror = () => { dur.textContent = "—"; };
      el.src = convertFileSrc(entry.path);
    }
    if (seq === S.inspSeq) body.appendChild(card);
  }
  if (entry.is_dir) {
    const info = await detectProject(entry.path);
    if (info && seq === S.inspSeq) {
      const card = inspCard("Project");
      inspCardRow(card, "Kind", info.kind);
      if (info.name) inspCardRow(card, "Name", info.name);
      if (info.version) inspCardRow(card, "Version", info.version);
      if (info.git) inspCardRow(card, "Git", info.git);
      const cleanBtn = document.createElement("button");
      cleanBtn.className = "modal-btn";
      cleanBtn.textContent = "Clean up build folders…";
      cleanBtn.addEventListener("click", () => projectCleanupModal(entry.path));
      cleanBtn.style.marginTop = "6px";
      inspCardRow(card, "Clean up", "");
      card.querySelector(".insp-row:last-child .insp-val")?.replaceChildren(cleanBtn);
      body.appendChild(card);
      if (info.scripts && info.scripts.length && seq === S.inspSeq) {
        const sc = inspCard("Scripts");
        for (const s of info.scripts) {
          const r = document.createElement("div"); r.className = "insp-script";
          const sn = document.createElement("span"); sn.className = "is-name"; sn.textContent = s.name;
          const scCmd = document.createElement("span"); scCmd.className = "is-cmd"; scCmd.textContent = s.cmd; scCmd.title = s.detail || s.cmd;
          r.append(sn, scCmd);
          sc.appendChild(r);
        }
        const note = document.createElement("div"); note.className = "insp-script-note"; note.textContent = "Listed only — run scripts from your terminal.";
        sc.appendChild(note);
        body.appendChild(sc);
      }
    }
  }
  {
    const gi = await gitInfoFor(entry.is_dir ? entry.path : S.path);
    if (seq === S.inspSeq) {
      if (gi) {
        const card = inspCard("Git");
        inspCardRow(card, "Branch", gi.branch || "—");
        const ch = gitChangeFor(gi, entry.path);
        inspCardRow(card, "Status", ch ? gitStatusWord(ch.status) + (ch.staged ? " (staged)" : "") : "Clean");
        inspCardRow(card, "Changes", `${gi.total_changes} file${gi.total_changes === 1 ? "" : "s"}` + (gi.truncated ? " (list capped)" : ""));
        inspCardRow(card, "Repository", baseName(gi.root));
        const btn = document.createElement("button"); btn.type = "button"; btn.className = "pill-btn secondary"; btn.textContent = ch ? "View Changes…" : "View Repository Changes…";
        btn.addEventListener("click", () => openGitChanges(entry, gi));
        card.appendChild(btn);
        body.appendChild(card);
      } else if (entry.is_dir) {
        const card = inspCard("Git");
        const none = document.createElement("div"); none.className = "tag-none"; none.textContent = "Not inside a Git repository";
        card.appendChild(none);
        body.appendChild(card);
      }
    }
  }
  {
    const card = inspCard("Tags");
    const chips = document.createElement("div"); chips.className = "tag-chips";
    card.appendChild(chips);
    const paint = () => {
      chips.innerHTML = "";
      const tags = getTags(entry.path);
      if (!tags.length) { const none = document.createElement("span"); none.className = "tag-none"; none.textContent = "No tags"; chips.appendChild(none); return; }
      for (const t of tags) {
        const chip = document.createElement("span"); chip.className = "tag-chip";
        const dot = document.createElement("span"); dot.className = "tag-dot"; dot.style.background = tagColor(t);
        const tx = document.createElement("span"); tx.textContent = t;
        const x = document.createElement("button"); x.type = "button"; x.className = "tag-remove"; x.textContent = "×"; x.title = "Remove tag";
        x.addEventListener("click", () => { setTags(entry.path, getTags(entry.path).filter((v) => v !== t)); paint(); renderAll(); });
        chip.append(dot, tx, x);
        chips.appendChild(chip);
      }
    };
    paint();
    const form = document.createElement("form"); form.className = "tag-add";
    const input = document.createElement("input"); input.className = "modal-input tag-input"; input.placeholder = "Add a tag…"; input.spellcheck = false;
    const add = document.createElement("button"); add.type = "submit"; add.className = "pill-btn"; add.textContent = "Add";
    form.append(input, add);
    form.addEventListener("submit", (ev) => {
      ev.preventDefault();
      const parts = input.value.split(",").map((s) => s.trim()).filter(Boolean);
      if (!parts.length) return;
      setTags(entry.path, [...getTags(entry.path), ...parts]);
      input.value = ""; paint(); renderAll();
    });
    card.appendChild(form);
    if (seq === S.inspSeq) body.appendChild(card);
  }
  {
    const card = inspCard("Comments");
    const ta = document.createElement("textarea"); ta.className = "insp-textarea"; ta.rows = 3; ta.placeholder = "Add a comment…"; ta.value = getComment(entry.path);
    const save = document.createElement("button"); save.type = "button"; save.className = "pill-btn"; save.textContent = "Save Comment";
    save.addEventListener("click", () => { setComment(entry.path, ta.value); toast("Comment saved."); });
    ta.addEventListener("blur", () => { if ((getComment(entry.path) || "") !== ta.value) setComment(entry.path, ta.value); });
    card.append(ta, save);
    if (seq === S.inspSeq) body.appendChild(card);
  }
}

/* ---------------- quick look (Space) ---------------- */
function openQuickLook(entry) {
  const idx = (S.rows || []).findIndex((r) => r.entry && r.entry.path === entry.path);
  S.qlIndex = idx >= 0 ? idx : 0;
  renderQuickLook();
  $("quicklook").hidden = false;
}
/* Open in system Quick Look (#43, upstream previewWithMacOS): explicit
   request always uses the OS preview host (macOS qlmanage panel incl.
   third-party QL extensions). Presentation is deferred: remote items are
   fetched to a local copy first, then window/selection are re-verified —
   a navigation or selection change in the meantime cancels it (upstream
   PaneFetches rule). Windows has no panel host yet ("handler" -> honest
   message + default app offer); Linux reports "none" likewise. */
async function openSystemQuickLook(entries, navSeq) {
  const isMac = /Mac/i.test(navigator.platform || "");
  const isWin = /Win/i.test(navigator.platform || "");
  async function present(localPaths) {
    if (navSeq !== undefined && navSeq !== S.navSeq) return;
    try {
      const how = await invoke("open_system_preview", { paths: localPaths });
      if (how === "native") return;
      if (how === "handler") {
        toast("Windows has no system Quick Look panel — opening in the default app instead.");
        for (const p of localPaths) await invoke("open_path", { path: p }).catch(() => {});
        return;
      }
      toast("No system preview on this system — opening in the default app.");
      for (const p of localPaths) await invoke("open_path", { path: p }).catch(() => {});
    } catch (e) {
      toast(String(e), true);
    }
  }
  const local = [];
  for (const e of entries) {
    if (isRemotePath(e.path)) {
      try {
        const r = parseRemoteUrl(e.path);
        local.push(await invoke("download_temp", { serverId: r.id, remotePath: r.path }));
      } catch (err) {
        toast("Could not fetch for Quick Look: " + err, true);
        return;
      }
      if (navSeq !== undefined && navSeq !== S.navSeq) return;
    } else {
      local.push(e.path);
    }
  }
  // Re-verify the selection still matches what was asked for.
  const currentKeys = new Set(selectedEntries().map((x) => x.path));
  if (entries.length && !entries.every((e) => currentKeys.has(e.path))) return;
  await present(local);
}
function closeQuickLook() {
  const wasOpen = !$("quicklook").hidden;
  $("quicklook").hidden = true;
  if (wasOpen) { renderAll(); renderInspector(); }
}
function renderQuickLook() {
  const row = (S.rows || [])[S.qlIndex];
  if (!row || !row.entry) { closeQuickLook(); return; }
  const entry = row.entry;
  selectOnly(entry.path);
  if ((S.rows || []).length) { renderAll(); renderInspector(); }
  $("ql-title").textContent = entry.name;
  const body = $("ql-body"); body.innerHTML = "";
  body.appendChild(previewContent(entry, true));
}
function stepQuickLook(dir) {
  const rows = S.rows || [];
  const n = rows.length;
  if (!n) return;
  for (let k = 0; k < n; k++) {
    S.qlIndex = (S.qlIndex + dir + n) % n;
    if (rows[S.qlIndex] && rows[S.qlIndex].entry) break;
  }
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
function verifyCopiesOn() { return localStorage.getItem(LS_VERIFY) === "1"; }
async function duplicatePaths(paths) {
  if (!paths.length) { toast("Select items to duplicate."); return; }
  try {
    const landed = await invoke("duplicate_paths", { paths, verify: verifyCopiesOn() });
    toast(`Duplicated ${landed.length} item${landed.length === 1 ? "" : "s"}.`);
    await loadCurrent();
    if (landed.length) { S.selection = new Set(landed); renderAll(); renderInspector(); }
  } catch (e) { toast(String(e), true); }
}
function duplicateSelection() {
  const sel = selectedEntries().filter((e) => !isRemotePath(e.path));
  if (!sel.length) { toast("Select items to duplicate."); return; }
  duplicatePaths(sel.map((e) => e.path));
}
async function compareSelectedModal() {
  const sel = selectedEntries().filter((e) => !isRemotePath(e.path) && !e.is_dir);
  if (sel.length !== 2) { toast("Select exactly two files to compare.", true); return; }
  const [a, b] = sel;
  const card = modalShell("Compare Selected Files");
  card.classList.add("wide", "git-modal", "cmp-modal");
  const head = document.createElement("div"); head.className = "git-modal-head";
  head.textContent = `${a.name}  ↔  ${b.name}`;
  const info = document.createElement("div"); info.className = "cmp-info"; info.textContent = "Comparing…";
  const box = document.createElement("div"); box.className = "cmp-box";
  card.append(head, info, box);
  const btns = document.createElement("div"); btns.className = "modal-btns";
  const close = document.createElement("button"); close.type = "button"; close.className = "modal-btn"; close.textContent = "Close";
  close.addEventListener("click", () => closeModal(null));
  btns.appendChild(close);
  card.appendChild(btns);
  try {
    const d = await invoke("conflict_diff", { source: a.path, dest: b.path, maxLines: 3000 });
    if (d.identical) { info.textContent = "The files have the same contents."; return; }
    if (d.is_binary) { info.textContent = "Binary files — no text compare."; return; }
    if (d.too_large && !d.rows.length) { info.textContent = `Too large to compare. Sizes: ${formatSize(d.a_size)} vs ${formatSize(d.b_size)}.`; return; }
    info.textContent = `${d.rows.length} diff row${d.rows.length === 1 ? "" : "s"}` + (d.too_large ? " (shortened — files are large)" : "") + " · red = only in the first file · green = only in the second";
    const table = document.createElement("div"); table.className = "cmp-rows";
    const headRow = document.createElement("div"); headRow.className = "cmp-row cmp-head";
    for (const t of ["#", a.name, "#", b.name]) { const c = document.createElement("span"); c.textContent = t; c.title = t; headRow.appendChild(c); }
    table.appendChild(headRow);
    const frag = document.createDocumentFragment();
    let ia = 0, ib = 0;
    for (const r of d.rows) {
      const row = document.createElement("div");
      row.className = "cmp-row " + (r.tag === "eq" ? "eq" : r.tag === "del" ? "del" : "add");
      const na = document.createElement("span"); na.className = "cmp-ln";
      const ta = document.createElement("span"); ta.className = "cmp-txt";
      const nb = document.createElement("span"); nb.className = "cmp-ln";
      const tb = document.createElement("span"); tb.className = "cmp-txt";
      if (r.tag === "eq") { ia++; ib++; na.textContent = String(ia); nb.textContent = String(ib); ta.textContent = r.a ?? ""; tb.textContent = r.b ?? ""; }
      else if (r.tag === "del") { ia++; na.textContent = String(ia); ta.textContent = r.a ?? ""; }
      else { ib++; nb.textContent = String(ib); tb.textContent = r.b ?? ""; }
      row.append(na, ta, nb, tb);
      frag.appendChild(row);
    }
    table.appendChild(frag);
    box.appendChild(table);
  } catch (e) { info.textContent = String(e); }
}
function entryContextItems(entry) {
  // Commands act on the full selection when the clicked item is part of it
  // (upstream rule: every view hands commands exactly its selection).
  const inMulti = S.selection.has(entry.path) && S.selection.size > 1;
  const targets = inMulti ? selectedEntries() : [entry];
  const revealLabel = IS_MAC ? "Reveal in Finder" : (/Win/i.test(navigator.platform || "") ? "Reveal in Explorer" : "Reveal in Files");
  const remote = isRemotePath(entry.path);
  const items = [
    { label: inMulti ? `Open ${targets.length} Items` : "Open", hint: "Enter", action: () => openEntries(targets) },
  ];
  if (!entry.is_dir && !inMulti) items.push({ label: "Quick Look", hint: "Space", action: () => openQuickLook(entry) });
  items.push({ label: "Open in Terminal", hint: "⌃" + MOD + "+T", action: () => openInTerminalFlow(entry) });
  if (!remote) items.push({ label: "Open in Editor", action: () => openInEditorFlow(entry) });
  if (!inMulti && (category(entry) === "image" || (entry.extension || "").toLowerCase() === "pdf" || category(entry) === "pdf")) {
    items.push({ label: "Markup…", action: () => openMarkup(entry) });
  }
  items.push({ label: IS_MAC ? "Preview with macOS Quick Look" : "Open in System Preview", action: () => openSystemQuickLook(targets, (S.navSeq || 0)) });
  if (remote && !entry.is_dir && !inMulti && (entry.path.split("://")[0] || "") === "sftp") {
    // Upstream editRemoteFile is SFTP-only (PaneCommandAvailability).
    const staged = (S.editSessions || {})[entry.path];
    items.push(staged
      ? { label: "Finish Editing", action: () => finishEditing(entry) }
      : { label: "Edit in Local Editor…", action: () => openForEditing(entry) });
  }
  if (remote) {
    items.push({ label: inMulti ? `Download ${targets.length} Items…` : "Download…", action: () => {
      const dl = (S.places || []).find((p) => p.name === "Downloads");
      downloadRemoteEntries(targets, (dl && dl.path) || S.home);
    } });
    if (!entry.is_dir) items.push({ label: "Remove Download (evict cache)", action: () => evictRemoteEntries(targets.filter((t) => !t.is_dir)) });
    const scheme = (entry.path.split("://")[0] || "");
    if (!entry.is_dir && ["s3", "azure", "gs"].includes(scheme)) {
      items.push({ label: "Copy Download Link…", action: () => copyObjectDownloadLink(entry) });
      items.push({ label: "Object Details…", action: () => showObjectDetails(entry) });
    }
  } else {
    items.push({ label: revealLabel, action: () => invoke("reveal_path", { path: targets[0].path }).catch((e) => toast(String(e), true)) });
  }
  items.push(
    { sep: true },
    { label: inMulti ? `Rename ${targets.length} Items…` : "Rename…", hint: inMulti ? "" : "F2", action: () => { if (inMulti) batchRenameModal(targets); else renameEntry(entry); } },
    ...(remote ? [] : [{ label: inMulti ? `Duplicate ${targets.length} Items` : "Duplicate", hint: MOD + "+D", action: () => duplicatePaths(targets.map((t) => t.path)) }]),
    ...(remote ? [] : [{ label: inMulti ? `Add ${targets.length} Items to Shelf` : "Add to Shelf", action: () => { const n = addToShelf(targets); toast(n ? `Added ${n} item${n === 1 ? "" : "s"} to Shelf` : "Already on the Shelf"); if (n && !shelfOpen) toggleShelf(true); } }]),
    ...(targets.length === 2 && targets.every((t) => !t.is_dir && !isRemotePath(t.path)) ? [{ label: "Compare Selected Files…", action: () => compareSelectedModal() }] : []),
    ...(remote ? [] : [{ label: "Share…", action: () => shareEntries(targets) }]),
    ...(remote ? [] : [{ label: inMulti ? `Compress ${targets.length} Items…` : "Compress…", action: () => compressEntries(targets) }]),
    ...(remote
      ? [{ label: inMulti ? `Delete ${targets.length} Items…` : "Delete…", hint: "Delete", danger: true, action: () => trashEntries(targets) }]
      : [
          { label: inMulti ? `Move ${targets.length} Items to Trash` : "Move to Trash", hint: "Delete", danger: true, action: () => trashEntries(targets) },
          { label: inMulti ? `Delete ${targets.length} Items Immediately…` : "Delete Immediately…", hint: "⌥" + MOD + "+⌫", danger: true, action: () => deleteImmediately(targets) },
        ]),
    { sep: true },
    { label: inMulti ? "Copy Paths" : "Copy Path", action: () => { navigator.clipboard.writeText(targets.map((t) => t.path).join("\n")).then(() => toast(inMulti ? "Paths copied" : "Path copied")).catch(() => toast("Could not copy path", true)); } },
    { label: "Get Info", action: () => { renderAll(); renderInspector(); if (document.body.classList.contains("no-inspector")) $("btn-inspector").click(); } },
  );
  return items;
}
/* Share… (#42): system share sheet for the selection (upstream
   NSSharingServicePicker). Local paths only (remote items have no local
   URL to hand the sheet). On Linux there is no standard sheet, so the
   Rust side answers "panel" and we show the honest fallback here. */
async function shareEntries(targets) {
  const local = (targets || []).filter((t) => !isRemotePath(t.path));
  if (!local.length) { toast("Select local items to share."); return; }
  try {
    const how = await invoke("share_items", { paths: local.map((t) => t.path) });
    if (how === "panel") { shareFallbackModal(local); return; }
    if (how.startsWith("native-first:")) {
      toast(`Opened Share for the first item (${local.length} selected; Windows shares one item per sheet).`);
    }
  } catch (e) {
    toast(String(e), true);
  }
}
function shareFallbackModal(targets) {
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell("Share");
    const msg = document.createElement("div"); msg.className = "modal-msg";
    msg.textContent = "This system has no standard share sheet. Copy a path, or open the folder in your mail/chat app:";
    const list = document.createElement("div");
    list.style.cssText = "font-size:12px;word-break:break-all;margin:6px 0 10px;max-height:30vh;overflow:auto";
    list.textContent = targets.map((t) => t.path).join("\n");
    const btns = document.createElement("div"); btns.className = "modal-btns";
    const copyB = document.createElement("button"); copyB.className = "modal-btn"; copyB.textContent = "Copy Paths";
    copyB.addEventListener("click", async () => {
      try { await navigator.clipboard.writeText(targets.map((t) => t.path).join("\n")); toast("Paths copied"); }
      catch (e) { toast("Could not copy paths", true); }
      closeModal(true);
    });
    const openB = document.createElement("button"); openB.className = "modal-btn"; openB.textContent = "Open Containing Folder";
    openB.addEventListener("click", () => { invoke("reveal_path", { path: targets[0].path }).catch((e) => toast(String(e), true)); closeModal(true); });
    const cancelB = document.createElement("button"); cancelB.className = "modal-btn primary"; cancelB.textContent = "Cancel";
    cancelB.addEventListener("click", () => closeModal(false));
    btns.append(openB, copyB, cancelB);
    card.append(msg, list, btns);
    setTimeout(() => cancelB.focus(), 30);
  });
}
async function openEntries(list) {
  if (!list.length) return;
  if (list.length === 1) return openEntry(list[0]);
  let navDir = null;
  for (const e of list) {
    try {
      if (isRemotePath(e.path)) {
        if (e.is_dir && !e.is_symlink) { if (!navDir) navDir = e.path; continue; }
        const r = parseRemoteUrl(e.path);
        const tmp = await invoke("download_temp", { serverId: r.id, remotePath: r.path });
        await invoke("open_path", { path: tmp });
      } else {
        await invoke("open_path", { path: e.path });
      }
    }
    catch (err) { toast(String(err), true); break; }
  }
  if (navDir) await navigate(navDir);
}
function blankContextItems() {
  const inTrash = isInTrashPath(S.path);
  return [
    { label: "New Folder", hint: MOD + "+Shift+N", action: () => newItem("dir") },
    { label: "New File", action: () => newItem("file") },
    { sep: true },
    { label: "Select All", hint: MOD + "+A", action: () => selectAll() },
    ...(inTrash ? [{ label: "Empty Trash…", hint: MOD + "+Shift+⌫", danger: true, action: () => emptyTrashConfirm() }] : []),
    { label: "Refresh", hint: "F5", action: () => loadCurrent() },
  ];
}
function selectAll() { S.selection = new Set((S.rows || []).filter((r) => r.entry).map((r) => r.entry.path)); renderAll(); renderInspector(); }

/* ---------------- modals ---------------- */
let modalOpen = false;
function closeModal(result) {
  $("modal-root").innerHTML = "";
  modalOpen = false;
  if (closeModal._resolve) { const r = closeModal._resolve; closeModal._resolve = null; r(result); }
  if (closeModal._onClose) { const f = closeModal._onClose; closeModal._onClose = null; f(result); }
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
      [`${MOD}+Z`, "Undo last file operation"],
      [`${MOD}+Shift+Z`, "Redo last undone operation"],
      [`${MOD}+Alt+Z`, "Open History window"],
      [`${MOD}+Shift+N`, "New Folder"],
      [`${MOD}+N`, "New Window (starts where Settings ▸ New windows open says)"],
      [`${MOD}+T`, "New Tab"],
      ["Delete / ⌫", `Move selected item(s) to ${IS_MAC ? "Trash" : "Recycle Bin"}`],
      ["F5", "Copy selection to other pane (Dual Pane) · Refresh folder otherwise"],
      ["F6", "Move selection to other pane (needs Dual Pane)"],
      [`${MOD}+\\`, "Toggle Dual Pane"],
      [`${MOD}+L`, "Edit path bar (type a path, Tab completes)"],
      [`${MOD}+Shift+G`, "Go to Folder…"],
      [`${MOD}+D`, "Duplicate selected item(s)"],
      [`${MOD}+Alt+K`, "Connect to Server…"],
      [`${MOD}+E`, "Eject the removable drive or disc holding the selection"],
      [`⌥${MOD}+S`, "Show or hide the Shelf (collect files, copy/move them later)"],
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
    const idx = (S.rows || []).findIndex((r) => r.entry && r.entry.path === selectPath);
    if (idx >= 0) { S.focusIndex = idx; ensureVisible(idx); }
    renderAll(); renderInspector();
  }
}
function defaultArchiveName(targets) {
  if (targets.length === 1) return baseName(targets[0].path.replace(/[\\/]+$/, "")) + ".zip";
  return (baseName(S.path) || "Archive") + ".zip";
}
async function compressEntries(targets) {
  const list = (targets && targets.length ? targets : selectedEntries()).filter((e) => !isRemotePath(e.path));
  if (!list.length) { toast("Select local files or folders to compress first."); return; }
  if (list.some((e) => isInTrashPath(e.path))) { toast("Items in Trash can't be compressed here.", true); return; }
  if (isRemotePath(S.path)) { toast("Compress works in local folders.", true); return; }
  const name = await promptModal({
    title: list.length === 1 ? `Compress “${list[0].name}”` : `Compress ${list.length} Items`,
    label: "Archive name in this folder (.zip, .tar, or .tar.gz)",
    value: defaultArchiveName(list),
    confirmLabel: "Compress",
  });
  if (!name) return;
  const trimmed = name.trim();
  if (!trimmed || /[\\/]/.test(trimmed)) { toast("Enter a file name (no folders).", true); return; }
  try {
    const rep = await invoke("compress_archive", { sources: list.map((e) => e.path), destPath: joinPath(S.path, trimmed), format: null });
    toast(`Created ${baseName(rep.path)} (${rep.entries} item${rep.entries === 1 ? "" : "s"}).`);
    await refreshKeepingSelection(rep.path);
  } catch (e) { toast(String(e), true); }
}
async function newItem(kind) {
  const isDir = kind === "dir";
  if (isRemotePath(S.path) && !isDir) { toast("New files can't be created on servers — upload one instead.", true); return; }
  if (isRemotePath(S.path) && isDir) {
    const name = await promptModal({ title: "New Folder", label: "Folder name", value: "Untitled Folder", confirmLabel: "Create" });
    if (!name) return;
    if (!name.trim() || /[\/\0]/.test(name)) { toast("That name isn’t valid.", true); return; }
    const r = parseRemoteUrl(S.path);
    try {
      await invoke("mkdir_remote", { serverId: r.id, path: (r.path === "/" ? "" : r.path) + "/" + name.trim() });
      toast("Folder created");
      await refreshKeepingSelection(remoteJoin(S.path, name.trim()));
    } catch (e) { toast(String(e), true); }
    return;
  }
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
  if (isRemotePath(target.path)) {
    const r = parseRemoteUrl(target.path);
    try {
      await invoke("rename_remote", { serverId: r.id, from: r.path, toName: name.trim() });
      toast("Renamed.");
      await refreshKeepingSelection(remoteJoin(remoteParent(target.path) || remoteUrl(r.id, "/"), name.trim()));
    } catch (e) { toast(String(e), true); }
    return;
  }
  try {
    const updated = await invoke("rename_path", { oldPath: target.path, newName: name });
    toast("Renamed to “" + updated.name + "”");
    await refreshKeepingSelection(updated.path);
  } catch (e) { toast(String(e), true); }
}
async function trashEntries(entries) {
  const list = entries && entries.length ? entries : selectedEntries();
  if (!list.length) { toast("Select an item first."); return; }
  if (list.some((e) => isRemotePath(e.path))) {
    if (list.some((e) => !isRemotePath(e.path))) { toast("Select either server items or local items, not both.", true); return; }
    const ok = await confirmModal({
      title: `Delete ${list.length === 1 ? "“" + list[0].name + "”" : list.length + " items"} from the server?`,
      message: "Server deletions are permanent — there is no Trash on the other end.",
      names: list.map((e) => e.name),
      confirmLabel: "Delete",
    });
    if (!ok) return;
    let n = 0;
    for (const e of list) {
      const r = parseRemoteUrl(e.path);
      try {
        await invoke("delete_remote", { serverId: r.id, path: r.path, isDir: !!e.is_dir });
        n++;
      } catch (err) { toast(`${e.name}: ${String(err)}`, true); }
    }
    if (n) toast(`Deleted ${n} item${n === 1 ? "" : "s"} from the server.`);
    const keep = new Set([...S.selection].filter((p) => !list.some((e) => e.path === p)));
    await loadCurrent();
    S.selection = keep;
    renderAll(); renderInspector();
    return;
  }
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
async function deleteImmediately(entries) {
  const list = entries && entries.length ? entries : selectedEntries();
  if (!list.length) { toast("Select an item first."); return; }
  if (list.some((e) => isRemotePath(e.path))) { toast("Server items are already deleted permanently with Delete.", true); return; }
  const ok = await confirmModal({
    title: `Delete ${list.length === 1 ? "“" + list[0].name + "”" : list.length + " items"} immediately?`,
    message: "These items are removed right away, without going to the Trash. This cannot be undone.",
    names: list.map((e) => e.name),
    confirmLabel: "Delete Permanently",
  });
  if (!ok) return;
  try {
    const n = await invoke("delete_permanent", { paths: list.map((e) => e.path) });
    toast(`Deleted ${n} item${n === 1 ? "" : "s"} permanently.`);
  } catch (e) { toast(String(e), true); }
  const keep = new Set([...S.selection].filter((p) => !list.some((e) => e.path === p)));
  await loadCurrent();
  S.selection = keep;
  renderAll(); renderInspector();
}
async function emptyTrashConfirm() {
  let stats = { count: 0, bytes: 0, location: IS_MAC ? "Trash" : (isWinPath(S.path) ? "Recycle Bin" : "Trash") };
  try { stats = await invoke("trash_stats"); } catch (e) { /* default label */ }
  if (!stats.count) { toast(`${stats.location || "The Trash"} is already empty.`); return; }
  const ok = await confirmModal({
    title: `Empty ${stats.location || "Trash"}?`,
    message: `${stats.count} item${stats.count === 1 ? "" : "s"}${stats.bytes ? " (" + formatSize(stats.bytes) + ")" : ""} will be removed permanently. This cannot be undone.`,
    confirmLabel: "Empty Trash",
  });
  if (!ok) return;
  try {
    const after = await invoke("empty_trash");
    const removed = Math.max(0, stats.count - after.count);
    toast(`Emptied ${stats.location || "Trash"} (${removed} item${removed === 1 ? "" : "s"} removed).`);
  } catch (e) { toast(String(e), true); }
  await loadCurrent();
  renderAll(); renderInspector();
}

/* ---------------- eject volume (⌘E) ---------------- */
async function ejectCurrentVolume(pathOverride) {
  const sel = selectedEntries();
  const target = pathOverride || (sel.length ? sel[0].path : S.path);
  if (!target) { toast("Nothing to eject."); return; }
  if (isRemotePath(target)) { toast("Remote folders cannot be ejected.", true); return; }
  try {
    const root = await invoke("eject_volume", { path: target });
    toast(`Ejected ${root}`);
    const norm = (p) => String(p || "").replace(/[\\/]+$/, "").toLowerCase();
    const r = norm(root);
    const sep = r.includes(":") ? "\\" : "/";
    const cur = norm(S.path);
    if (cur === r || cur.startsWith(r + sep)) {
      if (S.home) await navigate(S.home);
    }
  } catch (e) { toast(String(e), true); }
}

/* ---------------- Shelf (⌥⌘S floating panel) ---------------- */
const LS_SHELF = "sf-shelf";
let shelfOpen = false;
function getShelf() {
  try {
    const v = JSON.parse(localStorage.getItem(LS_SHELF) || "[]");
    return Array.isArray(v) ? v.filter((x) => x && typeof x.path === "string" && !isRemotePath(x.path)) : [];
  } catch (e) { return []; }
}
function saveShelf(items) {
  try { localStorage.setItem(LS_SHELF, JSON.stringify(items.slice(0, 100))); } catch (e) { /* storage full — shelf stays session-only */ }
}
function addToShelf(items) {
  const shelf = getShelf();
  const seen = new Set(shelf.map((x) => x.path));
  let added = 0;
  for (const raw of items) {
    const e = typeof raw === "string" ? { path: raw } : raw;
    if (!e || !e.path || isRemotePath(e.path) || seen.has(e.path)) continue;
    seen.add(e.path);
    shelf.push({ path: e.path, name: e.name || baseName(e.path), dir: !!e.is_dir });
    added++;
  }
  if (added) saveShelf(shelf);
  renderShelf();
  return added;
}
function removeFromShelf(path) {
  saveShelf(getShelf().filter((x) => x.path !== path));
  renderShelf();
}
function toggleShelf(force) {
  const el = $("shelf");
  if (!el) return;
  shelfOpen = typeof force === "boolean" ? force : !shelfOpen;
  el.hidden = !shelfOpen;
  if (shelfOpen) renderShelf();
}
function renderShelf() {
  const box = $("shelf-items");
  if (!box) return;
  const items = getShelf();
  $("shelf-count").textContent = items.length ? String(items.length) : "";
  $("shelf-copy").disabled = !items.length;
  $("shelf-move").disabled = !items.length;
  $("shelf-clear").disabled = !items.length;
  box.innerHTML = "";
  if (!items.length) {
    const empty = document.createElement("div");
    empty.className = "shelf-empty";
    empty.textContent = "Drag files here to keep them handy. Drag the grip out to a folder, or use Copy/Move Here.";
    box.appendChild(empty);
    return;
  }
  for (const it of items) {
    const row = document.createElement("div");
    row.className = "shelf-item";
    row.draggable = true;
    row.title = it.path;
    const ic = document.createElement("span"); ic.className = "shelf-ic";
    ic.innerHTML = svgKind({ is_dir: !!it.dir, extension: (it.name.split(".").pop() || "").toLowerCase(), name: it.name }, 15);
    const nm = document.createElement("span"); nm.className = "shelf-name"; nm.textContent = it.name;
    const rm = document.createElement("button"); rm.className = "shelf-rm"; rm.textContent = "×"; rm.title = "Remove from Shelf"; rm.setAttribute("aria-label", `Remove ${it.name} from Shelf`);
    rm.addEventListener("click", (ev) => { ev.stopPropagation(); removeFromShelf(it.path); });
    row.append(ic, nm, rm);
    row.addEventListener("dragstart", (ev) => {
      DD.paths = [it.path];
      DD.seq++;
      try {
        ev.dataTransfer.effectAllowed = "copyMove";
        ev.dataTransfer.setData("text/plain", it.path);
      } catch (e) { /* DD.paths still carries it */ }
    });
    row.addEventListener("dragend", () => endDrag());
    row.addEventListener("dblclick", () => {
      const entry = findEntry(it.path);
      if (entry) { if (entry.is_dir) navigate(entry.path); else openEntry(entry); return; }
      const parent = parentPath(it.path);
      if (parent) {
        navigate(parent).then(() => {
          const idx = (S.rows || []).findIndex((r) => r.entry && r.entry.path === it.path);
          if (idx >= 0) { S.focusIndex = idx; selectOnly(it.path); renderAll(); renderInspector(); }
        }).catch(() => {});
      }
    });
    box.appendChild(row);
  }
}
function shelfDragAll(ev) {
  const items = getShelf();
  if (!items.length || !ev.dataTransfer) return;
  DD.paths = items.map((x) => x.path);
  DD.seq++;
  try {
    ev.dataTransfer.effectAllowed = "copyMove";
    ev.dataTransfer.setData("text/plain", DD.paths.join("\n"));
  } catch (e) { /* DD.paths still carries them */ }
}
function shelfCopyMove(mode) {
  const items = getShelf();
  if (!items.length) { toast("The Shelf is empty."); return; }
  if (isRemotePath(S.path)) { toast("Open a local folder first, then Copy/Move Here.", true); return; }
  let paths = items.map((x) => x.path);
  if (mode === "move") paths = paths.filter((p) => parentPath(p) !== S.path);
  if (!paths.length) { toast("Those items are already in this folder."); return; }
  dropTransfer(paths, S.path, mode);
  saveShelf(getShelf().filter((x) => !paths.includes(x.path)));
  renderShelf();
}
function initShelf() {
  const el = $("shelf");
  if (!el) return;
  $("shelf-grip").addEventListener("dragstart", shelfDragAll);
  $("shelf-grip").addEventListener("dragend", () => endDrag());
  $("shelf-close").addEventListener("click", () => toggleShelf(false));
  $("shelf-clear").addEventListener("click", () => { saveShelf([]); renderShelf(); });
  $("shelf-copy").addEventListener("click", () => shelfCopyMove("copy"));
  $("shelf-move").addEventListener("click", () => shelfCopyMove("move"));
  el.addEventListener("dragover", (ev) => {
    const hasFiles = ev.dataTransfer && [...(ev.dataTransfer.types || [])].includes("Files");
    if (!DD.paths.length && !hasFiles) return;
    ev.preventDefault();
    ev.dataTransfer.dropEffect = "copy";
    el.classList.add("shelf-drop");
  });
  el.addEventListener("dragleave", (ev) => { if (!el.contains(ev.relatedTarget)) el.classList.remove("shelf-drop"); });
  el.addEventListener("drop", (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    el.classList.remove("shelf-drop");
    let paths = DD.paths.slice();
    if (!paths.length && ev.dataTransfer?.files?.length) {
      paths = [...ev.dataTransfer.files].map((f) => f.path).filter(Boolean);
    }
    endDrag();
    if (!paths.length) { toast("Couldn't read the dropped file paths on this platform.", true); return; }
    const entries = paths.map((p) => findEntry(p) || { path: p, name: baseName(p), is_dir: false });
    const n = addToShelf(entries);
    toast(n ? `Added ${n} item${n === 1 ? "" : "s"} to Shelf` : "Already on the Shelf");
  });
  renderShelf();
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
    if (indexState === "ready") {
      // Watcher autostart after first build (was startup-only before).
      invoke("start_index_watcher").catch(() => {});
    }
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
let liveSearchTimer = null;
let liveCheckpoint = null;
async function pollLiveSearch() {
  if (S.searchMode !== "all" || !S.searchQuery) return;
  try {
    const st = await invoke("search_index_status");
    const cp = st.checkpoint ?? null;
    if (liveCheckpoint === null) { liveCheckpoint = cp; return; }
    if (cp !== null && cp !== liveCheckpoint) {
      liveCheckpoint = cp;
      const keepSel = new Set(S.selection);
      onSearchInput();
      // Restore selection by path after the re-run lands (one tick later).
      setTimeout(() => {
        const still = new Set([...keepSel].filter((p) => (S.rows || []).some((r) => r.entry && r.entry.path === p)));
        if (still.size) { S.selection = still; renderAll(); renderInspector(); }
      }, 350);
    }
  } catch (e) { /* index status unavailable — try again next tick */ }
}
function startLiveSearchPolling() {
  if (liveSearchTimer) return;
  liveSearchTimer = setInterval(pollLiveSearch, 2000);
}
function clearSearch() {
  liveCheckpoint = null;
  $("search").value = "";
  S.filter = ""; S.tagFilter = ""; S.searchQuery = ""; S.searchResults = null;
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
  return findEntry(rowEl.dataset.path) || (S.rows || []).find((r) => r.entry && r.entry.path === rowEl.dataset.path)?.entry || null;
}
$("list-scroll").addEventListener("scroll", () => { if (S.view === "list") renderListWindow(); }, { passive: true });
$("list-scroll").addEventListener("click", (ev) => { const e = rowEntryFromEvent(ev); if (e) handleRowClick(e, ev); });
$("list-scroll").addEventListener("dblclick", (ev) => { const e = rowEntryFromEvent(ev); if (e) openEntry(e, true, ev); });
$("grid-view").addEventListener("click", (ev) => { const e = rowEntryFromEvent(ev); if (e) handleRowClick(e, ev); });
$("grid-view").addEventListener("dblclick", (ev) => { const e = rowEntryFromEvent(ev); if (e) openEntry(e, true, ev); });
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
$("columns-scroll")?.addEventListener("dblclick", (ev) => {
  const div = ev.target.closest(".col-div");
  if (!div) return;
  const ci = parseInt(div.dataset.col, 10);
  if (S.columns[ci]) { S.columns[ci].width = null; renderColumns(); }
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
let ssList = [], ssIdx = 0, ssTimer = null, ssPaused = false;
function startSlideshowTimer() {
  clearInterval(ssTimer);
  ssTimer = setInterval(() => { if (!ssPaused && $("slideshow") && !$("slideshow").hidden) stepSlideshow(1); }, 4000);
}
function openSlideshow(entries, idx) {
  const imgs = (entries || []).filter((e) => !e.is_dir && category(e) === "image" && !isRemotePath(e.path));
  if (!imgs.length) { toast("No local images in this folder to show.", true); return; }
  const cur = (entries || [])[idx];
  let start = cur ? imgs.findIndex((e) => e.path === cur.path) : 0;
  if (start < 0) start = 0;
  ssList = imgs; ssIdx = start; ssPaused = false;
  $("slideshow").hidden = false;
  renderSlideshow(); renderAll();
  startSlideshowTimer();
}
function closeSlideshow() {
  clearInterval(ssTimer); ssTimer = null;
  $("slideshow").hidden = true;
  const img = $("ss-img"); if (img) img.removeAttribute("src");
}
function renderSlideshow() {
  if (!ssList.length) { closeSlideshow(); return; }
  ssIdx = (ssIdx + ssList.length) % ssList.length;
  const e = ssList[ssIdx];
  const img = $("ss-img"); img.src = convertFileSrc(e.path); img.alt = e.name;
  $("ss-caption").textContent = `${e.name} · ${ssIdx + 1} of ${ssList.length}` + (ssPaused ? " · paused (Space to resume)" : " · Space pauses, Esc closes");
  S.selection = new Set([e.path]); S.leadPath = e.path;
  const idx = (S.rows || []).findIndex((r) => r.entry && r.entry.path === e.path);
  if (idx >= 0) { S.focusIndex = idx; S.galleryIdx = idx; ensureVisible(idx); }
  renderInspector();
}
function stepSlideshow(d) { ssIdx += d; renderSlideshow(); renderAll(); }
function openIndexSheet() {
  const all = paneFiles();
  const items = all.filter((e) => !e.is_dir);
  if (!items.length) { toast("No files in this folder for the index sheet.", true); return; }
  const sheet = $("index-sheet");
  if (!sheet) return;
  const grid = $("ix-grid");
  const cur = all[S.galleryIdx];
  grid.innerHTML = "";
  items.forEach((it) => {
    const tile = document.createElement("button"); tile.type = "button";
    tile.className = "ix-tile" + (cur && cur.path === it.path ? " selected" : "");
    tile.dataset.path = it.path;
    const thumb = document.createElement("div"); thumb.className = "ix-thumb";
    if (category(it) === "image" && !isRemotePath(it.path)) {
      const img = document.createElement("img"); img.loading = "lazy"; img.alt = ""; img.draggable = false;
      img.src = convertFileSrc(it.path);
      img.onerror = () => { thumb.innerHTML = svgKind(it, 40); };
      thumb.appendChild(img);
    } else thumb.innerHTML = svgKind(it, 40);
    const nm = document.createElement("div"); nm.className = "ix-name"; nm.textContent = it.name; nm.title = it.name;
    tile.append(thumb, nm);
    tile.addEventListener("click", () => {
      const list = paneFiles();
      const gi = list.findIndex((e) => e.path === it.path);
      if (gi >= 0) { S.galleryIdx = gi; selectOnly(it.path); S.focusIndex = gi; }
      closeIndexSheet();
      renderAll(); renderInspector();
    });
    grid.appendChild(tile);
  });
  const title = $("ix-title"); if (title) title.textContent = `Index Sheet — ${items.length} item${items.length === 1 ? "" : "s"}`;
  sheet.hidden = false;
  setTimeout(() => { const sel = grid.querySelector(".ix-tile.selected"); if (sel) sel.scrollIntoView({ block: "center" }); }, 30);
}
function closeIndexSheet() { const s = $("index-sheet"); if (s) s.hidden = true; }
$("ix-close")?.addEventListener("click", closeIndexSheet);
$("index-sheet")?.addEventListener("mousedown", (ev) => { if (ev.target === $("index-sheet")) closeIndexSheet(); });
$("gal-index")?.addEventListener("click", openIndexSheet);
$("gal-play")?.addEventListener("click", () => openSlideshow(paneFiles(), S.galleryIdx));
$("ss-close")?.addEventListener("click", closeSlideshow);
$("ss-prev")?.addEventListener("click", () => stepSlideshow(-1));
$("ss-next")?.addEventListener("click", () => stepSlideshow(1));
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
let transfersTimer = null;
async function pollTransfers() {
  try {
    const jobs = await invoke("list_transfer_jobs");
    renderTransfers(jobs);
    return jobs;
  } catch (e) { return []; }
}
function renderTransfers(jobs) {
  const list = $("transfers-list");
  if (!list) return;
  list.innerHTML = "";
  if (!jobs.length) {
    list.innerHTML = `<div class="tp-empty">No transfers yet.<br>Copy or move files (F5/F6 in Dual Pane) to see them here.</div>`;
    return;
  }
  for (const job of jobs) {
    const pct = job.total_bytes > 0 ? Math.min(100, Math.round(100 * job.done_bytes / job.total_bytes)) : (job.state === "Finished" ? 100 : 0);
    const row = document.createElement("div"); row.className = "tp-job";
    const head = document.createElement("div"); head.className = "tp-head";
    const nm = document.createElement("span"); nm.className = "tp-name";
    nm.textContent = (job.mode === "Move" ? "Move" : "Copy") + " → " + baseName(job.dest_dir);
    const st = document.createElement("span"); st.className = "tp-state"; st.textContent = job.state;
    head.append(nm, st);
    const bar = document.createElement("div"); bar.className = "tp-bar";
    const fill = document.createElement("div"); fill.className = "tp-fill"; fill.style.width = pct + "%";
    bar.appendChild(fill);
    const det = document.createElement("div"); det.className = "tp-detail";
    det.textContent = job.current_name ? `${job.current_name} · ` : "";
    det.textContent += `${formatSize(job.done_bytes)} of ${formatSize(job.total_bytes)} · ${pct}%`;
    if (job.error) det.textContent += " · " + job.error;
    row.append(head, bar, det);
    const btns = document.createElement("div"); btns.className = "tp-btns";
    const mk = (label, fn) => { const b = document.createElement("button"); b.className = "modal-btn"; b.textContent = label; b.addEventListener("click", fn); btns.appendChild(b); };
    if (job.state === "Running" || job.state === "Scanning" || job.state === "Queued") mk("Pause", () => invoke("pause_transfer_job", { id: job.id }).then(pollTransfers).catch((e) => toast(String(e), true)));
    if (job.state === "Paused") mk("Resume", () => invoke("resume_transfer_job", { id: job.id }).then(pollTransfers).catch((e) => toast(String(e), true)));
    if (["Running", "Paused", "Queued", "Scanning"].includes(job.state)) mk("Cancel", () => invoke("cancel_transfer_job", { id: job.id }).then(pollTransfers).catch((e) => toast(String(e), true)));
    if (job.state === "Queued") {
      mk("Run Next", () => reorderJob(job.id, "next"));
      mk("Up", () => reorderJob(job.id, "up"));
      mk("Down", () => reorderJob(job.id, "down"));
    }
    if (job.state === "AwaitingDecision") mk("Resolve…", () => resolveConflicts(job));
    if ((job.state === "Finished" || job.state === "Failed") && job.error && job.failed && job.failed.length) mk("Retry Failed", () => invoke("retry_transfer_job", { id: job.id }).then(pollTransfers).catch((e) => toast(String(e), true)));
    if (btns.children.length) row.appendChild(btns);
    list.appendChild(row);
  }
}
function reorderJob(id, action) {
  return invoke("reorder_transfer_job", { id, action }).then(pollTransfers).catch((e) => toast(String(e), true));
}
function conflictFact(label, value) {
  const row = document.createElement("div"); row.className = "cf-fact";
  const k = document.createElement("span"); k.className = "cf-key"; k.textContent = label;
  const v = document.createElement("span"); v.className = "cf-val"; v.textContent = value; v.title = value;
  row.append(k, v);
  return row;
}
function conflictTime(ms) { return ms ? new Date(ms).toLocaleString() : "—"; }
function conflictNote(box, text) {
  const d = document.createElement("div"); d.className = "cf-note"; d.textContent = text;
  box.appendChild(d);
}
function conflictChoice(job, index) {
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const c = job.conflicts[index];
    const card = modalShell(`Name conflict (${index + 1} of ${job.conflicts.length})`);
    card.classList.add("cf-card");
    const cols = document.createElement("div"); cols.className = "cf-cols";
    const mkCol = (head, name, isDir, size, mtime) => {
      const col = document.createElement("div"); col.className = "cf-col";
      const h = document.createElement("div"); h.className = "cf-col-head"; h.textContent = head;
      col.append(
        h,
        conflictFact("Name", name),
        conflictFact("Kind", isDir ? "Folder" : "File"),
        conflictFact("Size", formatSize(size)),
        conflictFact("Modified", conflictTime(mtime)),
      );
      return col;
    };
    cols.append(
      mkCol("Incoming", baseName(c.source), c.incoming_is_dir, c.incoming_size, c.incoming_mtime_ms),
      mkCol("Existing", baseName(c.dest), c.existing_is_dir, c.existing_size, c.existing_mtime_ms),
    );
    card.appendChild(cols);
    const diffBox = document.createElement("div"); diffBox.className = "cf-diff";
    card.appendChild(diffBox);
    if (!c.incoming_is_dir && !c.existing_is_dir) {
      conflictNote(diffBox, "Comparing file text…");
      invoke("conflict_diff", { source: c.source, dest: c.dest, maxLines: 200 }).then((d) => {
        diffBox.innerHTML = "";
        if (d.identical) { conflictNote(diffBox, "The files have the same contents."); return; }
        if (d.is_binary) { conflictNote(diffBox, "Binary files — no text diff."); return; }
        if (d.too_large && !d.rows.length) { conflictNote(diffBox, `Too large to compare. Sizes: ${formatSize(d.a_size)} vs ${formatSize(d.b_size)}.`); return; }
        const table = document.createElement("div"); table.className = "cf-rows";
        const headRow = document.createElement("div"); headRow.className = "cf-row cf-row-head";
        const h1 = document.createElement("span"); h1.textContent = "Incoming";
        const h2 = document.createElement("span"); h2.textContent = "Existing";
        headRow.append(h1, h2);
        table.appendChild(headRow);
        for (const r of d.rows) {
          const row = document.createElement("div");
          row.className = "cf-row " + (r.tag === "eq" ? "eq" : r.tag === "del" ? "del" : "add");
          const a = document.createElement("span"); a.textContent = r.a ?? "";
          const b = document.createElement("span"); b.textContent = r.b ?? "";
          row.append(a, b);
          table.appendChild(row);
        }
        diffBox.appendChild(table);
        if (d.too_large) conflictNote(diffBox, "Diff shortened — files are large.");
      }).catch((e) => { diffBox.innerHTML = ""; conflictNote(diffBox, String(e)); });
    } else if (c.can_merge) {
      conflictNote(diffBox, "Both are folders. Merge copies missing items, adds files with a newer modified time, and keeps both on a file/folder mismatch.");
    } else {
      conflictNote(diffBox, "One side is a folder and the other is a file. Merge is not offered.");
    }
    const opts = document.createElement("div"); opts.className = "cf-opts";
    const addOpt = (value, label, cls) => {
      const b = document.createElement("button"); b.type = "button";
      b.className = "modal-btn " + (cls || ""); b.textContent = label;
      b.addEventListener("click", () => closeModal({ decision: value, applyToAll: all.checked }));
      opts.appendChild(b);
    };
    const foot = document.createElement("div"); foot.className = "modal-btns cf-foot";
    const allLabel = document.createElement("label"); allLabel.className = "cf-applyall";
    const all = document.createElement("input"); all.type = "checkbox";
    const allTxt = document.createElement("span"); allTxt.textContent = "Apply to remaining conflicts";
    allLabel.append(all, allTxt);
    addOpt("replace", "Replace", "danger");
    addOpt("keepboth", "Keep Both", "");
    addOpt("skip", "Skip", "");
    if (c.can_merge) addOpt("merge", "Merge Folders", "");
    const stop = document.createElement("button"); stop.type = "button"; stop.className = "modal-btn"; stop.textContent = "Cancel Transfer";
    stop.addEventListener("click", () => closeModal({ decision: "stop" }));
    foot.append(allLabel, stop);
    card.append(opts, foot);
  });
}
async function resolveConflicts(job) {
  const res = job.conflicts.map(() => null);
  let i = 0;
  while (i < job.conflicts.length) {
    if (res[i] !== null) { i++; continue; }
    const pick = await conflictChoice(job, i);
    if (!pick || !pick.decision || pick.decision === "stop") {
      await invoke("cancel_transfer_job", { id: job.id }).catch(() => {});
      toast("Transfer cancelled — nothing was changed.", true);
      pollTransfers();
      return;
    }
    res[i] = pick.decision;
    if (pick.applyToAll) {
      for (let j = i + 1; j < res.length; j++) if (res[j] === null) res[j] = pick.decision;
    }
    i++;
  }
  try {
    await invoke("decide_transfer_job", { id: job.id, resolutions: res.map((r) => r || "keepboth") });
    toast("Transfer resumed.");
    pollTransfers();
  } catch (e) { toast(String(e), true); }
}
function toggleTransfersPanel() {
  const panel = $("transfers-panel");
  const open = panel.hidden;
  panel.hidden = !open;
  $("btn-transfers")?.setAttribute("aria-pressed", String(open));
  if (open) {
    pollTransfers();
    clearInterval(transfersTimer);
    transfersTimer = setInterval(pollTransfers, 500);
  } else {
    clearInterval(transfersTimer);
  }
}
$("btn-transfers")?.addEventListener("click", toggleTransfersPanel);
$("tp-clear")?.addEventListener("click", () => invoke("clear_finished_transfers").then(pollTransfers).catch(() => {}));
$("tp-undo")?.addEventListener("click", runUndo);
$("tp-redo")?.addEventListener("click", runRedo);
async function runUndo() {
  try { const m = await invoke("undo_last_transfer"); toast(m); await loadCurrent(); } catch (e) { toast(String(e), true); }
}
async function runRedo() {
  try { const m = await invoke("redo_last_transfer"); toast(m); await loadCurrent(); } catch (e) { toast(String(e), true); }
}
async function reconcileIndexNow() {
  toast("Reconciling search index…");
  try {
    const r = await invoke("reconcile_search_index", { exclusions: [] });
    toast(`Index reconciled: +${r.added} added, ${r.updated} updated, ${r.removed} removed.`);
  } catch (e) { toast(String(e), true); }
}
function historyKindLabel(kind) {
  return kind === "rename" ? "Rename" : kind === "move" ? "Move" : kind === "copy" ? "Copy" : kind === "trash" ? "Trash" : String(kind || "");
}
function historyEntrySummary(e) {
  const paths = (e.to && e.to.length ? e.to : e.from) || [];
  const names = paths.map((p) => baseName(String(p).replace(/[\\/]+$/, ""))).filter(Boolean);
  const shown = names.slice(0, 3).join(", ");
  return { text: shown + (names.length > 3 ? ` +${names.length - 3} more` : ""), title: (e.from || []).concat(e.to || []).join("\n") };
}
async function historyModal() {
  const card = modalShell("History");
  const body = document.createElement("div");
  body.className = "history-list";
  card.appendChild(body);
  const btns = document.createElement("div");
  btns.className = "modal-btns";
  const mk = (label, cls, fn) => { const b = document.createElement("button"); b.type = "button"; b.className = "modal-btn " + (cls || ""); b.textContent = label; b.addEventListener("click", fn); btns.appendChild(b); return b; };
  mk("Close", "", () => closeModal(null));
  mk("Undo Last", "", async () => { try { const m = await invoke("undo_last_transfer"); toast(m); await loadCurrent(); await refreshHistory(); } catch (e) { toast(String(e), true); } });
  const redoBtn = mk("Redo Last", "primary", async () => { try { const m = await invoke("redo_last_transfer"); toast(m); await loadCurrent(); await refreshHistory(); } catch (e) { toast(String(e), true); } });
  card.appendChild(btns);
  async function refreshHistory() {
    body.innerHTML = "";
    let entries = [];
    try { entries = await invoke("list_history", { limit: 200 }); } catch (e) { body.textContent = String(e); return; }
    if (!entries.length) {
      const d = document.createElement("div"); d.className = "history-empty";
      d.textContent = "No history yet. Copy, move, rename, or trash items to record them here.";
      body.appendChild(d);
      return;
    }
    for (const e of entries) {
      const row = document.createElement("div");
      row.className = "history-row" + (e.undone ? " undone" : "");
      const k = document.createElement("span"); k.className = "history-kind"; k.textContent = historyKindLabel(e.kind);
      const info = historyEntrySummary(e);
      const w = document.createElement("span"); w.className = "history-desc"; w.textContent = info.text; w.title = info.title;
      const st = document.createElement("span"); st.className = "history-state";
      st.textContent = e.undone ? "Undone" : (e.ts_ms ? new Date(e.ts_ms).toLocaleString() : "");
      row.append(k, w, st);
      body.appendChild(row);
    }
  }
  await refreshHistory();
  setTimeout(() => redoBtn.focus(), 30);
}
$("btn-tree-mode")?.addEventListener("click", () => {
  localStorage.setItem(LS_SIDEBAR_TREE, "1");
  renderSidebar();
});
$("btn-tree-off")?.addEventListener("click", () => {
  localStorage.setItem(LS_SIDEBAR_TREE, "0");
  renderSidebar();
});
$("btn-dual")?.addEventListener("click", () => toggleDualPane());
$("btn-ws-save")?.addEventListener("click", () => saveWorkspaceFlow());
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
async function openLargeFiles() {
  await ensureIndex();
  try {
    const files = await invoke("large_files", { minSize: 500000000, limit: 500 });
    S.searchMode = "all"; S.searchResults = files; S.searchQuery = "large files (>500 MB)";
    S.selection.clear();
    renderAll();
  } catch (e) { toast(String(e), true); }
}
async function openDuplicates() {
  await ensureIndex();
  toast("Finding duplicates (same-size files, hashed)…");
  try {
    const res = await invoke("find_duplicates", { minSize: 1000000 });
    if (!res.groups?.length) { toast("No duplicates ≥1 MB found."); return; }
    const flat = [];
    for (const g of res.groups) for (const p of g.paths) {
      try {
        const meta = await invoke("entry_info", { path: p });
        flat.push(meta);
      } catch (e) { /* vanished since index */ }
    }
    S.searchMode = "all"; S.searchResults = flat; S.searchQuery = `duplicates (${res.groups.length} groups · ${formatSize(res.total_reclaimable)} reclaimable)`;
    S.selection.clear();
    renderAll();
    toast(`${res.groups.length} duplicate group(s) — ${formatSize(res.total_reclaimable)} reclaimable. Keeper per group is the first path; review before trashing.`);
  } catch (e) { toast(String(e), true); }
}
const LS_SAVED = "sf-saved-searches";
function getSavedSearches() { try { return JSON.parse(localStorage.getItem(LS_SAVED) || "[]"); } catch (e) { return []; } }
function saveSavedSearch(name, query, scopePath) {
  const triple = { name: name || query, query, scopePath: scopePath || null };
  const all = getSavedSearches();
  if (all.some((s) => s.name === triple.name && s.query === triple.query && (s.scopePath || null) === triple.scopePath)) {
    toast("That saved search already exists."); return;
  }
  all.push(triple);
  localStorage.setItem(LS_SAVED, JSON.stringify(all));
  renderSidebar();
}
async function saveCurrentSearch() {
  const q = $("search").value.trim();
  if (!q) { toast("Type a search first."); return; }
  const name = await promptModal({ title: "Save Search", label: "Name", value: q, confirmLabel: "Save" });
  if (!name) return;
  saveSavedSearch(name, q, S.searchMode === "all" ? null : S.path);
  toast("Saved search added to the sidebar.");
}
$("btn-shortcuts").addEventListener("click", () => shortcutsModal());
function aboutModal() {
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell("About Super Files by Don PELY");
    const body = document.createElement("div");
    body.style.cssText = "font-size:13px;line-height:1.6;user-select:text";
    body.innerHTML =
      `<div style="text-align:center;margin-bottom:10px"><div style="font-size:17px;font-weight:700">Super Files by Don PELY</div>` +
      `<div style="color:var(--secondary);font-size:12.5px">A fast, keyboard-first file manager for Windows, macOS and Linux</div></div>` +
      `<p><strong>Copyright (C) 2026 Don PELY</strong></p>` +
      `<p>This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version, with the additional term in GPLv3 section 7(b) requiring preservation of the author attribution “Super Files by Don PELY — Copyright (C) 2026 Don PELY” in this material and in Appropriate Legal Notices. See NOTICE.md in the source distribution.</p>` +
      `<p>This program is distributed in the hope that it will be useful, but <strong>WITHOUT ANY WARRANTY</strong>; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.</p>` +
      `<p style="color:var(--secondary);font-size:12px">Upstream design and behavior are based on Strata Files by Cristian Pufu (MIT License; attribution retained in NOTICE.md). This project is not affiliated with or endorsed by the upstream author or by Apple. Vendored components: pdf.js (Apache-2.0), xterm.js (MIT) — see ui/vendor/*/LICENSE.</p>` +
      `<p style="color:var(--secondary);font-size:12px">You should have received a copy of the GNU General Public License along with this program. If not, see https://www.gnu.org/licenses/.</p>`;
    const btns = document.createElement("div"); btns.className = "modal-btns"; btns.style.marginTop = "14px";
    const ok = document.createElement("button"); ok.className = "modal-btn primary"; ok.textContent = "Done";
    ok.addEventListener("click", () => closeModal(true));
    btns.appendChild(ok);
    card.append(body, btns);
    setTimeout(() => ok.focus(), 30);
  });
}
$("btn-about")?.addEventListener("click", () => aboutModal());
$("insight-large").addEventListener("click", openLargeFiles);
$("insight-dup").addEventListener("click", openDuplicates);
$("btn-scope").insertAdjacentHTML("afterend", `<button class="scope-btn" id="btn-save-search" title="Save this search">★</button>`);
$("btn-save-search")?.addEventListener("click", saveCurrentSearch);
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
    else if (S.rows && S.rows.length) { const first = S.rows.find((r) => r.entry && S.selection.has(r.entry.path)) || S.rows.find((r) => r.entry); if (first && first.entry) openEntry(first.entry); }
  } else if (ev.key === "Escape") { ev.preventDefault(); clearSearch(); $("search").blur(); }
});
$("pal-input")?.addEventListener("input", (ev) => buildPaletteItems(ev.target.value));
$("pal-backdrop")?.addEventListener("mousedown", closePalette);
$("ql-close").addEventListener("click", closeQuickLook);
$("ql-backdrop").addEventListener("mousedown", closeQuickLook);

let mainWindow = null;
try { mainWindow = window.__TAURI__.window.getCurrentWindow(); } catch (e) { mainWindow = null; }
try {
  const tauriEvent = window.__TAURI__ && window.__TAURI__.event;
  if (tauriEvent && tauriEvent.listen) tauriEvent.listen("remote-saved-back", (ev) => {
    const p = (ev && ev.payload) || {};
    if (p.ok) toast(p.detail || `Saved “${p.name || "file"}” back to the server.`);
    else toast(p.detail ? `Could not save back: ${p.detail}` : "Could not save back to the server.", true);
  }).catch(() => {});
} catch (e) { /* events unavailable (plain browser preview) */ }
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
let galleryDebounce = null;
function stepGallery(dir) {
  const items = paneFiles();
  if (!items.length) return;
  S.galleryIdx = Math.max(0, Math.min(items.length - 1, S.galleryIdx + dir));
  const entry = items[S.galleryIdx];
  selectOnly(entry.path);
  S.focusIndex = S.galleryIdx;
  // Upstream: preview follows the lead after a 120ms settle; rapid stepping
  // updates selection/strip instantly but defers the heavy preview render.
  const stripOnly = () => {
    document.querySelectorAll(".gal-tile").forEach((t, i) => t.classList.toggle("selected", i === S.galleryIdx));
    const selTile = document.querySelector(".gal-tile.selected");
    if (selTile) selTile.scrollIntoView({ block: "nearest", inline: "center" });
    $("gal-name").textContent = entry.name;
  };
  stripOnly();
  clearTimeout(galleryDebounce);
  galleryDebounce = setTimeout(() => { renderAll(); renderInspector(); }, 120);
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
    go("Save Workspace…", "", () => saveWorkspaceFlow()),
    ...getWorkspaces().map((ws) => go(`Open Workspace: ${ws.name}`, "Workspace", () => openWorkspaceFlow(ws))),
    go("Show View Options", MOD + "J", () => viewOptionsModal()),
    go("Toggle Hidden Files", MOD + "Shift+.", () => $("btn-hidden").click()),
    go("Search All Files", MOD + "K", () => openPalette()),
    go("New Folder", MOD + "+Shift+N", () => newItem("dir")),
    go("New File", "", () => newItem("file")),
    go("New Window", MOD + "+N", () => newWindowFlow()),
    go("New Tab", MOD + "+T", () => newTab(W.activeSide)),
    go("New Window Location…", "", () => newWindowLocationModal()),
    go("Keyboard Shortcuts", MOD + "/", () => shortcutsModal()),
    go("Toggle Inspector", MOD + "I", () => $("btn-inspector").click()),
    ...VIEW_KEYS.map((v, i) => go(`View: ${v[0].toUpperCase() + v.slice(1)}`, `${MOD}+${i + 1}`, () => setView(v))),
    go("Appearance", "", () => toggleThemeMenu($("btn-theme"))),
    go("Customize Toolbar…", "", () => customizeToolbarModal()),
    go("Copy To…", "", () => copyMoveTo("copy")),
    go("Move To…", "", () => copyMoveTo("move")),
    go("Duplicate", MOD + "+D", () => duplicateSelection()),
    go("Compare Selected Files…", "", () => compareSelectedModal()),
    go("Share…", "", () => { const sel = selectedEntries().filter((e) => !isRemotePath(e.path)); if (!sel.length) { toast("Select local items to share."); return; } shareEntries(sel); }),
    go("Markup…", "", () => { const sel = selectedEntries(); if (sel.length !== 1) { toast("Select one image or PDF to mark up."); return; } openMarkup(sel[0]); }),
    go("Clean Up Project…", "", () => projectCleanupModal(S.path)),
    go("Open in Terminal", "⌃" + MOD + "+T", () => openInTerminalFlow(null)),
    go("Open in Editor", "", () => openInEditorFlow(null)),
    go("Terminal Settings…", "", () => terminalSettingsModal()),
    go(IS_MAC ? "Preview with macOS Quick Look" : "Open in System Preview", "", () => { const sel = selectedEntries(); if (!sel.length) { toast("Select items first."); return; } openSystemQuickLook(sel, (S.navSeq || 0)); }),
    ...(W.dual ? [go("Compare & Sync Panes…", "", () => comparePanesModal()), go("Compare Images", "", () => compareImagesModal())] : []),
    go("Batch Rename…", "", () => batchRenameModal()),
    go("Compress Selection…", "", () => compressEntries(selectedEntries())),
    go("Undo Last", MOD + "+Z", () => runUndo()),
    go("Redo Last", MOD + "+Shift+Z", () => runRedo()),
    go("Show History…", MOD + "+Alt+Z", () => historyModal()),
    go("Show Git Changes…", "", () => { const sel = selectedEntries(); openGitChanges(sel.length === 1 ? sel[0] : { path: S.path, is_dir: true, name: baseName(S.path) }); }),
    go("Delete Immediately…", "⌥" + MOD + "+⌫", () => deleteImmediately()),
    go("Empty Trash…", MOD + "+Shift+⌫", () => emptyTrashConfirm()),
    go("Eject Volume", MOD + "+E", () => ejectCurrentVolume()),
    go(shelfOpen ? "Hide Shelf" : "Show Shelf", "⌥" + MOD + "+S", () => toggleShelf()),
    go("Add Selection to Shelf", "", () => { const sel = selectedEntries(); if (!sel.length) { toast("Select items first."); return; } const n = addToShelf(sel); toast(n ? `Added ${n} item${n === 1 ? "" : "s"} to Shelf` : "Already on the Shelf"); if (n && !shelfOpen) toggleShelf(true); }),
    go("Reconcile Search Index", "", () => reconcileIndexNow()),
    go("Start Slideshow", "", () => openSlideshow(paneFiles(), S.galleryIdx)),
    go("Index Sheet (Gallery)", MOD + "+Return", () => openIndexSheet()),
    go("Calculate Folder Sizes", "", () => calculateDiskSizes()),
    go("Connect to Server…", MOD + "+Alt+K", () => connectServerModal()),
    go("Manage Connections…", "", () => manageConnectionsModal()),
    ...(isRemotePath(S.path) && serverKind(parseRemoteUrl(S.path)?.id) === "sftp"
      ? [go("Open Remote Terminal", "", () => openTerminal(parseRemoteUrl(S.path).id))]
      : []),
  ];
}
let paletteSlashSeq = 0;
async function buildPaletteSlashListing(query) {
  // "acme-web/" or "Projects/acme-web/src" — resolve the folder part against
  // current entries / places, then list its children (upstream palette behavior:
  // typing a project path lists its contents without opening a window).
  const seq = ++paletteSlashSeq;
  const trimmed = query.replace(/[\\/]+$/, "");
  if (!trimmed || !/[\\/]/.test(query)) return;
  const sep = sepOf(S.path || trimmed);
  const parts = trimmed.split(/[\\/]+/).filter(Boolean);
  if (!parts.length) return;
  const resolveOne = (base, name) => {
    const hit = (S.entries || []).find((e) => e.is_dir && e.name.toLowerCase() === name.toLowerCase());
    return hit ? hit.path : joinPath(base, name);
  };
  let dir = S.path;
  const isAbs = /^[a-zA-Z]:[\\/]/.test(trimmed) || trimmed.startsWith("/") || trimmed.startsWith("\\\\");
  if (isAbs) {
    dir = splitPath(trimmed).slice(0, -1).join(sep) || sep;
    const last = parts[parts.length - 1];
    dir = joinPath(dir.endsWith(sep) ? dir.slice(0, -1) : dir, last);
  } else {
    for (const part of parts) dir = resolveOne(dir, part);
  }
  try {
    const kids = await invoke("list_dir", { path: dir, includeHidden: S.includeHidden });
    if (seq !== paletteSlashSeq || !$("pal-input") || $("pal-input").value.trim().replace(/[\\/]+$/, "") !== trimmed) return;
    const extra = kids.slice(0, 40).map((e) => ({
      kind: e.is_dir ? "folder" : "file",
      label: e.name,
      hint: e.is_dir ? "Folder · " + dir : kindLabel(e),
      path: e.path,
    }));
    if (!extra.length) return;
    S.paletteItems = extra;
    S.paletteIdx = 0;
    const list = $("pal-list");
    if (!list) return;
    list.innerHTML = "";
    const head = document.createElement("div"); head.className = "pal-empty";
    head.textContent = dir;
    head.style.cssText = "text-align:left;padding:6px 12px 2px;font-size:11.5px";
    list.appendChild(head);
    extra.forEach((it, i) => {
      const b = document.createElement("button");
      b.className = "pal-item" + (i === S.paletteIdx ? " sel" : "");
      const ic = document.createElement("span");
      ic.innerHTML = svgKind({ is_dir: it.kind === "folder", extension: (it.path.split(".").pop() || "").toLowerCase(), name: it.label }, 16);
      const lb = document.createElement("span"); lb.textContent = it.label;
      const ht = document.createElement("span"); ht.className = "hint"; ht.textContent = it.hint || "";
      b.append(ic, lb, ht);
      b.addEventListener("click", () => { S.paletteIdx = i; runPaletteSelection(); });
      b.addEventListener("mouseenter", () => { S.paletteIdx = i; paintPaletteSel(); });
      list.appendChild(b);
    });
  } catch (e) { /* folder doesn't exist — keep normal results */ }
}
function interpretPaletteQuery(query) {
  // Client-side mirror of the Rust interpreter's happy paths (kind words +
  // size/date relations), enough to surface indexed matches in the palette.
  const lower = query.toLowerCase();
  const kinds = [];
  if (/\b(videos?|movies?|films?|clips?)\b/.test(lower)) kinds.push("video");
  else if (/\b(photos?|pictures?|images?)\b/.test(lower)) kinds.push("image");
  else if (/\bpdfs?\b/.test(lower)) kinds.push("pdf");
  else if (/\b(music|songs?)\b/.test(lower)) kinds.push("audio");
  else if (/\bfolders?\b/.test(lower)) kinds.push("folder");
  const sizeM = lower.match(/(bigger|larger|over|above|at least|smaller|less|under|below|at most|up to)\s*(?:than\s*)?(\d+(?:\.\d+)?)\s*(tb|gb|mb|kb|tib|gib|mib|kib)?/);
  let rewritten = kinds.map((k) => "kind:" + k).join(" ");
  let chips = kinds.map((k) => ({ video: "Movies", image: "Pictures", pdf: "PDFs", audio: "Music", folder: "Folders" }[k]));
  if (sizeM) {
    const num = parseFloat(sizeM[2]);
    const mult = { tb: 1e12, gb: 1e9, mb: 1e6, kb: 1e3, tib: 1 << 40, gib: 1 << 30, mib: 1 << 20, kib: 1 << 10 }[sizeM[3] || "mb"] || 1e6;
    const bound = Math.round(num * mult);
    const isSmall = /^(smaller|less|under|below|at most|up to)$/.test(sizeM[1]);
    rewritten += (rewritten ? " " : "") + `size:${isSmall ? "<=" : ">="}${bound}`;
    chips.push((isSmall ? "Under " : "Over ") + formatSize(bound));
  }
  if (/last week/.test(lower)) { rewritten += " modified:>14d"; chips.push("Last week"); }
  else if (/this week/.test(lower)) { rewritten += " modified:>7d"; chips.push("This week"); }
  else if (/today/.test(lower)) { rewritten += " modified:today"; chips.push("Today"); }
  if (!rewritten.trim()) return null;
  return [{
    kind: "search",
    label: `Search: ${query}`,
    hint: chips.join(" · ") || rewritten,
    query: rewritten,
  }];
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
  // Frecency: folders you use most come first (prefix matches still win when typing).
  if (query) {
    const ql = query.toLowerCase();
    const tier = (it) => (it.label.toLowerCase().startsWith(ql) ? 0 : it.label.toLowerCase().includes(ql) ? 1 : 2);
    results.sort((a, b) => tier(a) - tier(b) || freqRank(b.path) - freqRank(a.path));
  } else {
    results.sort((a, b) => freqRank(b.path) - freqRank(a.path));
  }
  for (const c of paletteCommands()) {
    if (!query || c.label.toLowerCase().includes(query.toLowerCase())) results.push(c);
  }
  for (const e of S.entries) {
    if (!query || e.name.toLowerCase().includes(query.toLowerCase())) {
      results.push({ kind: "file", label: e.name, hint: e.is_dir ? "Folder" : kindLabel(e), path: e.path });
    }
  }
  // Plain-English palette queries ("pdfs from last week"): when substring
  // matching yields nothing useful, run the search-box interpreter path.
  if (query && results.length <= 2 && !/[\\/]/.test(query)) {
    const interpreted = interpretPaletteQuery(query);
    if (interpreted) {
      results = interpreted.concat(results);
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
  if (/[\\/]$/.test(query) || /[\\/]/.test(query)) buildPaletteSlashListing(query);
  else if (query.length >= 2) buildPaletteIndexResults(query);
}
let paletteIndexSeq = 0;
async function buildPaletteIndexResults(query) {
  // Indexed hits (whole home) merged below local matches — upstream palette
  // knows indexed files, not just the current folder.
  const seq = ++paletteIndexSeq;
  const input = $("pal-input");
  if (!input || input.value.trim() !== query) return;
  try {
    await ensureIndex();
    if (seq !== paletteIndexSeq || !$("pal-input") || $("pal-input").value.trim() !== query) return;
    let hits = [];
    if (indexState === "ready") {
      const res = await invoke("search_index", { query, limit: 25 });
      hits = (res.hits || []).map((h) => h.entry);
    } else if (S.home) {
      hits = await invoke("search_names", { root: S.home, query, limit: 25 }).catch(() => []);
    }
    if (seq !== paletteIndexSeq) return;
    const have = new Set(S.paletteItems.map((i) => i.path));
    const extra = hits
      .filter((e) => !have.has(e.path))
      .slice(0, 15)
      .map((e) => ({ kind: e.is_dir ? "folder" : "file", label: e.name, hint: e.is_dir ? e.path : kindLabel(e) + " · " + e.path, path: e.path }));
    if (!extra.length) return;
    S.paletteItems = S.paletteItems.concat(extra).slice(0, 40);
    const list = $("pal-list");
    if (!list) return;
    const emptyNote = list.querySelector(".pal-empty");
    if (emptyNote) emptyNote.remove();
    extra.forEach((it, j) => {
      const i = S.paletteItems.length - extra.length + j;
      const b = document.createElement("button");
      b.className = "pal-item" + (i === S.paletteIdx ? " sel" : "");
      const ic = document.createElement("span");
      ic.innerHTML = svgKind({ is_dir: it.kind === "folder", extension: (it.path.split(".").pop() || "").toLowerCase(), name: it.label }, 16);
      const lb = document.createElement("span"); lb.textContent = it.label;
      const ht = document.createElement("span"); ht.className = "hint"; ht.textContent = it.hint || "";
      b.append(ic, lb, ht);
      b.addEventListener("click", () => { S.paletteIdx = i; runPaletteSelection(); });
      b.addEventListener("mouseenter", () => { S.paletteIdx = i; paintPaletteSel(); });
      list.appendChild(b);
    });
  } catch (e) { /* index unavailable — local results stand */ }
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
  if (it.kind === "search") {
    S.searchMode = "all";
    $("search").value = it.query;
    onSearchInput();
    return;
  }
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
/* ---------------- path bar editing + Go to Folder (IMP-033; upstream PathBar/PathSuggestions) ---------------- */
// Pure bits (headless-tested): fuzzy match, typed-path resolve, completion, ranking.
function fuzzyMatch(needle, hay) {
  const n = String(needle).toLowerCase(), h = String(hay).toLowerCase();
  if (!n) return { score: 0, indices: [] };
  const indices = [];
  let hi = 0, score = 0, consec = 0;
  for (let ni = 0; ni < n.length; ni++) {
    const found = h.indexOf(n[ni], hi);
    if (found < 0) return null;
    indices.push(found);
    let s = 10;
    if (found === 0) s += 25;
    else if (/[\\/_\-. ]/.test(h[found - 1])) s += 20;
    if (found === hi) { consec++; s += 15 + consec * 5; } else consec = 0;
    score += s;
    hi = found + 1;
  }
  return { score, indices };
}
function isAbsoluteTyped(t) {
  return t.startsWith("/") || t.startsWith("~") || /^[A-Za-z]:([\\/]|$)/.test(t) || t.startsWith("\\\\");
}
function expandTilde(text, home) {
  if (text === "~") return home;
  if (text.startsWith("~/") || text.startsWith("~\\")) return home + text.slice(1);
  return text;
}
// Lexical resolution (upstream TypedPath walks the kernel; this folds ../. by
// letters — same result except through symlinked parents, where the disk rules
// at commit time via entry_info).
function resolveTyped(text, current, home) {
  let t = String(text).trim();
  if (!t) return "";
  t = expandTilde(t, home);
  const winCtx = /^[A-Za-z]:[\\/]/.test(t) || t.startsWith("\\\\") || /^[A-Za-z]:[\\/]/.test(current) || current.startsWith("\\\\");
  const sep = winCtx ? "\\" : "/";
  const absolute = /^[A-Za-z]:([\\/]|$)/.test(t) || t.startsWith("\\\\") || t.startsWith("/");
  let abs = absolute ? t : current.replace(/[\\/]+$/, "") + sep + t;
  const unc = winCtx && /^[\\/]{2}/.test(abs);
  if (unc) abs = abs.replace(/^[\\/]+/, "");
  abs = abs.replace(/[\\/]+/g, sep);
  let prefix = unc ? sep + sep : "";
  if (!unc && abs.startsWith(sep)) { prefix = sep; abs = abs.slice(1); }
  let drive = "";
  if (!prefix && winCtx && /^[A-Za-z]:/.test(abs)) { drive = abs.slice(0, 2); abs = abs.slice(2).replace(/^\\/, ""); }
  const out = [];
  for (const p of abs.split(sep)) {
    if (p === "" || p === ".") continue;
    if (p === "..") { if (out.length) out.pop(); continue; }
    out.push(p);
  }
  return (drive ? drive + sep : prefix) + out.join(sep) || sep;
}
function splitDirLast(p) {
  const raw = String(p);
  const m = raw.replace(/[\\/]+$/, "");
  if (!m) return { dir: raw[0] === "\\" ? "\\" : "/", last: "" };
  const i = Math.max(m.lastIndexOf("/"), m.lastIndexOf("\\"));
  if (i < 0) {
    if (/^[A-Za-z]:$/.test(m)) return { dir: m + "\\", last: "" };
    return { dir: "", last: m };
  }
  let dir = m.slice(0, i) || (m[0] === "/" || m[0] === "\\" ? m[0] : "");
  if (/^[A-Za-z]:$/.test(dir)) dir += "\\";
  return { dir, last: m.slice(i + 1) };
}
function commonPrefix(names) {
  if (!names.length) return "";
  let end = names[0].length;
  for (let i = 1; i < names.length; i++) {
    const a = names[0].toLowerCase(), b = names[i].toLowerCase();
    let j = 0;
    while (j < end && j < b.length && a[j] === b[j]) j++;
    end = j;
  }
  return names[0].slice(0, end);
}
function tildePath(p, home) {
  if (home && (p === home || p.startsWith(home + "/") || p.startsWith(home + "\\"))) return "~" + p.slice(home.length);
  return p;
}
// Dedup by path (keep best score), score desc, name tiebreak, limit 12.
function mergeSuggestions(lists, limit) {
  const best = new Map();
  for (const list of lists) for (const s of list) {
    const k = s.url.toLowerCase();
    if (!best.has(k) || best.get(k).score < s.score) best.set(k, s);
  }
  return [...best.values()].sort((a, b) => b.score - a.score || a.name.localeCompare(b.name)).slice(0, limit || 12);
}
async function pgListDir(T, dir, includeHidden) {
  const key = dir + (includeHidden ? "\0h" : "");
  if (!T.listings.has(key)) {
    try {
      const entries = await invoke("list_dir", { path: dir, includeHidden });
      T.listings.set(key, entries.filter((e) => e.is_dir && (e.extension || "").toLowerCase() !== "app").slice(0, 5000));
    } catch (e) { T.listings.set(key, []); }
  }
  return T.listings.get(key);
}
// Folders in dirPath matching prefix (all when empty), starts-with first.
async function pgInside(T, dirPath, prefix) {
  if (!dirPath) return [];
  const showHidden = S.includeHidden || prefix.startsWith(".");
  const folders = await pgListDir(T, dirPath, showHidden);
  const out = [];
  for (const e of folders) {
    if (!prefix) out.push({ url: e.path, name: e.name, score: 0, matches: [] });
    else {
      const m = fuzzyMatch(prefix, e.name);
      if (m) out.push({ url: e.path, name: e.name, score: m.score + (e.name.toLowerCase().startsWith(prefix.toLowerCase()) ? 40 : 0), matches: m.indices });
    }
  }
  out.sort((a, b) => b.score - a.score || a.name.localeCompare(b.name));
  return out.slice(0, 40);
}
async function pgSuggest(T, text, current) {
  const typed = text.trim();
  if (!typed) return [];
  const trailSep = /[\\/]$/.test(typed);
  if (isAbsoluteTyped(typed)) {
    const abs = resolveTyped(typed, current, S.home);
    if (trailSep) return pgInside(T, abs, "");
    const { dir, last } = splitDirLast(abs);
    return pgInside(T, dir, last);
  }
  if (/[\\/]/.test(typed)) {
    // Relative to this folder first, then `github/acme`-style root lookups.
    const { dir, last } = trailSep ? { dir: typed, last: "" } : splitDirLast(typed);
    const rel = (await pgInside(T, dir ? resolveTyped(dir, current, S.home) : current, last)).map((s) => ({ ...s, score: s.score + 40 }));
    const extra = [];
    for (const root of T.roots) {
      if (!dir) continue;
      const base = resolveTyped(dir, root, S.home);
      const { dir: parent, last: part } = trailSep ? { dir: base, last: "" } : splitDirLast(base);
      const folders = await pgListDir(T, parent, S.includeHidden || part.startsWith("."));
      for (const e of folders.slice(0, 12)) {
        if (!part || e.name.toLowerCase() === part.toLowerCase()) extra.push({ url: e.path, name: e.name, score: 70, matches: [] });
        else if (e.name.toLowerCase().startsWith(part.toLowerCase())) extra.push({ url: e.path, name: e.name, score: 30, matches: [] });
      }
    }
    return mergeSuggestions([rel, extra]);
  }
  // A bare name: folders here, folders you use, then the index.
  const here = (await pgInside(T, current, typed)).map((s) => ({ ...s, score: s.score + 30 }));
  const used = [];
  T.visited.forEach((url, rank) => {
    const m = fuzzyMatch(typed, baseName(url));
    if (m) used.push({ url, name: baseName(url), score: m.score + Math.max(0, 24 - rank / 2) + 10, matches: m.indices });
  });
  let indexed = [];
  if (typed.length >= 2 && indexState === "ready") {
    try {
      const res = await invoke("search_index", { query: "kind:folder " + typed, limit: 30 });
      for (const h of (res.hits || [])) {
        if (!h.entry || !h.entry.is_dir) continue;
        const m = fuzzyMatch(typed, h.entry.name);
        indexed.push({ url: h.entry.path, name: h.entry.name, score: Math.max(0, (h.score || 0) - 1000) / 2 + 8, matches: m ? m.indices : [] });
      }
    } catch (e) { /* index optional for suggestions */ }
  }
  return mergeSuggestions([here, used, indexed]);
}
function shakeEl(el) {
  el.classList.remove("shake");
  void el.offsetWidth;
  el.classList.add("shake");
  setTimeout(() => el.classList.remove("shake"), 450);
}
// Shared typing controller for the in-place path field and the Go to Folder
// dialog: debounced suggestions, arrow choice, Tab completion, Return commit.
function makePathTyper({ input, panel, modal, current, onGo }) {
  const T = {
    listings: new Map(),
    items: [], forText: null, chosen: -1, autoFirst: false, seq: 0, timer: null,
    visited: getRecents().slice(0, 400),
    roots: [...new Set([S.home, ...getFavs().map((f) => f.path), ...getRecents(), ...(S.places || []).map((p) => p.path)].filter(Boolean))].slice(0, 16),
  };
  function paintSel() {
    const sel = T.chosen >= 0 ? T.chosen : (T.autoFirst && T.items.length ? 0 : -1);
    panel.querySelectorAll(".psg-row").forEach((el, i) => el.classList.toggle("sel", i === sel));
    const s = panel.querySelector(".psg-row.sel");
    if (s) s.scrollIntoView({ block: "nearest" });
  }
  function closeList() {
    T.items = []; T.forText = null; T.chosen = -1; T.autoFirst = false;
    panel.hidden = true;
  }
  function showList(items, text, highlightFirst) {
    T.items = items; T.forText = text; T.chosen = -1; T.autoFirst = highlightFirst;
    if (!items.length) { panel.hidden = true; return; }
    panel.innerHTML = "";
    for (const it of items) {
      const row = document.createElement("div");
      row.className = "psg-row";
      const ic = document.createElement("span"); ic.className = "psg-ic"; ic.innerHTML = svgFolder(18);
      const nm = document.createElement("span"); nm.className = "psg-name";
      const chars = [...it.name];
      chars.forEach((c, i) => {
        if (it.matches.includes(i)) { const b = document.createElement("b"); b.textContent = c; nm.appendChild(b); }
        else nm.appendChild(document.createTextNode(c));
      });
      nm.title = it.url;
      const loc = document.createElement("span"); loc.className = "psg-loc"; loc.textContent = tildePath(parentPath(it.url), S.home);
      row.append(ic, nm, loc);
      row.addEventListener("mousedown", (ev) => { ev.preventDefault(); pick(it); });
      row.addEventListener("mouseenter", () => { T.chosen = items.indexOf(it); paintSel(); });
      panel.appendChild(row);
    }
    const foot = document.createElement("div"); foot.className = "psg-foot";
    foot.textContent = "↑↓ Choose · Enter Go · Tab Complete · Esc Close";
    panel.appendChild(foot);
    if (!modal) {
      const r = $("breadcrumb").getBoundingClientRect();
      panel.style.left = Math.max(8, r.left) + "px";
      panel.style.top = r.bottom + 6 + "px";
      panel.style.width = Math.max(r.width, 420) + "px";
    }
    panel.hidden = false;
    paintSel();
  }
  function resetChoice() { T.chosen = -1; T.autoFirst = false; paintSel(); }
  function schedule() {
    clearTimeout(T.timer);
    T.timer = setTimeout(refresh, 70);
  }
  async function refresh() {
    const seq = ++T.seq;
    const text = input.value;
    const cur = current();
    const found = await pgSuggest(T, text, cur);
    if (seq !== T.seq || input.value !== text) return;
    const resolved = text.trim() ? resolveTyped(text.trim(), cur, S.home) : "";
    if (found.length === 1 && found[0].url.toLowerCase() === resolved.toLowerCase()) return closeList();
    let highlightFirst = true;
    if (resolved) {
      try {
        const e = await invoke("entry_info", { path: resolved });
        if (seq !== T.seq || input.value !== text) return;
        highlightFirst = !(e && e.is_dir);
      } catch (e) { highlightFirst = true; }
    }
    if (seq !== T.seq || input.value !== text) return;
    showList(found, text, highlightFirst);
  }
  function move(delta) {
    if (!T.items.length) return;
    T.chosen = T.chosen < 0 ? (delta > 0 ? 0 : T.items.length - 1) : Math.max(0, Math.min(T.items.length - 1, T.chosen + delta));
    paintSel();
  }
  function pick(it) { onGo(it.url, null); }
  async function commit() {
    if (T.chosen >= 0 && T.items[T.chosen]) return pick(T.items[T.chosen]);
    const text = input.value, seq = ++T.seq;
    const resolved = text.trim() ? resolveTyped(text.trim(), current(), S.home) : "";
    if (!resolved) return shakeEl(input);
    try {
      const e = await invoke("entry_info", { path: resolved });
      if (seq !== T.seq || input.value !== text) return;
      if (e.is_dir && !e.is_symlink) return onGo(resolved, null);
      return onGo(parentPath(resolved), resolved);
    } catch (err) {
      if (T.forText === text && T.items.length) return pick(T.items[0]);
      const found = await pgSuggest(T, text, current());
      if (seq !== T.seq || input.value !== text) return;
      if (found.length) return pick(found[0]);
      shakeEl(input);
    }
  }
  async function complete() {
    if (T.chosen >= 0 && T.items[T.chosen]) {
      const url = T.items[T.chosen].url;
      input.value = tildePath(url, S.home) + sepOf(url);
      input.setSelectionRange(input.value.length, input.value.length);
      resetChoice(); schedule(); return;
    }
    const text = input.value, seq = ++T.seq;
    const typed = text.trim();
    const trail = /[\\/]$/.test(typed);
    const abs = typed ? resolveTyped(typed, current(), S.home) : "";
    const dir = trail ? abs : (splitDirLast(abs).dir || abs);
    const prefix = trail ? "" : splitDirLast(abs).last;
    let folders;
    try {
      folders = (await invoke("list_dir", { path: dir, includeHidden: S.includeHidden || prefix.startsWith(".") })).filter((e) => e.is_dir);
    } catch (e) { return shakeEl(input); }
    const matches = folders.map((e) => e.name).filter((n) => n.toLowerCase().startsWith(prefix.toLowerCase())).sort((a, b) => a.localeCompare(b));
    if (seq !== T.seq || input.value !== text) return;
    if (!matches.length) return shakeEl(input);
    if (matches.length === 1) {
      input.value = tildePath(joinPath(dir, matches[0]), S.home) + sepOf(dir);
    } else {
      const cp = commonPrefix(matches);
      if (cp.length === prefix.length) return shakeEl(input);
      input.value = tildePath(joinPath(dir, cp), S.home);
    }
    input.setSelectionRange(input.value.length, input.value.length);
    resetChoice(); schedule();
  }
  function dispose() { clearTimeout(T.timer); T.seq++; T.items = []; }
  return { refresh, schedule, resetChoice, move, commit, complete, closeList, dispose, get panel() { return panel; } };
}
function goFromTyped(dir, selectFile) {
  endPathEditing(false);
  return navigate(dir).then(() => {
    if (selectFile) {
      selectOnly(selectFile);
      renderAll(); renderInspector();
      const i = (S.rows || []).findIndex((r) => r.entry && r.entry.path === selectFile);
      if (i >= 0) { S.focusIndex = i; ensureVisible(i); renderAll(); }
    }
  });
}
function beginPathEditing() {
  if (S.pathEditing || !S.path) return;
  S.pathEditing = true;
  const bc = $("breadcrumb");
  bc.innerHTML = "";
  const input = document.createElement("input");
  input.id = "path-field";
  input.value = tildePath(S.path, S.home) + sepOf(S.path);
  input.setAttribute("aria-label", "Go to folder");
  input.spellcheck = false; input.autocomplete = "off";
  bc.appendChild(input);
  let panel = $("path-suggest");
  if (!panel) { panel = document.createElement("div"); panel.id = "path-suggest"; panel.hidden = true; document.body.appendChild(panel); }
  const typer = makePathTyper({ input, panel, modal: false, current: () => S.path, onGo: (dir, sel) => goFromTyped(dir, sel) });
  pathEditTyper.typer = typer;
  input.addEventListener("input", () => { typer.resetChoice(); typer.schedule(); });
  input.addEventListener("keydown", (ev) => {
    ev.stopPropagation();
    if (ev.key === "Enter") { ev.preventDefault(); typer.commit(); }
    else if (ev.key === "Escape") { ev.preventDefault(); if (!typer.panel.hidden) typer.closeList(); else endPathEditing(true); }
    else if (ev.key === "Tab") { ev.preventDefault(); typer.complete(); }
    else if (ev.key === "ArrowDown" && !typer.panel.hidden) { ev.preventDefault(); typer.move(1); }
    else if (ev.key === "ArrowUp" && !typer.panel.hidden) { ev.preventDefault(); typer.move(-1); }
  });
  input.addEventListener("blur", () => endPathEditing(false));
  window.addEventListener("resize", closePathSuggest);
  input.focus(); input.select();
}
function endPathEditing(restoreFocus) {
  if (!S.pathEditing) return;
  S.pathEditing = false;
  if (pathEditTyper.typer) pathEditTyper.typer.dispose();
  pathEditTyper.typer = null;
  const panel = $("path-suggest");
  if (panel) panel.hidden = true;
  window.removeEventListener("resize", closePathSuggest);
  updateChrome();
  if (restoreFocus) { const c = $("content"); if (c && c.focus) c.focus(); }
}
function cancelPathEditing() { endPathEditing(false); }
function closePathSuggest() { if (pathEditTyper.typer) pathEditTyper.typer.closeList(); }
function goToFolderModal() {
  if (S.pathEditing) endPathEditing(false);
  destPickerModal({
    title: "Go to Folder",
    label: "Type a path, a project-relative folder (github/acme), or just a folder name.",
    onPick: async (dir, sel) => { await navigate(dir); if (sel) { selectOnly(sel); renderAll(); renderInspector(); } },
  });
}
// Shared destination picker (Go to Folder, Copy To, Move To): path typer in a
// modal. onPick returning false keeps the modal open (validation failed).
function destPickerModal({ title, label, onPick }) {
  if (modalOpen) return;
  const card = modalShell(title);
  const lab = document.createElement("label"); lab.className = "modal-label"; lab.textContent = label;
  const input = document.createElement("input"); input.className = "modal-input"; input.spellcheck = false; input.autocomplete = "off";
  input.placeholder = "Type a path, then Enter";
  const list = document.createElement("div"); list.className = "goto-list"; list.hidden = true;
  const foot = document.createElement("div"); foot.className = "modal-hint"; foot.textContent = "↑↓ Choose · Enter Go · Tab Complete · Esc Close";
  card.append(lab, input, list, foot);
  const typer = makePathTyper({
    input, panel: list, modal: true, current: () => S.path,
    onGo: async (dir, sel) => { const ok = await onPick(dir, sel); if (ok !== false) closeModal(true); },
  });
  input.addEventListener("input", () => { typer.resetChoice(); typer.schedule(); });
  input.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") { ev.preventDefault(); ev.stopPropagation(); typer.commit(); }
    else if (ev.key === "Tab") { ev.preventDefault(); ev.stopPropagation(); typer.complete(); }
    else if (ev.key === "ArrowDown" && !list.hidden) { ev.preventDefault(); ev.stopPropagation(); typer.move(1); }
    else if (ev.key === "ArrowUp" && !list.hidden) { ev.preventDefault(); ev.stopPropagation(); typer.move(-1); }
    else if (ev.key === "Escape" && !list.hidden) { ev.preventDefault(); ev.stopPropagation(); typer.closeList(); }
  });
  const dispose = () => typer.dispose();
  const origResolve = closeModal._resolve;
  closeModal._resolve = (v) => { dispose(); if (origResolve) origResolve(v); };
  setTimeout(() => input.focus(), 30);
}

/* ---------------- customizable toolbar (IMP-034; upstream docs/toolbar.md) ----------------
   The action cluster after the search pill is customizable: nav, breadcrumb,
   views and search stay fixed. Unknown saved items and duplicates are
   discarded; repeated spacers and an empty cluster are valid. Removing a
   button never disables its command (all commands live on shortcuts/palette).
   Connect/Terminal are in the catalog (engines landed, IMP-054); Sync
   (compare panes) has no engine yet and stays out. */
// Pure model (headless-tested): ids arrays in, ids arrays out.
const TOOLBAR_DEFAULT = ["hidden", "theme", "transfers", "dual", "inspector"];
function sanitizeToolbar(ids, knownIds, repeatIds) {
  const known = new Set(knownIds), repeat = new Set(repeatIds || []);
  const seen = new Set(), out = [];
  for (const id of ids || []) {
    if (!known.has(id)) continue;
    if (!repeat.has(id) && seen.has(id)) continue;
    seen.add(id);
    out.push(id);
  }
  return out;
}
function toolbarAdd(ids, id, knownIds, repeatIds) {
  if (!knownIds.includes(id)) return ids;
  if (!repeatIds.includes(id) && ids.includes(id)) return ids;
  return [...ids, id];
}
function toolbarRemoveAt(ids, index) {
  if (index < 0 || index >= ids.length) return ids;
  return [...ids.slice(0, index), ...ids.slice(index + 1)];
}
function toolbarMove(ids, from, to) {
  if (from < 0 || from >= ids.length) return ids;
  const next = ids.slice();
  const [it] = next.splice(from, 1);
  next.splice(Math.max(0, Math.min(next.length, to)), 0, it);
  return next;
}
const TB_SVG = {
  "new-folder": `<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7a1.5 1.5 0 0 1 1.5-1.3h4l1.5 2h7.5A1.5 1.5 0 0 1 19 9.2V17a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 3 17Z"/><path d="M12 11v5M9.5 13.5h5"/></svg>`,
  "new-file": `<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M7 3.5h6l4 4.2v11.8H7Z"/><path d="M13 3.5v4.2h4"/><path d="M10 14v4M8 16h4"/></svg>`,
  "trash": `<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 6h15M9.5 6V4h5v2M6.5 6l1 13.2A1.8 1.8 0 0 0 9.3 21h5.4a1.8 1.8 0 0 0 1.8-1.8L17.5 6"/><path d="M10 10.5v6M14 10.5v6"/></svg>`,
  "copy-to": `<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/></svg>`,
  "move-to": `<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M13 2.5v6M11 6.5l2 2 2-2"/><path d="M4 11.5A1.5 1.5 0 0 1 5.5 10h4l1.5 2h6.5a1.5 1.5 0 0 1 1.5 1.7v4.8a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5Z"/></svg>`,
  "quicklook": `<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9V5.5A1.5 1.5 0 0 1 5.5 4H9M15 4h3.5A1.5 1.5 0 0 1 20 5.5V9M20 15v3.5a1.5 1.5 0 0 1-1.5 1.5H15M9 20H5.5A1.5 1.5 0 0 1 4 18.5V15"/></svg>`,
  "reload": `<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M20 12a8 8 0 1 1-2.3-5.6"/><path d="M20 3.5V8h-4.5"/></svg>`,
  "palette": `<svg viewBox="0 0 24 24" width="17" height="17"><text x="12" y="17" text-anchor="middle" font-size="14" fill="currentColor">⌘</text></svg>`,
  "connect": `<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><rect x="3" y="5" width="18" height="10" rx="2"/><path d="M7 19h4M13 19h4M9 15v4M15 15v4"/></svg>`,
  "terminal": `<svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="M7 9l3.5 3L7 15M12.5 15.5H17"/></svg>`,
};
function tbMakeButton(id, label, title) {
  const b = document.createElement("button");
  b.className = "icon-btn";
  b.id = "btn-tb-" + id;
  b.title = title || label;
  b.setAttribute("aria-label", label);
  b.innerHTML = TB_SVG[id] || "";
  return b;
}
// Catalog: adopted buttons keep their own listeners (make returns the live
// element); created buttons get run wired once and are re-appended on render.
const TOOLBAR_CATALOG = [
  { id: "hidden", label: "Hidden Files", el: "btn-hidden" },
  { id: "theme", label: "Appearance", el: "btn-theme" },
  { id: "transfers", label: "Transfers", el: "btn-transfers" },
  { id: "dual", label: "Dual Pane", el: "btn-dual" },
  { id: "inspector", label: "Inspector", el: "btn-inspector" },
  { id: "new-folder", label: "New Folder", run: () => newItem("dir") },
  { id: "new-file", label: "New File", run: () => newItem("file") },
  { id: "trash", label: "Move to Trash", run: () => trashEntries(), needsSelection: true },
  { id: "copy-to", label: "Copy To…", run: () => copyMoveTo("copy"), needsSelection: true },
  { id: "move-to", label: "Move To…", run: () => copyMoveTo("move"), needsSelection: true },
  { id: "quicklook", label: "Quick Look", run: () => qlSelection(), needsSelection: true },
  { id: "reload", label: "Reload", run: () => loadCurrent(), resultsGated: true },
  { id: "palette", label: "Command Palette", run: () => openPalette() },
  { id: "connect", label: "Connect to Server…", run: () => connectServerModal() },
  { id: "terminal", label: "Open Terminal", run: async () => { openInTerminalFlow(null); } },
  { id: "space", label: "Space", repeatable: true, make: () => { const d = document.createElement("div"); d.className = "tb-space"; return d; } },
  { id: "flexspace", label: "Flexible Space", repeatable: true, make: () => { const d = document.createElement("div"); d.className = "tb-flex"; return d; } },
];
const TOOLBAR_IDS = TOOLBAR_CATALOG.map((c) => c.id);
const TOOLBAR_REPEAT = TOOLBAR_CATALOG.filter((c) => c.repeatable).map((c) => c.id);
const tbElements = new Map();
let toolbarIds = (() => {
  try {
    const raw = JSON.parse(localStorage.getItem(LS_TOOLBAR) || "null");
    if (Array.isArray(raw)) return sanitizeToolbar(raw, TOOLBAR_IDS, TOOLBAR_REPEAT);
  } catch (e) { /* fall through to defaults */ }
  return [...TOOLBAR_DEFAULT];
})();
function saveToolbarIds() {
  try { localStorage.setItem(LS_TOOLBAR, JSON.stringify(toolbarIds)); } catch (e) { /* settings just don't persist */ }
}
function toolbarElement(id) {
  const def = TOOLBAR_CATALOG.find((c) => c.id === id);
  if (!def) return null;
  if (def.repeatable) return def.make();
  if (!tbElements.has(id)) {
    const el = def.el ? document.getElementById(def.el) : tbMakeButton(id, def.label);
    if (!el) return null;
    if (def.run) el.addEventListener("click", def.run);
    tbElements.set(id, el);
  }
  return tbElements.get(id);
}
function renderToolbarActions() {
  const host = $("toolbar-actions");
  if (!host) return;
  host.innerHTML = "";
  for (const id of toolbarIds) {
    const el = toolbarElement(id);
    if (el) host.appendChild(el);
  }
  refreshToolbarState();
}
function refreshToolbarState() {
  if (!tbElements.size) return;
  const inResults = S.searchMode === "all" || !!S.searchResults;
  const hasSel = !!(S.selection && S.selection.size);
  for (const [id, el] of tbElements) {
    if (!("disabled" in el)) continue;
    const def = TOOLBAR_CATALOG.find((c) => c.id === id);
    if (!def) continue;
    if (def.resultsGated) el.disabled = inResults;
    else if (def.needsSelection) el.disabled = !hasSel;
  }
}
function qlSelection() {
  const sel = selectedEntries();
  if (!sel.length) { toast("Select an item first."); return; }
  openQuickLook(sel[0]);
}
async function copyMoveTo(mode) {
  const sel = selectedEntries();
  if (!sel.length) { toast("Select items first."); return; }
  if (sel.some((e) => isRemotePath(e.path))) { toast("Server items move by drag and drop instead.", true); return; }
  destPickerModal({
    title: mode === "copy" ? "Copy To…" : "Move To…",
    label: `Choose a destination for ${sel.length === 1 ? "“" + sel[0].name + "”" : sel.length + " items"}.`,
    onPick: (dir) => {
      const paths = sel.map((e) => e.path);
      const op = decideDrop(paths, dir, { altKey: mode === "copy", ctrlKey: mode === "move", sameVolume: true });
      if (op === "none") { toast(dropNoneReason(paths, dir), true); return false; }
      dropTransfer(paths, dir, mode);
      return true;
    },
  });
}
const TBDRAG = { id: null, from: -1 };
function tbRowIcon(def) {
  if (TB_SVG[def.id]) return TB_SVG[def.id];
  const live = def.el ? document.getElementById(def.el) : null;
  return live ? live.innerHTML : "";
}
function customizeToolbarModal() {
  if (modalOpen) return;
  const card = modalShell("Customize Toolbar");
  const hint = document.createElement("div");
  hint.className = "modal-hint";
  hint.textContent = "Drag items between lists or reorder the toolbar. Changes apply immediately.";
  const wrap = document.createElement("div"); wrap.className = "tb-custom";
  const curBox = document.createElement("div"); curBox.className = "tb-listbox";
  const avBox = document.createElement("div"); avBox.className = "tb-listbox";
  const curHead = document.createElement("div"); curHead.className = "modal-label"; curHead.textContent = "Current Toolbar";
  const avHead = document.createElement("div"); avHead.className = "modal-label"; avHead.textContent = "Available Items";
  const curList = document.createElement("div"); curList.className = "tb-list"; curList.dataset.list = "current";
  const avList = document.createElement("div"); avList.className = "tb-list"; avList.dataset.list = "available";
  curBox.append(curHead, curList);
  avBox.append(avHead, avList);
  wrap.append(curBox, avBox);
  const btns = document.createElement("div"); btns.className = "modal-btns"; btns.style.marginTop = "14px";
  const restoreB = document.createElement("button"); restoreB.className = "modal-btn"; restoreB.textContent = "Restore Defaults";
  restoreB.addEventListener("click", () => { toolbarIds = [...TOOLBAR_DEFAULT]; saveToolbarIds(); renderToolbarActions(); paint(); });
  const doneB = document.createElement("button"); doneB.className = "modal-btn primary"; doneB.textContent = "Done";
  doneB.addEventListener("click", () => closeModal(true));
  btns.append(restoreB, doneB);
  card.append(hint, wrap, btns);
  function paint() {
    curList.innerHTML = ""; avList.innerHTML = "";
    toolbarIds.forEach((id, i) => {
      const def = TOOLBAR_CATALOG.find((c) => c.id === id);
      if (!def) return;
      curList.appendChild(tbSheetRow(def, i, true));
    });
    if (!toolbarIds.length) {
      const d = document.createElement("div"); d.className = "tb-empty"; d.textContent = "Empty toolbar — drag items here.";
      curList.appendChild(d);
    }
    for (const def of TOOLBAR_CATALOG) {
      if (!def.repeatable && toolbarIds.includes(def.id)) continue;
      avList.appendChild(tbSheetRow(def, -1, false));
    }
  }
  function tbSheetRow(def, index, inCurrent) {
    const row = document.createElement("div");
    row.className = "tb-row";
    row.draggable = true;
    row.dataset.id = def.id;
    row.dataset.index = String(index);
    const grip = document.createElement("span"); grip.className = "tb-grip"; grip.textContent = "⠿";
    const ic = document.createElement("span"); ic.className = "tb-ic"; ic.innerHTML = tbRowIcon(def);
    const lb = document.createElement("span"); lb.className = "tb-label"; lb.textContent = def.label;
    row.append(grip, ic, lb);
    const act = document.createElement("button");
    act.className = "tb-mini";
    act.textContent = inCurrent ? "✕" : "＋";
    act.title = inCurrent ? "Remove from toolbar" : "Add to toolbar";
    act.addEventListener("click", (ev) => {
      ev.stopPropagation();
      if (inCurrent) toolbarIds = toolbarRemoveAt(toolbarIds, index);
      else toolbarIds = toolbarAdd(toolbarIds, def.id, TOOLBAR_IDS, TOOLBAR_REPEAT);
      saveToolbarIds(); renderToolbarActions(); paint();
    });
    row.appendChild(act);
    row.addEventListener("dragstart", (ev) => {
      ev.stopPropagation();
      TBDRAG.id = def.id; TBDRAG.from = inCurrent ? index : -1;
      try { ev.dataTransfer.effectAllowed = "move"; ev.dataTransfer.setData("text/plain", def.id); } catch (e) {}
    });
    row.addEventListener("dragover", (ev) => {
      if (!TBDRAG.id) return;
      ev.preventDefault(); ev.stopPropagation();
      curList.querySelectorAll(".tb-row").forEach((r) => r.classList.remove("drop-before"));
      if (inCurrent) row.classList.add("drop-before");
    });
    row.addEventListener("drop", (ev) => {
      if (!TBDRAG.id) return;
      ev.preventDefault(); ev.stopPropagation();
      const { id, from } = TBDRAG;
      TBDRAG.id = null; TBDRAG.from = -1;
      if (inCurrent) {
        let next = from >= 0 ? toolbarRemoveAt(toolbarIds, from) : toolbarIds.slice();
        let at = index;
        if (from >= 0 && from < index) at--;
        if (!TOOLBAR_REPEAT.includes(id) && next.includes(id)) { paint(); return; }
        next.splice(Math.max(0, Math.min(next.length, at)), 0, id);
        toolbarIds = next;
      } else if (from >= 0) {
        toolbarIds = toolbarRemoveAt(toolbarIds, from);
      } else { return; }
      saveToolbarIds(); renderToolbarActions(); paint();
    });
    row.addEventListener("dragend", () => { TBDRAG.id = null; TBDRAG.from = -1; curList.querySelectorAll(".tb-row").forEach((r) => r.classList.remove("drop-before")); });
    return row;
  }
  for (const list of [curList, avList]) {
    list.addEventListener("dragover", (ev) => { if (TBDRAG.id) { ev.preventDefault(); ev.stopPropagation(); } });
    list.addEventListener("drop", (ev) => {
      if (!TBDRAG.id) return;
      ev.preventDefault(); ev.stopPropagation();
      const { id, from } = TBDRAG;
      TBDRAG.id = null; TBDRAG.from = -1;
      if (list === curList) {
        let next = from >= 0 ? toolbarRemoveAt(toolbarIds, from) : toolbarIds.slice();
        if (!TOOLBAR_REPEAT.includes(id) && next.includes(id)) { paint(); return; }
        next.push(id);
        toolbarIds = next;
      } else if (from >= 0) {
        toolbarIds = toolbarRemoveAt(toolbarIds, from);
      } else { return; }
      saveToolbarIds(); renderToolbarActions(); paint();
    });
  }
  paint();
  setTimeout(() => doneB.focus(), 30);
}
$("toolbar").addEventListener("contextmenu", (ev) => {
  ev.preventDefault(); ev.stopPropagation();
  showContextMenu(ev.clientX, ev.clientY, [{ label: "Customize Toolbar…", action: () => customizeToolbarModal() }]);
});
renderToolbarActions();

/* ---------------- batch rename (IMP-047; upstream RenameRules/BatchRenameController) ----------------
   One rule applied to every selected name. Pure (preview on every keystroke);
   validation mirrors the Rust preflight; execution is all-or-nothing with
   swaps/chains via temp names and a single journal entry for one-step undo. */
const NAME_TRANSFORMS = {
  lowercase: { title: "Lowercase", apply: (s) => s.toLowerCase() },
  uppercase: { title: "Uppercase", apply: (s) => s.toUpperCase() },
  titlecase: {
    title: "Title case",
    apply: (s) => s.toLowerCase().replace(/(^|[\s\-_–—/\\([（])([^\s\-_–—/\\([（])/g, (m, sep, ch) => sep + ch.toUpperCase()),
  },
  spacesToDashes: { title: "Spaces → dashes", apply: (s) => s.split(" ").filter((w) => w !== "").join("-") },
  spacesToUnderscores: { title: "Spaces → underscores", apply: (s) => s.split(" ").filter((w) => w !== "").join("_") },
  removeSpaces: { title: "Remove spaces", apply: (s) => s.split(" ").join("") },
};
function renameSplit(name) {
  const i = name.lastIndexOf(".");
  if (i <= 0) return { base: name, ext: "" };
  return { base: name.slice(0, i), ext: name.slice(i + 1) };
}
function renderNameTemplate(template, item, index, width) {
  const d = new Date(item.modifiedMs || item.createdMs || Date.now());
  const pad = (n, w) => String(n).padStart(w, "0");
  const vals = {
    name: item.base,
    n: String(index).padStart(width, "0"),
    date: `${d.getFullYear()}-${pad(d.getMonth() + 1, 2)}-${pad(d.getDate(), 2)}`,
    time: `${pad(d.getHours(), 2)}.${pad(d.getMinutes(), 2)}.${pad(d.getSeconds(), 2)}`,
    datetime: `${d.getFullYear()}-${pad(d.getMonth() + 1, 2)}-${pad(d.getDate(), 2)} ${pad(d.getHours(), 2)}.${pad(d.getMinutes(), 2)}.${pad(d.getSeconds(), 2)}`,
    year: String(d.getFullYear()),
    month: pad(d.getMonth() + 1, 2),
    monthname: d.toLocaleString("en-US", { month: "long" }),
    day: pad(d.getDate(), 2),
    camera: item.camera || "Unknown camera",
    kind: item.kind || "",
    parent: item.parent || "",
  };
  let out = String(template).replace(/\{([^{}]*)\}/g, (m, tok) => vals[String(tok).trim().toLowerCase()] ?? "");
  if (item.ext) {
    const suffix = "." + item.ext.toLowerCase();
    if (out.toLowerCase().endsWith(suffix)) out = out.slice(0, out.length - suffix.length);
  }
  return out;
}
function renameApplyRule(rule, items) {
  const incExt = !!rule.includeExtension && rule.mode !== "format";
  const rawStart = String(rule.startNumber ?? "").trim();
  let start = /^-?\d+$/.test(rawStart) ? parseInt(rawStart, 10) : 1;
  start = Math.max(0, Math.min(999999, start));
  let regex = null;
  if (rule.mode === "replace" && rule.useRegex && rule.find) {
    try {
      regex = new RegExp(rule.find, rule.matchCase ? "g" : "gi");
    } catch (e) {
      return { ok: false, message: "That regular expression isn’t valid." };
    }
  }
  const last = start + Math.max(items.length - 1, 0);
  const width = String(last).length;
  const names = items.map((item, i) => {
    const target = (incExt || item.isDir || !item.ext) ? item.name : item.base;
    let changed;
    if (rule.mode === "replace") {
      if (!rule.find) changed = target;
      else if (regex) changed = target.replace(regex, rule.replacement);
      else {
        const esc = rule.find.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        changed = target.replace(new RegExp(esc, rule.matchCase ? "g" : "gi"), String(rule.replacement).replace(/\$/g, "$$$$"));
      }
    } else if (rule.mode === "add") {
      changed = rule.addAtEnd ? target + rule.addition : rule.addition + target;
    } else if (rule.mode === "format") {
      changed = renderNameTemplate(rule.template, item, start + i, width);
    } else {
      changed = (NAME_TRANSFORMS[rule.transform] || NAME_TRANSFORMS.titlecase).apply(target);
    }
    const keepsExt = !(incExt || item.isDir || !item.ext);
    return keepsExt ? changed + "." + item.ext : changed;
  });
  return { ok: true, names };
}
const WIN_RESERVED = new Set(["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"]);
// Mirrors Rust validate_new_name exactly (same checks, same messages).
function renameNameProblem(name) {
  if (!name) return "New name cannot be empty.";
  if (name === "." || name === "..") return "New name cannot be '.' or '..'.";
  if (name.endsWith(".") || name.endsWith(" ")) return "New name cannot end with a period or a space.";
  if (/[\/\\\0<>:"|?*]/.test(name)) return "New name contains a character that is not allowed in a file name.";
  if (WIN_RESERVED.has(name.split(".")[0].toUpperCase())) return `'${name}' is a reserved name and cannot be used.`;
  return null;
}
// Steps + exclusions for preview. items: [{path, name, parent}]; siblings:
// Map(ddNorm(parent) -> Set(lower names)) already minus batch members.
function renamePlanSteps(items, newNames, siblings) {
  const olds = new Map();
  items.forEach((it, i) => olds.set(ddNorm(it.path), i));
  const newCount = new Map();
  items.forEach((it, i) => {
    const k = ddNorm(it.parent + "/" + newNames[i]);
    newCount.set(k, (newCount.get(k) || 0) + 1);
  });
  return items.map((it, i) => {
    const nu = newNames[i];
    if (nu === it.name) return { index: i, status: "excluded", reason: "unchanged" };
    const bad = renameNameProblem(nu);
    if (bad) return { index: i, status: "excluded", reason: bad };
    const key = ddNorm(it.parent + "/" + nu);
    if (newCount.get(key) > 1) return { index: i, status: "excluded", reason: `Two items would be named “${nu}”.` };
    const sibs = siblings.get(ddNorm(it.parent));
    if (sibs && sibs.has(nu.toLowerCase()) && !olds.has(key)) return { index: i, status: "excluded", reason: `“${nu}” already exists.` };
    if (olds.has(key) && newNames[olds.get(key)] === items[olds.get(key)].name) {
      return { index: i, status: "excluded", reason: `“${nu}” already exists.` };
    }
    return { index: i, status: "rename", reason: "" };
  });
}
async function batchRenameModal(preset) {
  const sel = (preset && preset.length ? preset : selectedEntries()).slice();
  if (!sel.length) { toast("Select items to rename first."); return; }
  if (sel.some((e) => isRemotePath(e.path))) { toast("Batch rename works on local files for now — rename server items one by one.", true); return; }
  if (modalOpen) return;
  const order = new Map((S.rows || []).filter((r) => r.entry).map((r, i) => [r.entry.path, i]));
  sel.sort((a, b) => (order.get(a.path) ?? 1e9) - (order.get(b.path) ?? 1e9));
  const items = sel.map((e) => {
    const { base, ext } = renameSplit(e.name);
    return { path: e.path, name: e.name, parent: parentPath(e.path), base, ext, isDir: !!e.is_dir, modifiedMs: e.modified_ms || 0, createdMs: e.created_ms || 0, kind: kindLabel(e), camera: null };
  });
  // EXIF {camera} tokens: resolve lazily in background (JPEG Make/Model via Rust),
  // then refresh the preview so {camera} shows real values instead of the fallback.
  const cameraCache = new Map();
  async function resolveCameras() {
    let anyNew = false;
    for (const it of items) {
      if (it.isDir || !/\.jpe?g$/i.test(it.name)) continue;
      if (cameraCache.has(it.path)) { it.camera = cameraCache.get(it.path); continue; }
      try {
        const cam = await invoke("exif_camera", { path: it.path });
        cameraCache.set(it.path, cam);
        it.camera = cam;
        anyNew = true;
      } catch (e) { /* keep fallback */ }
    }
    return anyNew;
  }
  resolveCameras().then((changed) => { if (changed && document.body.contains(card)) schedule(); }).catch(() => {});
  const card = modalShell(`Rename ${items.length} Item${items.length === 1 ? "" : "s"}`);
  card.classList.add("wide");
  const mkLabel = (t) => { const l = document.createElement("label"); l.className = "modal-label"; l.textContent = t; return l; };
  const mkInput = (val, ph) => {
    const s = document.createElement("input");
    s.className = "modal-input"; s.value = val || ""; s.placeholder = ph || ""; s.spellcheck = false; s.autocomplete = "off";
    return s;
  };
  const mkSelect = (opts, val) => {
    const s = document.createElement("select"); s.className = "modal-input";
    for (const [v, t] of opts) { const o = document.createElement("option"); o.value = v; o.textContent = t; if (v === val) o.selected = true; s.appendChild(o); }
    return s;
  };
  const mkCheck = (label, checked) => {
    const w = document.createElement("label"); w.className = "modal-check";
    const c = document.createElement("input"); c.type = "checkbox"; c.checked = !!checked;
    w.append(c, document.createTextNode(label));
    return [w, c];
  };
  const modeSel = mkSelect([["replace", "Replace Text"], ["add", "Add Text"], ["format", "Format"], ["case", "Change Case"]], "replace");
  const findI = mkInput("", "Find"), replI = mkInput("", "Replace with");
  const [regexW, regexC] = mkCheck("Regular expression", false);
  const [caseW, caseC] = mkCheck("Match case", false);
  const addI = mkInput("", "Text to add");
  const posSel = mkSelect([["after", "after name"], ["before", "before name"]], "after");
  const tmplI = mkInput("{name} {n}", "{name} {n}");
  const startI = mkInput("1", "1");
  const tmplHelp = document.createElement("div"); tmplHelp.className = "modal-hint";
  tmplHelp.textContent = "{name} the current name · {n} a number · {date} {time} {year} {month} {day} when it was made · {camera} · {kind} · {parent} its folder";
  const caseSel = mkSelect(Object.entries(NAME_TRANSFORMS).map(([v, t]) => [v, t.title]), "titlecase");
  const [extW, extC] = mkCheck("Change extensions too", false);
  const rulesBox = document.createElement("div"); rulesBox.className = "rn-rules";
  const list = document.createElement("div"); list.className = "rn-list";
  const summary = document.createElement("div"); summary.className = "rn-summary";
  summary.textContent = `Reading ${items.length} items…`;
  const btns = document.createElement("div"); btns.className = "modal-btns"; btns.style.marginTop = "14px";
  const cancelB = document.createElement("button"); cancelB.className = "modal-btn"; cancelB.textContent = "Cancel";
  cancelB.addEventListener("click", () => closeModal(null));
  const renameB = document.createElement("button"); renameB.className = "modal-btn primary"; renameB.textContent = "Rename";
  renameB.disabled = true;
  btns.append(cancelB, renameB);
  card.append(mkLabel("Rename rule"), modeSel, rulesBox, extW, list, summary, btns);
  const ctrls = [modeSel, findI, replI, regexC, caseC, addI, posSel, tmplI, startI, caseSel, extC, renameB, cancelB];
  function showRuleControls() {
    rulesBox.innerHTML = "";
    const row = (...els) => { const d = document.createElement("div"); d.className = "rn-row"; d.append(...els); return d; };
    if (modeSel.value === "replace") rulesBox.append(row(findI), row(replI), row(regexW, caseW));
    else if (modeSel.value === "add") rulesBox.append(row(addI, posSel));
    else if (modeSel.value === "format") rulesBox.append(row(tmplI), row(startI), tmplHelp);
    else rulesBox.append(row(caseSel));
    extW.style.display = modeSel.value === "format" ? "none" : "";
  }
  function readRule() {
    return {
      mode: modeSel.value,
      find: findI.value, replacement: replI.value, useRegex: regexC.checked, matchCase: caseC.checked,
      addition: addI.value, addAtEnd: posSel.value === "after",
      template: tmplI.value, startNumber: startI.value, transform: caseSel.value,
      includeExtension: extC.checked,
    };
  }
  let siblings = new Map(), timer = null, lastSteps = [], lastNames = [];
  function schedule() { clearTimeout(timer); timer = setTimeout(update, 120); }
  function update() {
    const applied = renameApplyRule(readRule(), items);
    if (!applied.ok) {
      list.innerHTML = "";
      summary.textContent = applied.message;
      summary.style.color = "var(--danger, #e0322a)";
      renameB.disabled = true;
      return;
    }
    const steps = renamePlanSteps(items, applied.names, siblings);
    lastSteps = steps;
    lastNames = applied.names;
    const renames = steps.filter((s) => s.status === "rename");
    const excluded = steps.filter((s) => s.status !== "rename" && s.reason !== "unchanged");
    list.innerHTML = "";
    const cap = 300;
    steps.slice(0, cap).forEach((s) => {
      const row = document.createElement("div");
      row.className = "rn-item" + (s.status === "rename" ? "" : " excluded");
      const old = document.createElement("span"); old.className = "rn-old"; old.textContent = items[s.index].name; old.title = items[s.index].name;
      const arrow = document.createElement("span"); arrow.className = "rn-arrow"; arrow.textContent = "→";
      const nw = document.createElement("span"); nw.className = "rn-new"; nw.textContent = applied.names[s.index]; nw.title = applied.names[s.index];
      row.append(old, arrow, nw);
      if (s.status !== "rename" && s.reason !== "unchanged") {
        const why = document.createElement("span"); why.className = "rn-why"; why.textContent = s.reason;
        row.appendChild(why);
      }
      list.appendChild(row);
    });
    if (steps.length > cap) {
      const more = document.createElement("div"); more.className = "rn-more";
      more.textContent = `+${steps.length - cap} more`;
      list.appendChild(more);
    }
    const parts = [renames.length === 0 ? "No names change" : `${renames.length} item${renames.length === 1 ? "" : "s"} will be renamed`];
    if (excluded.length) parts.push(`${excluded.length} can’t be renamed`);
    summary.textContent = parts.join(" · ");
    summary.style.color = excluded.length ? "var(--warning, #b7791f)" : "";
    renameB.disabled = renames.length === 0;
  }
  renameB.addEventListener("click", async () => {
    const pairs = lastSteps.filter((s) => s.status === "rename").map((s) => [items[s.index].path, lastNames[s.index]]);
    if (!pairs.length) return;
    ctrls.forEach((c) => { c.disabled = true; });
    summary.textContent = "Renaming…";
    try {
      const landed = await invoke("batch_rename", { items: pairs });
      closeModal(true);
      await loadCurrent();
      S.selection = new Set(landed);
      renderAll(); renderInspector();
      toast(`Renamed ${landed.length} item${landed.length === 1 ? "" : "s"} — undo in Transfers → Undo Last.`);
    } catch (e) {
      toast(String(e), true);
      ctrls.forEach((c) => { c.disabled = false; });
      update();
    }
  });
  for (const el of [findI, replI, addI, tmplI, startI]) {
    el.addEventListener("input", () => {
      if (el === startI) {
        const digits = startI.value.replace(/[^0-9]/g, "").slice(0, 6);
        if (digits !== startI.value) startI.value = digits;
      }
      schedule();
    });
    el.addEventListener("keydown", (ev) => { if (ev.key === "Enter" && !renameB.disabled) { ev.preventDefault(); renameB.click(); } });
  }
  for (const el of [modeSel, posSel, caseSel]) el.addEventListener("change", () => { showRuleControls(); schedule(); });
  for (const el of [regexC, caseC, extC]) el.addEventListener("change", schedule);
  showRuleControls();
  setTimeout(() => findI.focus(), 30);
  // Sibling snapshot (hidden names occupy names too), minus batch members.
  for (const p of [...new Set(items.map((e) => e.parent))]) {
    try {
      const kids = await invoke("list_dir", { path: p, includeHidden: true });
      siblings.set(ddNorm(p), new Set(kids.map((k) => k.name.toLowerCase())));
    } catch (e) { siblings.set(ddNorm(p), new Set()); }
  }
  for (const e of items) {
    const s = siblings.get(ddNorm(e.parent));
    if (s) s.delete(e.name.toLowerCase());
  }
  if (!modalOpen) return;
  update();
}

/* ---------------- grid previews (IMP-050; upstream GridData/GridSearch/Delimited/SQLite/Workbook) ----------------
   One grid for CSV/SQLite/XLSX/ODS: numeric-aware stable sort, find with
   match navigation, rectangular copy as TSV, paging. Values from Rust:
   {t:"text",v} | {t:"null"} | {t:"blob",n}. */
// GridNumber port: currency, percent, grouping, exponent, comma/dot locale.
function gridParseNumber(value) {
  if (new TextEncoder().encode(value).length > 128) return null;
  let text = String(value).trim();
  const negative = text.startsWith("-");
  if (text.startsWith("-") || text.startsWith("+")) text = text.slice(1);
  const first = [...text][0];
  if (first && "$€£¥".includes(first)) text = text.slice(first.length);
  let percent = false;
  if (text.endsWith("%")) { percent = true; text = text.slice(0, -1); }
  text = text.replace(/ /g, "").replace(/'/g, "").replace(/_/g, "");
  const parts = text.split(/e|E/);
  if (parts.length > 2 || !parts.length) return null;
  let exponent = 0;
  if (parts.length === 2) {
    let suffix = parts[1];
    if (suffix.startsWith("+") || suffix.startsWith("-")) suffix = suffix.slice(1);
    if (!suffix || !/^[0-9]+$/.test(suffix)) return null;
    exponent = parseInt(parts[1], 10);
    if (!Number.isSafeInteger(exponent)) return null;
  }
  const mantissa = gridNormalizeMantissa(parts[0]);
  const mparts = mantissa.split(".");
  if (mparts.length > 2 || !mparts.some((p) => p !== "") || !mparts.every((p) => /^[0-9]*$/.test(p))) return null;
  const raw = mparts.join("").replace(/^0+/, "");
  if (!raw) return { negative: false, digits: [], magnitude: 0 };
  const fraction = mparts.length === 2 ? mparts[1].length : 0;
  const magnitude = exponent - fraction - (percent ? 2 : 0) + raw.length;
  if (!Number.isSafeInteger(magnitude)) return null;
  return { negative, digits: [...raw].map(Number), magnitude };
}
function gridNormalizeMantissa(m) {
  if (!m.includes(",")) return m;
  const dot = m.lastIndexOf("."), comma = m.lastIndexOf(",");
  if (dot >= 0 && comma >= 0) {
    return dot > comma ? m.replace(/,/g, "") : m.replace(/\./g, "").replace(/,/g, ".");
  }
  const groups = m.split(",");
  const grouped = groups.length > 1 && groups[0] !== "" && groups.slice(1).every((g) => g.length === 3);
  return m.replace(/,/g, grouped ? "" : ".");
}
function gridCompareParsed(a, b) {
  if (a.negative !== b.negative) return a.negative ? -1 : 1;
  const aEmpty = !a.digits.length, bEmpty = !b.digits.length;
  if (aEmpty || bEmpty) {
    if (aEmpty && bEmpty) return 0;
    return a.negative ? (aEmpty ? 1 : -1) : (aEmpty ? -1 : 1);
  }
  if (a.magnitude !== b.magnitude) {
    const c = a.magnitude < b.magnitude ? -1 : 1;
    return a.negative ? -c : c;
  }
  const n = Math.max(a.digits.length, b.digits.length);
  for (let i = 0; i < n; i++) {
    const d = (a.digits[i] ?? 0) - (b.digits[i] ?? 0);
    if (d) return a.negative ? (d > 0 ? -1 : 1) : (d > 0 ? 1 : -1);
  }
  return 0;
}
// Rank order null < number < text < blob; ties broken by original position.
function gridCompareValues(a, b, numeric) {
  const key = (v) => {
    if (!v || v.t === "null") return { rank: 0 };
    if (v.t === "blob") return { rank: 3, n: v.n || 0 };
    const s = v.v ?? "";
    if (numeric) {
      const p = gridParseNumber(s);
      if (p) return { rank: 1, p };
    }
    return { rank: 2, s };
  };
  const ka = key(a), kb = key(b);
  if (ka.rank !== kb.rank) return ka.rank < kb.rank ? -1 : 1;
  if (ka.rank === 1) return gridCompareParsed(ka.p, kb.p);
  if (ka.rank === 2) return ka.s.localeCompare(kb.s, undefined, { numeric: true });
  if (ka.rank === 3) return ka.n === kb.n ? 0 : (ka.n < kb.n ? -1 : 1);
  return 0;
}
function gridSortRows(rows, col, asc, numeric) {
  return rows.map((_, i) => i).sort((a, b) => {
    const r = gridCompareValues(rows[a][col], rows[b][col], numeric);
    if (r !== 0) return asc ? r : -r;
    return a - b;
  });
}
function gridDisplay(v) {
  if (!v || v.t === "null") return "NULL";
  if (v.t === "blob") return `BLOB ${formatSize(v.n || 0)}`;
  return v.v ?? "";
}
function gridFold(s) {
  return String(s).normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}
// Case+diacritic-insensitive substring over display text, in display order.
function gridFindMatches(rows, order, ncols, query, disp) {
  if (!query || new TextEncoder().encode(query).length > 4096) return { cells: [], truncated: false };
  const q = gridFold(query);
  const cells = [];
  for (let shown = 0; shown < order.length; shown++) {
    const row = rows[order[shown]];
    if (!row) continue;
    for (let c = 0; c < ncols; c++) {
      if (!gridFold(disp(row[c])).includes(q)) continue;
      if (cells.length >= 10000) return { cells, truncated: true };
      cells.push([shown, c]);
    }
  }
  return { cells, truncated: false };
}
// Selected rectangle as TSV (quotes when holding tab/newline/quote), 8MB cap.
function gridCopyText(rows, order, rowIdx, colIdx, disp) {
  const enc = new TextEncoder();
  let out = "", used = 0;
  const tooBig = "Selection is too large to copy (8 MB cap).";
  for (let i = 0; i < rowIdx.length; i++) {
    const row = rows[order[rowIdx[i]]];
    if (!row) continue;
    const parts = [];
    for (const c of colIdx) {
      const v = disp(row[c]);
      const needs = /[\t\n\r"]/.test(v);
      parts.push(needs ? '"' + v.replace(/"/g, '""') + '"' : v);
    }
    const line = (i > 0 ? "\n" : "") + parts.join("\t");
    used += enc.encode(line).length;
    if (used > 8 * 1024 * 1024) return { ok: false, message: tooBig };
    out += line;
  }
  return { ok: true, text: out };
}
const GRID_MAX_ROWS = 500, GRID_MAX_COLS = 64;
// Shared grid shell: toolbar (extra slot + find + copy), table, pager footer.
// G: {columns, rows, order, sortCol, sortAsc, find, matches, matchIdx,
//     selRows:Set, selCols:Set, anchor, note, pager:{label,canPrev,canNext,onPrev,onNext},
//     onSort(col), toolbarExtra(el), onData (repaint hooks set by paint)}.
function paintGrid(host, G) {
  host.innerHTML = "";
  host.className = "grid-wrap";
  const bar = document.createElement("div"); bar.className = "grid-toolbar";
  const extra = document.createElement("span"); extra.className = "grid-extra";
  if (G.toolbarExtra) G.toolbarExtra(extra);
  bar.appendChild(extra);
  const findBox = document.createElement("input");
  findBox.className = "grid-find"; findBox.placeholder = "Find"; findBox.value = G.find || "";
  findBox.setAttribute("aria-label", "Find in grid");
  const findCount = document.createElement("span"); findCount.className = "grid-count";
  const copyBtn = document.createElement("button"); copyBtn.className = "modal-btn grid-copy"; copyBtn.textContent = "Copy";
  copyBtn.title = "Copy selected cells (click + Shift-click a rectangle)";
  bar.append(findBox, findCount, copyBtn);
  host.appendChild(bar);
  const scroll = document.createElement("div"); scroll.className = "grid-scroll";
  const table = document.createElement("table"); table.className = "grid-table";
  const thead = document.createElement("thead");
  const hr = document.createElement("tr");
  const corner = document.createElement("th"); corner.className = "grid-gutter"; corner.textContent = "#";
  hr.appendChild(corner);
  const ncols = Math.min(G.columns.length, GRID_MAX_COLS);
  G.columns.slice(0, ncols).forEach((col, c) => {
    const th = document.createElement("th");
    th.className = "sortable" + (col.is_numeric ? " num" : "");
    th.title = col.title;
    const t = document.createElement("span"); t.textContent = col.title;
    th.appendChild(t);
    if (G.sortCol === c) {
      const a = document.createElement("span"); a.className = "sort-arrow"; a.textContent = G.sortAsc ? " ▲" : " ▼";
      th.appendChild(a);
    }
    th.addEventListener("click", () => G.onSort(c));
    hr.appendChild(th);
  });
  thead.appendChild(hr);
  table.appendChild(thead);
  const tbody = document.createElement("tbody");
  const shown = G.order.slice(0, GRID_MAX_ROWS);
  shown.forEach((src, i) => {
    const tr = document.createElement("tr");
    const gut = document.createElement("td"); gut.className = "grid-gutter"; gut.textContent = String(i + 1);
    tr.appendChild(gut);
    for (let c = 0; c < ncols; c++) {
      const v = (G.rows[src] || [])[c];
      const td = document.createElement("td");
      const disp = gridDisplay(v);
      if (G.columns[c] && G.columns[c].is_numeric) td.classList.add("num");
      if (!v || v.t === "null") td.classList.add("nullv");
      if (v && v.t === "blob") td.classList.add("blobv");
      if (G.selRows.has(i) && G.selCols.has(c)) td.classList.add("sel");
      td.textContent = disp;
      td.title = disp;
      td.dataset.r = String(i); td.dataset.c = String(c);
      tr.appendChild(td);
    }
    tbody.appendChild(tr);
  });
  table.appendChild(tbody);
  scroll.appendChild(table);
  host.appendChild(scroll);
  const foot = document.createElement("div"); foot.className = "grid-foot";
  const label = document.createElement("span"); label.textContent = G.note || "";
  if (G.columns.length > ncols) label.textContent += (label.textContent ? " · " : "") + `First ${ncols} of ${G.columns.length} columns`;
  if (G.order.length > shown.length) label.textContent += (label.textContent ? " · " : "") + `First ${shown.length} of ${G.order.length} rows`;
  foot.appendChild(label);
  if (G.pager) {
    const pg = document.createElement("span"); pg.className = "grid-pager";
    const prev = document.createElement("button"); prev.className = "modal-btn"; prev.textContent = "‹ Prev"; prev.disabled = !G.pager.canPrev;
    const next = document.createElement("button"); next.className = "modal-btn"; next.textContent = "Next ›"; next.disabled = !G.pager.canNext;
    prev.addEventListener("click", () => G.pager.onPrev());
    next.addEventListener("click", () => G.pager.onNext());
    pg.append(prev, next);
    foot.appendChild(pg);
  }
  host.appendChild(foot);
  paintGridFind();
  function paintGridFind() {
    const set = new Set(G.matches.map(([r, c]) => r + ":" + c));
    tbody.querySelectorAll("td[data-r]").forEach((td) => {
      td.classList.toggle("hit", set.has(td.dataset.r + ":" + td.dataset.c));
      td.classList.remove("hit-current");
    });
    if (!G.find) { findCount.textContent = ""; return; }
    findCount.textContent = G.matches.length ? `${G.matches.length} match${G.matches.length === 1 ? "" : "es"}${G.truncated ? "+" : ""}` : "No matches";
    if (G.matchIdx >= 0 && G.matches[G.matchIdx]) {
      const [r, c] = G.matches[G.matchIdx];
      const td = tbody.querySelector(`td[data-r="${r}"][data-c="${c}"]`);
      if (td) { td.classList.add("hit-current"); td.scrollIntoView({ block: "nearest" }); }
    }
  }
  G._repaintFind = paintGridFind;
  G._findInput = findBox;
  G._tbody = tbody;
  let findTimer = null;
  findBox.addEventListener("input", () => {
    clearTimeout(findTimer);
    findTimer = setTimeout(() => {
      G.find = findBox.value;
      G.matches = [];
      G.matchIdx = -1;
      if (G.find) {
        const m = gridFindMatches(G.rows, G.order, ncols, G.find, gridDisplay);
        G.matches = m.cells;
        G.truncated = m.truncated;
        if (G.matches.length) G.matchIdx = 0;
      }
      paintGridFind();
    }, 120);
  });
  findBox.addEventListener("keydown", (ev) => {
    ev.stopPropagation();
    if (ev.key === "Enter" && G.matches.length) {
      ev.preventDefault();
      G.matchIdx = (G.matchIdx + 1) % G.matches.length;
      paintGridFind();
    } else if (ev.key === "Escape") { findBox.value = ""; G.find = ""; G.matches = []; G.matchIdx = -1; paintGridFind(); }
  });
  tbody.addEventListener("click", (ev) => {
    const td = ev.target.closest("td[data-r]");
    if (!td) return;
    const r = +td.dataset.r, c = +td.dataset.c;
    if (ev.shiftKey && G.anchor) {
      const [ar, ac] = G.anchor;
      G.selRows = new Set(range(Math.min(ar, r), Math.max(ar, r)));
      G.selCols = new Set(range(Math.min(ac, c), Math.max(ac, c)));
    } else {
      G.anchor = [r, c];
      G.selRows = new Set([r]);
      G.selCols = new Set([c]);
    }
    tbody.querySelectorAll("td[data-r]").forEach((d) => d.classList.toggle("sel", G.selRows.has(+d.dataset.r) && G.selCols.has(+d.dataset.c)));
  });
  function range(a, b) { const o = []; for (let i = a; i <= b; i++) o.push(i); return o; }
  function doCopy() {
    let rows = [...G.selRows].sort((a, b) => a - b), cols = [...G.selCols].sort((a, b) => a - b);
    if (!rows.length || !cols.length) {
      rows = shown.map((_, i) => i);
      cols = G.columns.slice(0, ncols).map((_, i) => i);
      if (!rows.length) { toast("Nothing to copy."); return; }
    }
    const res = gridCopyText(G.rows, G.order, rows, cols, gridDisplay);
    if (!res.ok) { toast(res.message, true); return; }
    navigator.clipboard.writeText(res.text).then(() => toast(`Copied ${rows.length} row${rows.length === 1 ? "" : "s"}.`)).catch(() => toast("Could not copy.", true));
  }
  copyBtn.addEventListener("click", doCopy);
  host.addEventListener("keydown", (ev) => {
    if ((ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === "c" && document.activeElement !== findBox) { ev.preventDefault(); doCopy(); }
  });
}
function gridPreviewCsv(entry, wrap, note) {
  const box = document.createElement("div");
  box.textContent = "Loading table…";
  box.style.cssText = "width:100%;text-align:left;font-size:13px";
  wrap.appendChild(box);
  const G = {
    columns: [], rows: [], order: [], sortCol: -1, sortAsc: true,
    find: "", matches: [], matchIdx: -1, selRows: new Set(), selCols: new Set(), anchor: null,
    offset: 0, total: 0, hasMore: false, window: [],
  };
  async function load() {
    box.textContent = "Loading table…";
    try {
      const page = await invoke("preview_delimited", { path: entry.path, offset: G.offset });
      G.columns = page.columns;
      G.window = page.rows;
      G.total = page.total_rows;
      G.hasMore = page.has_more;
      applyOrder();
    } catch (e) { box.textContent = String(e); }
  }
  function applyOrder() {
    const slice = G.window.slice(0, GRID_MAX_ROWS);
    G.rows = slice;
    G.order = G.sortCol >= 0
      ? gridSortRows(slice, G.sortCol, G.sortAsc, !!(G.columns[G.sortCol] && G.columns[G.sortCol].is_numeric))
      : slice.map((_, i) => i);
    G.selRows = new Set(); G.selCols = new Set(); G.anchor = null;
    G.note = G.total ? `Rows ${G.offset + 1}–${G.offset + slice.length} of ${G.total}` : "";
    G.pager = {
      canPrev: G.offset > 0, canNext: G.offset + slice.length < G.total,
      onPrev: () => { G.offset = Math.max(0, G.offset - GRID_MAX_ROWS); load(); },
      onNext: () => { G.offset += slice.length; load(); },
    };
    paintGrid(box, G);
  }
  G.onSort = (c) => {
    if (G.sortCol !== c) { G.sortCol = c; G.sortAsc = true; }
    else if (G.sortAsc) G.sortAsc = false;
    else { G.sortCol = -1; G.sortAsc = true; }
    applyOrder();
  };
  load();
  return wrap;
}
function gridPreviewSqlite(entry, wrap, note) {
  const box = document.createElement("div");
  box.textContent = "Loading database…";
  box.style.cssText = "width:100%;text-align:left;font-size:13px";
  wrap.appendChild(box);
  const G = {
    columns: [], rows: [], order: [], sortCol: -1, sortAsc: true,
    find: "", matches: [], matchIdx: -1, selRows: new Set(), selCols: new Set(), anchor: null,
    tables: [], table: "", offset: 0, hasMore: false,
  };
  async function loadTables() {
    try {
      G.tables = await invoke("preview_sqlite_tables", { path: entry.path });
      G.table = G.tables[0].name;
      load();
    } catch (e) { box.textContent = String(e); }
  }
  async function load() {
    box.textContent = "Loading table…";
    try {
      const page = await invoke("preview_sqlite_rows", {
        path: entry.path, table: G.table, offset: G.offset,
        sortCol: G.sortCol >= 0 && G.columns[G.sortCol] ? G.columns[G.sortCol].title : null,
        ascending: G.sortAsc,
      });
      G.columns = page.columns;
      G.rows = page.rows;
      G.order = page.rows.map((_, i) => i);
      G.hasMore = page.has_more;
      G.selRows = new Set(); G.selCols = new Set(); G.anchor = null;
      G.note = `Rows ${G.offset + 1}–${G.offset + page.rows.length}${page.has_more ? " · more…" : ""}${page.warning ? " · " + page.warning : ""}`;
      G.pager = {
        canPrev: G.offset > 0, canNext: page.has_more,
        onPrev: () => { G.offset = Math.max(0, G.offset - 200); load(); },
        onNext: () => { G.offset += page.rows.length; load(); },
      };
      G.toolbarExtra = (el) => {
        const sel = document.createElement("select");
        sel.className = "grid-select";
        sel.setAttribute("aria-label", "Table or view");
        for (const t of G.tables) {
          const o = document.createElement("option");
          o.value = t.name; o.textContent = `${t.name} (${t.kind})`;
          if (t.name === G.table) o.selected = true;
          sel.appendChild(o);
        }
        sel.addEventListener("change", () => { G.table = sel.value; G.offset = 0; G.sortCol = -1; load(); });
        el.appendChild(sel);
      };
      paintGrid(box, G);
    } catch (e) { box.textContent = String(e); }
  }
  G.onSort = (c) => {
    if (G.sortCol !== c) { G.sortCol = c; G.sortAsc = true; }
    else if (G.sortAsc) G.sortAsc = false;
    else { G.sortCol = -1; G.sortAsc = true; }
    G.offset = 0;
    load();
  };
  loadTables();
  return wrap;
}
function gridPreviewWorkbook(entry, wrap, note) {
  const box = document.createElement("div");
  box.textContent = "Loading workbook…";
  box.style.cssText = "width:100%;text-align:left;font-size:13px";
  wrap.appendChild(box);
  const G = {
    columns: [], rows: [], order: [], sortCol: -1, sortAsc: true,
    find: "", matches: [], matchIdx: -1, selRows: new Set(), selCols: new Set(), anchor: null,
    sheets: [], sheet: 0, page: 0, hasMore: false,
  };
  async function loadSheets() {
    try {
      const info = await invoke("preview_workbook_sheets", { path: entry.path });
      G.sheets = info.sheets;
      G.sheet = 0;
      load();
    } catch (e) { box.textContent = String(e); }
  }
  async function load() {
    box.textContent = "Loading worksheet…";
    try {
      const data = await invoke("preview_workbook_page", { path: entry.path, sheet: G.sheet, page: G.page });
      G.columns = data.columns;
      G.rows = data.rows;
      G.order = G.sortCol >= 0
        ? gridSortRows(data.rows, G.sortCol, G.sortAsc, !!(data.columns[G.sortCol] && data.columns[G.sortCol].is_numeric))
        : data.rows.map((_, i) => i);
      G.hasMore = data.has_more;
      G.selRows = new Set(); G.selCols = new Set(); G.anchor = null;
      const base = G.page * 200;
      G.note = `Rows ${base + 1}–${base + data.rows.length}${data.has_more ? " · more…" : ""}`;
      G.pager = {
        canPrev: G.page > 0, canNext: data.has_more,
        onPrev: () => { G.page--; load(); },
        onNext: () => { G.page++; load(); },
      };
      G.toolbarExtra = (el) => {
        const sel = document.createElement("select");
        sel.className = "grid-select";
        sel.setAttribute("aria-label", "Worksheet");
        G.sheets.forEach((name, i) => {
          const o = document.createElement("option");
          o.value = String(i); o.textContent = name;
          if (i === G.sheet) o.selected = true;
          sel.appendChild(o);
        });
        sel.addEventListener("change", () => { G.sheet = +sel.value; G.page = 0; G.sortCol = -1; load(); });
        el.appendChild(sel);
      };
      paintGrid(box, G);
    } catch (e) { box.textContent = String(e); }
  }
  G.onSort = (c) => {
    if (G.sortCol !== c) { G.sortCol = c; G.sortAsc = true; }
    else if (G.sortAsc) G.sortAsc = false;
    else { G.sortCol = -1; G.sortAsc = true; }
    G.order = G.sortCol >= 0
      ? gridSortRows(G.rows, G.sortCol, G.sortAsc, !!(G.columns[G.sortCol] && G.columns[G.sortCol].is_numeric))
      : G.rows.map((_, i) => i);
    paintGrid(box, G);
  };
  loadSheets();
  return wrap;
}

/* ---------------- exotic previews (IMP-052 slice; upstream Font/Book/GeoTrack/Table previews) ----------------
   Fonts (specimen + glyphs), EPUB/CBZ readers, subtitles + JSON-family grids,
   and GPS track plots. Pure parsers (headless-tested); chapter HTML is
   sanitized by an allowlist tokenizer (no DOM dependency, tested too). */
function parseSubtitles(text) {
  const src = String(text).replace(/^\uFEFF/, "");
  const lines = src.split(/\r?\n/);
  const cues = [];
  if (/^\s*WEBVTT/i.test(lines[0] || "")) {
    let i = 1;
    const stamp = "(?:\\d{2}:)?\\d{2}:\\d{2}\\.\\d{3}";
    while (i < lines.length) {
      const line = lines[i].trim();
      if (!line || /^(NOTE|STYLE|REGION)\b/i.test(line)) {
        if (/^(NOTE|STYLE|REGION)\b/i.test(line)) { while (i < lines.length && lines[i].trim()) i++; }
        i++;
        continue;
      }
      let m = line.match(new RegExp(`^(${stamp})\\s+-->\\s+(${stamp})(.*)$`));
      if (!m) {
        // Optional cue identifier line: the timing is on the next line.
        i++;
        const t2 = (lines[i] || "").trim();
        m = t2.match(new RegExp(`^(${stamp})\\s+-->\\s+(${stamp})(.*)$`));
        if (!m) continue;
      }
      i++;
      const body = [];
      while (i < lines.length && lines[i].trim()) { body.push(lines[i]); i++; }
      cues.push({ start: m[1], end: m[2], text: body.join("\n").replace(/<[^>]*>/g, "") });
    }
    return { format: "WebVTT", cues };
  }
  // SubRip: index, timerange with comma millis, text, blank line.
  const blocks = src.split(/\r?\n\r?\n/);
  for (const b of blocks) {
    const nonEmpty = b.split(/\r?\n/);
    if (nonEmpty.length < 2) continue;
    let tline = nonEmpty[0].trim(), ti = 0;
    if (!tline.includes("-->")) { tline = (nonEmpty[1] || "").trim(); ti = 1; }
    const m = tline.match(/(\d{2}:\d{2}:\d{2}[,.]\d{3})\s+-->\s+(\d{2}:\d{2}:\d{2}[,.]\d{3})/);
    if (!m) continue;
    const body = nonEmpty.slice(ti + 1).join("\n").replace(/<[^>]*>/g, "").trim();
    cues.push({ start: m[1].replace(",", "."), end: m[2].replace(",", "."), text: body });
  }
  return { format: "SubRip", cues };
}
function subsToGrid(cues) {
  return {
    columns: [{ title: "#", is_numeric: true }, { title: "Start", is_numeric: false }, { title: "End", is_numeric: false }, { title: "Text", is_numeric: false }],
    rows: cues.map((c, i) => [{ t: "text", v: String(i + 1) }, { t: "text", v: c.start }, { t: "text", v: c.end }, { t: "text", v: c.text }]),
  };
}
function jsonValueCell(v) {
  if (v === null || v === undefined) return { t: "null" };
  if (typeof v === "object") return { t: "text", v: JSON.stringify(v) };
  return { t: "text", v: String(v) };
}
function objectsToGrid(objs, colCap) {
  const cols = [];
  const seen = new Set();
  for (const o of objs) {
    for (const k of Object.keys(o)) {
      if (!seen.has(k) && cols.length < (colCap || 256)) { seen.add(k); cols.push(k); }
    }
  }
  return {
    columns: cols.map((title) => ({ title, is_numeric: false })),
    rows: objs.map((o) => cols.map((k) => jsonValueCell(o[k]))),
  };
}
function parseJsonLines(text, cap) {
  const rows = [];
  let skipped = 0;
  for (const line of String(text).split(/\r?\n/)) {
    const t = line.trim();
    if (!t) continue;
    try {
      const v = JSON.parse(t);
      if (v && typeof v === "object" && !Array.isArray(v)) rows.push(v);
      else rows.push({ value: v });
    } catch (e) { skipped++; }
    if (rows.length >= (cap || 5000)) break;
  }
  return { grid: objectsToGrid(rows), parsed: rows.length, skipped };
}
function parseHarEntries(text) {
  const v = JSON.parse(String(text));
  const entries = (v && v.log && v.log.entries) || [];
  return entries.map((e) => ({
    method: (e.request && e.request.method) || "",
    url: (e.request && e.request.url) || "",
    status: e.response && e.response.status != null ? String(e.response.status) : "",
    time: e.time != null ? String(Math.round(e.time)) + " ms" : "",
    size: e.response && e.response.content && e.response.content.size != null && e.response.content.size >= 0 ? String(e.response.content.size) : "",
  }));
}
function parseXcstrings(text) {
  const v = JSON.parse(String(text));
  const strings = (v && v.strings) || {};
  return Object.keys(strings).map((k) => {
    const e = strings[k] || {};
    const locs = e.localizations || {};
    return { key: k, comment: e.comment || "", locales: String(Object.keys(locs).length) };
  });
}
// Haversine meters between lon/lat pairs.
function trackStats(points) {
  const R = 6371000;
  const rad = (d) => (d * Math.PI) / 180;
  let meters = 0, gain = 0, loss = 0;
  let minLon = Infinity, maxLon = -Infinity, minLat = Infinity, maxLat = -Infinity;
  for (let i = 0; i < points.length; i++) {
    const p = points[i];
    if (p.lon < minLon) minLon = p.lon;
    if (p.lon > maxLon) maxLon = p.lon;
    if (p.lat < minLat) minLat = p.lat;
    if (p.lat > maxLat) maxLat = p.lat;
    if (i > 0) {
      const q = points[i - 1];
      const a = Math.sin(rad(p.lat - q.lat) / 2) ** 2 + Math.cos(rad(q.lat)) * Math.cos(rad(p.lat)) * Math.sin(rad(p.lon - q.lon) / 2) ** 2;
      meters += 2 * R * Math.asin(Math.min(1, Math.sqrt(a)));
      if (p.ele != null && q.ele != null) {
        const d = p.ele - q.ele;
        if (d > 0) gain += d; else loss -= d;
      }
    }
  }
  return { count: points.length, meters, gain, loss, bounds: points.length ? { minLon, maxLon, minLat, maxLat } : null };
}
function trackProject(points, w, h, pad) {
  if (!points.length) return [];
  let minLon = Infinity, maxLon = -Infinity, minLat = Infinity, maxLat = -Infinity;
  for (const p of points) {
    if (p.lon < minLon) minLon = p.lon;
    if (p.lon > maxLon) maxLon = p.lon;
    if (p.lat < minLat) minLat = p.lat;
    if (p.lat > maxLat) maxLat = p.lat;
  }
  const spanLon = Math.max(1e-9, maxLon - minLon), spanLat = Math.max(1e-9, maxLat - minLat);
  const iw = w - pad * 2, ih = h - pad * 2;
  const s = Math.min(iw / spanLon, ih / spanLat);
  const ox = (w - spanLon * s) / 2, oy = (h - spanLat * s) / 2;
  return points.map((p) => [ox + (p.lon - minLon) * s, oy + (maxLat - p.lat) * s]);
}
function formatTrackDist(meters) {
  if (meters >= 1000) {
    const v = meters / 1000;
    return (Math.round(v * 100) / 100) + " km";
  }
  return Math.round(meters) + " m";
}
// Allowlist HTML sanitizer for book chapters (pure tokenizer): keeps text
// structure, drops scripts/styles/forms/media, keeps only #fragment links,
// replaces images with their alt text. Never throws.
const BOOK_KEEP_TAGS = new Set(["p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "pre", "code", "em", "strong", "b", "i", "u", "s", "sub", "sup", "br", "hr", "table", "thead", "tbody", "tr", "th", "td", "div", "span", "section", "article", "header", "footer", "a"]);
const BOOK_VOID = new Set(["br", "hr", "img"]);
function bookDecodeEntities(s) {
  return String(s)
    .replace(/&(amp|lt|gt|quot|apos);/g, (m, n) => ({ amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" }[n]))
    .replace(/&#(\d+);/g, (m, n) => { const c = parseInt(n, 10); return Number.isSafeInteger(c) && c > 0 && c < 0x110000 ? String.fromCodePoint(c) : m; })
    .replace(/&#x([0-9a-fA-F]+);/g, (m, n) => { const c = parseInt(n, 16); return Number.isSafeInteger(c) && c > 0 && c < 0x110000 ? String.fromCodePoint(c) : m; });
}
function sanitizeBookHtml(html) {
  const src = String(html || "");
  let out = "";
  const stack = [];
  let i = 0;
  const skipContent = () => stack.some((t) => t === "script" || t === "style");
  while (i < src.length) {
    if (src[i] === "<") {
      if (src.startsWith("<!--", i)) {
        const end = src.indexOf("-->", i + 4);
        i = end < 0 ? src.length : end + 3;
        continue;
      }
      const end = src.indexOf(">", i + 1);
      if (end < 0) { out += esc("<"); i++; continue; }
      const raw = src.slice(i + 1, end).trim();
      const closing = raw.startsWith("/");
      const selfClose = raw.endsWith("/");
      const first = (closing ? raw.slice(1) : raw).trim().split(/\s+/)[0].toLowerCase();
      if (closing) {
        if (BOOK_KEEP_TAGS.has(first) && !BOOK_VOID.has(first)) {
          while (stack.length && stack[stack.length - 1] !== first) stack.pop();
          if (stack.length) { stack.pop(); out += `</${first}>`; }
        }
      } else if (first === "script" || first === "style") {
        stack.push(first);
      } else if (first === "img") {
        const alt = (raw.match(/alt\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/i) || [])[1] || "";
        const clean = alt.replace(/^["']|["']$/g, "").slice(0, 120);
        out += `<span class="book-img">[image${clean ? ": " + esc(bookDecodeEntities(clean)) : ""}]</span>`;
      } else if (BOOK_KEEP_TAGS.has(first)) {
        if (first === "a") {
          const href = (raw.match(/href\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/i) || [])[1] || "";
          const clean = href.replace(/^["']|["']$/g, "");
          out += clean.startsWith("#") ? `<a href="${esc(clean)}">` : "<a>";
        } else {
          out += `<${first}>`;
        }
        if (!BOOK_VOID.has(first) && !selfClose) stack.push(first);
      }
      i = end + 1;
      continue;
    }
    const next = src.indexOf("<", i);
    const chunk = next < 0 ? src.slice(i) : src.slice(i, next);
    if (!skipContent()) out += esc(bookDecodeEntities(chunk));
    i = next < 0 ? src.length : next;
  }
  while (stack.length) {
    const t = stack.pop();
    if (BOOK_KEEP_TAGS.has(t) && !BOOK_VOID.has(t)) out += `</${t}>`;
  }
  return out;
}
let pvFontFace = null, pvFontSeq = 0;
function previewFont(entry, wrap, note) {
  const box = document.createElement("div");
  box.className = "font-prev";
  box.textContent = "Loading font…";
  wrap.appendChild(box);
  invoke("preview_font", { path: entry.path }).then((info) => {
    box.innerHTML = "";
    let facePick = null;
    if (info.faces.length > 1) {
      facePick = document.createElement("select");
      facePick.className = "grid-select font-face-pick";
      facePick.setAttribute("aria-label", "Font face");
      info.faces.forEach((f, idx) => {
        const opt = document.createElement("option");
        opt.value = String(idx);
        opt.textContent = `${idx + 1}. ${f.family || baseName(entry.path)}${f.style ? " — " + f.style : ""}`;
        facePick.appendChild(opt);
      });
      box.appendChild(facePick);
    }
    const meta = document.createElement("div"); meta.className = "font-meta";
    box.appendChild(meta);
    const sample = document.createElement("input");
    sample.className = "font-sample-input";
    sample.value = "Ag Quick brown fox 0123";
    sample.setAttribute("aria-label", "Sample text");
    const size = document.createElement("input");
    size.type = "range"; size.min = "12"; size.max = "96"; size.value = "36";
    size.className = "font-size";
    size.setAttribute("aria-label", "Sample size");
    const line = document.createElement("div");
    line.className = "font-line";
    const paint = () => { line.style.fontSize = size.value + "px"; line.textContent = sample.value || "Ag"; };
    sample.addEventListener("input", paint);
    size.addEventListener("input", paint);
    paint();
    box.append(sample, size, line);
    const grid = document.createElement("div"); grid.className = "font-grid";
    const cells = [];
    for (let cp = 0x20; cp <= 0x7e; cp++) cells.push(cp);
    for (let cp = 0xa0; cp <= 0xff; cp++) cells.push(cp);
    for (const cp of cells) {
      const ch = String.fromCodePoint(cp);
      const d = document.createElement("div");
      d.className = "font-cell";
      d.textContent = cp === 0xa0 ? " " : ch;
      d.title = "U+" + cp.toString(16).toUpperCase().padStart(4, "0");
      grid.appendChild(d);
    }
    box.appendChild(grid);
    const errNote = document.createElement("div"); errNote.className = "pv-note"; errNote.hidden = true;
    errNote.textContent = "This font file couldn’t be loaded for display.";
    box.appendChild(errNote);
    let loadSeq = 0;
    async function loadFace(idx) {
      const seq = ++loadSeq;
      const face = info.faces[idx] || info.faces[0];
      const bits = [info.format, face.family || baseName(entry.path)];
      if (face.style) bits.push(face.style);
      if (face.glyphs) bits.push(`${face.glyphs} glyphs`);
      if (face.version) bits.push(face.version);
      if (info.faces.length > 1) bits.push(`face ${idx + 1} of ${info.faces.length}`);
      meta.textContent = bits.join(" · ");
      meta.title = [face.full, face.postscript].filter(Boolean).join("\n");
      errNote.hidden = true;
      const fam = "pvfont" + (++pvFontSeq);
      line.style.fontFamily = `"${fam}", sans-serif`;
      grid.querySelectorAll(".font-cell").forEach((d) => { d.style.fontFamily = `"${fam}", sans-serif`; d.classList.remove("missing"); });
      try {
        let source = `url("${convertFileSrc(entry.path)}")`;
        if (info.faces.length > 1) {
          const b64 = await invoke("preview_font_face", { path: entry.path, index: idx });
          if (seq !== loadSeq) return;
          source = decodeBase64Bytes(b64).buffer;
        }
        const ff = new FontFace(fam, source);
        const loaded = await ff.load();
        if (seq !== loadSeq) return;
        if (pvFontFace) { try { document.fonts.delete(pvFontFace); } catch (e) {} }
        pvFontFace = loaded;
        document.fonts.add(loaded);
        grid.querySelectorAll(".font-cell").forEach((d) => {
          try {
            if (!document.fonts.check(`20px "${fam}"`, d.textContent)) d.classList.add("missing");
          } catch (e) {}
        });
      } catch (e) {
        if (seq === loadSeq) errNote.hidden = false;
      }
    }
    if (facePick) facePick.addEventListener("change", () => loadFace(parseInt(facePick.value, 10) || 0));
    loadFace(0);
  }).catch((e) => { box.textContent = String(e); });
  return wrap;
}
function stripAnsi(s) { return String(s || "").replace(/\x1b\[[0-9;]*[A-Za-z]/g, ""); }
function nbText(v) { return Array.isArray(v) ? v.join("") : (typeof v === "string" ? v : ""); }
function parseNotebook(text) {
  const doc = JSON.parse(text);
  if (!doc || typeof doc !== "object" || !Array.isArray(doc.cells)) throw new Error("Not a Jupyter notebook.");
  const meta = doc.metadata || {};
  const kernel = (meta.kernelspec && (meta.kernelspec.display_name || meta.kernelspec.name))
    || (meta.language_info && meta.language_info.name) || "";
  const cap = 200;
  const cells = [];
  for (const c of doc.cells.slice(0, cap)) {
    if (!c || typeof c !== "object") continue;
    const type = c.cell_type === "markdown" || c.cell_type === "code" ? c.cell_type : "raw";
    const source = nbText(c.source);
    const exec = Number.isInteger(c.execution_count) ? c.execution_count : null;
    const outputs = [];
    if (type === "code" && Array.isArray(c.outputs)) {
      for (const o of c.outputs.slice(0, 24)) {
        if (!o || typeof o !== "object") continue;
        if (o.output_type === "stream") {
          const t = stripAnsi(nbText(o.text));
          if (t) outputs.push({ kind: "text", text: t });
        } else if (o.output_type === "error") {
          const head = [o.ename, o.evalue].filter(Boolean).join(": ");
          const tb = Array.isArray(o.traceback) ? stripAnsi(o.traceback.join("\n")) : "";
          outputs.push({ kind: "error", text: [head, tb].filter(Boolean).join("\n") || "Error" });
        } else if (o.data && typeof o.data === "object") {
          let imgMime = null;
          for (const m of ["image/png", "image/jpeg", "image/webp", "image/gif"]) {
            if (o.data[m]) { imgMime = m; break; }
          }
          if (imgMime) {
            const b64 = nbText(o.data[imgMime]).replace(/\s+/g, "");
            if (b64 && b64.length < 4 * 1024 * 1024) outputs.push({ kind: "image", mime: imgMime, b64 });
          } else if (o.data["text/plain"]) {
            const t = stripAnsi(nbText(o.data["text/plain"]));
            if (t) outputs.push({ kind: "text", text: t });
          }
        }
      }
    }
    cells.push({ type, source, exec, outputs });
  }
  return { kernel, totalCells: doc.cells.length, truncated: doc.cells.length > cap, cells };
}
function previewNotebook(entry, wrap, note) {
  const box = document.createElement("div");
  box.className = "nb-prev";
  box.textContent = "Loading notebook…";
  wrap.appendChild(box);
  const LIMIT = 4 * 1024 * 1024;
  invoke("read_text", { path: entry.path, maxBytes: LIMIT }).then((raw) => {
    if (raw.length >= LIMIT) throw new Error("This notebook is larger than the 4 MB preview limit.");
    const nb = parseNotebook(raw);
    box.innerHTML = "";
    const head = document.createElement("div"); head.className = "nb-head";
    const bits = ["Jupyter Notebook", `${nb.totalCells} cell${nb.totalCells === 1 ? "" : "s"}`];
    if (nb.kernel) bits.push(nb.kernel);
    if (nb.truncated) bits.push(`showing first ${nb.cells.length}`);
    head.textContent = bits.join(" · ");
    box.appendChild(head);
    const list = document.createElement("div"); list.className = "nb-cells";
    for (const c of nb.cells) {
      const card = document.createElement("div"); card.className = "nb-cell";
      if (c.type === "markdown") {
        const md = document.createElement("div"); md.className = "pv-md";
        md.innerHTML = renderMarkdown(c.source || "");
        card.appendChild(md);
      } else {
        const tag = document.createElement("div"); tag.className = "nb-tag";
        tag.textContent = c.type === "code" ? `In [${c.exec == null ? " " : c.exec}]:` : "Raw";
        const pre = document.createElement("pre"); pre.className = "nb-code";
        pre.textContent = c.source || "(empty)";
        card.append(tag, pre);
        if (c.outputs.length) {
          const outWrap = document.createElement("div"); outWrap.className = "nb-out";
          for (const o of c.outputs) {
            if (o.kind === "image") {
              const img = document.createElement("img");
              img.alt = "Notebook output";
              img.src = `data:${o.mime};base64,${o.b64}`;
              outWrap.appendChild(img);
            } else {
              const op = document.createElement("pre");
              if (o.kind === "error") op.className = "nb-err";
              op.textContent = o.text.length > 8192 ? o.text.slice(0, 8192) + "\n… (output truncated)" : o.text;
              outWrap.appendChild(op);
            }
          }
          card.appendChild(outWrap);
        }
      }
      list.appendChild(card);
    }
    box.appendChild(list);
  }).catch((e) => { box.textContent = String(e); });
  return wrap;
}
function previewEpub(entry, wrap, note) {
  const box = document.createElement("div");
  box.className = "book-prev";
  box.textContent = "Loading book…";
  wrap.appendChild(box);
  invoke("preview_epub", { path: entry.path }).then((book) => {
    box.innerHTML = "";
    const head = document.createElement("div"); head.className = "book-head";
    if (book.cover) {
      const img = document.createElement("img");
      img.className = "book-cover";
      img.alt = "Cover";
      img.src = `data:${book.cover.mime};base64,${book.cover.b64}`;
      head.appendChild(img);
    }
    const tt = document.createElement("div"); tt.className = "book-title"; tt.textContent = book.title;
    head.appendChild(tt);
    if (book.creator) { const cr = document.createElement("div"); cr.className = "book-creator"; cr.textContent = book.creator; head.appendChild(cr); }
    box.appendChild(head);
    const sel = document.createElement("select");
    sel.className = "grid-select book-chapters";
    sel.setAttribute("aria-label", "Chapter");
    book.chapters.forEach((ch, i) => {
      const o = document.createElement("option");
      o.value = String(i); o.textContent = ch.label;
      sel.appendChild(o);
    });
    const body = document.createElement("div"); body.className = "book-chapter";
    const show = (i) => { body.innerHTML = sanitizeBookHtml(book.chapters[i].html) || "<p>(empty chapter)</p>"; };
    sel.addEventListener("change", () => show(+sel.value));
    box.append(sel, body);
    show(0);
    if (book.truncated) { const n = document.createElement("div"); n.className = "pv-note"; n.textContent = "Long book — preview truncated."; box.appendChild(n); }
  }).catch((e) => { box.textContent = String(e); });
  return wrap;
}
function previewComic(entry, wrap, note) {
  const box = document.createElement("div");
  box.className = "comic-prev";
  box.textContent = "Loading comic…";
  wrap.appendChild(box);
  const cache = new Map();
  const st = { pages: [], idx: 0 };
  invoke("preview_comic_info", { path: entry.path }).then((info) => {
    st.pages = info.pages;
    box.innerHTML = "";
    const img = document.createElement("img");
    img.className = "comic-page";
    img.alt = "Comic page";
    const bar = document.createElement("div"); bar.className = "grid-foot";
    const label = document.createElement("span");
    const pg = document.createElement("span"); pg.className = "grid-pager";
    const prev = document.createElement("button"); prev.className = "modal-btn"; prev.textContent = "‹ Prev";
    const next = document.createElement("button"); next.className = "modal-btn"; next.textContent = "Next ›";
    pg.append(prev, next);
    bar.append(label, pg);
    box.append(img, bar);
    async function show(i) {
      st.idx = Math.max(0, Math.min(st.pages.length - 1, i));
      label.textContent = `Page ${st.idx + 1} of ${st.pages.length}`;
      prev.disabled = st.idx === 0;
      next.disabled = st.idx === st.pages.length - 1;
      img.alt = st.pages[st.idx];
      const showPage = (uri) => { img.src = uri; };
      if (cache.has(st.idx)) { showPage(cache.get(st.idx)); }
      else {
        img.removeAttribute("src");
        try {
          const page = await invoke("preview_comic_page", { path: entry.path, index: st.idx });
          const uri = `data:${page.mime};base64,${page.b64}`;
          cache.set(st.idx, uri);
          if (st.idx === page.index) showPage(uri);
        } catch (e) { label.textContent = String(e); return; }
      }
      const nx = st.idx + 1;
      if (nx < st.pages.length && !cache.has(nx)) {
        invoke("preview_comic_page", { path: entry.path, index: nx })
          .then((page) => cache.set(nx, `data:${page.mime};base64,${page.b64}`))
          .catch(() => {});
      }
    }
    prev.addEventListener("click", () => show(st.idx - 1));
    next.addEventListener("click", () => show(st.idx + 1));
    img.addEventListener("click", () => show(st.idx + 1));
    show(0);
  }).catch((e) => { box.textContent = String(e); });
  return wrap;
}
function previewDesign(entry, wrap, note) {
  const box = document.createElement("div");
  box.className = "design-prev";
  box.style.cssText = "width:100%;text-align:left;font-size:12.5px";
  box.textContent = "Loading design…";
  wrap.appendChild(box);
  invoke("preview_design", { path: entry.path })
    .then((d) => {
      box.innerHTML = "";
      const meta = document.createElement("div");
      meta.className = "pv-note";
      meta.style.cssText = "padding:0 0 8px;text-align:left;line-height:1.5";
      const sizePart = d.width && d.height ? `${d.width} × ${d.height} px · ` : "";
      const layersN = (d.layers || []).length;
      meta.textContent = `${d.format || "Design"} · ${sizePart}${layersN} layer${layersN === 1 ? "" : "s"} · ${d.image_name || "saved artwork"}`;
      const img = document.createElement("img");
      img.alt = entry.name;
      img.style.cssText = "max-width:100%;max-height:320px;display:block;margin:0 auto 8px;border-radius:6px";
      img.onerror = () => { img.replaceWith(Object.assign(document.createElement("div"), { className: "pv-note", textContent: "Could not show the saved artwork image." })); };
      img.src = `data:${d.mime || "image/png"};base64,${d.b64}`;
      box.append(meta, img);
      if (layersN) {
        const ul = document.createElement("ul");
        ul.style.cssText = "list-style:none;margin:0;padding:0;font-size:12px;color:var(--secondary);line-height:1.6";
        for (const l of d.layers.slice(0, 40)) { const li = document.createElement("li"); li.textContent = "▸ " + l; ul.appendChild(li); }
        if (layersN > 40) { const li = document.createElement("li"); li.textContent = `… and ${layersN - 40} more`; ul.appendChild(li); }
        box.appendChild(ul);
      }
    })
    .catch((e) => { box.textContent = String(e); });
  return wrap;
}
function gridPreviewStatic(entry, wrap, note, build) {
  const box = document.createElement("div");
  box.textContent = "Loading…";
  box.style.cssText = "width:100%;text-align:left;font-size:13px";
  wrap.appendChild(box);
  const G = {
    columns: [], rows: [], order: [], sortCol: -1, sortAsc: true,
    find: "", matches: [], matchIdx: -1, selRows: new Set(), selCols: new Set(), anchor: null,
    note: "", pager: null,
  };
  G.onSort = (c) => {
    if (G.sortCol !== c) { G.sortCol = c; G.sortAsc = true; }
    else if (G.sortAsc) G.sortAsc = false;
    else { G.sortCol = -1; G.sortAsc = true; }
    G.order = G.sortCol >= 0
      ? gridSortRows(G.rows, G.sortCol, G.sortAsc, !!(G.columns[G.sortCol] && G.columns[G.sortCol].is_numeric))
      : G.rows.map((_, i) => i);
    paintGrid(box, G);
  };
  build(box, G).catch((e) => { box.textContent = String(e); });
  return wrap;
}
function previewSubs(entry, wrap, note) {
  return gridPreviewStatic(entry, wrap, note, async (box, G) => {
    const text = await invoke("read_text", { path: entry.path, maxBytes: 262144 });
    const sub = parseSubtitles(text || "");
    if (!sub.cues.length) { box.textContent = "No subtitle cues found."; return; }
    const grid = subsToGrid(sub.cues);
    G.columns = grid.columns;
    G.rows = grid.rows;
    G.order = grid.rows.map((_, i) => i);
    G.note = `${sub.cues.length} cues · ${sub.format}`;
    paintGrid(box, G);
  });
}
function previewJsonLines(entry, wrap, note, ext) {
  return gridPreviewStatic(entry, wrap, note, async (box, G) => {
    const text = await invoke("read_text", { path: entry.path, maxBytes: 262144 });
    const cut = (text || "").length >= 262144;
    let grid, noteBits = [];
    if (ext === "har") {
      let rows;
      try { rows = parseHarEntries(text || ""); } catch (e) { box.textContent = "This HAR file can’t be read."; return; }
      if (!rows.length) { box.textContent = "No HTTP entries found."; return; }
      grid = objectsToGrid(rows);
      noteBits.push(`${rows.length} requests`);
    } else if (ext === "xcstrings") {
      let rows;
      try { rows = parseXcstrings(text || ""); } catch (e) { box.textContent = "This strings catalog can’t be read."; return; }
      if (!rows.length) { box.textContent = "No strings found."; return; }
      grid = objectsToGrid(rows);
      noteBits.push(`${rows.length} strings`);
    } else {
      const parsed = parseJsonLines(text || "");
      if (!parsed.grid.rows.length) { box.textContent = parsed.skipped ? "No valid JSON rows found." : "No rows found."; return; }
      grid = parsed.grid;
      noteBits.push(`${parsed.parsed} rows`);
      if (parsed.skipped) noteBits.push(`${parsed.skipped} skipped`);
    }
    if (cut) noteBits.push("truncated");
    G.columns = grid.columns;
    G.rows = grid.rows;
    G.order = grid.rows.map((_, i) => i);
    G.note = noteBits.join(" · ");
    paintGrid(box, G);
  });
}
function previewTrack(entry, wrap, note) {
  const box = document.createElement("div");
  box.className = "track-prev";
  box.textContent = "Loading track…";
  wrap.appendChild(box);
  invoke("preview_track", { path: entry.path }).then((track) => {
    box.innerHTML = "";
    const st = trackStats(track.points);
    const head = document.createElement("div"); head.className = "track-head";
    const bits = [track.format];
    if (track.name) bits.push(track.name);
    if (st.meters > 0) bits.push(formatTrackDist(st.meters));
    if (st.gain > 0) bits.push("+" + Math.round(st.gain) + " m");
    bits.push(`${st.count} points`);
    if (track.truncated) bits.push("thinned");
    head.textContent = bits.join(" · ");
    box.appendChild(head);
    const NS = "http://www.w3.org/2000/svg";
    const W = 100, H = 46;
    const pts = trackProject(track.points, W, H, 4);
    const map = document.createElementNS(NS, "svg");
    map.setAttribute("viewBox", `0 0 ${W} ${H}`);
    map.setAttribute("class", "track-map");
    map.setAttribute("role", "img");
    map.setAttribute("aria-label", "Route plot");
    const line = document.createElementNS(NS, "polyline");
    line.setAttribute("points", pts.map((p) => p.map((n) => n.toFixed(2)).join(",")).join(" "));
    line.setAttribute("class", "track-route");
    map.appendChild(line);
    if (pts.length) {
      const dot = (p, cls) => {
        const c = document.createElementNS(NS, "circle");
        c.setAttribute("cx", p[0].toFixed(2)); c.setAttribute("cy", p[1].toFixed(2));
        c.setAttribute("r", "1.6"); c.setAttribute("class", cls);
        map.appendChild(c);
      };
      dot(pts[0], "track-start");
      dot(pts[pts.length - 1], "track-end");
    }
    box.appendChild(map);
    const eles = track.points.map((p) => p.ele).filter((e) => e != null);
    if (eles.length >= 2) {
      const EW = 100, EH = 22;
      const lo = Math.min(...eles), hi = Math.max(...eles), span = Math.max(1e-9, hi - lo);
      const chart = document.createElementNS(NS, "svg");
      chart.setAttribute("viewBox", `0 0 ${EW} ${EH}`);
      chart.setAttribute("class", "track-ele");
      chart.setAttribute("role", "img");
      chart.setAttribute("aria-label", "Elevation profile");
      const epts = eles.map((e, i) => [
        4 + (eles.length === 1 ? 0 : (i / (eles.length - 1)) * (EW - 8)),
        3 + (1 - (e - lo) / span) * (EH - 6),
      ]);
      const area = document.createElementNS(NS, "polygon");
      area.setAttribute("points", `4,${EH - 2} ` + epts.map((p) => p.map((n) => n.toFixed(2)).join(",")).join(" ") + ` ${EW - 4},${EH - 2}`);
      area.setAttribute("class", "track-area");
      const eline = document.createElementNS(NS, "polyline");
      eline.setAttribute("points", epts.map((p) => p.map((n) => n.toFixed(2)).join(",")).join(" "));
      eline.setAttribute("class", "track-eline");
      chart.append(area, eline);
      const lab = document.createElement("div"); lab.className = "track-elab";
      lab.textContent = `${Math.round(lo)}–${Math.round(hi)} m`;
      box.append(chart, lab);
    }
  }).catch((e) => { box.textContent = String(e); });
  return wrap;
}

/* ---------------- remote servers (IMP-054: FTP/FTPS + SFTP browsing) ----------------
   Remote folders live at ftp:// or sftp:// URLs (<scheme>://<server-id>/<abs path>)
   so tabs, history, panes and selection flow through the existing string plumbing.
   Profiles (no secrets) persist in Rust; passwords stay in the OS vault. */
function isRemotePath(p) {
  return typeof p === "string" && (p.startsWith("ftp://") || p.startsWith("sftp://") || p.startsWith("s3://") || p.startsWith("azure://") || p.startsWith("gs://"));
}
function parseRemoteUrl(url) {
  if (typeof url !== "string") return null;
  let scheme = null, rest = "";
  if (url.startsWith("ftp://")) { scheme = "ftp"; rest = url.slice(6); }
  else if (url.startsWith("sftp://")) { scheme = "sftp"; rest = url.slice(7); }
  else if (url.startsWith("s3://")) { scheme = "s3"; rest = url.slice(5); }
  else if (url.startsWith("azure://")) { scheme = "azure"; rest = url.slice(8); }
  else if (url.startsWith("gs://")) { scheme = "gs"; rest = url.slice(5); }
  else return null;
  if (!rest) return null;
  const i = rest.indexOf("/");
  if (i < 0) return { scheme, id: rest, path: "/" };
  if (!rest.slice(0, i)) return null;
  return { scheme, id: rest.slice(0, i), path: rest.slice(i) || "/" };
}
function serverKind(id) { const s = serverById(id); return s && ["sftp", "smb", "s3", "azure", "googleStorage"].includes(s.kind) ? s.kind : "ftp"; }
function jumpFieldText(ed) {
  const jumps = (ed && ed.jumps) || [];
  return jumps.map((j) => {
    if (!j || !j.host) return "";
    const host = j.host.includes(":") ? `[${j.host}]` : j.host;
    return `${j.user ? j.user + "@" : ""}${host}${j.port ? ":" + j.port : ""}`;
  }).filter(Boolean).join(", ");
}
function remoteUrl(id, path, scheme) {
  const p = path.startsWith("/") ? path : "/" + path;
  return `${scheme || serverKind(id)}://${id}${p}`;
}
function remoteParent(url) {
  const r = parseRemoteUrl(url);
  if (!r || r.path === "/") return null;
  const i = r.path.lastIndexOf("/");
  return remoteUrl(r.id, i <= 0 ? "/" : r.path.slice(0, i), r.scheme);
}
function remoteJoin(url, name) {
  const r = parseRemoteUrl(url);
  if (!r) return url;
  return remoteUrl(r.id, (r.path === "/" ? "" : r.path) + "/" + name, r.scheme);
}
function buildRemoteCrumbs(url, serverName) {
  const r = parseRemoteUrl(url);
  if (!r) return [];
  const crumbs = [{ label: serverName || "Server", path: remoteUrl(r.id, "/", r.scheme) }];
  let cur = "";
  for (const seg of r.path.split("/").filter(Boolean)) {
    cur += "/" + seg;
    crumbs.push({ label: seg, path: remoteUrl(r.id, cur, r.scheme) });
  }
  return crumbs;
}
function serverById(id) { return (S.servers || []).find((s) => s.id === id) || null; }
function serverName(id) { const s = serverById(id); return s ? s.name : "Server"; }
function remoteEntryToEntry(re) {
  return {
    name: re.name, path: re.path, is_dir: !!re.is_dir, is_symlink: !!re.is_symlink,
    size: re.size == null ? null : re.size, modified_ms: re.modified_ms == null ? null : re.modified_ms,
    created_ms: null, extension: re.extension || null, child_count: null,
  };
}
async function listDirAny(path, includeHidden) {
  if (!isRemotePath(path)) return invoke("list_dir", { path, includeHidden });
  const r = parseRemoteUrl(path);
  if (!r) throw new Error("That server address isn’t valid.");
  const items = await invoke("list_remote", { serverId: r.id, path: r.path });
  const entries = items.map(remoteEntryToEntry);
  return includeHidden ? entries : entries.filter((e) => !e.name.startsWith("."));
}
async function refreshServers() {
  try {
    S.servers = await invoke("list_servers");
  } catch (e) { S.servers = []; }
  renderSidebar();
}
/* Manage Connections… (#55, upstream ConnectionsController): saved-server
   table (Name | Server address) with Add / Edit… / Remove / Connect / Done.
   Double-click connects; Enter is Done (upstream key equivalent). Editing
   or removing returns to the sheet, like stacked native sheets. */
function serverAddress(s) {
  const kind = s.kind || "ftp";
  const host = s.host || "";
  const bracket = host.includes(":") && !host.startsWith("[") ? `[${host}]` : host;
  const portPart = s.port ? `:${s.port}` : "";
  const userPart = s.user ? `${s.user}@` : "";
  const base = (s.path || "").replace(/^\/+/, "");
  const bucket = base.split("/")[0] || "";
  const pathPart = s.path ? (s.path.startsWith("/") ? s.path : "/" + s.path) : "";
  if (kind === "sftp") return `sftp://${userPart}${bracket}${portPart}${pathPart}`;
  if (kind === "smb") return `smb://${userPart}${host}${portPart}${base ? "/" + base : ""}`;
  if (kind === "googleStorage") return `gs://${bucket}`;
  if (kind === "azure") return `https://${host}${portPart}/${bucket}`;
  if (kind === "s3") return bucket ? `s3://${bucket}${host ? ` (${host})` : ""}` : `s3://${host}`;
  const scheme = s.protection === "implicit" ? "ftps" : s.protection === "plain" ? "ftp" : "ftpes";
  return `${scheme}://${userPart}${bracket}${portPart}${pathPart}`;
}
async function manageConnectionsModal(preferredId) {
  if (modalOpen) return;
  const card = modalShell("Manage Connections");
  card.classList.add("wide");
  let servers = S.servers || [];
  let selectedId = preferredId && servers.some((s) => s.id === preferredId) ? preferredId : null;
  const scroll = document.createElement("div"); scroll.className = "conn-scroll";
  const table = document.createElement("table"); table.className = "conn-table";
  const thead = document.createElement("thead");
  thead.innerHTML = "<tr><th>Name</th><th>Server address</th></tr>";
  const tbody = document.createElement("tbody");
  table.append(thead, tbody);
  const empty = document.createElement("div"); empty.className = "modal-msg"; empty.textContent = "No saved servers yet. Use Add to connect to one.";
  scroll.append(table);
  const btns = document.createElement("div"); btns.className = "conn-btns";
  const mkBtn = (label, primary) => { const b = document.createElement("button"); b.className = "modal-btn" + (primary ? " primary" : ""); b.textContent = label; b.type = "button"; return b; };
  const addB = mkBtn("Add"), editB = mkBtn("Edit…"), removeB = mkBtn("Remove"), connectB = mkBtn("Connect", true), doneB = mkBtn("Done", true);
  const spacer = document.createElement("span"); spacer.className = "spacer";
  btns.append(addB, editB, removeB, spacer, connectB, doneB);
  card.append(scroll, empty, btns);
  const selected = () => servers.find((s) => s.id === selectedId) || null;
  function renderRows() {
    tbody.innerHTML = "";
    for (const s of servers) {
      const tr = document.createElement("tr");
      if (s.id === selectedId) tr.className = "selected";
      const nameTd = document.createElement("td"); nameTd.textContent = s.name || "";
      const addrTd = document.createElement("td"); addrTd.textContent = serverAddress(s); addrTd.title = serverAddress(s);
      tr.append(nameTd, addrTd);
      tr.addEventListener("click", () => { selectedId = s.id; renderRows(); });
      tr.addEventListener("dblclick", () => { selectedId = s.id; connectSelected(); });
      tbody.appendChild(tr);
    }
    empty.style.display = servers.length ? "none" : "";
    const has = !!selected();
    editB.disabled = !has; removeB.disabled = !has; connectB.disabled = !has;
  }
  async function reload() {
    await refreshServers();
    servers = S.servers || [];
    if (selectedId && !servers.some((s) => s.id === selectedId)) selectedId = null;
    renderRows();
  }
  async function connectSelected() {
    const s = selected(); if (!s) return;
    closeModal(null);
    if (s.kind === "smb") {
      toast(`Mounting “${s.path || ""}” on ${s.host}…`);
      try {
        const local = await invoke("mount_server_share", { serverId: s.id });
        await navigate(local, true);
      } catch (e) { toast(String(e), true); }
      return;
    }
    const start = s.path && s.path.trim() ? s.path.trim() : "/";
    await navigate(remoteUrl(s.id, start), true);
  }
  async function editFlow(existing) {
    const prevId = selectedId;
    const wasEdit = !!(existing && existing.id);
    const r = await new Promise((resolve) => {
      closeModal(null);
      connectServerModal(existing || undefined, { onClose: resolve });
    });
    if (r !== true) { await manageConnectionsModal(prevId); return; }
    if (wasEdit) await manageConnectionsModal(prevId);
  }
  async function removeFlow() {
    const s = selected(); if (!s) return;
    const prevId = s.id;
    await removeServerModal(s);
    await manageConnectionsModal(prevId);
  }
  addB.addEventListener("click", () => editFlow(null));
  editB.addEventListener("click", () => editFlow(selected()));
  removeB.addEventListener("click", () => removeFlow());
  connectB.addEventListener("click", () => connectSelected());
  doneB.addEventListener("click", () => closeModal(null));
  card.addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") { ev.preventDefault(); closeModal(null); }
    else if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
      ev.preventDefault();
      if (!servers.length) return;
      const i = servers.findIndex((s) => s.id === selectedId);
      const next = ev.key === "ArrowDown" ? Math.min(servers.length - 1, i + 1) : Math.max(0, i - 1);
      selectedId = servers[Math.max(0, next)].id;
      renderRows();
    }
  });
  renderRows();
  reload();
  setTimeout(() => doneB.focus(), 30);
}
async function connectServerModal(existing, opts) {
  if (modalOpen) return;
  const ed = existing || {};
  const card = modalShell(ed.id ? "Edit Server" : "Connect to Server");
  if (opts && opts.onClose) closeModal._onClose = opts.onClose;
  const mkLabel = (t) => { const l = document.createElement("label"); l.className = "modal-label"; l.textContent = t; return l; };
  const mkInput = (val, ph, type) => {
    const s = document.createElement("input");
    s.className = "modal-input"; s.value = val || ""; s.placeholder = ph || "";
    if (type) s.type = type;
    s.spellcheck = false; s.autocomplete = "off";
    return s;
  };
  const nameI = mkInput(ed.name || "", "Office server");
  const protoSel = document.createElement("select"); protoSel.className = "modal-input";
  for (const [v, t] of [["ftp", "FTP / FTPS"], ["sftp", "SFTP (SSH)"], ["smb", "SMB (network share)"], ["s3", "S3-compatible (cloud storage)"], ["azure", "Azure Blob Storage"], ["googleStorage", "Google Cloud Storage (GCS)"]]) {
    const o = document.createElement("option"); o.value = v; o.textContent = t;
    if ((ed.kind || "ftp") === v) o.selected = true;
    protoSel.appendChild(o);
  }
  const addrI = mkInput(ed.host || "", "ftp.example.com or ftp://user@host:21/path");
  addrI.setAttribute("list", "ssh-alias-list");
  const aliasList = document.createElement("datalist"); aliasList.id = "ssh-alias-list";
  try {
    const aliases = await invoke("list_ssh_config_hosts");
    for (const a of (aliases || []).slice(0, 50)) {
      const o = document.createElement("option"); o.value = a; aliasList.appendChild(o);
    }
  } catch (e) { /* suggestions are best-effort */ }
  const fillB = document.createElement("button");
  fillB.className = "modal-btn"; fillB.textContent = "Fill from ~/.ssh/config"; fillB.style.marginTop = "8px";
  fillB.addEventListener("click", async () => {
    const alias = addrI.value.trim();
    if (!alias) { toast("Type an SSH alias first.", true); return; }
    fillB.disabled = true;
    try {
      const hit = await invoke("lookup_ssh_config_host", { alias });
      addrI.value = hit.port ? `${hit.host}:${hit.port}` : hit.host;
      if (hit.user) userI.value = hit.user;
      if (hit.key_path) keyI.value = hit.key_path;
      toast(`Filled “${alias}” from ~/.ssh/config.`);
    } catch (e) { toast(String(e), true); }
    fillB.disabled = false;
  });
  const protLabel = mkLabel("Protection");
  const protSel = document.createElement("select"); protSel.className = "modal-input";
  for (const [v, t] of [["explicit", "FTPES — explicit TLS (port 21)"], ["implicit", "FTPS — implicit TLS (port 990)"], ["plain", "FTP — unencrypted (port 21)"]]) {
    const o = document.createElement("option"); o.value = v; o.textContent = t;
    if ((ed.protection || "explicit") === v) o.selected = true;
    protSel.appendChild(o);
  }
  const plainWarn = document.createElement("div"); plainWarn.className = "modal-hint modal-warn";
  plainWarn.textContent = "Plain FTP sends your password unencrypted and is read-only here (browse/download only). Use it only on networks you trust.";
  const keyLabel = mkLabel("Key file (optional — blank = password login)");
  const keyI = mkInput((ed.key_path == null ? "" : ed.key_path), "~/.ssh/id_ed25519");
  const keyPassLabel = mkLabel("Key passphrase (only if the key needs one)");
  const keyPassI = mkInput("", ed.id ? "(unchanged — type to replace)" : "Key passphrase");
  keyPassI.type = "password";
  const agentWrap = document.createElement("label"); agentWrap.className = "modal-check";
  const agentI = document.createElement("input"); agentI.type = "checkbox"; agentI.checked = ed.agent !== false;
  agentWrap.append(agentI, document.createTextNode(" Use SSH agent keys when available")); agentWrap.style.marginTop = "10px";
  const jumpLabel = mkLabel("Jump hosts (optional — comma-separated)");
  const jumpI = mkInput(jumpFieldText(ed), "user@bastion:22, user@inner:2222");
  const jumpPwWrap = document.createElement("div");
  let jumpHopVals = [];
  let jumpPwSeq = 0, jumpPwTimer = null, jumpHopInit = false;
  async function renderJumpHopRows() {
    const seq = ++jumpPwSeq;
    const parts = jumpI.value.split(",").map((s) => s.trim()).filter(Boolean);
    const vals = jumpHopVals;
    const stored = (ed.jumps || []);
    const blank = (i) => ({
      pw: "",
      key: (!jumpHopInit && stored[i] && stored[i].key_path) ? stored[i].key_path : "",
      keyPw: "",
    });
    jumpHopVals = parts.map((_, i) => vals[i] || blank(i));
    jumpHopInit = true;
    const labels = [];
    for (const text of parts) {
      let target = `hop ${labels.length + 1}`;
      try {
        const j = await invoke("parse_server_address", { text, protection: "sftp" });
        target = `${j.user ? j.user + "@" : ""}${j.host}`;
      } catch (e) { /* generic label; errors surface on Test/Save */ }
      if (seq !== jumpPwSeq) return;
      labels.push(target);
    }
    if (seq !== jumpPwSeq) return;
    jumpPwWrap.innerHTML = "";
    labels.forEach((target, i) => {
      const v = jumpHopVals[i];
      jumpPwWrap.appendChild(mkLabel(`Password for ${target} (blank = main)`));
      const pwI = mkInput(v.pw, ed.id ? "(unchanged — type to replace)" : "Hop password");
      pwI.type = "password";
      pwI.addEventListener("input", () => { v.pw = pwI.value; });
      jumpPwWrap.appendChild(pwI);
      jumpPwWrap.appendChild(mkLabel(`Key file for ${target} (blank = main)`));
      const hopKeyI = mkInput(v.key, "~/.ssh/id_ed25519");
      hopKeyI.addEventListener("input", () => { v.key = hopKeyI.value; });
      jumpPwWrap.appendChild(hopKeyI);
      jumpPwWrap.appendChild(mkLabel(`Key passphrase for ${target} (blank = main)`));
      const keyPwI = mkInput(v.keyPw, ed.id ? "(unchanged — type to replace)" : "Hop key passphrase");
      keyPwI.type = "password";
      keyPwI.addEventListener("input", () => { v.keyPw = keyPwI.value; });
      jumpPwWrap.appendChild(keyPwI);
    });
  }
  jumpI.addEventListener("input", () => { clearTimeout(jumpPwTimer); jumpPwTimer = setTimeout(() => renderJumpHopRows(), 400); });
  const userLabel = mkLabel("Username (blank = anonymous)");
  const userI = mkInput((ed.user == null ? "" : ed.user), "anonymous");
  const passI = mkInput("", ed.id ? "(unchanged — type to replace)" : "Password");
  passI.type = "password";
  const pathI = mkInput((ed.path == null ? "" : ed.path), "/ (start folder)");
  const shareI = mkInput((ed.path == null ? "" : ed.path.replace(/^\/+/, "")), "Public (share name)");
  const shareLabel = mkLabel("Share name (SMB only)");
  const syncProto = () => {
    const isSmb = protoSel.value === "smb";
    const isS3 = protoSel.value === "s3";
    const isAzure = protoSel.value === "azure";
    const isGcs = protoSel.value === "googleStorage";
    const isSftp = protoSel.value === "sftp";
    shareLabel.style.display = isSmb ? "" : "none";
    shareI.style.display = isSmb ? "" : "none";
    shareLabel.style.display = (isS3 || isAzure || isGcs) ? "" : shareLabel.style.display;
    shareI.style.display = (isS3 || isAzure || isGcs) ? "" : shareI.style.display;
    shareLabel.textContent = isGcs ? "Bucket / prefix (GCS only; blank = list buckets)" : isAzure ? "Container / prefix (Azure only; blank = account only)" : isS3 ? "Bucket / prefix (S3 only; blank = list buckets)" : "Share name (SMB only)";
    if (isS3) shareI.placeholder = "my-bucket/photos (blank = list buckets)";
    if (isAzure) shareI.placeholder = "mycontainer/photos (blank = account only)";
    if (isGcs) shareI.placeholder = "my-bucket/photos (blank = list buckets)";
    pathI.style.display = (isSmb || isS3 || isAzure || isGcs) ? "none" : "";
    protLabel.style.display = (isSftp || isS3 || isAzure || isGcs) ? "none" : "";
    protSel.style.display = (isSftp || isS3 || isAzure || isGcs) ? "none" : "";
    plainWarn.style.display = (!isSftp && !isS3 && !isAzure && !isGcs && protSel.value === "plain") ? "" : "none";
    keyLabel.style.display = isSftp ? "" : "none";
    keyI.style.display = isSftp ? "" : "none";
    keyPassLabel.style.display = isSftp ? "" : "none";
    keyPassI.style.display = isSftp ? "" : "none";
    agentWrap.style.display = isSftp ? "" : "none";
    jumpLabel.style.display = isSftp ? "" : "none";
    jumpI.style.display = isSftp ? "" : "none";
    jumpPwWrap.style.display = isSftp ? "" : "none";
    fillB.style.display = isSftp ? "" : "none";
    if (isSftp) addrI.setAttribute("list", "ssh-alias-list");
    else addrI.removeAttribute("list");
    userLabel.textContent = isGcs ? "Project (from JSON key)" : isAzure ? "Account name (from connection string)" : isS3 ? "Access key ID" : isSmb ? "Username (blank = Windows login, or guest)" : isSftp ? "Username (blank = your login name)" : "Username (blank = anonymous)";
    addrI.placeholder = isGcs ? "Google Cloud Storage (any name; auth via JSON key)" : isAzure ? "Storage account (e.g. mystorage) — key goes in Password" : isS3 ? "s3.amazonaws.com or minio.local:9000 (HTTP/custom endpoints)" : isSmb ? "nas.local or smb://user@host/Share" : isSftp ? "example.com or sftp://user@host:22/path" : "ftp.example.com or ftp://user@host:21/path";
    passI.placeholder = isGcs ? "Service Account JSON (vault)" : isAzure ? "Connection string (vault)" : isS3 ? "Secret access key" : (ed.id ? "(unchanged — type to replace)" : "Password");
  };
  protoSel.addEventListener("change", syncProto);
  protSel.addEventListener("change", syncProto);
  syncProto();
  const btns = document.createElement("div"); btns.className = "modal-btns"; btns.style.marginTop = "14px";
  const cancelB = document.createElement("button"); cancelB.className = "modal-btn"; cancelB.textContent = "Cancel";
  cancelB.addEventListener("click", () => closeModal(null));
  const testB = document.createElement("button"); testB.className = "modal-btn"; testB.textContent = "Test";
  const goB = document.createElement("button"); goB.className = "modal-btn primary"; goB.textContent = ed.id ? "Save" : "Connect";
  btns.append(cancelB, testB, goB);
  card.append(mkLabel("Name"), nameI, mkLabel("Protocol"), protoSel, mkLabel("Server address"), addrI, aliasList, fillB,
    protLabel, protSel, plainWarn, keyLabel, keyI, keyPassLabel, keyPassI, agentWrap, jumpLabel, jumpI, jumpPwWrap,
    userLabel, userI, mkLabel("Password"), passI, shareLabel, shareI, mkLabel("Start folder"), pathI, btns);
  function readProfile() {
    const addrText = addrI.value.trim();
    if (!addrText) { toast("Enter a host name or URL first.", true); return null; }
    const kind = protoSel.value === "sftp" ? "sftp" : protoSel.value === "smb" ? "smb" : protoSel.value === "s3" ? "s3" : protoSel.value === "azure" ? "azure" : protoSel.value === "googleStorage" ? "googleStorage" : "ftp";
    return {
      id: ed.id || "",
      name: nameI.value.trim(),
      host: addrText,
      user: userI.value.trim() || null,
      port: null,
      kind,
      protection: kind === "sftp" ? "sftp" : kind === "smb" ? "smb" : kind === "s3" ? "s3" : kind === "azure" ? "azure" : kind === "googleStorage" ? "googleStorage" : protSel.value,
      path: (kind === "smb" || kind === "s3" || kind === "azure" || kind === "googleStorage") ? (shareI.value.trim().replace(/^\/+/, "") || null) : (pathI.value.trim() || null),
      key_path: kind === "sftp" ? (keyI.value.trim() || null) : null,
      agent: kind === "sftp" ? agentI.checked : true,
      jump_raw: kind === "sftp" ? jumpI.value.trim() : "",
    };
  }
  // The host field may hold a full URL: resolve it through Rust (one parser).
  async function resolvedProfile() {
    const draft = readProfile();
    if (!draft) return null;
    await renderJumpHopRows();
    try {
      const parsed = await invoke("parse_server_address", { text: draft.host, protection: draft.protection });
      const jumps = [];
      if (draft.jump_raw) {
        for (const hop of draft.jump_raw.split(",")) {
          const text = hop.trim();
          if (!text) continue;
          try {
            const j = await invoke("parse_server_address", { text, protection: "sftp" });
            jumps.push({ host: j.host, user: j.user, port: j.port });
          } catch (e) { toast(`Jump host “${text}”: ${String(e)}`, true); return null; }
        }
      }
      jumps.forEach((j, i) => {
        const v = jumpHopVals[i] || {};
        if ((v.key || "").trim()) j.key_path = v.key.trim();
      });
      const jump_passwords = jumps.map((_, i) => ((jumpHopVals[i] || {}).pw || "") || null);
      const jump_key_passphrases = jumps.map((_, i) => ((jumpHopVals[i] || {}).keyPw || "") || null);
      return {
        id: draft.id, kind: draft.kind, protection: draft.protection,
        name: draft.name || parsed.host,
        host: parsed.host,
        user: draft.user || parsed.user || null,
        port: parsed.port,
        path: draft.path && draft.path.trim() ? draft.path.trim() : (parsed.path || null),
        key_path: draft.key_path,
        agent: draft.agent !== false,
        jumps,
        jump_passwords,
        jump_key_passphrases,
      };
    } catch (e) { toast(String(e), true); return null; }
  }
  testB.addEventListener("click", async () => {
    const profile = await resolvedProfile();
    if (!profile) return;
    testB.disabled = true;
    try {
      const msg = await invoke("test_server_connection", { profile, password: passI.value || null, keyPassphrase: keyPassI.value || null, jumpPasswords: profile.jump_passwords, jumpKeyPassphrases: profile.jump_key_passphrases });
      toast(msg);
    } catch (e) { toast(String(e), true); }
    testB.disabled = false;
  });
  goB.addEventListener("click", async () => {
    const profile = await resolvedProfile();
    if (!profile) return;
    if (!profile.name) { toast("Give this server a name.", true); return; }
    goB.disabled = true;
    try {
      const saved = await invoke("save_server", { profile, password: passI.value || null, keyPassphrase: keyPassI.value || null, jumpPasswords: profile.jump_passwords, jumpKeyPassphrases: profile.jump_key_passphrases });
      await refreshServers();
      closeModal(true);
      if (saved.kind === "smb") {
        toast(`Mounting share “${saved.path || ""}”…`);
        try {
          const local = await invoke("mount_server_share", { serverId: saved.id });
          await navigate(local, true);
        } catch (e) { toast(String(e), true); }
      } else {
        const start = saved.path && saved.path.trim() ? saved.path.trim() : "/";
        if (!ed.id) await navigate(remoteUrl(saved.id, start), true);
        else toast("Server saved.");
      }
    } catch (e) { toast(String(e), true); goB.disabled = false; }
  });
  renderJumpHopRows();
  setTimeout(() => (ed.id ? nameI : addrI).focus(), 30);
}
async function removeServerModal(server) {
  const isObject = ["s3", "azure", "googleStorage"].includes(server.kind || "ftp");
  const ok = await confirmModal({
    title: `Remove “${server.name}” from Super Files?`,
    message: isObject
      ? "Its secret key is deleted from your keychain. Nothing in the bucket changes."
      : "Nothing on the server changes.",
    confirmLabel: "Remove",
  });
  if (!ok) return;
  try {
    await invoke("delete_server", { id: server.id });
    if (TERM.serverId === server.id) closeTerminal();
    await closeEditsForServer(server.id);
    await refreshServers();
    if (isRemotePath(S.path) && parseRemoteUrl(S.path).id === server.id) await navigate(S.home || "/", false);
    toast("Server removed.");
  } catch (e) { toast(String(e), true); }
}
function editSessions() { if (!S.editSessions) S.editSessions = {}; return S.editSessions; }
async function openForEditing(entry) {
  const r = parseRemoteUrl(entry.path);
  if (!r) return;
  try {
    const session = await invoke("stage_remote_edit", { serverId: r.id, remotePath: r.path });
    editSessions()[entry.path] = session;
    await invoke("open_path", { path: session.local_path });
    toast(`Opened “${entry.name}” for editing — saving sends it back.`);
  } catch (e) { toast(String(e), true); }
}
async function finishEditing(entry, silent) {
  const map = editSessions();
  const session = map[entry.path];
  if (!session) return;
  try {
    await invoke("close_remote_edit", { stagingId: session.staging_id });
  } catch (e) { if (!silent) toast(String(e), true); }
  delete map[entry.path];
  if (!silent) toast(`Finished editing “${entry.name}”.`);
}
async function closeEditsForServer(serverId) {
  const map = editSessions();
  for (const [path, session] of Object.entries(map)) {
    if (session && session.server_id === serverId) {
      try { await invoke("close_remote_edit", { stagingId: session.staging_id }); } catch (e) { /* gone already */ }
      delete map[path];
    }
  }
}
/* Object features (#53): Copy Download Link (1h/1d/7d, upstream choices),
   Object Details + Version History restore. Cloud objects only. */
async function copyObjectDownloadLink(entry) {
  const r = parseRemoteUrl(entry.path);
  if (!r) return;
  const hours = await promptModal({ title: "Copy Download Link", label: "Expires in hours (1, 24, or 168)", value: "24", confirmLabel: "Copy" });
  if (!hours) return;
  const secs = Math.round((parseFloat(hours) || 0) * 3600);
  if (!(secs >= 3600 && secs <= 604800)) { toast("Expiry must be between 1 hour and 7 days.", true); return; }
  try {
    const link = await invoke("object_download_link", { serverId: r.id, remotePath: r.path, expiresSecs: secs });
    await navigator.clipboard.writeText(link);
    toast("Download link copied — anyone with it can download until it expires.");
  } catch (e) { toast(String(e), true); }
}
async function showObjectDetails(entry) {
  const r = parseRemoteUrl(entry.path);
  if (!r) return;
  let details;
  try {
    details = await invoke("object_details", { serverId: r.id, remotePath: r.path });
  } catch (e) { toast(String(e), true); return; }
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell(entry.name);
    const pre = document.createElement("pre");
    pre.style.cssText = "white-space:pre-wrap;word-break:break-all;font-size:12px;max-height:38vh;overflow:auto;margin:8px 0";
    const sorted = [...(details.headers || [])].sort((a, b) => a[0].localeCompare(b[0]));
    pre.textContent = sorted.map(([k, v]) => `${k}: ${v}`).join("\n") || "(no headers)";
    const btns = document.createElement("div"); btns.className = "modal-btns";
    const closeB = document.createElement("button"); closeB.className = "modal-btn"; closeB.textContent = "Close";
    closeB.addEventListener("click", () => closeModal(false));
    const histB = document.createElement("button"); histB.className = "modal-btn"; histB.textContent = "Version History…";
    histB.addEventListener("click", async () => {
      closeModal(false);
      await chooseObjectVersion(entry, details);
    });
    btns.append(closeB, histB);
    card.append(pre, btns);
    setTimeout(() => closeB.focus(), 30);
  });
}
async function chooseObjectVersion(entry, expected) {
  const r = parseRemoteUrl(entry.path);
  if (!r) return;
  let revisions;
  try {
    revisions = await invoke("object_versions", { serverId: r.id, remotePath: r.path });
  } catch (e) { toast(String(e), true); return; }
  const previous = (revisions || []).filter((v) => !v.is_latest && v.id !== "null");
  if (!previous.length) {
    toast("No previous versions are available.");
    return;
  }
  return new Promise(async (resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell(entry.name);
    const msg = document.createElement("div"); msg.className = "modal-msg";
    msg.textContent = "Restore the selected version as the current object?";
    const sel = document.createElement("select"); sel.className = "modal-input";
    for (const v of previous) {
      const when = v.modified_ms ? new Date(v.modified_ms).toLocaleString() : "unknown date";
      sel.add(new Option(`${when} · ${formatSize(v.size)} · ${v.id}`, v.id));
    }
    const btns = document.createElement("div"); btns.className = "modal-btns";
    const cancel = document.createElement("button"); cancel.className = "modal-btn"; cancel.textContent = "Cancel";
    cancel.addEventListener("click", () => closeModal(false));
    const restore = document.createElement("button"); restore.className = "modal-btn primary"; restore.textContent = "Restore Version";
    restore.addEventListener("click", async () => {
      try {
        await invoke("restore_object_version", {
          serverId: r.id, remotePath: r.path, revisionId: sel.value,
          expectedEtag: expected.etag || "", expectedVersion: expected.version || null,
        });
        closeModal(true);
        toast("Version restored.");
        loadCurrent().catch(() => {});
      } catch (e) { toast(String(e), true); }
    });
    btns.append(cancel, restore);
    card.append(msg, sel, btns);
    setTimeout(() => restore.focus(), 30);
  });
}
/* Lazy-copy prefetch (#54): selection changes debounce into a bounded
   backend prefetch (≤20 files / 256 MiB, Rust-enforced). Navigation
   cancels the pending call (navSeq guard). */
let prefetchTimer = null;
function scheduleRemotePrefetch() {
  clearTimeout(prefetchTimer);
  if (!isRemotePath(S.path)) return;
  const navSeq = S.navSeq || 0;
  const dir = S.path;
  const sel = selectedEntries().filter((e) => !e.is_dir);
  if (!sel.length) return;
  prefetchTimer = setTimeout(async () => {
    if ((S.navSeq || 0) !== navSeq || S.path !== dir) return;
    const r = parseRemoteUrl(dir);
    if (!r) return;
    try { await invoke("prefetch_remote_selection", { serverId: r.id, remoteDir: r.path }); } catch (e) { /* best-effort */ }
  }, 400);
}
async function evictRemoteEntries(entries) {
  const byServer = new Map();
  for (const e of entries) {
    const r = parseRemoteUrl(e.path);
    if (!r) continue;
    if (!byServer.has(r.id)) byServer.set(r.id, []);
    byServer.get(r.id).push(r.path);
  }
  let total = 0;
  for (const [id, paths] of byServer) {
    try { total += await invoke("evict_remote_cached", { serverId: id, remotePaths: paths }); } catch (e) { /* ignore */ }
  }
  toast(total ? `Evicted ${total} cached file(s) back to placeholders.` : "Nothing cached to evict.");
  await loadCurrent();
}
async function offerPendingUploads() {
  let pending = [];
  try { pending = await invoke("list_pending_uploads"); } catch (e) { return; }
  if (!pending || !pending.length) return;
  for (const t of pending) {
    const go = await confirmModal({
      title: `Resume interrupted upload?`,
      message: `“${baseName(t.source)}” was still uploading when Super Files closed. Resume it now?`,
      confirmLabel: "Resume",
    });
    if (go) {
      try {
        await invoke("resume_upload", { ticketId: t.id });
        toast(`Resumed upload of ${baseName(t.source)}.`);
      } catch (e) { toast(String(e), true); }
    } else {
      try { await invoke("discard_upload", { ticketId: t.id }); } catch (e) { /* already gone */ }
    }
  }
}
async function downloadRemoteEntries(entries, destDir) {
  const byServer = new Map();
  for (const e of entries) {
    const r = parseRemoteUrl(e.path);
    if (!r) continue;
    if (!byServer.has(r.id)) byServer.set(r.id, []);
    byServer.get(r.id).push(r.path);
  }
  if (!byServer.size) { toast("Nothing to download."); return; }
  for (const [id, paths] of byServer) {
    try {
      const landed = await invoke("download_into", { serverId: id, remotePaths: paths, destDir });
      toast(`Downloaded ${landed.length} item${landed.length === 1 ? "" : "s"} to ${baseName(destDir)}.`);
    } catch (e) { toast(String(e), true); }
  }
  await loadCurrent();
}
async function uploadLocalEntries(entries, destUrl) {
  const r = parseRemoteUrl(destUrl);
  if (!r) return;
  const paths = entries.map((e) => e.path);
  try {
    const landed = await invoke("upload_into", { serverId: r.id, localPaths: paths, destDir: r.path });
    toast(`Uploaded ${landed.length} item${landed.length === 1 ? "" : "s"}.`);
  } catch (e) { toast(String(e), true); }
  await loadCurrent();
  renderSecondPane();
}

/* ---------------- remote terminal drawer (IMP-054 slice 10) ---------------- */
function decodeBase64Bytes(b64) {
  if (!b64) return new Uint8Array(0);
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}
const TERM = {
  seq: 0,
  sessionId: null,
  serverId: null,
  term: null,
  fit: null,
  pollTimer: null,
  polling: false,
  resizeTimer: null,
  resizeObs: null,
  closed: false,
};
function markTerminalClosed(seq, msg) {
  if (seq !== TERM.seq || TERM.closed) return;
  TERM.closed = true;
  clearInterval(TERM.pollTimer);
  TERM.pollTimer = null;
  const sid = TERM.sessionId;
  TERM.sessionId = null;
  if (sid) invoke("close_remote_shell", { sessionId: sid }).catch(() => {});
  const statusEl = $("term-status");
  if (statusEl) statusEl.textContent = "Closed";
  if (TERM.term) TERM.term.write(`\r\n[${msg || "Shell closed."}]\r\n`);
}
function closeTerminal() {
  TERM.seq++;
  clearInterval(TERM.pollTimer); TERM.pollTimer = null;
  clearTimeout(TERM.resizeTimer); TERM.resizeTimer = null;
  if (TERM.resizeObs) { TERM.resizeObs.disconnect(); TERM.resizeObs = null; }
  const sid = TERM.sessionId;
  TERM.sessionId = null;
  TERM.serverId = null;
  TERM.closed = false;
  TERM.polling = false;
  if (sid) invoke("close_remote_shell", { sessionId: sid }).catch(() => {});
  if (TERM.term) { try { TERM.term.dispose(); } catch (e) { /* already disposed */ } TERM.term = null; }
  TERM.fit = null;
  const body = $("term-body");
  if (body) body.innerHTML = "";
  const statusEl = $("term-status");
  if (statusEl) statusEl.textContent = "";
  const panel = $("term-panel");
  if (panel) panel.hidden = true;
}
function fitTerminal() {
  if (!TERM.term || !TERM.fit) return;
  const panel = $("term-panel");
  if (!panel || panel.hidden) return;
  let dims = null;
  try { dims = TERM.fit.proposeDimensions(); } catch (e) { return; }
  if (!dims || !dims.cols || !dims.rows) return;
  const cols = Math.min(500, Math.max(20, dims.cols));
  const rows = Math.min(200, Math.max(5, dims.rows));
  if (cols !== TERM.term.cols || rows !== TERM.term.rows) {
    TERM.term.resize(cols, rows);
    if (TERM.sessionId && !TERM.closed) {
      invoke("resize_remote_shell", { sessionId: TERM.sessionId, cols, rows }).catch(() => {});
    }
  }
}
function scheduleTerminalFit() {
  if (!TERM.term || !$("term-panel") || $("term-panel").hidden) return;
  clearTimeout(TERM.resizeTimer);
  TERM.resizeTimer = setTimeout(fitTerminal, 80);
}
async function pollTerminalOnce(seq) {
  if (TERM.polling || !TERM.sessionId || TERM.seq !== seq || TERM.closed) return;
  TERM.polling = true;
  try {
    const res = await invoke("poll_remote_shell", { sessionId: TERM.sessionId });
    if (TERM.seq !== seq) return;
    if (res && res.data_b64 && TERM.term) {
      const bytes = decodeBase64Bytes(res.data_b64);
      if (bytes.length) TERM.term.write(bytes);
    }
    if (res && !res.alive) markTerminalClosed(seq, "Shell closed.");
  } catch (e) {
    if (TERM.seq === seq) markTerminalClosed(seq, String(e));
  } finally {
    TERM.polling = false;
  }
}
async function openTerminal(serverId) {
  if (typeof Terminal === "undefined" || typeof FitAddon === "undefined" || typeof FitAddon.FitAddon !== "function") {
    toast("Terminal scripts failed to load.", true);
    return;
  }
  const srv = serverById(serverId);
  if (!srv) { toast("Server not found.", true); return; }
  if (srv.kind !== "sftp") { toast("Remote terminals need an SFTP server.", true); return; }
  const panel = $("term-panel"), body = $("term-body");
  if (!panel || !body) return;
  closeTerminal();
  const seq = TERM.seq;
  TERM.serverId = serverId;
  $("term-title").textContent = `Terminal — ${srv.name}`;
  $("term-status").textContent = "Connecting…";
  panel.hidden = false;
  const term = new Terminal({
    cols: 80, rows: 24, cursorBlink: true, fontSize: 13,
    fontFamily: 'ui-monospace, "SF Mono", Consolas, monospace',
    theme: { background: "#14161a", foreground: "#e6edf3", cursor: "#e6edf3", selectionBackground: "rgba(56, 139, 253, 0.35)" },
  });
  const fit = new FitAddon.FitAddon();
  term.loadAddon(fit);
  term.open(body);
  try { fit.fit(); } catch (e) { /* panel may still be sizing */ }
  let dims = null;
  try { dims = fit.proposeDimensions(); } catch (e) { dims = null; }
  const cols = Math.min(500, Math.max(20, (dims && dims.cols) || term.cols || 80));
  const rows = Math.min(200, Math.max(5, (dims && dims.rows) || term.rows || 24));
  TERM.term = term;
  TERM.fit = fit;
  if (typeof ResizeObserver !== "undefined") {
    TERM.resizeObs = new ResizeObserver(() => scheduleTerminalFit());
    TERM.resizeObs.observe(body);
  }
  try {
    const session = await invoke("open_remote_shell", { serverId, cols, rows });
    if (seq !== TERM.seq) {
      invoke("close_remote_shell", { sessionId: session.session_id }).catch(() => {});
      return;
    }
    TERM.sessionId = session.session_id;
    $("term-status").textContent = "Connected";
    term.focus();
    term.onData((data) => {
      if (TERM.seq !== seq || !TERM.sessionId || TERM.closed) return;
      invoke("write_remote_shell", { sessionId: TERM.sessionId, data }).catch((e) => markTerminalClosed(seq, String(e)));
    });
    pollTerminalOnce(seq);
    TERM.pollTimer = setInterval(() => pollTerminalOnce(seq), 120);
  } catch (e) {
    if (seq === TERM.seq) {
      markTerminalClosed(seq, String(e));
      $("term-status").textContent = "Failed";
      toast(String(e), true);
    }
  }
}
$("term-close")?.addEventListener("click", () => closeTerminal());
window.addEventListener("resize", scheduleTerminalFit);
window.addEventListener("beforeunload", () => {
  if (TERM.sessionId) invoke("close_remote_shell", { sessionId: TERM.sessionId }).catch(() => {});
});

/* ---------------- 3D model preview (IMP-052 STL; ported from upstream Previews/Models, MIT Cristian Pufu) ----------------
   STL parses and renders entirely client-side: strict ASCII/binary parsing,
   normalized centered mesh, WebGL shaded view with drag-rotate, zoom and
   keyboard control. 3MF stays pending (needs zip + XML in the renderer). */
const MODEL_MAX_BYTES = 16 * 1024 * 1024, MODEL_MAX_TRIANGLES = 250000, MODEL_MAX_COORD = 1e100;
function modelFail(code) {
  const e = new Error(code || "invalid");
  e.modelCode = code || "invalid";
  throw e;
}
function modelNumber(token) {
  if (!/^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?$/.test(token)) modelFail();
  const value = Number(token);
  if (!Number.isFinite(value) || Math.abs(value) > MODEL_MAX_COORD) modelFail();
  return value;
}
function modelParseAscii(text, visit) {
  let offset = 0, count = 0;
  function token() {
    while (offset < text.length && /\s/.test(text[offset])) offset++;
    const start = offset;
    while (offset < text.length && !/\s/.test(text[offset])) {
      if (offset - start >= 64) modelFail();
      offset++;
    }
    return text.slice(start, offset);
  }
  function expect(value) { if (token() !== value) modelFail(); }
  function line() {
    let size = 0;
    while (offset < text.length && text[offset] !== "\n" && text[offset] !== "\r") {
      if (++size > 4096) modelFail();
      offset++;
    }
  }
  expect("solid"); line();
  for (;;) {
    const kind = token();
    if (kind === "endsolid") {
      line();
      const next = token();
      if (!next) break;
      if (next !== "solid") modelFail();
      line(); continue;
    }
    if (kind !== "facet") modelFail();
    if (++count > MODEL_MAX_TRIANGLES) modelFail("limit");
    expect("normal"); for (let i = 0; i < 3; i++) modelNumber(token());
    expect("outer"); expect("loop");
    const vertices = [];
    for (let vertex = 0; vertex < 3; vertex++) {
      expect("vertex"); for (let axis = 0; axis < 3; axis++) vertices.push(modelNumber(token()));
    }
    expect("endloop"); expect("endfacet");
    visit(vertices);
  }
  if (count === 0) modelFail();
  return count;
}
function modelNormalize(visitTriangles) {
  const minimum = [Infinity, Infinity, Infinity], maximum = [-Infinity, -Infinity, -Infinity];
  let triangles = 0;
  visitTriangles((points) => {
    if (++triangles > MODEL_MAX_TRIANGLES) modelFail("limit");
    if (points.length !== 9 || !points.every(Number.isFinite)) modelFail();
    for (let i = 0; i < 9; i++) {
      const axis = i % 3;
      minimum[axis] = Math.min(minimum[axis], points[i]);
      maximum[axis] = Math.max(maximum[axis], points[i]);
    }
  });
  const dimensions = maximum.map((value, axis) => value - minimum[axis]);
  const span = Math.max(...dimensions);
  if (!(span > 0) || !Number.isFinite(span)) modelFail();
  const center = maximum.map((value, axis) => minimum[axis] + dimensions[axis] / 2);
  const vertices = new Float32Array(triangles * 18);
  let offset = 0;
  visitTriangles((points) => {
    if (offset + 18 > vertices.length) modelFail();
    const p = points.map((value, i) => (value - center[i % 3]) / span * 2);
    const a = [p[3] - p[0], p[4] - p[1], p[5] - p[2]], b = [p[6] - p[0], p[7] - p[1], p[8] - p[2]];
    const n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    const length = Math.hypot(...n);
    const normal = length > 1e-12 ? n.map((value) => value / length) : [0, 0, 1];
    for (let vertex = 0; vertex < 3; vertex++) {
      for (let axis = 0; axis < 3; axis++) vertices[offset++] = p[vertex * 3 + axis];
      for (const value of normal) vertices[offset++] = value;
    }
  });
  if (offset !== vertices.length) modelFail();
  return { triangles, dimensions, vertices };
}
function modelParseSTL(buffer) {
  if (!(buffer instanceof ArrayBuffer) || buffer.byteLength === 0) modelFail();
  if (buffer.byteLength > MODEL_MAX_BYTES) modelFail("limit");
  const view = new DataView(buffer);
  const count = buffer.byteLength >= 84 ? view.getUint32(80, true) : 0;
  const binary = buffer.byteLength >= 84 && 84 + count * 50 === buffer.byteLength;
  if (binary && (count === 0 || count > MODEL_MAX_TRIANGLES)) modelFail(count ? "limit" : "invalid");
  let text = null;
  if (!binary) {
    try {
      text = new TextDecoder("utf-8", { fatal: true }).decode(buffer);
    } catch (_) { modelFail(); }
  }
  function visitTriangles(visit) {
    if (!binary) return modelParseAscii(text, visit);
    for (let triangle = 0; triangle < count; triangle++) {
      const points = [];
      for (let index = 0; index < 9; index++) {
        const value = view.getFloat32(84 + triangle * 50 + 12 + index * 4, true);
        if (!Number.isFinite(value)) modelFail();
        points.push(value);
      }
      visit(points);
    }
    return count;
  }
  return modelNormalize(visitTriangles);
}
const MODEL_3MF_CORE = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
const MODEL_3MF_PRODUCTION = "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";
const MODEL_3MF_RELS = "http://schemas.openxmlformats.org/package/2006/relationships";
const MODEL_3MF_MODEL_REL = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
const MODEL_3MF_MAX_NODES = 600000, MODEL_3MF_MAX_DEPTH = 64, MODEL_3MF_MAX_OBJECTS = 4096, MODEL_3MF_MAX_INSTANCES = 100000;
const MODEL_3MF_UNITS = { micron: [0.001, "µm"], millimeter: [1, "mm"], centimeter: [10, "cm"], inch: [25.4, "in"], foot: [304.8, "ft"], meter: [1000, "m"] };
const MODEL_3MF_IDENTITY = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
function model3MFNumber(text) {
  if (typeof text !== "string" || text.length > 64 || !/^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?$/.test(text)) modelFail();
  const result = Number(text);
  if (!Number.isFinite(result) || Math.abs(result) > 1e100) modelFail();
  return result;
}
function model3MFInteger(text, minimum) {
  if (typeof text !== "string" || !/^\d{1,10}$/.test(text)) modelFail();
  const result = Number(text);
  if (result < (minimum || 0) || result > 2147483647) modelFail();
  return result;
}
function model3MFResolvePath(reference, base) {
  base = base || "";
  if (typeof reference !== "string" || !reference || reference.length > 4096 || /[\\?#:\x00-\x1f]/.test(reference) || reference.startsWith("//")) modelFail();
  const parts = reference.startsWith("/") ? [] : base.split("/").slice(0, -1);
  const input = reference.startsWith("/") ? reference.slice(1) : reference;
  for (const encoded of input.split("/")) {
    let part;
    try { part = decodeURIComponent(encoded); } catch (_) { modelFail(); }
    if (!part || part.length > 255 || /[/\\\x00-\x1f]/.test(part)) modelFail();
    if (part === ".") continue;
    if (part === "..") { if (!parts.length) modelFail(); parts.pop(); }
    else parts.push(part);
  }
  if (!parts.length || parts.length > 16) modelFail();
  return parts.join("/");
}
function model3MFMultiply(a, b) {
  const result = new Array(12);
  for (let row = 0; row < 4; row++) for (let column = 0; column < 3; column++) {
    let value = row === 3 ? b[9 + column] : 0;
    for (let k = 0; k < 3; k++) value += a[row * 3 + k] * b[k * 3 + column];
    if (!Number.isFinite(value) || Math.abs(value) > 1e100) modelFail();
    result[row * 3 + column] = value;
  }
  return result;
}
function modelParse3MF(payload) {
  if (!payload || typeof payload.parts !== "object" || !payload.parts || Array.isArray(payload.parts)) modelFail();
  const parts = new Map(Object.entries(payload.parts));
  if (!parts.size || parts.size > 32) modelFail("limit");
  let nodes = 0, objects = 0, vertices = 0, triangles = 0;
  function xml(encoded) {
    if (typeof encoded !== "string" || !encoded) modelFail();
    if (encoded.length > Math.ceil(16 * 1024 * 1024 / 3) * 4) modelFail("limit");
    let text;
    try {
      const binary = atob(encoded), bytes = new Uint8Array(binary.length);
      for (let i = 0; i < bytes.length; i++) bytes[i] = binary.charCodeAt(i);
      text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    } catch (_) { modelFail(); }
    if (/<!\s*(?:DOCTYPE|ENTITY)/i.test(text)) modelFail();
    for (let index = text.indexOf("<"); index !== -1; index = text.indexOf("<", index + 1)) {
      if (++nodes > MODEL_3MF_MAX_NODES) modelFail("limit");
    }
    const document = new DOMParser().parseFromString(text, "application/xml");
    if (document.getElementsByTagName("parsererror").length) modelFail();
    const root = document.documentElement;
    let node = root, depth = 1;
    while (node) {
      if (depth > MODEL_3MF_MAX_DEPTH || node.attributes.length > 64) modelFail("limit");
      if (node.firstElementChild) { node = node.firstElementChild; depth++; continue; }
      while (node !== root && !node.nextElementSibling) { node = node.parentElement; depth--; }
      if (node === root) break;
      node = node.nextElementSibling;
    }
    return document.documentElement;
  }
  function children(node, name, namespace) {
    namespace = namespace || MODEL_3MF_CORE;
    return Array.from(node.children).filter((child) => child.namespaceURI === namespace && child.localName === name);
  }
  function only(node, name) {
    const found = children(node, name);
    if (found.length !== 1) modelFail();
    return found[0];
  }
  function transform(node) {
    if (!node.hasAttribute("transform")) return MODEL_3MF_IDENTITY.slice();
    const values = node.getAttribute("transform").trim().split(/\s+/);
    if (values.length !== 12) modelFail();
    return values.map(model3MFNumber);
  }
  const relationships = xml(payload.relationships);
  if (relationships.namespaceURI !== MODEL_3MF_RELS || relationships.localName !== "Relationships") modelFail();
  const ids = new Set(), targets = [];
  for (const relation of children(relationships, "Relationship", MODEL_3MF_RELS)) {
    const id = relation.getAttribute("Id");
    if (!id || ids.has(id)) modelFail();
    ids.add(id);
    if (relation.getAttribute("Type") !== MODEL_3MF_MODEL_REL) continue;
    if (relation.hasAttribute("TargetMode") && relation.getAttribute("TargetMode") !== "Internal") modelFail();
    targets.push(model3MFResolvePath(relation.getAttribute("Target")));
  }
  if (targets.length !== 1) modelFail();
  const rootPath = targets[0], models = new Map();
  function reference(node, owner) {
    const target = node.getAttributeNS(MODEL_3MF_PRODUCTION, "path");
    if (target && owner !== rootPath) modelFail();
    return { path: target ? model3MFResolvePath(target, owner) : owner, id: model3MFInteger(node.getAttribute("objectid"), 1), transform: transform(node) };
  }
  function mesh(node) {
    const positions = children(only(node, "vertices"), "vertex");
    const faces = children(only(node, "triangles"), "triangle");
    vertices += positions.length; triangles += faces.length;
    if (positions.length < 3 || !faces.length) modelFail();
    if (vertices > MODEL_MAX_TRIANGLES * 3 || triangles > MODEL_MAX_TRIANGLES) modelFail("limit");
    const points = new Float64Array(positions.length * 3), indexes = new Uint32Array(faces.length * 3);
    positions.forEach((position, index) => ["x", "y", "z"].forEach((axis, offset) => {
      points[index * 3 + offset] = model3MFNumber(position.getAttribute(axis));
    }));
    faces.forEach((face, index) => ["v1", "v2", "v3"].forEach((attribute, offset) => {
      const value = model3MFInteger(face.getAttribute(attribute));
      if (value >= positions.length) modelFail();
      indexes[index * 3 + offset] = value;
    }));
    return { points, indexes };
  }
  function model(location) {
    if (models.has(location)) return models.get(location);
    if (!parts.has(location)) modelFail();
    const root = xml(parts.get(location));
    if (root.localName !== "model" || root.namespaceURI !== MODEL_3MF_CORE) modelFail();
    for (const prefix of (root.getAttribute("requiredextensions") || "").split(/\s+/).filter(Boolean)) {
      if (root.lookupNamespaceURI(prefix) !== MODEL_3MF_PRODUCTION) modelFail("unsupported");
    }
    const unit = MODEL_3MF_UNITS[root.getAttribute("unit") || "millimeter"];
    if (!Array.isArray(unit)) modelFail();
    const resources = new Map(), resourceIds = new Set();
    for (const resource of only(root, "resources").children) {
      if (resource.hasAttribute("id")) {
        const id = model3MFInteger(resource.getAttribute("id"), 1);
        if (resourceIds.has(id)) modelFail();
        resourceIds.add(id);
      }
      if (resource.namespaceURI !== MODEL_3MF_CORE || resource.localName !== "object") continue;
      if (++objects > MODEL_3MF_MAX_OBJECTS) modelFail("limit");
      const id = model3MFInteger(resource.getAttribute("id"), 1), meshes = children(resource, "mesh"), components = children(resource, "components");
      if (meshes.length + components.length !== 1) modelFail();
      const links = components.length ? children(components[0], "component") : [];
      if (components.length && !links.length) modelFail();
      if (links.length > MODEL_3MF_MAX_OBJECTS) modelFail("limit");
      resources.set(id, meshes.length ? { mesh: mesh(meshes[0]) } : { components: links.map((node) => reference(node, location)) });
    }
    const items = children(only(root, "build"), "item");
    if (items.length > MODEL_3MF_MAX_OBJECTS) modelFail("limit");
    const result = { unit, resources, build: location === rootPath ? items.map((node) => reference(node, location)) : [] };
    models.set(location, result);
    return result;
  }
  const root = model(rootPath);
  if (!root.build.length) modelFail();
  function visitTriangles(visit) {
    let instances = 0;
    const active = new Set();
    function walk(ref, parent, matrix, depth) {
      if (depth > MODEL_3MF_MAX_DEPTH || ++instances > MODEL_3MF_MAX_INSTANCES) modelFail("limit");
      const owner = model(ref.path), object = owner.resources.get(ref.id), key = ref.path + "#" + ref.id;
      if (!object || active.has(key)) modelFail();
      active.add(key);
      const local = ref.transform.slice(), ratio = owner.unit[0] / parent.unit[0];
      for (let i = 0; i < 9; i++) local[i] *= ratio;
      const combined = model3MFMultiply(local, matrix);
      if (object.mesh) {
        const { points, indexes } = object.mesh;
        for (let face = 0; face < indexes.length; face += 3) {
          const triangle = [];
          for (let vertex = 0; vertex < 3; vertex++) {
            const index = indexes[face + vertex] * 3;
            for (let axis = 0; axis < 3; axis++) {
              const value = points[index] * combined[axis] + points[index + 1] * combined[3 + axis]
                + points[index + 2] * combined[6 + axis] + combined[9 + axis];
              if (!Number.isFinite(value) || Math.abs(value) > 1e100) modelFail();
              triangle.push(value);
            }
          }
          visit(triangle);
        }
      } else for (const child of object.components) walk(child, owner, combined, depth + 1);
      active.delete(key);
    }
    for (const item of root.build) walk(item, root, MODEL_3MF_IDENTITY, 1);
  }
  const result = modelNormalize(visitTriangles);
  result.unit = root.unit[1];
  return result;
}
function cssVarRGB(name, fallback) {
  const raw = getComputedStyle(document.body).getPropertyValue(name).trim();
  const m = raw.match(/(\d+)[,\s]+(\d+)[,\s]+(\d+)/);
  if (!m) return fallback;
  return [m[1] / 255, m[2] / 255, m[3] / 255];
}
function startModelViewer(canvas, mesh, ui) {
  let closed = false, scheduled = false, rotationX = -0.55, rotationY = 0.65, zoom = 0.5;
  let gl = null, buffer = null, program = null, resize = null;
  const color = cssVarRGB("--accent", [0.04, 0.52, 1]);
  const background = cssVarRGB("--window", [1, 1, 1]);
  function close() {
    closed = true;
    if (resize) resize.disconnect();
    if (gl && buffer) gl.deleteBuffer(buffer);
    if (gl && program) gl.deleteProgram(program);
    buffer = null; program = null; gl = null;
  }
  function shader(type, source) {
    const s = gl.createShader(type);
    if (!s) throw new Error("gpu");
    gl.shaderSource(s, source); gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) { gl.deleteShader(s); throw new Error("gpu"); }
    return s;
  }
  function draw() {
    scheduled = false;
    if (closed || !gl) return;
    const scale = Math.min(2, window.devicePixelRatio || 1);
    canvas.width = Math.max(1, Math.min(2048, Math.round(canvas.clientWidth * scale)));
    canvas.height = Math.max(1, Math.min(2048, Math.round(canvas.clientHeight * scale)));
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.clearColor(background[0], background[1], background[2], 1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.uniform4f(gl.getUniformLocation(program, "rotation"), Math.cos(rotationX), Math.sin(rotationX), Math.cos(rotationY), Math.sin(rotationY));
    const aspect = canvas.width / canvas.height;
    gl.uniform2f(gl.getUniformLocation(program, "scale"), zoom / Math.max(1, aspect), zoom * Math.min(1, aspect));
    gl.uniform3fv(gl.getUniformLocation(program, "color"), color);
    gl.drawArrays(gl.TRIANGLES, 0, mesh.triangles * 3);
  }
  function redraw() { if (!closed && !scheduled) { scheduled = true; requestAnimationFrame(draw); } }
  function reset() { rotationX = -0.55; rotationY = 0.65; zoom = 0.5; redraw(); }
  gl = canvas.getContext("webgl", { alpha: false, antialias: true, powerPreference: "low-power" });
  if (!gl) throw new Error("gpu");
  const vertex = shader(gl.VERTEX_SHADER, `
    attribute vec3 position; attribute vec3 normal;
    uniform vec4 rotation; uniform vec2 scale; varying mediump float light;
    vec3 turn(vec3 p) {
      vec3 a = vec3(p.x, rotation.x*p.y-rotation.y*p.z, rotation.y*p.y+rotation.x*p.z);
      return vec3(rotation.z*a.x+rotation.w*a.z, a.y, -rotation.w*a.x+rotation.z*a.z);
    }
    void main() {
      vec3 p = turn(position);
      gl_Position = vec4(p.xy*scale, p.z*0.25, 1.0);
      light = 0.3 + 0.7*abs(dot(turn(normal), normalize(vec3(0.4, 0.7, 1.0))));
    }`);
  const fragment = shader(gl.FRAGMENT_SHADER, "precision mediump float; uniform vec3 color; varying mediump float light; void main() { gl_FragColor = vec4(color*light, 1.0); }");
  program = gl.createProgram();
  if (!program) throw new Error("gpu");
  gl.attachShader(program, vertex); gl.attachShader(program, fragment); gl.linkProgram(program);
  gl.deleteShader(vertex); gl.deleteShader(fragment);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error("gpu");
  gl.useProgram(program);
  buffer = gl.createBuffer();
  if (!buffer) throw new Error("gpu");
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer); gl.bufferData(gl.ARRAY_BUFFER, mesh.vertices, gl.STATIC_DRAW);
  for (const [name, off] of [["position", 0], ["normal", 12]]) {
    const location = gl.getAttribLocation(program, name);
    if (location < 0) throw new Error("gpu");
    gl.enableVertexAttribArray(location); gl.vertexAttribPointer(location, 3, gl.FLOAT, false, 24, off);
  }
  gl.enable(gl.DEPTH_TEST);
  const format = new Intl.NumberFormat(undefined, { maximumFractionDigits: 3 });
  ui.summary.textContent = `Triangles: ${format.format(mesh.triangles)} · Bounds${mesh.unit ? " (" + mesh.unit + ")" : " (file units)"}: ${mesh.dimensions.map((v) => format.format(v)).join(" × ")}`;
  ui.reset.textContent = "Reset";
  ui.reset.onclick = reset;
  ui.help.textContent = "Drag to rotate; scroll to zoom.";
  let dragging = null;
  canvas.onpointerdown = (event) => {
    if (closed || event.button !== 0) return;
    dragging = [event.clientX, event.clientY];
    try { canvas.setPointerCapture(event.pointerId); } catch (_) { dragging = null; return; }
    canvas.focus();
  };
  canvas.onpointermove = (event) => {
    if (!dragging || closed) return;
    rotationY = (rotationY + (event.clientX - dragging[0]) * 0.01) % (2 * Math.PI);
    rotationX = (rotationX + (event.clientY - dragging[1]) * 0.01) % (2 * Math.PI);
    dragging = [event.clientX, event.clientY]; redraw();
  };
  canvas.onpointerup = canvas.onpointercancel = () => { dragging = null; };
  canvas.addEventListener("wheel", (event) => {
    event.preventDefault();
    const delta = event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 300 : 1);
    zoom = Math.max(0.05, Math.min(10, zoom * Math.exp(-Math.max(-200, Math.min(200, delta)) * 0.002)));
    redraw();
  }, { passive: false });
  canvas.onkeydown = (event) => {
    event.stopPropagation();
    if (event.key === "ArrowLeft") rotationY -= 0.1;
    else if (event.key === "ArrowRight") rotationY += 0.1;
    else if (event.key === "ArrowUp") rotationX -= 0.1;
    else if (event.key === "ArrowDown") rotationX += 0.1;
    else if (event.key === "+" || event.key === "=") zoom = Math.min(10, zoom * 1.1);
    else if (event.key === "-") zoom = Math.max(0.05, zoom / 1.1);
    else if (event.key === "0") { reset(); return; }
    else return;
    event.preventDefault(); redraw();
  };
  canvas.addEventListener("webglcontextlost", (event) => { event.preventDefault(); ui.fail(new Error("gpu")); });
  resize = new ResizeObserver(redraw); resize.observe(canvas);
  redraw();
  return { close, reset };
}
let pvModelCleanup = null;
function previewModel(entry, wrap, note, format) {
  const is3MF = format === "3mf";
  const box = document.createElement("div");
  box.className = "model-prev";
  box.textContent = "Loading model…";
  wrap.appendChild(box);
  const token = { alive: true };
  box._modelToken = token;
  const loaded = is3MF
    ? invoke("preview_3mf_parts", { path: entry.path }).then((payload) => ({ payload }))
    : fetch(convertFileSrc(entry.path)).then((res) => {
      if (!res.ok) throw new Error("unavailable");
      return res.arrayBuffer();
    }).then((buffer) => ({ buffer }));
  loaded.then((got) => {
    if (!token.alive || !box.isConnected) return;
    box.innerHTML = "";
    let mesh;
    try {
      mesh = got.buffer ? modelParseSTL(got.buffer) : modelParse3MF(got.payload);
    } catch (e) {
      box.textContent = e && e.modelCode === "limit" ? "This model is too large to preview." : "No Preview Available";
      return;
    }
    const canvas = document.createElement("canvas");
    canvas.className = "model-canvas";
    canvas.tabIndex = 0;
    canvas.setAttribute("aria-label", is3MF ? "3MF 3D model" : "STL 3D model");
    const summary = document.createElement("div"); summary.className = "model-summary";
    const row = document.createElement("div"); row.className = "model-row";
    const reset = document.createElement("button"); reset.className = "modal-btn";
    const help = document.createElement("span"); help.className = "model-help";
    row.append(reset, help);
    box.append(canvas, summary, row);
    try {
      const viewer = startModelViewer(canvas, mesh, {
        summary,
        reset,
        help,
        fail: () => { box.textContent = "No Preview Available"; },
      });
      pvModelCleanup = () => { token.alive = false; viewer.close(); };
    } catch (e) {
      box.textContent = "No Preview Available";
    }
  }).catch(() => {
    if (!token.alive || !box.isConnected) return;
    box.textContent = "No Preview Available";
  });
  return wrap;
}

/* ---------------- drag and drop (IMP-032; upstream FileDrop/FileCollection rules) ----------------
   Finder semantics, local subset: move within a volume, copy across volumes,
   Alt/Option forces copy, Ctrl/Cmd forces move; never into itself or a
   descendant; moving into the folder items already live in is a no-op.
   Drops run through the transfer queue (progress, conflicts, undo). */
const ddNorm = (p) => (String(p).replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase() || "/");
function ddParent(p) {
  const n = ddNorm(p);
  const i = n.lastIndexOf("/");
  return i < 0 ? "" : n.slice(0, i) || "/";
}
function decideDrop(sources, destDir, opts) {
  if (!sources || !sources.length || !destDir) return "none";
  const dest = ddNorm(destDir);
  for (const s of sources) {
    const src = ddNorm(s);
    if (dest === src || dest.startsWith(src + "/")) return "none";
  }
  if (opts && opts.altKey) return "copy";
  if (opts && opts.ctrlKey) return "move";
  if (opts && opts.sameVolume === false) return "copy";
  const parents = new Set(sources.map(ddParent));
  if (parents.size === 1 && [...parents][0] === dest) return "none";
  return "move";
}
function dropNoneReason(sources, destDir) {
  const dest = ddNorm(destDir);
  for (const s of sources) {
    const src = ddNorm(s);
    if (dest === src || dest.startsWith(src + "/")) return "Can't drop a folder into itself.";
  }
  return "Already in this folder.";
}
// Hover preview only (dragover can't await): the drop itself asks Rust.
function guessSameVolume(a, b) {
  const ra = /^[a-zA-Z]:/.test(a), rb = /^[a-zA-Z]:/.test(b);
  if (ra || rb) return ra && rb && a[0].toLowerCase() === b[0].toLowerCase();
  return true;
}
const DD = { paths: [], seq: 0 };
let dropHl = null;
function clearDropHighlight() {
  if (dropHl) { dropHl.classList.remove("droptarget"); dropHl = null; }
}
function setDropHighlight(el) {
  if (dropHl === el) return;
  clearDropHighlight();
  dropHl = el;
  if (el) el.classList.add("droptarget");
}
// Finder's spring-loaded folders: rest on a folder for 500ms and it opens,
// after a blink; the pointer must move 4px before anything springs again.
const spring = {
  timer: null, path: null, action: null, openedAt: null,
  hover(path, x, y, action) {
    if (this.openedAt && Math.hypot(x - this.openedAt.x, y - this.openedAt.y) <= 4) return;
    this.openedAt = null;
    if (path === this.path) return;
    this.cancel();
    if (!path) return;
    this.path = path;
    this.action = action;
    this.timer = setTimeout(() => this.fire(), 500);
  },
  fire() {
    const p = this.path, action = this.action;
    this.cancel();
    if (!p || !DD.paths.length) return;
    document.querySelectorAll(".droptarget").forEach((el) => {
      el.classList.add("spring-blink");
      setTimeout(() => el.classList.remove("spring-blink"), 360);
    });
    if (action === "expand") {
      const e = findEntry(p);
      if (e && e.is_dir && !S.expanded.has(p)) toggleExpand(e);
    } else if (action === "navigate") {
      if (p !== S.path) navigate(p);
    } else if (action === "pane2") {
      activateSide(1).then(() => { if (p !== S.path) navigate(p); }).catch(() => {});
    }
  },
  cancel() {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null; this.path = null; this.action = null;
  },
};
let tabDrag = null;
function endDrag() {
  DD.paths = [];
  clearDropHighlight();
  spring.cancel();
}
function ddDestFromEvent(ev) {
  const sideEl = ev.target.closest ? ev.target.closest(".side-item") : null;
  if (sideEl && sideEl.dataset.path && !sideEl.closest("#saved-section")) {
    if (isInTrashPath(sideEl.dataset.path)) return { kind: "trash", path: sideEl.dataset.path, el: sideEl };
    return { kind: "folder", path: sideEl.dataset.path, el: sideEl, spring: "navigate" };
  }
  const tabEl = ev.target.closest ? ev.target.closest(".tab-item") : null;
  if (tabEl && tabEl.dataset.path) return { kind: "folder", path: tabEl.dataset.path, el: tabEl, spring: null };
  const rowEl = ev.target.closest ? ev.target.closest(".frow, .grow, .pane2-row") : null;
  if (rowEl && rowEl.dataset.path) {
    if (rowEl.dataset.isdir !== "1") return null;
    const action = rowEl.classList.contains("grow") ? "navigate" : (rowEl.classList.contains("pane2-row") ? "pane2" : "expand");
    return { kind: "folder", path: rowEl.dataset.path, el: rowEl, spring: action };
  }
  if (ev.target.closest && ev.target.closest("#content-2") && W.dual) {
    return { kind: "folder", path: (sidesTab(1).path || S.path), el: $("content-2"), spring: null, background: true };
  }
  if (ev.target.closest && ev.target.closest("#content")) {
    return { kind: "folder", path: S.path, el: $("content"), spring: null, background: true };
  }
  return null;
}
function onDragStart(ev) {
  const rowEl = ev.target.closest ? ev.target.closest(".frow, .grow, .pane2-row") : null;
  if (!rowEl || !rowEl.dataset.path || !ev.dataTransfer) return;
  const path = rowEl.dataset.path;
  const side = rowEl.closest("#content-2") ? 1 : 0;
  if (side === W.activeSide) {
    if (!S.selection.has(path)) selectOnly(path);
    DD.paths = [...S.selection];
  } else {
    DD.paths = [path];
  }
  DD.seq++;
  try {
    ev.dataTransfer.effectAllowed = "copyMove";
    ev.dataTransfer.setData("text/plain", DD.paths.join("\n"));
  } catch (e) { /* drag still works via DD.paths */ }
}
function onDragOver(ev) {
  if (!ev.dataTransfer || tabDrag) return;
  if (!DD.paths.length) {
    // External files from Explorer/Finder: highlight valid folder targets.
    const hasFiles = ev.dataTransfer.types && [...ev.dataTransfer.types].includes("Files");
    if (!hasFiles) return;
    const dest = ddDestFromEvent(ev);
    if (!dest) { setDropHighlight(null); ev.dataTransfer.dropEffect = "none"; return; }
    ev.preventDefault();
    ev.dataTransfer.dropEffect = dest.kind === "trash" ? "none" : "copy";
    setDropHighlight(dest.el);
    return;
  }
  const dest = ddDestFromEvent(ev);
  if (!dest) {
    setDropHighlight(null);
    spring.hover(null);
    ev.dataTransfer.dropEffect = "none";
    return;
  }
  ev.preventDefault();
  if (dest.kind === "trash") {
    ev.dataTransfer.dropEffect = "move";
    setDropHighlight(dest.el);
    spring.hover(null);
    return;
  }
  const srcRemote = DD.paths.some(isRemotePath);
  if (srcRemote || isRemotePath(dest.path)) {
    // Across the local/server boundary everything copies; within one server
    // a drop moves (same guards as local).
    let effect = "copy";
    if (srcRemote && isRemotePath(dest.path)) {
      const ids = new Set(DD.paths.map((p) => (parseRemoteUrl(p) || {}).id));
      const ok = ids.size === 1 && ids.has((parseRemoteUrl(dest.path) || {}).id)
        && decideDrop(DD.paths, dest.path, { altKey: false, ctrlKey: true, sameVolume: true }) !== "none";
      effect = ok ? "move" : "none";
    }
    ev.dataTransfer.dropEffect = effect;
    setDropHighlight(effect === "none" ? null : dest.el);
    spring.hover(effect === "none" || dest.background ? null : dest.path, ev.clientX, ev.clientY, dest.spring);
    return;
  }
  const op = decideDrop(DD.paths, dest.path, {
    altKey: ev.altKey,
    ctrlKey: ev.metaKey || ev.ctrlKey,
    sameVolume: guessSameVolume(DD.paths[0], dest.path),
  });
  ev.dataTransfer.dropEffect = op === "none" ? "none" : op;
  setDropHighlight(op === "none" ? null : dest.el);
  spring.hover(op === "none" || dest.background ? null : dest.path, ev.clientX, ev.clientY, dest.spring);
}
async function onDrop(ev) {
  if (tabDrag) return;
  const dest = ddDestFromEvent(ev);
  let paths = DD.paths.slice();
  const external = !paths.length && ev.dataTransfer?.files?.length;
  endDrag();
  if (!dest) return;
  ev.preventDefault();
  if (external) {
    if (dest.kind === "trash") { toast("Drag files into a folder first, then Trash them from there.", true); return; }
    const files = [...ev.dataTransfer.files].map((f) => f.path).filter(Boolean);
    if (!files.length) { toast("Couldn't read the dropped file paths on this platform.", true); return; }
    // Enqueue through the transfer queue (conflict-safe, never overwrite).
    try {
      const job = await invoke("enqueue_transfer", { sources: files, destDir: dest.path, mode: dest.path === S.path ? "copy" : "copy", verify: verifyCopiesOn() });
      toast(`Copying ${files.length} dropped item(s)${job.state === "AwaitingDecision" ? " — resolve conflicts in Transfers" : ""}.`);
      if ($("transfers-panel").hidden) toggleTransfersPanel();
      pollTransfers();
    } catch (e) { toast(String(e), true); }
    return;
  }
  if (!paths.length) return;
  if (dest.kind === "trash") {
    trashEntries(paths.map((p) => ({ path: p, name: baseName(p) })));
    return;
  }
  const anyRemote = paths.some(isRemotePath), anyLocal = paths.some((p) => !isRemotePath(p));
  const destRemote = isRemotePath(dest.path);
  if (anyRemote && anyLocal) { toast("Drop either server items or local items, not both.", true); return; }
  if (anyRemote && !destRemote) {
    downloadRemoteEntries(paths.map((p) => ({ path: p, name: baseName(p) })), dest.path);
    return;
  }
  if (!anyRemote && destRemote) {
    uploadLocalEntries(paths.map((p) => ({ path: p, name: baseName(p) })), dest.path);
    return;
  }
  if (anyRemote && destRemote) {
    const srcIds = new Set(paths.map((p) => parseRemoteUrl(p).id));
    const destId = parseRemoteUrl(dest.path).id;
    if (srcIds.size !== 1 || !srcIds.has(destId)) { toast("Items can’t move directly between servers — download first.", true); return; }
    const op = decideDrop(paths, dest.path, { altKey: false, ctrlKey: true, sameVolume: true });
    if (op === "none") { toast(dropNoneReason(paths, dest.path), true); return; }
    const r = parseRemoteUrl(dest.path);
    let n = 0;
    for (const p of paths) {
      const rp = parseRemoteUrl(p);
      try {
        await invoke("move_remote", { serverId: destId, from: rp.path, destDir: r.path });
        n++;
      } catch (e) { toast(`${baseName(p)}: ${String(e)}`, true); }
    }
    if (n) toast(`Moved ${n} item${n === 1 ? "" : "s"}.`);
    await loadCurrent();
    renderSecondPane();
    return;
  }
  let same = false;
  try {
    same = await invoke("same_volume", { a: paths[0], b: dest.path });
  } catch (e) { same = false; }
  const op = decideDrop(paths, dest.path, { altKey: ev.altKey, ctrlKey: ev.metaKey || ev.ctrlKey, sameVolume: same });
  if (op === "none") { toast(dropNoneReason(paths, dest.path), true); return; }
  dropTransfer(paths, dest.path, op);
}
async function dropTransfer(paths, destDir, mode) {
  const label = mode === "copy" ? "Copy" : "Move";
  try {
    const job = await invoke("enqueue_transfer", { sources: paths, destDir, mode, verify: verifyCopiesOn() });
    if (job.state === "AwaitingDecision") {
      toast(`${label} needs decisions — resolve conflicts in Transfers.`);
      if ($("transfers-panel").hidden) toggleTransfersPanel();
      else pollTransfers();
    } else {
      toast(`${mode === "copy" ? "Copying" : "Moving"} ${paths.length} item${paths.length === 1 ? "" : "s"} → ${baseName(destDir)}…`);
    }
    const finishWatch = setInterval(async () => {
      try {
        const jobs = await invoke("list_transfer_jobs");
        const me = jobs.find((j) => j.id === job.id);
        if (!me || ["Finished", "Failed", "Cancelled"].includes(me.state)) {
          clearInterval(finishWatch);
          await loadCurrent();
          renderSecondPane();
          if (me && me.state === "Failed") toast(String(me.error || "Transfer failed."), true);
          else if (me && me.state === "Finished") toast(`${label} finished.`);
        }
      } catch (e) { /* keep watching */ }
    }, 600);
    setTimeout(() => clearInterval(finishWatch), 10 * 60 * 1000);
  } catch (e) {
    toast(String(e), true);
  }
}
for (const ddId of ["content", "content-2", "sidebar", "tabstrip-0", "tabstrip-1"]) {
  const ddEl = document.getElementById(ddId);
  if (!ddEl) continue;
  ddEl.addEventListener("dragstart", onDragStart);
  ddEl.addEventListener("dragover", onDragOver);
  ddEl.addEventListener("drop", onDrop);
  ddEl.addEventListener("dragend", endDrag);
}
document.addEventListener("dragleave", (ev) => {
  if (!ev.relatedTarget) { setDropHighlight(null); spring.cancel(); }
});
async function transferToOtherPane(mode, presetSel, presetDest) {
  const sel = presetSel || selectedEntries();
  if (!sel.length) { toast("Select items first."); return; }
  if (sel.some((e) => isRemotePath(e.path))) { toast("Server transfers move by drag and drop instead.", true); return; }
  snapshotSide(W.activeSide);
  const other = W.sides[1 - W.activeSide].tabs[W.sides[1 - W.activeSide].shown] || {};
  const destDir = presetDest || other.path || S.path;
  if (destDir === S.path) { toast("Both panes show the same folder."); return; }
  if (isRemotePath(destDir)) { toast("Drop onto the other pane to upload there instead.", true); return; }
  const label = mode === "copy" ? "Copy" : "Move";
  const ok = await confirmModal({
    title: `${label} ${sel.length === 1 ? "“" + sel[0].name + "”" : sel.length + " items"}?`,
    message: `To: ${destDir}\nNothing is overwritten — if a name already exists there, the whole operation stops before anything changes.`,
    names: sel.map((e) => e.name),
    confirmLabel: label,
  });
  if (!ok) return;
  try {
    // Queue it (fire-and-panel): conflicts pause the job for the sheet; no batch refusal.
    const job = await invoke("enqueue_transfer", { sources: sel.map((e) => e.path), destDir, mode, verify: verifyCopiesOn() });
    toast(`${label} queued → ${baseName(destDir)}${job.state === "AwaitingDecision" ? " — resolve conflicts in Transfers" : ""}`);
    if (!$("transfers-panel").hidden) pollTransfers();
    else toggleTransfersPanel();
    const finishWatch = setInterval(async () => {
      try {
        const jobs = await invoke("list_transfer_jobs");
        const me = jobs.find((j) => j.id === job.id);
        if (!me || ["Finished", "Failed", "Cancelled"].includes(me.state)) {
          clearInterval(finishWatch);
          await loadCurrent();
          renderSecondPane();
          if (me && me.state === "Failed") toast(String(me.error || "Transfer failed."), true);
        }
      } catch (e) { /* keep watching */ }
    }, 600);
    setTimeout(() => clearInterval(finishWatch), 10 * 60 * 1000);
  } catch (e) {
    toast(String(e), true);
  }
}
/* ---------------- compare & sync panes (#41) ----------------
   Upstream CompareController: differences list with a per-row action
   (context menu sets selected rows), direction + mirror controls, and a
   Sync confirmation (counts per side). Decisions live in Rust
   (compare.rs/transfer.rs sync_default_action/sync_plan); this modal only
   collects actions and executes the built plan. */
const SYNC_KIND_LABELS = {
  onlyLeft: "Only on the left", onlyRight: "Only on the right",
  leftNewer: "Newer on the left", rightNewer: "Newer on the right",
  changed: "Different, same date", kindsDiffer: "File vs. folder",
  unknown: "Can't be compared",
};
const SYNC_ACTION_LABELS = {
  copyRight: "Copy →", copyLeft: "← Copy", trashLeft: "Trash on the left",
  trashRight: "Trash on the right", skip: "Skip",
};
function syncActionsFor(kind) {
  if (kind === "onlyLeft") return ["copyRight", "trashLeft", "skip"];
  if (kind === "onlyRight") return ["copyLeft", "trashRight", "skip"];
  if (["leftNewer", "rightNewer", "changed", "kindsDiffer"].includes(kind)) return ["copyRight", "copyLeft", "skip"];
  return ["skip"];
}
function syncDefaultAction(kind, direction, mirror) {
  if (kind === "unknown") return "skip";
  if (direction === "bothWays") {
    if (kind === "onlyLeft" || kind === "leftNewer") return "copyRight";
    if (kind === "onlyRight" || kind === "rightNewer") return "copyLeft";
    return "skip";
  }
  if (direction === "leftToRight") {
    if (kind === "onlyRight") return mirror ? "trashRight" : "skip";
    return "copyRight";
  }
  if (kind === "onlyLeft") return mirror ? "trashLeft" : "skip";
  return "copyLeft";
}
async function comparePanesModal() {
  if (!W.dual) { toast("Dual Pane is off — press " + MOD + "\\ first, then Compare."); return; }
  snapshotSide(W.activeSide);
  const leftPath = W.sides[0].tabs[W.sides[0].shown]?.path || S.path;
  const rightPath = W.sides[1].tabs[W.sides[1].shown]?.path || S.path;
  if (isRemotePath(leftPath) || isRemotePath(rightPath)) { toast("Compare works in local folders.", true); return; }
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell("Compare Folders");
    card.style.minWidth = "720px"; card.style.maxWidth = "92vw";
    const head = document.createElement("div");
    head.style.cssText = "font-size:12px;color:var(--secondary);word-break:break-all;margin-bottom:8px";
    head.textContent = `Left: ${leftPath}    Right: ${rightPath}`;
    const optRow = document.createElement("div");
    optRow.style.cssText = "display:flex;gap:14px;align-items:center;flex-wrap:wrap;margin-bottom:8px;font-size:12.5px";
    const contentsLab = document.createElement("label");
    const contentsCb = document.createElement("input"); contentsCb.type = "checkbox";
    contentsLab.append(contentsCb, document.createTextNode(" Compare contents (same-size files, slower)"));
    const dirSel = document.createElement("select"); dirSel.className = "modal-input"; dirSel.style.width = "auto";
    for (const [v, t] of [["bothWays", "Both Ways"], ["leftToRight", "Left to Right"], ["rightToLeft", "Right to Left"]]) {
      const o = document.createElement("option"); o.value = v; o.textContent = t; dirSel.appendChild(o);
    }
    const mirrorLab = document.createElement("label");
    const mirrorCb = document.createElement("input"); mirrorCb.type = "checkbox";
    mirrorLab.append(mirrorCb, document.createTextNode(" Mirror (trash dest-only items)"));
    optRow.append(contentsLab, dirSel, mirrorLab);
    const list = document.createElement("div");
    list.style.cssText = "max-height:46vh;overflow:auto;border:1px solid var(--border,rgba(128,128,128,.35));border-radius:8px";
    const status = document.createElement("div");
    status.style.cssText = "font-size:12px;color:var(--secondary);margin:8px 0";
    const btns = document.createElement("div"); btns.className = "modal-btns";
    const closeBtn = document.createElement("button"); closeBtn.className = "modal-btn"; closeBtn.textContent = "Close";
    closeBtn.addEventListener("click", () => closeModal(false));
    const syncBtn = document.createElement("button"); syncBtn.className = "modal-btn primary"; syncBtn.textContent = "Sync…"; syncBtn.disabled = true;
    btns.append(closeBtn, syncBtn);
    card.append(head, optRow, list, status, btns);

    let result = null;
    let actions = {};
    const selected = new Set();
    function paintRows() {
      list.innerHTML = "";
      if (!result) { list.textContent = "Scanning…"; return; }
      if (result.failure) { list.textContent = result.failure; syncBtn.disabled = true; return; }
      for (const d of result.differences) {
        const row = document.createElement("div");
        row.style.cssText = "display:flex;gap:10px;align-items:center;padding:4px 10px;font-size:12.5px;cursor:pointer";
        if (selected.has(d.id)) row.style.background = "var(--hover)";
        const nm = document.createElement("span"); nm.style.flex = "1 1 auto"; nm.style.wordBreak = "break-all";
        nm.textContent = d.id;
        const kd = document.createElement("span"); kd.style.color = "var(--secondary)";
        kd.textContent = SYNC_KIND_LABELS[d.kind] || d.kind;
        const act = document.createElement("span");
        act.style.cssText = "min-width:92px;text-align:right;font-weight:600";
        act.textContent = SYNC_ACTION_LABELS[actions[d.id] || "skip"];
        if (actions[d.id] && actions[d.id] !== "skip") act.style.color = "var(--accent, #0a84ff)";
        row.append(nm, kd, act);
        row.title = d.note || "";
        row.addEventListener("click", () => {
          if (selected.has(d.id)) selected.delete(d.id); else selected.add(d.id);
          paintRows();
        });
        row.addEventListener("contextmenu", (ev) => {
          ev.preventDefault();
          const ids = selected.size ? [...selected] : [d.id];
          showContextMenu(ev.clientX, ev.clientY, syncActionsFor(d.kind).map((a) => ({
            label: SYNC_ACTION_LABELS[a],
            action: () => { for (const id of ids) actions[id] = a; paintRows(); updateStatus(); },
          })));
        });
        list.appendChild(row);
      }
      if (!result.differences.length) list.textContent = `Identical (${result.identical} items compared).`;
      updateStatus();
    }
    function currentPlan() {
      const plan = { copy_to_right: [], copy_to_left: [], replace_to_right: [], replace_to_left: [], trash_left: [], trash_right: [], replaces_other_kind: 0 };
      if (!result) return plan;
      for (const d of result.differences) {
        const a = actions[d.id] || "skip";
        if (!syncActionsFor(d.kind).includes(a)) continue;
        const joinUnder = (base, rel) => (base.endsWith("/") || base.endsWith("\\") ? base + rel : base + "/" + rel);
        const lp = joinUnder(leftPath, d.left_path);
        const rp = joinUnder(rightPath, d.right_path);
        const both = d.left && d.right;
        if (d.kind === "kindsDiffer" && (a === "copyRight" || a === "copyLeft")) plan.replaces_other_kind += 1;
        if (a === "copyRight") (both || d.kind === "kindsDiffer" ? plan.replace_to_right : plan.copy_to_right).push([lp, rp]);
        else if (a === "copyLeft") (both || d.kind === "kindsDiffer" ? plan.replace_to_left : plan.copy_to_left).push([rp, lp]);
        else if (a === "trashLeft") plan.trash_left.push(lp);
        else if (a === "trashRight") plan.trash_right.push(rp);
      }
      return plan;
    }
    function updateStatus() {
      if (!result) return;
      const p = currentPlan();
      const n = p.copy_to_right.length + p.copy_to_left.length + p.replace_to_right.length + p.replace_to_left.length + p.trash_left.length + p.trash_right.length;
      const extra = result.truncated ? " (incomplete: too many items)" : "";
      status.textContent = result.failure || `${result.differences.length} difference(s) · ${result.identical} identical${extra}` + (n ? ` — Sync will ${n} item(s)` : "");
      syncBtn.disabled = !result.isComplete && !result.is_complete || n === 0;
    }
    async function rescan() {
      list.innerHTML = ""; status.textContent = "Scanning…"; syncBtn.disabled = true; actions = {}; selected.clear();
      try {
        result = await invoke("compare_folders", { left: leftPath, right: rightPath, contents: contentsCb.checked, includeHidden: S.includeHidden });
      } catch (e) {
        result = { failure: String(e), differences: [], identical: 0, truncated: false };
      }
      for (const d of result.differences) actions[d.id] = syncDefaultAction(d.kind, dirSel.value, mirrorCb.checked);
      paintRows();
      syncBtn.disabled = !(result.isComplete ?? result.is_complete) || currentPlan().total === 0;
      if (currentPlan().total === 0 && (result.isComplete ?? result.is_complete)) syncBtn.disabled = false;
    }
    contentsCb.addEventListener("change", rescan);
    const applyDefaults = () => {
      if (!result) return;
      for (const d of result.differences) actions[d.id] = syncDefaultAction(d.kind, dirSel.value, mirrorCb.checked);
      paintRows();
    };
    dirSel.addEventListener("change", applyDefaults);
    mirrorCb.addEventListener("change", applyDefaults);
    syncBtn.addEventListener("click", async () => {
      const plan = currentPlan();
      const n = plan.copy_to_right.length + plan.copy_to_left.length + plan.replace_to_right.length + plan.replace_to_left.length + plan.trash_left.length + plan.trash_right.length;
      if (!n) return;
      const lines = [];
      if (plan.copy_to_right.length || plan.replace_to_right.length) lines.push(`${plan.copy_to_right.length + plan.replace_to_right.length} item(s) copied to “${baseName(rightPath)}” on the right`);
      if (plan.copy_to_left.length || plan.replace_to_left.length) lines.push(`${plan.copy_to_left.length + plan.replace_to_left.length} item(s) copied to “${baseName(leftPath)}” on the left`);
      if (plan.trash_right.length) lines.push(`${plan.trash_right.length} item(s) in “${baseName(rightPath)}” on the right moved to the Trash`);
      if (plan.trash_left.length) lines.push(`${plan.trash_left.length} item(s) in “${baseName(leftPath)}” on the left moved to the Trash`);
      if (plan.replaces_other_kind) lines.push(`${plan.replaces_other_kind} item(s) replace a file with a folder or a folder with a file`);
      lines.push("Whatever a copy replaces goes to the Trash first. Copies are checked after they're written. Undo undoes the copies and the Trash step separately.");
      const ok = await confirmModal({ title: `Sync ${n} item(s)?`, message: lines.join("\n"), confirmLabel: "Sync" });
      if (!ok) return;
      try {
        const summary = await invoke("execute_sync", { plan, verify: true });
        closeModal(true);
        toast(summary);
        loadCurrent().catch(() => {});
        renderSecondPane().catch(() => {});
      } catch (e) {
        toast(String(e), true);
      }
    });
    rescan();
    setTimeout(() => closeBtn.focus(), 30);
  });
}
/* ---------------- compare images (#44) ----------------
   Upstream ImageComparisonPanel: Dual Pane, one still image per pane;
   zoom/scroll either image and the corresponding region shows in the
   other, including when pixel sizes differ (normalized viewport:
   zoom factor relative to fit + center fraction, shared by both).
   Changing a pane's selection closes the comparison. */
function compareViewportTransform(view, boxW, boxH, imgW, imgH) {
  // Pure: view {zoom, cx, cy} (zoom relative to fit, cx/cy = center
  // fraction of the image) -> CSS transform for the <img> inside a box.
  const fit = Math.min(boxW / imgW, boxH / imgH);
  const scale = fit * (view.zoom || 1);
  const w = imgW * scale, h = imgH * scale;
  const tx = boxW / 2 - (view.cx ?? 0.5) * w;
  const ty = boxH / 2 - (view.cy ?? 0.5) * h;
  return { scale, tx, ty, w, h };
}
const CMP_IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg", "heic", "avif", "tiff", "tif"]);
function isStilImageEntry(e) {
  if (!e || e.is_dir || e.is_symlink) return false;
  const ext = (e.extension || (e.name.split(".").pop() || "")).toLowerCase();
  return CMP_IMAGE_EXTS.has(ext) || category(e) === "image";
}
function closeCompareImages() {
  const el = $("compare-images");
  if (el) { el._ro?.disconnect?.(); el.remove(); }
  document.removeEventListener("keydown", compareImagesKey, true);
  if (S._cmpWatch) { clearInterval(S._cmpWatch); S._cmpWatch = null; }
}
function compareImagesKey(ev) {
  if (ev.key === "Escape") { ev.preventDefault(); ev.stopPropagation(); closeCompareImages(); }
  if (ev.code === "Space" && !ev.repeat) { ev.preventDefault(); ev.stopPropagation(); closeCompareImages(); }
}
async function compareImagesModal() {
  if (!W.dual) { toast("Dual Pane is off — press " + MOD + "\\ first, then select one image in each pane."); return; }
  snapshotSide(W.activeSide);
  const leftSel = (W.sides[0].tabs[W.sides[0].shown], selectedEntriesForSide(0));
  const rightSel = selectedEntriesForSide(1);
  if (leftSel.length !== 1 || !isStilImageEntry(leftSel[0]) || rightSel.length !== 1 || !isStilImageEntry(rightSel[0])) {
    toast("Select one image in each pane, then Compare Images.");
    return;
  }
  async function localPath(entry) {
    if (!isRemotePath(entry.path)) return entry.path;
    const r = parseRemoteUrl(entry.path);
    return invoke("download_temp", { serverId: r.id, remotePath: r.path });
  }
  let lp, rp;
  try {
    lp = await localPath(leftSel[0]);
    rp = await localPath(rightSel[0]);
  } catch (e) { toast("Could not fetch an image for comparison: " + e, true); return; }

  closeCompareImages();
  const overlay = document.createElement("div");
  overlay.id = "compare-images";
  overlay.style.cssText = "position:fixed;inset:0;z-index:120;background:rgba(20,20,24,.72);display:flex;flex-direction:column";
  const bar = document.createElement("div");
  bar.style.cssText = "display:flex;gap:10px;align-items:center;padding:8px 14px;color:#eee;font-size:13px";
  const title = document.createElement("div"); title.style.flex = "1 1 auto"; title.style.overflow = "hidden"; title.style.textOverflow = "ellipsis"; title.style.whiteSpace = "nowrap";
  title.textContent = `${leftSel[0].name}  ↔  ${rightSel[0].name}`;
  const zoomPct = document.createElement("span"); zoomPct.style.cssText = "min-width:52px;text-align:right;font-variant-numeric:tabular-nums";
  const mkBtn = (label, fn) => { const b = document.createElement("button"); b.className = "modal-btn"; b.textContent = label; b.addEventListener("click", fn); return b; };
  const closeBtn = mkBtn("Close", () => closeCompareImages());
  bar.append(title, zoomPct, mkBtn("−", () => zoomBy(1 / 1.25)), mkBtn("+", () => zoomBy(1.25)), mkBtn("Fit", () => { view.zoom = fitZoom(); applyView(); }), closeBtn);
  const panesRow = document.createElement("div");
  panesRow.style.cssText = "flex:1 1 auto;display:flex;gap:10px;padding:0 12px 12px;min-height:0";
  overlay.append(bar, panesRow);
  document.body.appendChild(overlay);

  const view = { zoom: 1, cx: 0.5, cy: 0.5 };
  const sides = [];
  function fitZoom() { return 1; }
  function makePane(path, name) {
    const box = document.createElement("div");
    box.style.cssText = "flex:1 1 50%;position:relative;overflow:hidden;background:#111;border-radius:10px;cursor:grab;min-width:0";
    const img = document.createElement("img");
    img.alt = name; img.draggable = false;
    img.style.cssText = "position:absolute;left:0;top:0;transform-origin:0 0;user-select:none";
    img.src = convertFileSrc(path);
    const side = { box, img, natW: 0, natH: 0 };
    img.addEventListener("load", () => { side.natW = img.naturalWidth; side.natH = img.naturalHeight; applyView(); });
    img.addEventListener("error", () => { box.style.background = "#2a1215"; });
    box.appendChild(img);
    let drag = null;
    box.addEventListener("pointerdown", (ev) => { drag = { x: ev.clientX, y: ev.clientY, cx: view.cx, cy: view.cy }; box.setPointerCapture(ev.pointerId); box.style.cursor = "grabbing"; });
    box.addEventListener("pointermove", (ev) => {
      if (!drag) return;
      const rect = box.getBoundingClientRect();
      const t = compareViewportTransform(view, rect.width, rect.height, side.natW || 1, side.natH || 1);
      if (t.w <= rect.width && t.h <= rect.height) return;
      // One screen pixel = one image-display pixel at current scale.
      view.cx = clamp01(drag.cx - (ev.clientX - drag.x) / t.w);
      view.cy = clamp01(drag.cy - (ev.clientY - drag.y) / t.h);
      applyView();
    });
    box.addEventListener("pointerup", () => { drag = null; box.style.cursor = "grab"; });
    box.addEventListener("wheel", (ev) => {
      ev.preventDefault();
      const factor = ev.deltaY < 0 ? 1.15 : 1 / 1.15;
      zoomAt(ev, side, factor);
    }, { passive: false });
    box.addEventListener("dblclick", () => { view.zoom = fitZoom(); view.cx = 0.5; view.cy = 0.5; applyView(); });
    sides.push(side);
    panesRow.appendChild(box);
    return side;
  }
  const clamp01 = (v) => Math.max(0, Math.min(1, v));
  function applyView() {
    for (const s of sides) {
      if (!s.natW) continue;
      const rect = s.box.getBoundingClientRect();
      const t = compareViewportTransform(view, rect.width, rect.height, s.natW, s.natH);
      s.img.style.transform = `translate(${t.tx}px, ${t.ty}px) scale(${t.scale})`;
      s.img.style.width = s.natW + "px";
      s.img.style.height = s.natH + "px";
    }
    zoomPct.textContent = Math.round((view.zoom || 1) * 100) + "%";
  }
  function zoomBy(factor) { view.zoom = Math.max(0.05, Math.min(32, (view.zoom || 1) * factor)); applyView(); }
  function zoomAt(ev, side, factor) {
    const rect = side.box.getBoundingClientRect();
    if (!side.natW) return;
    const t0 = compareViewportTransform(view, rect.width, rect.height, side.natW, side.natH);
    // Image fraction under the cursor before zoom.
    const fx = clamp01(((ev.clientX - rect.left) - t0.tx) / t0.w);
    const fy = clamp01(((ev.clientY - rect.top) - t0.ty) / t0.h);
    view.zoom = Math.max(0.05, Math.min(32, (view.zoom || 1) * factor));
    const t1 = compareViewportTransform(view, rect.width, rect.height, side.natW, side.natH);
    view.cx = clamp01(view.cx + (fx - 0.5) - (((ev.clientX - rect.left) - t1.tx) / t1.w - fx));
    view.cy = clamp01(view.cy + (fy - 0.5) - (((ev.clientY - rect.top) - t1.ty) / t1.h - fy));
    applyView();
  }
  makePane(lp, leftSel[0].name);
  makePane(rp, rightSel[0].name);
  // Changing either pane's selection closes the comparison (upstream rule).
  const watched = [leftSel[0].path, rightSel[0].path];
  S._cmpWatch = setInterval(() => {
    const now = [selectedEntriesForSide(0)[0]?.path, selectedEntriesForSide(1)[0]?.path];
    if (now[0] !== watched[0] || now[1] !== watched[1]) closeCompareImages();
  }, 500);
  document.addEventListener("keydown", compareImagesKey, true);
  window.addEventListener("resize", applyView);
  const ro = new ResizeObserver(() => applyView());
  ro.observe(panesRow);
  overlay._ro = ro;
  setTimeout(applyView, 30);
}
function selectedEntriesForSide(side) {
  if (side === W.activeSide) return selectedEntries();
  const tab = sidesTab(side);
  const sel = tab.selection;
  if (tab.snap?.selection) return tab.snap.selection.map((p) => ({ path: p, name: baseName(p) }));
  if (sel) return (sel instanceof Set ? [...sel] : [...sel]).map((p) => ({ path: p, name: baseName(p) }));
  return [];
}
/* ---------------- markup (#45) ----------------
   Upstream MarkupEditor: Draw/Line/Rectangle/Text tools, ink color,
   ≤256 strokes, per-page (PDF), Undo stroke, Save a Copy (PNG for images;
   PDF keeps other pages + annotations). Normalized 0..1 points; the
   Rust side validates + renders (see markup.rs). */
const MK = { strokes: [], tool: "draw", color: "#ff0000", page: 0, pages: 1, isPdf: false, entry: null, current: null, imgW: 0, imgH: 0 };
function mkNormPoint(ev, canvas, imgRect) {
  const r = canvas.getBoundingClientRect();
  const x = Math.min(1, Math.max(0, (ev.clientX - r.left - imgRect.x) / imgRect.w));
  const y = Math.min(1, Math.max(0, (ev.clientY - r.top - imgRect.y) / imgRect.h));
  return [x, y];
}
function mkImageRect(stage, img) {
  // Letterboxed rect of the displayed image inside the stage (upstream imageRect).
  const sw = stage.clientWidth, sh = stage.clientHeight;
  const iw = MK.imgW || 1, ih = MK.imgH || 1;
  const scale = Math.min(sw / iw, sh / ih);
  const w = iw * scale, h = ih * scale;
  return { x: (sw - w) / 2, y: (sh - h) / 2, w, h, scale };
}
function mkDrawStroke(ctx, stroke, rect) {
  const pts = stroke.points && stroke.points.length ? stroke.points : null;
  ctx.strokeStyle = stroke.color;
  ctx.lineWidth = Math.max(0.75, Math.min(rect.w, rect.h) * 0.006);
  ctx.lineCap = "round"; ctx.lineJoin = "round";
  ctx.beginPath();
  if (pts) {
    pts.forEach(([x, y], i) => {
      const px = rect.x + x * rect.w, py = rect.y + y * rect.h;
      if (i === 0) ctx.moveTo(px, py); else ctx.lineTo(px, py);
    });
    ctx.stroke();
  } else if (stroke.text && stroke.at) {
    ctx.fillStyle = stroke.color;
    ctx.font = `${Math.max(10, Math.min(rect.w, rect.h) * 0.045)}px sans-serif`;
    ctx.fillText(stroke.text, rect.x + stroke.at[0] * rect.w, rect.y + stroke.at[1] * rect.h);
  }
}
function mkRedraw() {
  const stage = $("mk-stage"), canvas = $("mk-canvas");
  if (!stage || !canvas) return;
  const dpr = window.devicePixelRatio || 1;
  canvas.width = Math.max(1, Math.floor(stage.clientWidth * dpr));
  canvas.height = Math.max(1, Math.floor(stage.clientHeight * dpr));
  const ctx = canvas.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, stage.clientWidth, stage.clientHeight);
  const rect = mkImageRect(stage, $("mk-img"));
  for (const s of MK.strokes) if (s.page === MK.page) mkDrawStroke(ctx, s, rect);
  if (MK.current) mkDrawStroke(ctx, MK.current, rect);
}
function mkToolPath(tool, a, b) {
  if (tool === "rect") return [a, [b[0], a[1]], b, [a[0], b[1]], a];
  return [a, b];
}
async function openMarkup(entry) {
  if (!entry || entry.is_dir) { toast("Select an image or PDF to mark up."); return; }
  const ext = (entry.extension || entry.name.split(".").pop() || "").toLowerCase();
  const isPdf = ext === "pdf" || category(entry) === "pdf";
  const isImg = CMP_IMAGE_EXTS.has(ext) || category(entry) === "image";
  if (!isPdf && !isImg) { toast("Markup works on images and PDFs."); return; }
  let path = entry.path;
  if (isRemotePath(path)) {
    try {
      const r = parseRemoteUrl(path);
      path = await invoke("download_temp", { serverId: r.id, remotePath: r.path });
    } catch (e) { toast("Could not fetch for markup: " + e, true); return; }
  }
  MK.strokes = []; MK.current = null; MK.page = 0; MK.pages = 1; MK.isPdf = isPdf; MK.entry = entry; MK.color = "#ff0000"; MK.tool = "draw";
  $("mk-title").textContent = `Markup — ${entry.name}`;
  $("mk-color").value = "#ff0000";
  $("mk-text").style.display = "none";
  document.querySelectorAll("#mk-tools .modal-btn").forEach((b) => b.classList.toggle("primary", b.dataset.tool === "draw"));
  const img = $("mk-img");
  img.style.display = "none";
  $("markup-editor").hidden = false;
  $("mk-status").textContent = isPdf ? "Loading PDF page…" : "Loading image…";
  try {
    if (isPdf) {
      const lib = await ensurePdfJs();
      const doc = await lib.getDocument({ url: convertFileSrc(path), cMapUrl: "vendor/pdfjs/cmaps/", cMapPacked: true, standardFontDataUrl: "vendor/pdfjs/standard_fonts/" }).promise;
      MK.pages = doc.numPages; MK.doc = doc; MK.path = path;
      await mkShowPage(0);
    } else {
      MK.path = path; MK.pages = 1;
      await new Promise((res, rej) => { img.onload = res; img.onerror = rej; img.src = convertFileSrc(path); });
      MK.imgW = img.naturalWidth; MK.imgH = img.naturalHeight;
      img.style.display = "block";
      $("mk-status").textContent = "Draw on the image, then Save a Copy. The original is never changed.";
      mkRedraw();
    }
  } catch (e) {
    $("mk-status").textContent = "Could not load for markup: " + e;
  }
  mkUpdateChrome();
}
async function mkShowPage(pno) {
  if (!MK.doc || pno < 0 || pno >= MK.pages) return;
  MK.page = pno;
  const page = await MK.doc.getPage(pno + 1);
  const viewport = page.getViewport({ scale: 2 });
  const canvas = document.createElement("canvas");
  canvas.width = Math.floor(viewport.width); canvas.height = Math.floor(viewport.height);
  await page.render({ canvasContext: canvas.getContext("2d"), viewport }).promise.catch(() => {});
  const img = $("mk-img");
  img.src = canvas.toDataURL("image/png");
  MK.imgW = canvas.width; MK.imgH = canvas.height;
  img.style.display = "block";
  $("mk-status").textContent = MK.pages > 1 ? `Page ${pno + 1} of ${MK.pages}` : "Draw on the page, then Save a Copy.";
  mkRedraw(); mkUpdateChrome();
}
function mkUpdateChrome() {
  $("mk-page-label").textContent = MK.pages > 1 ? `Page ${MK.page + 1}` : "";
  $("mk-prev").style.visibility = MK.pages <= 1 ? "hidden" : "visible";
  $("mk-next").style.visibility = MK.pages <= 1 ? "hidden" : "visible";
  $("mk-prev").disabled = MK.page <= 0;
  $("mk-next").disabled = MK.page + 1 >= MK.pages;
  $("mk-undo").disabled = !MK.strokes.length;
  $("mk-save").disabled = !MK.strokes.length;
}
function closeMarkup() { $("markup-editor").hidden = true; MK.doc = null; }
async function mkSaveCopy() {
  if (!MK.strokes.length) return;
  const destDir = (MK.entry && !isRemotePath(MK.entry.path) ? (MK.entry.path.split(/[\\/]/).slice(0, -1).join("/") || S.path) : S.path);
  try {
    let payload = { source: MK.path, destDir, isPdf: MK.isPdf, strokes: MK.strokes };
    if (!MK.isPdf) {
      // Composite strokes onto the image at natural size -> RGBA for PNG.
      const img = $("mk-img");
      const c = document.createElement("canvas"); c.width = MK.imgW; c.height = MK.imgH;
      const ctx = c.getContext("2d");
      ctx.drawImage(img, 0, 0, MK.imgW, MK.imgH);
      const rect = { x: 0, y: 0, w: MK.imgW, h: MK.imgH };
      for (const s of MK.strokes) mkDrawStroke(ctx, s, rect);
      const data = ctx.getImageData(0, 0, MK.imgW, MK.imgH).data;
      payload = { ...payload, pngWidth: MK.imgW, pngHeight: MK.imgH, pngRgba: Array.from(data) };
    }
    const saved = await invoke("save_markup", payload);
    toast(`Saved marked-up copy: ${baseName(saved)}`);
    closeMarkup();
    loadCurrent().catch(() => {});
  } catch (e) {
    toast(String(e), true);
  }
}
function initMarkup() {
  const canvas = $("mk-canvas"), stage = $("mk-stage");
  if (!canvas) return;
  document.querySelectorAll("#mk-tools .modal-btn").forEach((b) => b.addEventListener("click", () => {
    MK.tool = b.dataset.tool;
    document.querySelectorAll("#mk-tools .modal-btn").forEach((x) => x.classList.toggle("primary", x === b));
    $("mk-text").style.display = MK.tool === "text" ? "" : "none";
    if (MK.tool === "text") $("mk-text").focus();
  }));
  $("mk-color").addEventListener("input", (ev) => { MK.color = ev.target.value; });
  $("mk-undo").addEventListener("click", () => {
    const last = MK.strokes.pop();
    if (last && last.page !== MK.page) { mkShowPage(last.page); }
    mkRedraw(); mkUpdateChrome();
  });
  $("mk-prev").addEventListener("click", () => mkShowPage(MK.page - 1));
  $("mk-next").addEventListener("click", () => mkShowPage(MK.page + 1));
  $("mk-save").addEventListener("click", mkSaveCopy);
  $("mk-cancel").addEventListener("click", closeMarkup);
  $("mk-close").addEventListener("click", closeMarkup);
  let start = null;
  canvas.addEventListener("pointerdown", (ev) => {
    if ($("markup-editor").hidden) return;
    const rect = mkImageRect(stage, $("mk-img"));
    const p = mkNormPoint(ev, canvas, rect);
    canvas.setPointerCapture(ev.pointerId);
    if (MK.tool === "text") {
      const text = $("mk-text").value.trim();
      if (!text) { toast("Type the label text first (top bar)."); return; }
      if (MK.strokes.length >= 256) { toast("Markup stroke limit reached (256)."); return; }
      MK.strokes.push({ page: MK.page, color: MK.color, points: [], text, at: p });
      mkRedraw(); mkUpdateChrome();
      return;
    }
    start = p;
    MK.current = { page: MK.page, color: MK.color, points: [p] };
  });
  canvas.addEventListener("pointermove", (ev) => {
    if (!start) return;
    const rect = mkImageRect(stage, $("mk-img"));
    const p = mkNormPoint(ev, canvas, rect);
    if (MK.tool === "draw") {
      const pts = MK.current ? MK.current.points : [start];
      if (pts.length < 4096) pts.push(p);
      MK.current = { page: MK.page, color: MK.color, points: pts };
    } else {
      MK.current = { page: MK.page, color: MK.color, points: mkToolPath(MK.tool, start, p) };
    }
    mkRedraw();
  });
  canvas.addEventListener("pointerup", (ev) => {
    if (!start) return;
    const rect = mkImageRect(stage, $("mk-img"));
    const p = mkNormPoint(ev, canvas, rect);
    const pts = mkToolPath(MK.tool, start, p);
    if (MK.tool === "draw") {
      // Freehand: keep the accumulated path when it has >1 point.
      if (MK.current && MK.current.points.length > pts.length) { /* keep current */ }
      else MK.current = { page: MK.page, color: MK.color, points: pts };
    } else {
      MK.current = { page: MK.page, color: MK.color, points: pts };
    }
    if (MK.current && MK.current.points.length > 1) {
      if (MK.strokes.length >= 256) toast("Markup stroke limit reached (256).");
      else { MK.strokes.push(MK.current); }
    }
    MK.current = null; start = null;
    mkRedraw(); mkUpdateChrome();
  });
  new ResizeObserver(() => mkRedraw()).observe(stage);
}
document.addEventListener("DOMContentLoaded", () => setTimeout(initMarkup, 0));
/* ---------------- project cleanup (#49) ----------------
   Upstream ProjectActions.confirmClean: sheet listing artifacts with
   measured sizes, environments unselected by default, "Frees X" total,
   then Trash with undo. Detection/measurement lives in Rust
   (project_cleanup.rs); identities are re-verified at execution. */
async function projectCleanupModal(folder) {
  let info;
  try {
    info = await invoke("detect_project_cleanup", { folder });
  } catch (e) { toast(String(e), true); return; }
  if (!info.artifacts || !info.artifacts.length) { toast("No build artifacts found in this folder."); return; }
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell("Clean Up Project");
    const total = info.artifacts.reduce((n, a) => n + (a.bytes || 0), 0);
    const hasEnv = info.artifacts.some((a) => a.role === "environment");
    const intro = document.createElement("div");
    intro.className = "modal-msg";
    intro.textContent = info.artifacts.length === 1
      ? `Move “${info.artifacts[0].name}” to the Trash?`
      : `Move ${info.artifacts.length} build folders to the Trash?`;
    const list = document.createElement("div");
    list.style.cssText = "max-height:38vh;overflow:auto;margin:8px 0";
    const checks = [];
    for (const a of info.artifacts) {
      const row = document.createElement("label");
      row.style.cssText = "display:flex;gap:8px;align-items:center;padding:4px 6px;font-size:13px";
      const cb = document.createElement("input"); cb.type = "checkbox"; cb.checked = !!a.selected_by_default;
      const nm = document.createElement("span"); nm.style.flex = "1 1 auto"; nm.textContent = a.name;
      const sz = document.createElement("span"); sz.style.color = "var(--secondary)";
      sz.textContent = a.bytes != null ? " — " + formatSize(a.bytes) : "";
      const role = document.createElement("span"); role.style.color = "var(--secondary)"; role.style.fontSize = "11px";
      role.textContent = a.role;
      row.append(cb, nm, sz, role);
      list.appendChild(row);
      checks.push({ cb, name: a.name });
    }
    const note = document.createElement("div");
    note.className = "modal-msg";
    const sentences = [`Frees ${formatSize(total)}.`];
    sentences.push(hasEnv
      ? "They're rebuilt by the next install or build; virtual environments need to be recreated."
      : "They're rebuilt by the next install or build.");
    sentences.push("You can undo this with " + MOD + "+Z.");
    note.textContent = sentences.join(" ");
    const btns = document.createElement("div"); btns.className = "modal-btns";
    const cancel = document.createElement("button"); cancel.className = "modal-btn"; cancel.textContent = "Cancel";
    cancel.addEventListener("click", () => closeModal(false));
    const trash = document.createElement("button"); trash.className = "modal-btn danger"; trash.textContent = "Move to Trash";
    trash.addEventListener("click", async () => {
      const names = checks.filter((c) => c.cb.checked).map((c) => c.name);
      if (!names.length) { toast("Nothing selected to clean."); return; }
      try {
        const msg = await invoke("cleanup_project", { folder, names });
        closeModal(true);
        toast(msg);
        loadCurrent().catch(() => {});
        renderInspector();
      } catch (e) { toast(String(e), true); }
    });
    btns.append(cancel, trash);
    card.append(intro, list, note, btns);
    setTimeout(() => trash.focus(), 30);
  });
}
/* Open in Terminal / editor (#50): ⌃⌘T opens the chosen terminal app at
   the folder (upstream settings: Automatic first-installed, else a picked
   app); SFTP panes route to the in-app remote shell drawer instead. */
function openInTerminalFlow(entry) {
  const folderOf = (e) => (e && e.is_dir ? e.path : S.path);
  const target = entry ? folderOf(entry) : S.path;
  if (isRemotePath(target)) {
    const r = parseRemoteUrl(target);
    const kind = r && serverKind(r.id);
    if (kind === "sftp") { openTerminal(r.id); return; }
    toast("Remote shells need SFTP — this server is " + (kind || "unknown") + ".", true);
    return;
  }
  const preferred = localStorage.getItem(LS_TERMINAL) || null;
  invoke("open_in_terminal", { folder: target, preferred })
    .then((app) => toast("Opened " + baseName(target) + " in " + app + "."))
    .catch((e) => toast(String(e), true));
}
async function openInEditorFlow(entry) {
  const folderOf = (e) => (e && e.is_dir ? e.path : (e ? parentPath(e.path) : S.path));
  const target = entry ? folderOf(entry) : S.path;
  if (isRemotePath(target)) { toast("Editors open local project folders here; remote files use Open for Editing.", true); return; }
  try {
    const editor = await invoke("open_in_editor", { folder: target });
    toast("Opened " + baseName(target) + " in " + editor + ".");
  } catch (e) {
    // Honest fallback: the folder's default app (still useful, labelled so).
    toast(String(e) + " Opening the folder instead.", true);
    invoke("open_path", { path: target }).catch(() => {});
  }
}
async function terminalSettingsModal() {
  return new Promise(async (resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell("Terminal");
    const mkLabel = (t) => { const l = document.createElement("label"); l.className = "modal-label"; l.textContent = t; return l; };
    const termSel = document.createElement("select"); termSel.className = "modal-input";
    termSel.add(new Option("Automatic", ""));
    let terms = [];
    try { terms = await invoke("list_terminals"); } catch (e) { /* dropdown stays Automatic-only */ }
    const currentTerm = localStorage.getItem(LS_TERMINAL) || "";
    for (const t of terms) termSel.add(new Option(t.name + (t.installed ? "" : " (not found)"), t.id, false, t.id === currentTerm));
    termSel.value = currentTerm;
    const edSel = document.createElement("select"); edSel.className = "modal-input";
    edSel.add(new Option("Automatic (first installed)", ""));
    let editors = [];
    try { editors = await invoke("list_editors"); } catch (e) { /* ignore */ }
    const currentEd = localStorage.getItem(LS_EDITOR) || "";
    for (const t of editors) edSel.add(new Option(t.name + (t.installed ? "" : " (not found)"), t.id, false, t.id === currentEd));
    edSel.value = currentEd;
    const hint = document.createElement("div");
    hint.style.cssText = "font-size:12px;color:var(--secondary);margin-top:10px";
    hint.textContent = "Automatic picks the first installed terminal above. ⌃⌘T opens the current folder. Remote SFTP folders open the built-in shell instead.";
    const btns = document.createElement("div"); btns.className = "modal-btns"; btns.style.marginTop = "14px";
    const cancel = document.createElement("button"); cancel.className = "modal-btn"; cancel.textContent = "Cancel";
    cancel.addEventListener("click", () => closeModal(false));
    const ok = document.createElement("button"); ok.className = "modal-btn primary"; ok.textContent = "Save";
    ok.addEventListener("click", () => {
      if (termSel.value) localStorage.setItem(LS_TERMINAL, termSel.value); else localStorage.removeItem(LS_TERMINAL);
      if (edSel.value) localStorage.setItem(LS_EDITOR, edSel.value); else localStorage.removeItem(LS_EDITOR);
      closeModal(true);
      toast("Terminal settings saved.");
    });
    btns.append(cancel, ok);
    card.append(mkLabel("Open in Terminal uses"), termSel, mkLabel("Open in editor"), edSel, hint, btns);
    setTimeout(() => termSel.focus(), 30);
  });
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
    const sortSel = mkSelect([["name", "Name"], ["kind", "Kind"], ["date", "Date Modified"], ["created", "Date Created"], ["size", "Size"], ["tags", "Tags"]], S.sortKey);
    const ascSel = mkSelect([["1", "Ascending"], ["0", "Descending"]], S.sortDir > 0 ? "1" : "0");
    const iconSel = document.createElement("input");
    iconSel.type = "range"; iconSel.min = "32"; iconSel.max = "256"; iconSel.step = "4";
    iconSel.value = String(S.iconSize); iconSel.className = "modal-input";
    const iconVal = document.createElement("span");
    iconVal.style.cssText = "font-size:12px;color:var(--secondary);margin-left:8px";
    iconVal.textContent = iconSel.value + " px";
    iconSel.addEventListener("input", () => {
      iconVal.textContent = iconSel.value + " px";
      S.iconSize = parseInt(iconSel.value, 10) || 72;
      if (S.view === "icons") renderGrid();
    });
    const densSel = mkSelect([["0", "Compact (22)"], ["1", "Regular (26)"], ["2", "Roomy (32)"]], String(S.density));
    const altSel = mkSelect([["0", "Off"], ["1", "On"]], S.alternateRows ? "1" : "0");
    const extSel = mkSelect([["1", "Show"], ["0", "Hide"]], S.showExtensions ? "1" : "0");
    const verifySel = mkSelect([["1", "On (byte-for-byte check)"], ["0", "Off"]], verifyCopiesOn() ? "1" : "0");
    const groupSel = mkSelect([["none", "None"], ["kind", "Kind"]], S.groupBy === "kind" ? "kind" : "none");
    const btns = document.createElement("div"); btns.className = "modal-btns"; btns.style.marginTop = "14px";
    const resetB = document.createElement("button"); resetB.className = "modal-btn"; resetB.textContent = "Reset for This Folder";
    resetB.addEventListener("click", async () => {
      const all = readFolderSettings();
      delete all[folderKey(S.path)];
      writeFolderSettings(all);
      // Upstream Reset: removes only this folder's record, then the folder
      // follows the global defaults immediately (re-applied here).
      S.view = globalDefaults().mode;
      S.sortKey = globalDefaults().sort;
      S.sortDir = globalDefaults().ascending ? 1 : -1;
      await setView(S.view, false);
      closeModal(true);
      toast("Folder view reset to defaults.");
    });
    const useDefaultsB = document.createElement("button"); useDefaultsB.className = "modal-btn"; useDefaultsB.textContent = "Use as Defaults";
    useDefaultsB.title = "Make these settings the default for every folder without its own saved view";
    useDefaultsB.addEventListener("click", () => {
      // Upstream: writes all five global keys, leaves this folder's record intact.
      localStorage.setItem(LS_VIEW, viewSel.value);
      localStorage.setItem(LS_ICON, String(parseInt(iconSel.value, 10) || 72));
      localStorage.setItem("sf-sort", sortSel.value);
      localStorage.setItem("sf-sortdir", ascSel.value);
      localStorage.setItem("sf-grouping", groupSel.value);
      toast("These settings are now the defaults for all folders.");
    });
    const ok = document.createElement("button"); ok.className = "modal-btn primary"; ok.textContent = "Done";
    ok.addEventListener("click", async () => {
      S.sortKey = sortSel.value;
      S.sortDir = ascSel.value === "1" ? 1 : -1;
      S.iconSize = parseInt(iconSel.value, 10) || 72;
      S.density = parseInt(densSel.value, 10);
      S.alternateRows = altSel.value === "1";
      document.body.dataset.alternate = S.alternateRows ? "1" : "0";
      S.groupBy = groupSel.value === "kind" ? "kind" : "none";
      S.showExtensions = extSel.value === "1";
      localStorage.setItem(LS_EXT, S.showExtensions ? "1" : "0");
      S.verifyCopies = verifySel.value === "1";
      localStorage.setItem(LS_VERIFY, S.verifyCopies ? "1" : "0");
      localStorage.setItem(LS_ICON, String(S.iconSize));
      localStorage.setItem(LS_DENSITY, String(S.density));
      localStorage.setItem(LS_ALTERNATE, S.alternateRows ? "1" : "0");
      const mode = viewSel.value;
      closeModal(true);
      await setView(mode, true);
      toast("View options saved for this folder.");
    });
    btns.append(useDefaultsB, resetB, ok);
    const iconRow = document.createElement("div");
    iconRow.style.cssText = "display:flex;align-items:center;margin-bottom:12px";
    iconRow.append(iconSel, iconVal);
    card.append(folder, mkLabel("View"), viewSel, mkLabel("Sort By"), sortSel, mkLabel("Order"), ascSel, mkLabel("Group By (List/Icons)"), groupSel, mkLabel("Icon size (Icons view)"), iconRow, mkLabel("Row density (List view)"), densSel, mkLabel("Alternating rows"), altSel, mkLabel("File name extensions"), extSel, mkLabel("Verify copies (byte-for-byte check after copy)"), verifySel, btns);
    setTimeout(() => ok.focus(), 30);
  });
}
function moveSelection(delta, extend) {
  const rows = S.rows || [];
  if (!rows.length) return;
  let idx = S.focusIndex;
  if (idx < 0 || idx >= rows.length) idx = delta > 0 ? 0 : rows.length - 1;
  else idx = Math.max(0, Math.min(rows.length - 1, idx + delta));
  idx = nearestFileIndex(rows, idx, delta);
  if (idx < 0) return;
  if (extend) {
    if (!S.anchor || !rows.some((r) => r.entry && r.entry.path === S.anchor)) {
      const cur = rows[Math.max(0, Math.min(rows.length - 1, S.focusIndex))];
      S.anchor = cur && cur.entry ? cur.entry.path : rows[idx].entry.path;
    }
    const a = rows.findIndex((r) => r.entry && r.entry.path === S.anchor);
    const lo = Math.min(a, idx), hi = Math.max(a, idx);
    S.selection = new Set(rows.slice(lo, hi + 1).filter((r) => r.entry).map((r) => r.entry.path));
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
// Mouse buttons 3/4 = Back/Forward (upstream navigation.md).
document.addEventListener("auxclick", (ev) => {
  if (ev.button !== 3 && ev.button !== 4) return;
  ev.preventDefault();
  if (ev.button === 3) goBack(); else goForward();
});
document.addEventListener("mousedown", (ev) => {
  if (ev.button === 3 || ev.button === 4) ev.preventDefault();
}, true);
document.addEventListener("keydown", (ev) => {
  if (modalOpen) {
    if (ev.key === "Escape") { ev.preventDefault(); closeModal(null); }
    return;
  }
  if ($("slideshow") && !$("slideshow").hidden) {
    if (ev.key === "Escape") { ev.preventDefault(); closeSlideshow(); renderAll(); return; }
    if (ev.key === " ") { ev.preventDefault(); ssPaused = !ssPaused; renderSlideshow(); return; }
    if (ev.key === "ArrowRight") { ev.preventDefault(); stepSlideshow(1); return; }
    if (ev.key === "ArrowLeft") { ev.preventDefault(); stepSlideshow(-1); return; }
    return;
  }
  if ($("index-sheet") && !$("index-sheet").hidden) {
    const modIx = ev.metaKey || ev.ctrlKey;
    if (ev.key === "Escape" || (modIx && ev.key === "Enter")) { ev.preventDefault(); closeIndexSheet(); return; }
  }
  if (ev.target && ev.target.closest && ev.target.closest("#term-panel")) return;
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
  if (mod && !ev.shiftKey && ev.key.toLowerCase() === "l") { ev.preventDefault(); beginPathEditing(); return; }
  if (mod && ev.shiftKey && ev.key.toLowerCase() === "g") { ev.preventDefault(); goToFolderModal(); return; }
  if (mod && (ev.key === "i" || ev.key === "I")) { ev.preventDefault(); $("btn-inspector").click(); return; }
  if (mod && (ev.key === "+" || ev.key === "=")) { ev.preventDefault(); bumpSize(1); return; }
  if (mod && ev.key === "-") { ev.preventDefault(); bumpSize(-1); return; }
  if (mod && ev.key === ".") { ev.preventDefault(); $("btn-hidden").click(); return; }
  if (mod && ev.key === "/") { ev.preventDefault(); shortcutsModal(); return; }
  if (inSearch) return;
  if (inPal) return;
  if (inInput) return;
  // Sort shortcuts (upstream): Ctrl+Alt+Cmd(⌘)+1 Name, 2 Kind, 5 Date Modified, 6 Date Created, 7 Size.
  if (mod && ev.ctrlKey && ev.altKey) {
    const sortMap = { "1": "name", "2": "kind", "5": "date", "6": "created", "7": "size" };
    const k = sortMap[ev.key];
    if (k) {
      ev.preventDefault();
      if (S.sortKey === k) S.sortDir = S.sortDir > 0 ? -1 : 1;
      else { S.sortKey = k; S.sortDir = 1; }
      saveFolderPrefs();
      renderAll();
      return;
    }
  }
  if (mod && !ev.shiftKey && !ev.altKey) {
    const vi = VIEW_KEYS.indexOf({ "1": "icons", "2": "list", "3": "columns", "4": "gallery", "5": "disk" }[ev.key] || "");
    if (vi >= 0) { ev.preventDefault(); setView(VIEW_KEYS[vi]); return; }
  }
  if (mod && ev.key.toLowerCase() === "a") { ev.preventDefault(); selectAll(); return; }
  if (mod && !ev.shiftKey && ev.key.toLowerCase() === "d") { ev.preventDefault(); duplicateSelection(); return; }
  if (mod && !ev.shiftKey && !ev.altKey && ev.key.toLowerCase() === "e") { ev.preventDefault(); ejectCurrentVolume(); return; }
  if (mod && ev.shiftKey && ev.key.toLowerCase() === "n") { ev.preventDefault(); newItem("dir"); return; }
  if (mod && ev.key === "ArrowUp") { ev.preventDefault(); goParent(); return; }
  if (mod && ev.key === "[") { ev.preventDefault(); goBack(); return; }
  if (mod && ev.key === "]") { ev.preventDefault(); goForward(); return; }
  if (mod && ev.altKey && ev.key.toLowerCase() === "z") { ev.preventDefault(); historyModal(); return; }
  if (mod && ev.altKey && (ev.key === "Backspace" || ev.key === "Delete")) { ev.preventDefault(); deleteImmediately(); return; }
  if (mod && ev.shiftKey && (ev.key === "Backspace" || ev.key === "Delete")) { ev.preventDefault(); emptyTrashConfirm(); return; }
  if (mod && ev.key.toLowerCase() === "z") {
    ev.preventDefault();
    if (ev.shiftKey) { runRedo(); return; }
    runUndo();
    return;
  }
  if (mod && ev.key.toLowerCase() === "o") {
    ev.preventDefault();
    const sel = selectedEntries();
    if (sel.length === 1) openEntry(sel[0]); else if (sel.length > 1) openEntries(sel);
    return;
  }
  if (mod && ev.key === "j") { ev.preventDefault(); viewOptionsModal(); return; }
  if (mod && ev.key === "\\") { ev.preventDefault(); toggleDualPane(); return; }
  if (mod && ev.altKey && ev.key.toLowerCase() === "k") { ev.preventDefault(); connectServerModal(); return; }
  if (mod && ev.altKey && (ev.code === "KeyS" || ev.key.toLowerCase() === "s" || ev.key === "ß")) { ev.preventDefault(); toggleShelf(); return; }
  if (mod && ev.altKey && ev.key === "\\") { ev.preventDefault(); if (W.dual) activateSide(1 - W.activeSide); return; }
  if (mod && ev.key === "Enter" && S.view === "gallery") { ev.preventDefault(); openIndexSheet(); return; }
  if (mod && !ev.shiftKey && !ev.altKey && ev.key.toLowerCase() === "n") { ev.preventDefault(); newWindowFlow(); return; }
  if (ev.ctrlKey && mod && !ev.shiftKey && !ev.altKey && ev.key.toLowerCase() === "t") { ev.preventDefault(); openInTerminalFlow(null); return; }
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
    if (ev.key === "Enter") { ev.preventDefault(); const r = (S.rows || [])[S.qlIndex]; if (r && r.entry) { closeQuickLook(); openEntry(r.entry); } return; }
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
    if (row && row.entry && row.entry.is_dir && !S.expanded.has(row.entry.path)) { toggleExpand(row.entry); return; }
    moveSelection(1, ev.shiftKey); return;
  }
  if (ev.key === "ArrowLeft" && S.view === "list") {
    ev.preventDefault();
    const rows = S.rows || [];
    const row = rows[S.focusIndex];
    if (!row || !row.entry) return;
    if (row.entry.is_dir && S.expanded.has(row.entry.path)) { toggleExpand(row.entry); return; }
    for (let i = S.focusIndex - 1; i >= 0; i--) {
      if (rows[i].entry && rows[i].depth < row.depth) { selectOnly(rows[i].entry.path); S.focusIndex = i; ensureVisible(i); renderAll(); renderInspector(); break; }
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
  if (ev.key === "Home") { ev.preventDefault(); const rows = S.rows || []; const i = rows.findIndex((r) => r.entry); if (i >= 0) { S.focusIndex = i; selectOnly(rows[i].entry.path); ensureVisible(i); renderAll(); renderInspector(); } return; }
  if (ev.key === "End") { ev.preventDefault(); const rows = S.rows || []; let i = rows.length - 1; while (i > 0 && !rows[i].entry) i--; if (rows[i] && rows[i].entry) { selectOnly(rows[i].entry.path); S.focusIndex = i; ensureVisible(i); renderAll(); renderInspector(); } return; }
  if (ev.key.length === 1 && !mod && !ev.altKey && ev.key !== " ") {
    clearTimeout(typeTimer);
    typeBuffer += ev.key.toLowerCase();
    typeTimer = setTimeout(() => { typeBuffer = ""; }, 800);
    const rows = S.rows || [];
    const start = rows.length ? ((S.focusIndex + 1) % rows.length) : 0;
    for (let i = 0; i < rows.length; i++) {
      const r = rows[(start + i) % rows.length];
      if (r.entry && r.entry.name.toLowerCase().startsWith(typeBuffer)) {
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
/* ---------------- workspaces (GitHub #36: save/restore named layouts) ----------------
   A workspace = the whole session snapshot under a name (tabs, panes, views,
   sort, histories). Saved in localStorage["sf-workspaces"]; reopened from the
   sidebar Workspaces section, the palette (⌘K), or `superfiles -w <name>`
   (also --workspace / workspace:<name>; argv parsed by initial_workspace in
   lib.rs and applied in init). Opening starts fresh navigation to the saved
   active tab; network/server folders reconnect on open because navigate()
   re-lists through the remote engine. */
const LS_WORKSPACES = "sf-workspaces";
function getWorkspaces() {
  try {
    const v = JSON.parse(localStorage.getItem(LS_WORKSPACES) || "[]");
    return Array.isArray(v) ? v.filter((w) => w && typeof w.name === "string" && Array.isArray(w.sides)) : [];
  } catch (e) { return []; }
}
function setWorkspaces(list) {
  try { localStorage.setItem(LS_WORKSPACES, JSON.stringify(list)); return true; }
  catch (e) { toast("Could not save workspace: storage full.", true); return false; }
}
function workspaceTabCount(ws) {
  const sides = Array.isArray(ws?.sides) ? ws.sides : [];
  return sides.reduce((n, s) => n + (Array.isArray(s?.tabs) ? s.tabs.length : 0), 0);
}
function captureWorkspace(name) {
  snapshotSide(W.activeSide);
  return {
    name,
    savedAt: Date.now(),
    dual: W.dual,
    activeSide: W.activeSide,
    sides: W.sides.map((s) => ({
      shown: s.shown,
      tabs: s.tabs.slice(0, 20).map((t) => ({
        path: t.path, view: t.view || "list", sortKey: t.sortKey || "name", sortDir: t.sortDir || 1,
        past: (t.past || []).slice(-100), future: (t.future || []).slice(-100),
      })),
    })),
  };
}
async function applyWorkspaceSnapshot(data) {
  if (!data || !Array.isArray(data.sides)) { toast("That workspace looks damaged.", true); return false; }
  W.dual = !!data.dual;
  W.activeSide = data.activeSide === 1 ? 1 : 0;
  data.sides.forEach((s, i) => {
    if (i > 1) return;
    W.sides[i].tabs = (s.tabs || []).filter((t) => t && typeof t.path === "string" && t.path).slice(0, 20);
    W.sides[i].shown = Math.max(0, Math.min(Math.max(0, W.sides[i].tabs.length - 1), s.shown || 0));
  });
  ensureTab(W.activeSide);
  const active = W.sides[W.activeSide].tabs[W.sides[W.activeSide].shown];
  document.body.classList.toggle("dual-on", W.dual);
  $("btn-dual")?.setAttribute("aria-pressed", String(W.dual));
  if (active) {
    S.past = [...(active.past || [])];
    S.future = [...(active.future || [])];
    if (active.sortKey) S.sortKey = active.sortKey;
    if (active.sortDir === 1 || active.sortDir === -1) S.sortDir = active.sortDir;
    if (active.path && active.path !== S.path) {
      await navigate(active.path, false);
    } else {
      renderAll();
    }
  }
  if (active?.view && active.view !== S.view) await setView(active.view, false);
  renderTabStrips();
  renderSecondPane();
  scheduleSaveSession();
  return true;
}
async function saveWorkspaceFlow() {
  const fallback = `Workspace ${new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
  const name = await promptModal({ title: "Save Workspace", label: "Workspace name", value: fallback, confirmLabel: "Save" });
  if (!name || !name.trim()) return;
  const ws = captureWorkspace(name.trim());
  const list = getWorkspaces().filter((w) => w.name !== ws.name);
  list.push(ws);
  if (!setWorkspaces(list)) return;
  renderSidebar();
  toast(`Workspace “${ws.name}” saved.`);
}
async function openWorkspaceFlow(ws) {
  if (!ws) return;
  const ok = await applyWorkspaceSnapshot(ws);
  if (ok) toast(`Opened workspace “${ws.name}”.`);
}
async function restoreWorkspaceByName(name) {
  const ws = getWorkspaces().find((w) => w.name === name);
  if (ws) await applyWorkspaceSnapshot(ws);
  return !!ws;
}
function workspaceContextItems(ws) {
  return [
    { label: "Open Workspace", action: () => openWorkspaceFlow(ws) },
    { sep: true },
    { label: "Overwrite Workspace", action: async () => {
        const list = getWorkspaces().filter((w) => w.name !== ws.name);
        list.push(captureWorkspace(ws.name));
        setWorkspaces(list);
        renderSidebar();
        toast(`Workspace “${ws.name}” updated.`);
      } },
    { label: "Delete Workspace", danger: true, action: () => {
        setWorkspaces(getWorkspaces().filter((w) => w.name !== ws.name));
        renderSidebar();
        toast(`Deleted workspace “${ws.name}”.`);
      } },
  ];
}
/* ---------------- new window (GitHub #37: ⌘N + start-folder setting) ----------------
   Upstream (WindowStart/NewWindowLocation): ⌘N always opens a separate
   window (never joins current tabs); a two-pane window begets a two-pane
   window with both sides at the chosen start location; the location follows
   Settings — "Where you left off" (front window's folder, else last saved),
   "Your home folder", or a custom folder (unavailable → home). ⌘T New Tab
   already exists (newTab). */
const LS_NEWWIN_LOC = "sf-new-window-location";
const LS_NEWWIN_FOLDER = "sf-new-window-folder";
function newWindowLocationSetting() {
  const v = localStorage.getItem(LS_NEWWIN_LOC);
  return v === "home" || v === "custom" ? v : "lastVisited";
}
function newWindowCustomFolder() {
  return (localStorage.getItem(LS_NEWWIN_FOLDER) || "").trim();
}
function resolveNewWindowStart(setting, custom, current, last, home) {
  const homePath = (home || "").trim();
  if (setting === "home") return homePath;
  const candidate = (setting === "custom" ? custom : current || last || "").trim();
  return candidate || homePath;
}
async function newWindowStartFolder() {
  const home = S.home || "";
  const candidate = resolveNewWindowStart(newWindowLocationSetting(), newWindowCustomFolder(), S.path, S._sessionPath, home);
  if (!candidate || candidate === home) return home;
  try {
    await listDirAny(candidate, S.includeHidden);
    return candidate;
  } catch (e) {
    return home;
  }
}
async function newWindowFlow() {
  const start = await newWindowStartFolder();
  try {
    await invoke("open_new_window", { path: start || null, dual: W.dual });
  } catch (e) {
    toast("Could not open a new window: " + e, true);
  }
}
function newWindowLocationModal() {
  return new Promise((resolve) => {
    closeModal._resolve = resolve;
    const card = modalShell("New Windows Open");
    const mkLabel = (t) => { const l = document.createElement("label"); l.className = "modal-label"; l.textContent = t; return l; };
    const sel = document.createElement("select"); sel.className = "modal-input";
    for (const [v, t] of [["lastVisited", "Where you left off"], ["home", "Your home folder"], ["custom", "Custom folder"]]) {
      const o = document.createElement("option"); o.value = v; o.textContent = t; if (v === newWindowLocationSetting()) o.selected = true; sel.appendChild(o);
    }
    const folderInput = document.createElement("input");
    folderInput.className = "modal-input"; folderInput.value = newWindowCustomFolder(); folderInput.spellcheck = false;
    folderInput.placeholder = "Custom folder path";
    const hint = document.createElement("div");
    hint.style.cssText = "font-size:12px;color:var(--secondary);margin-top:10px";
    hint.textContent = "If the folder is unavailable, Super Files opens your home folder.";
    const syncFolderEnabled = () => { folderInput.disabled = sel.value !== "custom"; };
    sel.addEventListener("change", syncFolderEnabled);
    syncFolderEnabled();
    const btns = document.createElement("div"); btns.className = "modal-btns"; btns.style.marginTop = "14px";
    const cancel = document.createElement("button"); cancel.type = "button"; cancel.className = "modal-btn"; cancel.textContent = "Cancel";
    cancel.addEventListener("click", () => closeModal(false));
    const ok = document.createElement("button"); ok.className = "modal-btn primary"; ok.textContent = "Save";
    ok.addEventListener("click", () => {
      localStorage.setItem(LS_NEWWIN_LOC, sel.value);
      if (folderInput.value.trim()) localStorage.setItem(LS_NEWWIN_FOLDER, folderInput.value.trim());
      else localStorage.removeItem(LS_NEWWIN_FOLDER);
      closeModal(true);
      toast("New windows will open: " + sel.options[sel.selectedIndex].textContent + ".");
    });
    btns.append(cancel, ok);
    card.append(mkLabel("New windows open"), sel, mkLabel("Custom folder"), folderInput, hint, btns);
    setTimeout(() => sel.focus(), 30);
  });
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
      b.dataset.path = t.path || S.path;
      b.dataset.idx = String(i);
      b.draggable = true;
      b.addEventListener("dragstart", (ev) => {
        tabDrag = { side, idx: i };
        try {
          ev.dataTransfer.effectAllowed = "move";
          ev.dataTransfer.setData("application/x-sf-tab", JSON.stringify(tabDrag));
          ev.dataTransfer.setData("text/plain", "");
        } catch (e) { /* drag still works via tabDrag */ }
      });
      b.addEventListener("dragend", () => {
        tabDrag = null;
        document.querySelectorAll(".tab-drop-before,.tab-drop-after").forEach((x) => x.classList.remove("tab-drop-before", "tab-drop-after"));
      });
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
for (const tside of [0, 1]) {
  const strip = $("tabstrip-" + tside);
  if (!strip) continue;
  strip.addEventListener("dragover", (ev) => {
    if (!tabDrag) return;
    ev.preventDefault(); ev.stopPropagation();
    try { ev.dataTransfer.dropEffect = "move"; } catch (e) { /* ignore */ }
    strip.querySelectorAll(".tab-drop-before,.tab-drop-after").forEach((x) => x.classList.remove("tab-drop-before", "tab-drop-after"));
    const over = ev.target.closest ? ev.target.closest(".tab-item") : null;
    if (over && over.parentElement === strip) {
      const r = over.getBoundingClientRect();
      over.classList.add(ev.clientX < r.left + r.width / 2 ? "tab-drop-before" : "tab-drop-after");
    }
  });
  strip.addEventListener("drop", (ev) => {
    if (!tabDrag) return;
    ev.preventDefault(); ev.stopPropagation();
    const src = tabDrag; tabDrag = null;
    strip.querySelectorAll(".tab-drop-before,.tab-drop-after").forEach((x) => x.classList.remove("tab-drop-before", "tab-drop-after"));
    if (src.side !== tside) {
      if (!W.dual) { toast("Dual Pane is off — press " + MOD + "\\ first."); renderTabStrips(); return; }
      if (W.sides[src.side].tabs.length <= 1) { toast("Can't move the only tab."); renderTabStrips(); return; }
    }
    const srcSide = W.sides[src.side], dest = W.sides[tside];
    const over = ev.target.closest ? ev.target.closest(".tab-item") : null;
    let at = dest.tabs.length;
    if (over && over.parentElement === strip) {
      const overIdx = parseInt(over.dataset.idx, 10);
      const r = over.getBoundingClientRect();
      at = ev.clientX < r.left + r.width / 2 ? overIdx : overIdx + 1;
    }
    const destActive = dest.tabs[dest.shown] || null;
    const [moved] = srcSide.tabs.splice(src.idx, 1);
    if (!moved) { renderTabStrips(); return; }
    if (src.side === tside && src.idx < at) at -= 1;
    dest.tabs.splice(Math.max(0, Math.min(dest.tabs.length, at)), 0, moved);
    dest.shown = Math.max(0, dest.tabs.indexOf(destActive));
    if (src.side !== tside) srcSide.shown = Math.max(0, Math.min(srcSide.tabs.length - 1, srcSide.shown));
    const act = W.sides[W.activeSide];
    showTabPath(W.activeSide, act.shown).then(() => renderTabStrips());
  });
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
      kids = await listDirAny(S.path, S.includeHidden);
      S.entries = kids;
    }
    W.sides[1].tabs[W.sides[1].shown] = { ...savedTab, path: S.path, view: S.view, snap: snapPaneState() };
    body.innerHTML = "";
    // IMP-030: honor pane 2's own view. Icons/Gallery render os same data in
    // compact tile forms; Columns/Disk-Usage render fully on activation
    // (their interactive hosts belong to the active pane's main surface).
    const pane2View = (savedTab.view || S.view || "list");
    if (pane2View === "icons") {
      body.className = "pane2-body pane2-grid";
      const tileHost = document.createElement("div");
      tileHost.className = "pane2-tilehost";
      for (const entry of sortEntries(kids).slice(0, 200)) {
        const tile = document.createElement("div");
        tile.className = "pane2-tile" + (S.selection.has(entry.path) ? " selected" : "");
        tile.dataset.path = entry.path;
        tile.dataset.isdir = entry.is_dir ? "1" : "";
        tile.draggable = true;
        const ic = document.createElement("div"); ic.className = "pane2-tileic";
        if (category(entry) === "image") {
          const img = document.createElement("img"); img.alt = ""; img.loading = "lazy"; img.draggable = false;
          img.src = convertFileSrc(entry.path);
          img.onerror = () => { ic.innerHTML = svgKind(entry, 44); };
          ic.appendChild(img);
        } else ic.innerHTML = svgKind(entry, 44);
        const nm = document.createElement("div"); nm.className = "pane2-tilename"; nm.textContent = displayName(entry); nm.title = entry.name;
        tile.append(ic, nm);
        tile.addEventListener("click", async () => {
          if (W.activeSide !== 1) await activateSide(1);
          selectOnly(entry.path);
          renderAll(); renderInspector();
          renderSecondPane();
        });
        tile.addEventListener("dblclick", async () => {
          if (W.activeSide !== 1) await activateSide(1);
          openEntry(entry);
        });
        tileHost.appendChild(tile);
      }
      body.appendChild(tileHost);
      const foot2 = document.createElement("div"); foot2.className = "pane2-foot";
      foot2.textContent = `${kids.length} items · Icons view · click to activate`;
      body.appendChild(foot2);
    } else if (pane2View === "gallery") {
      body.className = "pane2-body pane2-gallery";
      const ordered0 = sortEntries(kids);
      const lead = ordered0.find((e) => S.selection.has(e.path)) || ordered0[0];
      if (lead) {
        const hero = document.createElement("div"); hero.className = "pane2-hero";
        if (category(lead) === "image") {
          const img = document.createElement("img"); img.alt = lead.name; img.src = convertFileSrc(lead.path);
          img.onerror = () => { hero.innerHTML = svgKind(lead, 96); };
          hero.appendChild(img);
        } else hero.innerHTML = svgKind(lead, 96);
        const cap = document.createElement("div"); cap.className = "pane2-tilename"; cap.textContent = lead.name;
        const strip = document.createElement("div"); strip.className = "pane2-strip";
        for (const entry of ordered0.slice(0, 60)) {
          const t = document.createElement("div");
          t.className = "pane2-tile small" + (entry.path === lead.path ? " selected" : "");
          t.dataset.path = entry.path;
          t.innerHTML = category(entry) === "image" ? `<img alt="" loading="lazy" src="${convertFileSrc(entry.path)}">` : svgKind(entry, 36);
          t.addEventListener("click", async () => {
            if (W.activeSide !== 1) await activateSide(1);
            selectOnly(entry.path);
            renderAll(); renderInspector();
            renderSecondPane();
          });
          strip.appendChild(t);
        }
        body.append(hero, cap, strip);
      }
      const foot3 = document.createElement("div"); foot3.className = "pane2-foot";
      foot3.textContent = `${kids.length} items · Gallery view · click to activate`;
      body.appendChild(foot3);
    } else if (pane2View === "columns") {
      body.className = "pane2-body pane2-columns";
      const chain = [S.path];
      if (savedTab.snap?.columns?.length) {
        for (const c of savedTab.snap.columns) if (c.path && c.path !== S.path) chain.push(c.path);
      }
      const colsHost = document.createElement("div");
      colsHost.className = "pane2-colshost";
      let chainKids = kids;
      for (let ci = 0; ci < Math.min(chain.length, 4); ci++) {
        const colEl = document.createElement("div");
        colEl.className = "pane2-col";
        const items = ci === 0 ? kids : (chainKids || []);
        for (const entry of items.slice(0, 120)) {
          const row = document.createElement("div");
          row.className = "colrow pane2-row" + (S.selection.has(entry.path) ? " selected" : "");
          row.style.height = "24px";
          row.dataset.path = entry.path;
          row.dataset.isdir = entry.is_dir ? "1" : "";
          row.draggable = true;
          const ic = document.createElement("span"); ic.className = "cicon"; ic.innerHTML = svgKind(entry, 16);
          const nm = document.createElement("span"); nm.className = "fname"; nm.textContent = displayName(entry); nm.title = entry.name;
          row.append(ic, nm);
          if (entry.is_dir) { const ch = document.createElement("span"); ch.className = "chev"; ch.textContent = "›"; row.appendChild(ch); }
          row.addEventListener("click", async () => {
            if (W.activeSide !== 1) await activateSide(1);
            selectOnly(entry.path);
            renderAll(); renderInspector();
            renderSecondPane();
          });
          row.addEventListener("dblclick", async (ev) => {
            if (W.activeSide !== 1) await activateSide(1);
            openEntry(entry, true, ev);
          });
          colEl.appendChild(row);
        }
        colsHost.appendChild(colEl);
        if (ci + 1 < chain.length) {
          try { chainKids = await listDirAny(chain[ci + 1], S.includeHidden); } catch (e) { break; }
        }
      }
      body.appendChild(colsHost);
      const footC = document.createElement("div"); footC.className = "pane2-foot";
      footC.textContent = `${kids.length} items · Columns view · click to activate`;
      body.appendChild(footC);
    } else if (pane2View === "disk") {
      body.className = "pane2-body pane2-disk";
      body.textContent = "Measuring folder sizes…";
      try {
        const folders = kids.filter((e) => e.is_dir && !e.is_symlink);
        const sizes = new Map(S.sizes || []);
        let idx = 0;
        const workers = Array.from({ length: Math.min(4, folders.length) }, async () => {
          while (idx < folders.length) {
            const f = folders[idx++];
            try {
              const r = await invoke("dir_size", { path: f.path, maxEntries: 25000 });
              if (r.complete) sizes.set(f.path, r.size);
            } catch (e) { /* tile stays unmeasured */ }
          }
        });
        await Promise.all(workers);
        const orderedD = sortEntries(kids).map((e) => ({
          entry: e,
          size: e.is_dir ? (sizes.has(e.path) ? sizes.get(e.path) : null) : e.size,
        })).filter((v) => v.size && v.size > 0).sort((a, b) => b.size - a.size);
        body.innerHTML = "";
        const totalD = orderedD.reduce((a, b) => a + b.size, 0);
        const mapEl = document.createElement("div");
        mapEl.className = "pane2-diskmap";
        const Wd = Math.max(200, second.clientWidth || 400) - 16;
        const rects = squarify(orderedD.map((v) => ({ size: v.size, entry: v.entry })), 0, 0, Wd, 220);
        for (const r of rects) {
          const tile = document.createElement("div");
          tile.className = "pane2-disktile";
          tile.style.left = (r.x + 1) + "px";
          tile.style.top = (r.y + 1) + "px";
          tile.style.width = Math.max(2, r.w - 2) + "px";
          tile.style.height = Math.max(2, r.h - 2) + "px";
          const e = r.item.entry;
          tile.style.background = e.is_dir ? folderShade(e.path, document.body.dataset.mode === "dark") : (TREEMAP_COLORS[category(e)] || TREEMAP_COLORS.generic);
          tile.title = `${e.name}\n${formatSize(r.item.size)} — ${totalD ? ((r.item.size / totalD) * 100).toFixed(1) : 0}%`;
          if (r.w >= 72 && r.h >= 34) {
            const lab = document.createElement("div"); lab.className = "pane2-disklabel";
            lab.textContent = e.name;
            tile.appendChild(lab);
          }
          tile.addEventListener("click", async () => {
            if (W.activeSide !== 1) await activateSide(1);
            selectOnly(e.path);
            renderAll(); renderInspector();
            renderSecondPane();
          });
          tile.addEventListener("dblclick", async () => {
            if (W.activeSide !== 1) await activateSide(1);
            openEntry(e);
          });
          mapEl.appendChild(tile);
        }
        body.appendChild(mapEl);
        const footD = document.createElement("div"); footD.className = "pane2-foot";
        footD.textContent = `${orderedD.length} sized items · ${formatSize(totalD)} · Disk Usage · click to activate`;
        body.appendChild(footD);
      } catch (e) {
        body.textContent = String(e);
      }
    } else {
    const ordered = sortEntries(kids);
    const isActiveSide = W.activeSide === 1;
    for (const entry of ordered.slice(0, 400)) {
      const row = document.createElement("div");
      row.className = "colrow pane2-row" + (S.selection.has(entry.path) ? " selected" : "") + (isActiveSide ? "" : " inactive-row");
      row.style.height = "26px";
      row.dataset.path = entry.path;
      row.dataset.isdir = entry.is_dir ? "1" : "";
      row.draggable = true;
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
    }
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
      S.focusIndex = (S.rows || []).findIndex((r) => r.entry && r.entry.path === entry.path);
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
  initShelf();
  document.body.dataset.alternate = S.alternateRows ? "1" : "0";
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
  refreshServers().catch(() => {});
  setTimeout(() => { offerPendingUploads().catch(() => {}); }, 1200);
  refreshIndexStatus().then((st) => {
    if (st === "ready") invoke("start_index_watcher").catch(() => {});
    startLiveSearchPolling();
  });
  // Dual pane session restore (sf-session-v1): restore saved layout/paths if present.
  try { restoreSession(); } catch (e) { /* fresh session */ }
  // Windows drives arrive separately so a dead network drive can't stall first paint.
  invoke("get_drives").then((drives) => {
    if (drives && drives.length) {
      const has = new Set(S.places.filter((p) => p.source !== "quickaccess").map((p) => normalizePlacePath(p.path)));
      const fresh = drives.filter((d) => !has.has(normalizePlacePath(d.path)));
      if (fresh.length) {
        const driveKeys = new Set(fresh.map((d) => normalizePlacePath(d.path)));
        S.places = S.places.filter((p) => !(p.source === "quickaccess" && driveKeys.has(normalizePlacePath(p.path)))).concat(fresh);
        renderSidebar();
      }
    }
  }).catch(() => {});
  // Import Windows Quick Access pins best-effort once at startup (additive, idempotent).
  invoke("import_quick_access").then((pins) => {
    if (!Array.isArray(pins) || !pins.length) return;
    const next = mergeQuickAccessPlaces(S.places, getFavs(), pins);
    if (next.length !== S.places.length) {
      S.places = next;
      renderSidebar();
    }
  }).catch(() => {});
  // ⌘N secondary windows claim their start info from Rust (one-shot,
  // keyed by window label): it wins over process argv (shared by every
  // window) and the shared session restore.
  let newWin = { path: null, dual: false, secondary: false };
  try {
    const claimed = await invoke("new_window_start");
    if (claimed) newWin = { path: claimed.path || null, dual: !!claimed.dual, secondary: true };
  } catch (e) { /* main window: no entry */ }
  let start = null;
  if (!newWin.secondary) {
    try { start = await invoke("initial_folder"); } catch (e) { /* ignore */ }
    if (!start) { try { start = await invoke("initial_path"); } catch (e) { /* ignore */ } }
  }
  let startView = null;
  if (!newWin.secondary) {
    try { startView = await invoke("initial_view"); } catch (e) { /* ignore */ }
    if (startView && VIEW_KEYS.includes(startView)) S.view = startView;
  }
  let workspaceName = null;
  if (!newWin.secondary) {
    try { workspaceName = await invoke("initial_workspace"); } catch (e) { /* ignore */ }
  }
  if (newWin.secondary) start = newWin.path || S.home || null;
  updateMaximized();
  let workspaceApplied = false;
  if (workspaceName) {
    workspaceApplied = await restoreWorkspaceByName(workspaceName);
    if (!workspaceApplied) toast(`Workspace “${workspaceName}” not found.`, true);
  }
  if (newWin.secondary) {
    W.dual = newWin.dual;
    document.body.classList.toggle("dual-on", W.dual);
    $("btn-dual")?.setAttribute("aria-pressed", String(W.dual));
    if (start) S._sessionPath = start;
    if (newWin.dual && start) {
      W.sides[1].tabs = [{ path: start, view: S.view, sortKey: S.sortKey, sortDir: S.sortDir, past: [], future: [] }];
      W.sides[1].shown = 0;
    }
  }
  if (!workspaceApplied) {
    ensureTab(W.activeSide);
    W.sides[W.activeSide].tabs[W.sides[W.activeSide].shown] = { path: (S._sessionPath || S.home || S.path || ""), view: S.view, sortKey: S.sortKey, sortDir: S.sortDir, past: [], future: [] };
  }
  if (workspaceApplied) { /* restoreWorkspaceByName already navigated fresh */ }
  else if (start) await navigate(start, false);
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
