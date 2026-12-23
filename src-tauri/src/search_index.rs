//! Search index for Super Files by Don PELY (Phase 2 first cut: name + metadata).
//!
//! Ports upstream Strata Files' IndexSearch behavior: roots = home (+ /Applications
//! on macOS), noise folders (~/Library + marker/name rules) descended and sized but
//! hidden from default search, user exclusions (whole-component, case-insensitive),
//! query syntax (terms, !exclude, ext:/kind:/size:/modified:/in:/regex:/case:,
//! leading-dot inclusion) and upstream scoring (1000 baseline, positionScore
//! 120/70/45/20, pathScore 4096/1024, recency bonuses, depth/name penalties).
//! Content search, SQLCipher and the FSEvents journal are later phases (see
//! docs/SEARCH_INDEX_SPEC.md). Storage: plain SQLite (FTS5 trigram) in the OS cache dir.

use crate::fs_engine::Entry;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use unicode_normalization::UnicodeNormalization;

pub const NOISE_NAMES: [&str; 25] = [
    "node_modules", ".git", ".hg", ".svn", "DerivedData", "__pycache__", ".venv", "venv",
    ".gradle", ".next", ".nuxt", ".turbo", ".cache", "Caches", ".npm", ".yarn", ".pnpm-store",
    ".build", ".swiftpm", ".Trash", ".godot", ".mypy_cache", ".pytest_cache", ".ruff_cache",
    "Pods",
];
const SKIP_DIRS: [&str; 4] = [".git", "node_modules", "target", ".cache"];

#[derive(Debug, Clone, PartialEq)]
pub struct IndexRow {
    pub path: String,
    pub name: String,
    pub name_folded: String,
    pub path_folded: String,
    pub ext: String,
    pub kind: String,
    pub is_dir: bool,
    pub is_package: bool,
    pub is_symlink: bool,
    pub is_hidden: bool,
    pub is_noise: bool,
    pub size: Option<i64>,
    pub mtime_ms: i64,
    pub depth: i32,
    pub parent_folded: String,
}

pub fn fold(s: &str) -> String {
    // NFD decompose, drop combining marks, lowercase, recompose (upstream folding).
    let decomposed: String = s.nfd().collect();
    let stripped: String = decomposed
        .chars()
        .filter(|c| !(0x0300..=0x036F).contains(&(*c as u32)))
        .collect();
    stripped.to_lowercase().nfc().collect()
}

fn kind_of(ext: &str) -> &'static str {
    match ext {
        "png"|"jpg"|"jpeg"|"gif"|"webp"|"bmp"|"ico"|"svg"|"heic"|"avif"|"tiff"|"tif" => "image",
        "mp4"|"mov"|"m4v"|"webm"|"mkv"|"avi" => "video",
        "mp3"|"wav"|"flac"|"m4a"|"aac"|"ogg"|"aiff" => "audio",
        "pdf"|"epub" => "book",
        "cbz"|"cbr"|"cb7"|"cbt" => "comic",
        "zip"|"tar"|"gz"|"tgz"|"bz2"|"xz"|"7z"|"rar"|"iso" => "archive",
        "app" => "app",
        "txt"|"md"|"markdown"|"log"|"csv"|"tsv" => "document",
        "swift"|"js"|"ts"|"jsx"|"tsx"|"py"|"rs"|"go"|"java"|"c"|"h"|"cpp"|"hpp"|"cs"|"rb"|"php"|"sh"|"json"|"yml"|"yaml"|"toml"|"html"|"htm"|"css"|"sql" => "code",
        "xls"|"xlsx"|"ods" => "spreadsheet",
        "ppt"|"pptx"|"odp" => "presentation",
        "doc"|"docx"|"odt"|"rtf" => "document",
        _ => "other",
    }
}

pub fn index_db_path() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("superfiles-by-don-pely").join("index.db"))
}

pub fn open_db() -> Result<Connection, String> {
    let path = index_db_path().ok_or("No cache directory available.".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let conn = Connection::open(&path).map_err(|e| format!("Could not open search index: {e}"))?;
    init_schema(&conn)?;
    Ok(conn)
}

pub fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS entries(
           id INTEGER PRIMARY KEY,
           path TEXT NOT NULL,
           name TEXT NOT NULL,
           name_folded TEXT NOT NULL,
           stem_folded TEXT NOT NULL,
           path_folded TEXT NOT NULL,
           parent_folded TEXT NOT NULL DEFAULT '',
           ext TEXT NOT NULL DEFAULT '',
           kind TEXT NOT NULL DEFAULT 'other',
           is_dir INTEGER NOT NULL DEFAULT 0,
           is_package INTEGER NOT NULL DEFAULT 0,
           is_symlink INTEGER NOT NULL DEFAULT 0,
           is_hidden INTEGER NOT NULL DEFAULT 0,
           is_noise INTEGER NOT NULL DEFAULT 0,
           size INTEGER,
           mtime_ms INTEGER NOT NULL DEFAULT 0,
           depth INTEGER NOT NULL DEFAULT 0
         );
         CREATE UNIQUE INDEX IF NOT EXISTS idx_entries_path ON entries(path);
         CREATE INDEX IF NOT EXISTS idx_entries_parent ON entries(parent_folded);
         CREATE INDEX IF NOT EXISTS idx_entries_ext ON entries(ext);
         CREATE INDEX IF NOT EXISTS idx_entries_kind ON entries(kind);
         CREATE INDEX IF NOT EXISTS idx_entries_mtime ON entries(mtime_ms);
         CREATE INDEX IF NOT EXISTS idx_entries_size ON entries(size);
         CREATE INDEX IF NOT EXISTS idx_entries_noise ON entries(is_noise, is_hidden);
         CREATE VIRTUAL TABLE IF NOT EXISTS entries_fts USING fts5(name_folded, content='entries', content_rowid='id', tokenize='trigram');
         CREATE TRIGGER IF NOT EXISTS entries_ai AFTER INSERT ON entries BEGIN
           INSERT INTO entries_fts(rowid, name_folded) VALUES (new.id, new.name_folded);
         END;
         CREATE TRIGGER IF NOT EXISTS entries_ad AFTER DELETE ON entries BEGIN
           INSERT INTO entries_fts(entries_fts, rowid, name_folded) VALUES('delete', old.id, old.name_folded);
         END;
         CREATE TRIGGER IF NOT EXISTS entries_au AFTER UPDATE OF name_folded ON entries BEGIN
           INSERT INTO entries_fts(entries_fts, rowid, name_folded) VALUES('delete', old.id, old.name_folded);
           INSERT INTO entries_fts(rowid, name_folded) VALUES (new.id, new.name_folded);
         END;",
    )
    .map_err(|e| format!("Could not initialize search index: {e}"))?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexStatus {
    pub state: String, // idle | building | ready | error
    pub entries: i64,
    pub roots: Vec<String>,
    pub message: String,
}

static STATUS: Mutex<Option<IndexStatus>> = Mutex::new(None);
static BUILDING: Mutex<bool> = Mutex::new(false);

pub fn status() -> IndexStatus {
    if let Ok(g) = STATUS.lock() {
        if let Some(s) = g.clone() {
            return s;
        }
    }
    let count = open_db()
        .and_then(|c| c.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string()))
        .unwrap_or(0);
    IndexStatus {
        state: if count > 0 { "ready".into() } else { "idle".into() },
        entries: count,
        roots: default_roots(),
        message: String::new(),
    }
}

fn set_status(s: IndexStatus) {
    if let Ok(mut g) = STATUS.lock() {
        *g = Some(s);
    }
}

pub fn default_roots() -> Vec<String> {
    let mut roots = Vec::new();
    if let Some(h) = dirs::home_dir() {
        roots.push(h.to_string_lossy().into_owned());
    }
    #[cfg(target_os = "macos")]
    roots.push("/Applications".to_string());
    roots
}

fn is_excluded(path: &Path, exclusions: &HashSet<String>) -> bool {
    // Whole-component, case-insensitive match (upstream IndexExclusions).
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy().to_lowercase();
        if exclusions.contains(&s) {
            return true;
        }
    }
    false
}

pub fn build_index(exclusions: Vec<String>) -> Result<IndexStatus, String> {
    let mut guard = BUILDING.lock().map_err(|e| e.to_string())?;
    if *guard {
        return Ok(IndexStatus { state: "building".into(), entries: 0, roots: default_roots(), message: "Index build already running.".into() });
    }
    *guard = true;
    let result = build_index_inner(&exclusions);
    *guard = false;
    result
}

fn build_index_inner(exclusions: &[String]) -> Result<IndexStatus, String> {
    let roots = default_roots();
    let excl: HashSet<String> = exclusions.iter().take(100).map(|s| s.to_lowercase()).collect();
    let noise_roots: Vec<PathBuf> = dirs::home_dir()
        .map(|h| h.join("Library"))
        .into_iter()
        .collect();

    let mut rows: Vec<IndexRow> = Vec::new();
    for root in &roots {
        let root_path = PathBuf::from(root);
        if !root_path.exists() {
            continue;
        }
        set_status(IndexStatus { state: "building".into(), entries: rows.len() as i64, roots: roots.clone(), message: format!("Indexing {root}…") });
        scan_dir(&root_path, &root_path, 0, false, false, &excl, &noise_roots, &mut rows);
    }

    // Folder sizes: aggregate bottom-up (children have larger depth; sort desc depth).
    let mut idx: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (i, r) in rows.iter().enumerate() {
        idx.insert(r.path_folded.clone(), i);
    }
    let order: Vec<usize> = {
        let mut v: Vec<usize> = (0..rows.len()).collect();
        v.sort_by_key(|&i| -(rows[i].depth));
        v
    };
    for &i in &order {
        if rows[i].is_dir {
            let prefix = format!("{}/", rows[i].path_folded.trim_end_matches('/'));
            let mut sum: i64 = 0;
            let mut known = false;
            for r in rows.iter() {
                if r.path_folded.starts_with(&prefix) {
                    if let Some(s) = r.size {
                        sum += s;
                        known = true;
                    }
                }
            }
            if known {
                rows[i].size = Some(sum);
            }
        }
    }

    let mut conn = open_db()?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM entries", []).map_err(|e| e.to_string())?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO entries(path,name,name_folded,stem_folded,path_folded,parent_folded,ext,kind,is_dir,is_package,is_symlink,is_hidden,is_noise,size,mtime_ms,depth)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            )
            .map_err(|e| e.to_string())?;
        for r in &rows {
            let stem = r.name.rsplit_once('.').map(|(a, _)| a).unwrap_or(&r.name).to_string();
            stmt.execute(params![
                r.path,
                r.name,
                r.name_folded,
                fold(&stem),
                r.path_folded,
                r.parent_folded,
                r.ext,
                r.kind,
                r.is_dir as i32,
                r.is_package as i32,
                r.is_symlink as i32,
                r.is_hidden as i32,
                r.is_noise as i32,
                r.size,
                r.mtime_ms,
                r.depth,
            ])
            .map_err(|e| e.to_string())?;
        }
    }
    tx.execute(
        "INSERT INTO meta(key,value) VALUES('built_at', strftime('%s','now')) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;

    let st = IndexStatus {
        state: "ready".into(),
        entries: rows.len() as i64,
        roots,
        message: "Index ready.".into(),
    };
    set_status(st.clone());
    Ok(st)
}

#[allow(clippy::too_many_arguments)]
fn scan_dir(
    dir: &Path,
    root: &Path,
    depth: i32,
    parent_hidden: bool,
    parent_noise: bool,
    exclusions: &HashSet<String>,
    noise_roots: &[PathBuf],
    rows: &mut Vec<IndexRow>,
) {
    let reader = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    let in_library = noise_roots.iter().any(|n| dir.starts_with(n));
    for item in reader.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let lower = name.to_lowercase();
        if depth > 0 && SKIP_DIRS.contains(&lower.as_str()) && ![".git"].contains(&lower.as_str()) {
            // node_modules/target/.cache pruned entirely at index time is wrong for
            // upstream (they are noise, not excluded) — so only prune nothing here;
            // handled by is_noise below. Kept for clarity, no continue.
        }
        if is_excluded(&path, exclusions) {
            continue;
        }
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let is_symlink = meta.file_type().is_symlink();
        let is_dir = meta.is_dir() && !is_symlink;
        let hidden = parent_hidden || name.starts_with('.');
        let noise_name = NOISE_NAMES.contains(&name.as_str());
        let is_noise = parent_noise || in_library || noise_name;
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is_package = is_dir && (ext == "app" || ext == "framework" || ext == "bundle");
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let size = if is_dir {
            None
        } else {
            Some(meta.len() as i64)
        };
        let path_str = path.to_string_lossy().into_owned();
        let parent_str = dir.to_string_lossy().into_owned();
        rows.push(IndexRow {
            path: path_str.clone(),
            name: name.clone(),
            name_folded: fold(&name),
            path_folded: fold(&path_str.replace('\\', "/")),
            ext: ext.clone(),
            kind: kind_of(&ext).to_string(),
            is_dir,
            is_package,
            is_symlink,
            is_hidden: hidden,
            is_noise,
            size,
            mtime_ms,
            depth: depth + 1,
            parent_folded: fold(&parent_str.replace('\\', "/")),
        });
        if is_dir {
            scan_dir(&path, root, depth + 1, hidden, is_noise, exclusions, noise_roots, rows);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ParsedQuery {
    pub terms: Vec<String>,
    pub excludes: Vec<String>,
    pub exts: Vec<String>,
    pub kinds: Vec<String>,
    pub min_size: Option<i64>,
    pub max_size: Option<i64>,
    pub min_mtime: Option<i64>,
    pub max_mtime: Option<i64>,
    pub scope_path: Option<String>,
    pub scope_name: Option<String>,
    pub regex_raw: Option<String>,
    pub case_sensitive: bool,
    pub include_hidden: bool,
    pub include_noise: bool,
}

pub fn split_terms(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut chars = q.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => in_q = !in_q,
            '\\' if in_q && matches!(chars.peek(), Some('"') | Some('\\')) => {
                cur.push(chars.next().unwrap());
            }
            ' ' | '\t' if !in_q => {
                if !cur.is_empty() {
                    out.push(cur.clone());
                    cur.clear();
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn parse_size_bound(s: &str) -> Option<i64> {
    let s = s.trim().to_lowercase();
    let units: [(&str, i64); 10] = [
        ("tib", 1 << 40), ("tb", 1_000_000_000_000),
        ("gib", 1 << 30), ("gb", 1_000_000_000),
        ("mib", 1 << 20), ("mb", 1_000_000),
        ("kib", 1 << 10), ("kb", 1000),
        ("b", 1),
        ("", 1),
    ];
    let num_end = s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len());
    let (num, unit) = s.split_at(num_end);
    let v: f64 = num.parse().ok()?;
    for (u, mult) in units {
        if unit == u {
            return Some((v * mult as f64) as i64);
        }
    }
    None
}

fn parse_modified_bound(spec: &str, now_ms: i64) -> (Option<i64>, Option<i64>) {
    let day = 86_400_000i64;
    let start_of_day = now_ms - (now_ms % day);
    match spec.to_lowercase().as_str() {
        "today" => (Some(start_of_day), None),
        "yesterday" => (Some(start_of_day - day), Some(start_of_day)),
        "thisweek" | "week" => (Some(now_ms - 7 * day), None),
        "thismonth" | "month" => (Some(now_ms - 30 * day), None),
        _ => {
            if let Some(rest) = spec.strip_prefix('<') {
                if let Some(n) = rest.strip_suffix('d') {
                    if let Ok(d) = n.parse::<i64>() {
                        return (Some(now_ms - d * day), None);
                    }
                }
            }
            if let Some(rest) = spec.strip_prefix('>') {
                if let Some(n) = rest.strip_suffix('d') {
                    if let Ok(d) = n.parse::<i64>() {
                        return (None, Some(now_ms - d * day));
                    }
                }
            }
            if let Some((a, b)) = spec.split_once("..") {
                let pa = parse_date_ms(a.trim());
                let pb = parse_date_ms(b.trim());
                return (pa, pb);
            }
            if let Some(d) = parse_date_ms(spec) {
                if spec.len() == 4 {
                    // whole year
                    let y = spec.parse::<i64>().unwrap_or(1970);
                    let start = days_from_civil(y, 1, 1) * day;
                    return (Some(start), Some(start + 365 * day));
                }
                return (Some(d), Some(d + day));
            }
            (None, None)
        }
    }
}

fn days_from_civil(y_in: i64, m: u32, d: u32) -> i64 {
    // Howard Hinnant days_from_civil (days since 1970-01-01 offset handled by +719468).
    let y = if m <= 2 { y_in - 1 } else { y_in };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn parse_date_ms(s: &str) -> Option<i64> {
    let mut parts = s.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    Some(days_from_civil(y, m, d) * 86_400_000)
}

const KIND_VALUES: &[(&str, &str)] = &[
    ("folder", "folder"), ("folders", "folder"), ("dir", "folder"), ("directory", "folder"), ("directories", "folder"),
    ("file", "file"), ("files", "file"),
    ("image", "image"), ("images", "image"), ("photo", "image"), ("photos", "image"), ("picture", "image"), ("pictures", "image"), ("pic", "image"),
    ("video", "video"), ("videos", "video"), ("movie", "video"), ("movies", "video"),
    ("audio", "audio"), ("music", "audio"), ("sound", "audio"), ("song", "audio"), ("songs", "audio"),
    ("doc", "document"), ("docs", "document"), ("document", "document"), ("documents", "document"), ("text", "document"),
    ("book", "book"), ("books", "book"), ("ebook", "book"), ("ebooks", "book"),
    ("comic", "comic"), ("comics", "comic"),
    ("code", "code"), ("source", "code"), ("src", "code"),
    ("archive", "archive"), ("archives", "archive"), ("zip", "archive"), ("compressed", "archive"),
    ("app", "app"), ("apps", "app"), ("application", "app"), ("applications", "app"),
    ("spreadsheet", "spreadsheet"), ("spreadsheets", "spreadsheet"),
    ("presentation", "presentation"), ("presentations", "presentation"), ("slides", "presentation"),
    ("diskimage", "diskimage"), ("diskimages", "diskimage"),
    ("pdf", "pdf"), ("pdfs", "pdf"),
];

fn size_word_range(w: &str) -> Option<(Option<i64>, Option<i64>)> {
    match w {
        "empty" => Some((Some(0), Some(0))),
        "tiny" => Some((None, Some(10_000))),
        "small" => Some((None, Some(1_000_000))),
        "medium" => Some((Some(1_000_000), Some(100_000_000))),
        "large" => Some((Some(100_000_000), Some(1_000_000_000))),
        "huge" => Some((Some(1_000_000_000), None)),
        _ => None,
    }
}

pub fn parse_query(raw: &str) -> ParsedQuery {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let mut q = ParsedQuery::default();
    for tok in split_terms(raw) {
        let lower = tok.to_lowercase();
        if let Some(v) = lower.strip_prefix("ext:").or_else(|| lower.strip_prefix("extension:")) {
            q.exts.extend(v.split([';', ',', '|']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
            continue;
        }
        if let Some(v) = lower.strip_prefix("kind:").or_else(|| lower.strip_prefix("type:")).or_else(|| lower.strip_prefix("is:")) {
            match KIND_VALUES.iter().find(|(k, _)| *k == v) {
                Some((_, canon)) => q.kinds.push(canon.to_string()),
                None => q.exts.push(v.to_string()),
            }
            continue;
        }
        if let Some(v) = lower.strip_prefix("size:") {
            if let Some((lo, hi)) = size_word_range(v) {
                if q.min_size.is_none() { q.min_size = lo; }
                if q.max_size.is_none() { q.max_size = hi; }
            } else if let Some((a, b)) = v.split_once("..") {
                q.min_size = parse_size_bound(a);
                q.max_size = parse_size_bound(b);
            } else if let Some(rest) = v.strip_prefix(">=") {
                q.min_size = parse_size_bound(rest);
            } else if let Some(rest) = v.strip_prefix("<=") {
                q.max_size = parse_size_bound(rest);
            } else if let Some(rest) = v.strip_prefix('>') {
                q.min_size = parse_size_bound(rest).map(|x| x + 1);
            } else if let Some(rest) = v.strip_prefix('<') {
                q.max_size = parse_size_bound(rest).map(|x| x - 1);
            } else {
                let x = parse_size_bound(v);
                q.min_size = x;
                q.max_size = x;
            }
            continue;
        }
        if let Some(v) = lower
            .strip_prefix("modified:")
            .or_else(|| lower.strip_prefix("mod:"))
            .or_else(|| lower.strip_prefix("date:"))
            .or_else(|| lower.strip_prefix("dm:"))
        {
            let (lo, hi) = parse_modified_bound(v, now_ms);
            q.min_mtime = lo;
            q.max_mtime = hi;
            continue;
        }
        if tok.to_lowercase().starts_with("in:") {
            let v = &tok[3..];
            if v.starts_with('/') || v.starts_with('~') || v.contains('/') || v.contains('\\') {
                let expanded = if let Some(rest) = v.strip_prefix('~') {
                    dirs::home_dir()
                        .map(|h| h.join(rest.trim_start_matches('/')).to_string_lossy().into_owned())
                        .unwrap_or_else(|| v.to_string())
                } else {
                    v.to_string()
                };
                q.scope_path = Some(expanded);
            } else {
                q.scope_name = Some(fold(v));
            }
            continue;
        }
        if let Some(v) = lower.strip_prefix("regex:").or_else(|| lower.strip_prefix("re:")) {
            if v.chars().count() <= 500 {
                q.regex_raw = Some(if q.case_sensitive { tok[tok.to_lowercase().find(':').unwrap() + 1..].to_string() } else { v.to_string() });
            }
            continue;
        }
        if lower == "case:" || lower == "case:yes" || lower == "case:on" || lower == "case:match" || lower == "case:sensitive" {
            q.case_sensitive = true;
            continue;
        }
        if lower.starts_with("case:") {
            continue;
        }
        if let Some(stripped) = tok.strip_prefix('!').or_else(|| tok.strip_prefix('-')) {
            if !stripped.is_empty() {
                q.excludes.push(fold(stripped));
            }
            continue;
        }
        if let Some(rest) = tok.strip_prefix("*.") {
            if !rest.contains('*') {
                let parts: Vec<&str> = rest.split('.').collect();
                q.exts.push(parts.last().unwrap_or(&"").to_lowercase());
                if parts.len() > 1 {
                    q.terms.push(fold(&parts[..parts.len() - 1].join(".")));
                }
            }
            continue;
        }
        // Plain term (may be a/b path term — handled in matching via terms containing '/').
        q.terms.push(tok.clone());
    }

    // Inclusion rules (upstream finish()).
    let noise_words = ["library", "node_modules", "caches", "deriveddata", "pods", ".git"];
    let build_words = ["target", "dist", "build", "bin", "obj", "out", "coverage"];
    let mut include_hidden = false;
    let mut include_noise = false;
    for t in &q.terms {
        if t.starts_with('.') {
            include_hidden = true;
        }
        if noise_words.contains(&fold(t).as_str()) {
            include_noise = true;
        }
        for part in t.split('/') {
            if part.starts_with('.') {
                include_hidden = true;
            }
        }
    }
    if let Some(sn) = &q.scope_name {
        if sn.starts_with('.') || noise_words.contains(&sn.as_str()) {
            include_hidden = true;
        }
        if noise_words.contains(&sn.as_str()) {
            include_noise = true;
        }
        if build_words.contains(&sn.as_str()) {
            include_noise = true;
        }
    }
    q.include_hidden = include_hidden;
    q.include_noise = include_noise;
    q
}

fn position_score(term_folded: &str, name_folded: &str, name_raw: &str, case_sensitive: bool) -> i64 {
    let (needle, hay) = if case_sensitive {
        (term_folded.to_string(), name_raw.to_string())
    } else {
        (term_folded.to_string(), name_folded.to_string())
    };
    if hay == needle {
        return 120;
    }
    if hay.starts_with(&needle) {
        return 70;
    }
    // After space - _ . boundary.
    let bytes = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.len() <= bytes.len() {
        for i in 0..=bytes.len() - nb.len() {
            if &bytes[i..i + nb.len()] == nb {
                if i == 0 {
                    return 70;
                }
                let prev = bytes[i - 1] as char;
                if matches!(prev, ' ' | '-' | '_' | '.') {
                    return 45;
                }
                return 20;
            }
        }
    }
    0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub entry: Entry,
    pub score: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub hits: Vec<SearchHit>,
    pub total: i64,
    pub chips: Vec<String>,
}

pub fn search_index(raw_query: &str, limit: usize) -> Result<SearchResult, String> {
    let q = parse_query(raw_query);
    let conn = open_db()?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    // Candidate narrowing: FTS trigram for first term >=3 chars (folded).
    let first_folded = q.terms.first().map(|t| fold(t)).unwrap_or_default();
    let mut sql = String::from(
        "SELECT id,path,name,name_folded,path_folded,parent_folded,ext,kind,is_dir,is_package,is_symlink,is_hidden,is_noise,size,mtime_ms,depth FROM entries WHERE 1=1",
    );
    let mut binds: Vec<rusqlite::types::Value> = Vec::new();
    if first_folded.chars().count() >= 3 && q.regex_raw.is_none() {
        sql = String::from(
            "SELECT e.id,e.path,e.name,e.name_folded,e.path_folded,e.parent_folded,e.ext,e.kind,e.is_dir,e.is_package,e.is_symlink,e.is_hidden,e.is_noise,e.size,e.mtime_ms,e.depth \
             FROM entries e JOIN entries_fts f ON f.rowid = e.id WHERE entries_fts MATCH ?1",
        );
        binds.push(rusqlite::types::Value::Text(format!("\"{}\"", first_folded.replace('"', ""))));
    }
    if !q.include_hidden {
        sql.push_str(" AND is_hidden = 0");
    }
    if !q.include_noise {
        sql.push_str(" AND is_noise = 0");
    }
    if let Some(sp) = &q.scope_path {
        sql.push_str(" AND (path = ? OR path_folded LIKE ? ESCAPE '\\')");
        binds.push(rusqlite::types::Value::Text(sp.clone()));
        binds.push(rusqlite::types::Value::Text(format!("{}%", fold(sp).trim_end_matches('/'))));
    }
    if let Some(sn) = &q.scope_name {
        sql.push_str(" AND parent_folded LIKE ?");
        binds.push(rusqlite::types::Value::Text(format!("%/{}/%", sn)));
    }
    if !q.exts.is_empty() {
        let ph: Vec<String> = q.exts.iter().enumerate().map(|(i, _)| format!("?{}", binds.len() + i + 1)).collect();
        sql.push_str(&format!(" AND ext IN ({})", ph.join(",")));
        for e in &q.exts {
            binds.push(rusqlite::types::Value::Text(e.to_lowercase()));
        }
    }
    if !q.kinds.is_empty() {
        let mut conds: Vec<String> = Vec::new();
        for k in &q.kinds {
            match k.as_str() {
                "folder" => conds.push("is_dir = 1".into()),
                "file" => conds.push("is_dir = 0".into()),
                "app" => conds.push("(is_package = 1 AND ext = 'app')".into()),
                "pdf" => conds.push("ext = 'pdf'".into()),
                "spreadsheet" => conds.push("kind = 'spreadsheet'".into()),
                "presentation" => conds.push("kind = 'presentation'".into()),
                "diskimage" => conds.push("(ext IN ('dmg','iso','img'))".into()),
                other => {
                    conds.push(format!("kind = ?{}", binds.len() + 1));
                    binds.push(rusqlite::types::Value::Text(other.to_string()));
                }
            }
        }
        if !conds.is_empty() {
            sql.push_str(&format!(" AND ({})", conds.join(" OR ")));
        }
    }
    if let Some(v) = q.min_size {
        sql.push_str(&format!(" AND size >= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.max_size {
        sql.push_str(&format!(" AND size <= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.min_mtime {
        sql.push_str(&format!(" AND mtime_ms >= ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }
    if let Some(v) = q.max_mtime {
        sql.push_str(&format!(" AND mtime_ms < ?{}", binds.len() + 1));
        binds.push(rusqlite::types::Value::Integer(v));
    }

    let mut stmt = conn.prepare(&sql).map_err(|e| format!("Search failed: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(binds.iter()), |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, i64>(10)?,
                row.get::<_, i64>(11)?,
                row.get::<_, i64>(12)?,
                row.get::<_, Option<i64>>(13)?,
                row.get::<_, i64>(14)?,
                row.get::<_, i64>(15)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let regex_obj = q.regex_raw.as_ref().map(|pat| {
        if q.case_sensitive {
            regex::Regex::new(pat).ok()
        } else {
            regex::RegexBuilder::new(pat).case_insensitive(true).build().ok()
        }
    });
    let mut hits: Vec<(String, String, String, String, String, String, String, i64, i64, i64, i64, i64, Option<i64>, i64, i64)> = Vec::new();
    for r in rows.flatten() {
        hits.push(r);
    }
    if q.regex_raw.is_some() && matches!(regex_obj, Some(None)) {
        return Ok(SearchResult { hits: vec![], total: 0, chips: vec![] });
    }

    let mut scored: Vec<SearchHit> = Vec::new();
    let mut total_matched: i64 = 0;
    for (path, name, name_folded, path_folded, parent_folded, ext, kind, is_dir, is_package, _sym, _hidden, _noise, size, mtime_ms, depth) in hits {
        let mut ok = true;
        let mut score: i64 = 1000;
        // Excludes.
        for ex in &q.excludes {
            if name_folded.contains(ex.as_str()) {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        // Terms: AND of substrings; a/b: ancestors match leading parts, name matches last.
        for (ti, term) in q.terms.iter().enumerate() {
            if term.contains('/') {
                let parts: Vec<&str> = term.split('/').collect();
                let (ancestors, last) = parts.split_at(parts.len() - 1);
                let last_folded = fold(last[0]);
                let name_ok = if q.case_sensitive {
                    name.contains(last[0])
                } else {
                    name_folded.contains(&last_folded)
                };
                if !name_ok {
                    ok = false;
                    break;
                }
                let mut path_ok = true;
                for a in ancestors {
                    if !parent_folded.contains(&fold(a)) {
                        path_ok = false;
                        break;
                    }
                }
                if !path_ok {
                    ok = false;
                    break;
                }
                score += position_score(&last_folded, &name_folded, &name, q.case_sensitive) + 20 + 4096;
                continue;
            }
            if let Some(re) = &regex_obj {
                if let Some(re) = re {
                    if !re.is_match(&name) {
                        ok = false;
                        break;
                    }
                    score += 10;
                    continue;
                }
            }
            let tf = fold(term);
            let hit = if q.case_sensitive {
                name.contains(term)
            } else {
                name_folded.contains(&tf)
            };
            if !hit {
                ok = false;
                break;
            }
            if ti == 0 {
                score += position_score(&tf, &name_folded, &name, q.case_sensitive);
            } else {
                score += 10;
            }
        }
        if !ok {
            continue;
        }
        if let Some(re) = &regex_obj {
            if q.terms.is_empty() {
                if let Some(re) = re {
                    if !re.is_match(&name) {
                        continue;
                    }
                    score += 10;
                } else {
                    continue;
                }
            }
        }
        let age = now_ms - mtime_ms;
        if age < 86_400_000 {
            score += 12;
        } else if age < 7 * 86_400_000 {
            score += 8;
        } else if age < 30 * 86_400_000 {
            score += 4;
        }
        if is_package == 1 {
            score += 10;
        } else if is_dir == 1 {
            score += 4;
        }
        score -= depth * 2 + (name.chars().count() as i64) / 6;
        total_matched += 1;
        let entry = Entry {
            name: name.clone(),
            path: path.clone(),
            is_dir: is_dir == 1,
            is_symlink: _sym == 1,
            size: size.map(|v| v.max(0) as u64),
            modified_ms: Some(mtime_ms as i128),
            extension: if ext.is_empty() { None } else { Some(ext.clone()) },
            created_ms: None,
            child_count: None,
            width: None,
            height: None,
        };
        let _ = (path_folded, parent_folded, kind);
        scored.push(SearchHit { entry, score });
    }
    scored.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.entry.path.cmp(&b.entry.path)));
    scored.truncate(limit.max(1));
    Ok(SearchResult {
        total: total_matched,
        hits: scored,
        chips: build_chips(&q),
    })
}

fn build_chips(q: &ParsedQuery) -> Vec<String> {
    let mut chips = Vec::new();
    for k in &q.kinds {
        chips.push(match k.as_str() {
            "video" => "Movies".into(),
            "image" => "Images".into(),
            "folder" => "Folders".into(),
            "file" => "Files".into(),
            other => other.to_string(),
        });
    }
    for e in &q.exts {
        chips.push(format!(".{}", e));
    }
    if let Some(v) = q.min_size {
        if v > 0 {
            chips.push(format!("Over {}", crate::fs_engine::format_bytes_pub(v as u64)));
        }
    }
    chips
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_strips_case_and_accents() {
        assert_eq!(fold("Café"), fold("cafe"));
        assert_eq!(fold("FILE.TXT"), "file.txt");
    }

    #[test]
    fn parse_filters() {
        let q = parse_query("kind:video size:>500mb café !draft");
        assert_eq!(q.kinds, vec!["video"]);
        assert_eq!(q.min_size, Some(500_000_001));
        assert_eq!(q.excludes.len(), 1);
        let q2 = parse_query("*.tar.gz");
        assert!(q2.exts.contains(&"gz".to_string()));
        let q3 = parse_query("modified:<7d");
        assert!(q3.min_mtime.is_some());
        let q4 = parse_query("size:empty");
        assert_eq!((q4.min_size, q4.max_size), (Some(0), Some(0)));
    }

    #[test]
    fn kind_app_needs_package_and_app_ext() {
        // kind:app cond in SQL is (is_package=1 AND ext='app'); here just url-check kinds parse.
        let q = parse_query("kind:app");
        assert!(q.kinds.contains(&"app".to_string()));
    }
}
