// Super Files by Don PELY
// Copyright (C) 2026 Don PELY
//
// This program is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or (at your
// option) any later version, WITH the additional term in GPLv3 section
// 7(b) requiring preservation of the author attribution
// "Super Files by Don PELY — Copyright (C) 2026 Don PELY" in this material
// and in Appropriate Legal Notices. See NOTICE.md.
// This program is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
// General Public License for more details.

//! Compare & Sync two folder trees (GitHub #41). Port of upstream
//! `FolderCompare`/`CompareController` decisions:
//! - differences by relative path; only the topmost missing item is listed
//! - files compare by size, then content (opt-in checkbox) or date (2 s
//!   tolerance); links compare by target; case-insensitive name matching,
//!   with `a`/`A` clashes reported as unknown (never guessed)
//! - unreadable folders are "unknown", never "empty": sync leaves them alone
//! - refusals up front: unreadable side, or one side inside the other
//! - stops at 300,000 items per side and says the list is incomplete

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const ITEM_LIMIT: usize = 300_000;
pub const DATE_TOLERANCE_S: i64 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompareItem {
    pub is_dir: bool,
    pub is_link: bool,
    pub size: i64,
    pub modified_ms: i64,
    /// Relative path as spelled on its own side.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    pub id: String,
    pub kind: String, // onlyLeft|onlyRight|leftNewer|rightNewer|changed|kindsDiffer|unknown
    pub left: Option<CompareItem>,
    pub right: Option<CompareItem>,
    pub left_path: String,
    pub right_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompareResult {
    pub differences: Vec<Difference>,
    pub identical: usize,
    pub scanned: usize,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

impl CompareResult {
    pub fn is_complete(&self) -> bool {
        !self.truncated && self.failure.is_none()
    }
}

#[derive(Default)]
struct Scan {
    items: HashMap<String, CompareItem>,
    unknown: HashMap<String, String>,
    truncated: bool,
}

/// Whether one path is the other or inside it (separator-aware).
pub fn nested_paths(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> String {
        s.trim_end_matches(['/', '\\']).to_string()
    }
    let (a, b) = (norm(a), norm(b));
    a == b || a.starts_with(&format!("{}/", b)) || a.starts_with(&format!("{}\\", b)) || b.starts_with(&format!("{}/", a)) || b.starts_with(&format!("{}\\", a))
}

fn real_path(p: &str) -> String {
    std::fs::canonicalize(p)
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_else(|_| p.to_string())
}

fn scan_side(root: &Path, include_hidden: bool, ignoring_case: bool) -> Scan {
    let mut scan = Scan::default();
    fn walk(
        dir: &Path,
        root: &Path,
        include_hidden: bool,
        ignoring_case: bool,
        scan: &mut Scan,
    ) {
        if scan.items.len() >= ITEM_LIMIT {
            scan.truncated = true;
            return;
        }
        let rd = match std::fs::read_dir(dir) {
            Ok(r) => r,
            Err(_) => return,
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if scan.items.len() >= ITEM_LIMIT {
                scan.truncated = true;
                return;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".DS_Store" {
                continue;
            }
            let path = entry.path();
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let ft = meta.file_type();
            let is_link = ft.is_symlink();
            let is_dir = meta.is_dir() && !is_link;
            if !ft.is_file() && !is_dir && !is_link {
                continue; // sockets/pipes/devices left out (upstream)
            }
            if !include_hidden && name.starts_with('.') {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| name.clone());
            let key = if ignoring_case { rel.to_lowercase() } else { rel.clone() };
            if let Some(other) = scan.items.get(&key) {
                if other.path != rel {
                    scan.unknown.entry(key).or_insert_with(|| {
                        format!("“{}” and “{}” differ only in case; the other side can't tell them apart", other.path, rel)
                    });
                    continue;
                }
            }
            // A folder that can't be read would look empty: unknown, not missing.
            let mut unreadable = false;
            if is_dir {
                match std::fs::read_dir(&path) {
                    Ok(rd2) => {
                        // Probe readability without consuming the walk below
                        // (the recursive call re-reads; cheap enough here).
                        drop(rd2);
                    }
                    Err(_) => {
                        unreadable = true;
                    }
                }
                if unreadable {
                    scan.unknown.entry(key.clone()).or_insert_with(|| format!("“{}” can't be read", rel));
                }
            }
            let modified_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            scan.items.insert(
                key,
                CompareItem {
                    is_dir,
                    is_link,
                    size: if is_dir { 0 } else { meta.len() as i64 },
                    modified_ms,
                    path: rel,
                },
            );
            if is_dir && !unreadable {
                walk(&path, root, include_hidden, ignoring_case, scan);
            }
        }
    }
    walk(root, root, include_hidden, ignoring_case, &mut scan);
    scan
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    use std::io::Read as _;
    let (mut fa, mut fb) = match (std::fs::File::open(a), std::fs::File::open(b)) {
        (Ok(x), Ok(y)) => (x, y),
        _ => return false,
    };
    // Refuse non-regular files (fds opened follow links only after the
    // caller's symlink_metadata already classified them; compare reads
    // sides by their scanned relative paths, which are regular files).
    let mut ba = vec![0u8; 1 << 20];
    let mut bb = vec![0u8; 1 << 20];
    loop {
        let (na, nb) = match (fa.read(&mut ba), fb.read(&mut bb)) {
            (Ok(x), Ok(y)) => (x, y),
            _ => return false,
        };
        if na != nb {
            return false;
        }
        if na == 0 {
            return true;
        }
        if ba[..na] != bb[..nb] {
            return false;
        }
    }
}

fn parent_rel(key: &str) -> String {
    match key.rfind('/') {
        Some(i) => key[..i].to_string(),
        None => String::new(),
    }
}

/// Compare two trees. `contents` = read same-size file pairs byte-for-byte.
pub fn compare(left: &Path, right: &Path, contents: bool, include_hidden: bool) -> CompareResult {
    let mut result = CompareResult::default();
    // Refusals (upstream `refusal`): unreadable side, or nested sides by
    // real path (a folder can't be copied into itself).
    for (root, other) in [(left, right), (right, left)] {
        let _ = other;
        match std::fs::read_dir(root) {
            Ok(_) => {}
            Err(_) => {
                let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.to_string_lossy().into_owned());
                result.failure = Some(format!("“{}” can't be read.", name));
                return result;
            }
        }
    }
    let lr = real_path(&left.to_string_lossy());
    let rr = real_path(&right.to_string_lossy());
    if nested_paths(&lr, &rr) {
        result.failure = Some("A folder can't be copied into itself".to_string());
        return result;
    }

    // Case-insensitive name matching (upstream): unless BOTH volumes are
    // case-sensitive. We can't query that portably, so: Windows/macOS
    // default volumes are case-insensitive; Linux usually case-sensitive.
    // Rule: ignore case on Windows/macOS, exact on Linux.
    let ignoring_case = cfg!(any(windows, target_os = "macos"));
    let lscan = scan_side(left, include_hidden, ignoring_case);
    let rscan = scan_side(right, include_hidden, ignoring_case);
    result.scanned = lscan.items.len() + rscan.items.len();
    result.truncated = lscan.truncated || rscan.truncated;

    let mut unknown: HashMap<String, String> = lscan.unknown.clone();
    for (k, v) in &rscan.unknown {
        unknown.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let mut keys: Vec<String> = lscan
        .items
        .keys()
        .chain(rscan.items.keys())
        .chain(unknown.keys())
        .cloned()
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    keys.sort();

    let inside_unknown = |key: &str, unknown: &HashMap<String, String>| -> bool {
        let mut p = parent_rel(key);
        while !p.is_empty() {
            if unknown.contains_key(&p) {
                return true;
            }
            p = parent_rel(&p);
        }
        false
    };
    let parent_shared = |key: &str| -> bool {
        let parent = parent_rel(key);
        if parent.is_empty() {
            return true;
        }
        let li = lscan.items.get(&parent);
        let ri = rscan.items.get(&parent);
        matches!((li, ri), (Some(l), Some(r)) if l.is_dir && r.is_dir && !l.is_link && !r.is_link)
            && !unknown.contains_key(&parent)
    };

    for key in &keys {
        if inside_unknown(key, &unknown) {
            continue;
        }
        let l = lscan.items.get(key);
        let r = rscan.items.get(key);
        if let Some(note) = unknown.get(key) {
            result.differences.push(Difference {
                id: l.map(|x| x.path.clone()).or_else(|| r.map(|x| x.path.clone())).unwrap_or_else(|| key.clone()),
                kind: "unknown".to_string(),
                left: l.cloned(),
                right: r.cloned(),
                left_path: l.map(|x| x.path.clone()).unwrap_or_else(|| r.map(|x| x.path.clone()).unwrap_or_else(|| key.clone())),
                right_path: r.map(|x| x.path.clone()).unwrap_or_else(|| l.map(|x| x.path.clone()).unwrap_or_else(|| key.clone())),
                note: Some(note.clone()),
            });
            continue;
        }
        if !parent_shared(key) {
            continue;
        }
        match (l, r) {
            (Some(li), None) => {
                result.differences.push(Difference {
                    id: li.path.clone(),
                    kind: "onlyLeft".to_string(),
                    left: Some(li.clone()),
                    right: None,
                    left_path: li.path.clone(),
                    right_path: li.path.clone(),
                    note: None,
                });
            }
            (None, Some(ri)) => {
                result.differences.push(Difference {
                    id: ri.path.clone(),
                    kind: "onlyRight".to_string(),
                    left: None,
                    right: Some(ri.clone()),
                    left_path: ri.path.clone(),
                    right_path: ri.path.clone(),
                    note: None,
                });
            }
            (Some(li), Some(ri)) => {
                if li.is_dir != ri.is_dir || li.is_link != ri.is_link {
                    result.differences.push(Difference {
                        id: li.path.clone(),
                        kind: "kindsDiffer".to_string(),
                        left: Some(li.clone()),
                        right: Some(ri.clone()),
                        left_path: li.path.clone(),
                        right_path: ri.path.clone(),
                        note: None,
                    });
                    continue;
                }
                if li.is_dir && !li.is_link {
                    result.identical += 1;
                    continue;
                }
                // Files (or links).
                let gap_s = (li.modified_ms - ri.modified_ms) / 1000;
                let same_date = gap_s.abs() <= DATE_TOLERANCE_S;
                let same = if li.is_link {
                    let lt = std::fs::read_link(left.join(&li.path)).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                    let rt = std::fs::read_link(right.join(&ri.path)).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                    lt == rt
                } else if li.size != ri.size {
                    false
                } else if contents {
                    same_bytes(&left.join(&li.path), &right.join(&ri.path))
                } else {
                    same_date
                };
                if same {
                    result.identical += 1;
                } else {
                    result.differences.push(Difference {
                        id: li.path.clone(),
                        kind: if same_date {
                            "changed".to_string()
                        } else if gap_s > 0 {
                            "leftNewer".to_string()
                        } else {
                            "rightNewer".to_string()
                        },
                        left: Some(li.clone()),
                        right: Some(ri.clone()),
                        left_path: li.path.clone(),
                        right_path: ri.path.clone(),
                        note: None,
                    });
                }
            }
            (None, None) => {}
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "superfiles-compare-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn write_at(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    #[test]
    fn classifies_differences() {
        let root = test_root("classify");
        let left = root.join("L");
        let right = root.join("R");
        std::fs::create_dir_all(left.join("sub")).unwrap();
        std::fs::create_dir_all(right.join("sub")).unwrap();
        write_at(&left, "only-left.txt", "L");
        write_at(&right, "only-right.txt", "R");
        write_at(&left, "same.txt", "same body");
        write_at(&right, "same.txt", "same body");
        write_at(&left, "sub/file.txt", "newer");
        write_at(&right, "sub/file.txt", "older!");
        // newer on the left: bump mtime forward by rewriting + touch via filetime-less trick:
        // both written now; force left newer by sleeping is flaky — instead make sizes differ
        // and contents mode off + dates equal => changed.
        write_at(&left, ".hidden.txt", "h");
        write_at(&left, "nodeep/only.txt", "deep missing folder is topmost");
        write_at(&right, "conflict", "file");
        std::fs::create_dir_all(right.join("conflict-dir")).unwrap();
        write_at(&left, "conflict-dir", "file-vs-dir");

        let res = compare(&left, &right, false, false);
        assert!(res.is_complete(), "failure={:?}", res.failure);
        let kinds: HashMap<String, String> = res.differences.iter().map(|d| (d.id.clone(), d.kind.clone())).collect();
        assert_eq!(kinds.get("only-left.txt").map(|s| s.as_str()), Some("onlyLeft"));
        assert_eq!(kinds.get("only-right.txt").map(|s| s.as_str()), Some("onlyRight"));
        assert!(!kinds.contains_key("same.txt"), "identical files are not listed");
        assert!(kinds.contains_key("sub/file.txt"), "differing file at same size+date tolerance listed: {:?}", kinds);
        assert!(!kinds.contains_key(".hidden.txt"), "hidden excluded by default");
        assert_eq!(kinds.get("nodeep").map(|s| s.as_str()), Some("onlyLeft"), "topmost missing folder only");
        assert!(!kinds.contains_key("nodeep/only.txt"));
        assert_eq!(kinds.get("conflict-dir").map(|s| s.as_str()), Some("kindsDiffer"));

        let res_hidden = compare(&left, &right, false, true);
        assert!(res_hidden.differences.iter().any(|d| d.id == ".hidden.txt"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn refusal_for_nested_and_unreadable() {
        let root = test_root("refuse");
        let left = root.join("L");
        std::fs::create_dir_all(left.join("inner")).unwrap();
        let res = compare(&left, &left.join("inner"), false, false);
        assert_eq!(res.failure.as_deref(), Some("A folder can't be copied into itself"));
        let res = compare(&root.join("missing"), &left, false, false);
        assert!(res.failure.unwrap().contains("can't be read"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sync_defaults_and_plan() {
        use crate::transfer::{sync_default_action, sync_plan, SyncAction, SyncDirection};
        assert_eq!(sync_default_action("onlyLeft", SyncDirection::BothWays, false), SyncAction::CopyRight);
        assert_eq!(sync_default_action("leftNewer", SyncDirection::BothWays, false), SyncAction::CopyRight);
        assert_eq!(sync_default_action("rightNewer", SyncDirection::BothWays, false), SyncAction::CopyLeft);
        assert_eq!(sync_default_action("changed", SyncDirection::BothWays, false), SyncAction::Skip);
        assert_eq!(sync_default_action("onlyRight", SyncDirection::LeftToRight, true), SyncAction::TrashRight);
        assert_eq!(sync_default_action("onlyRight", SyncDirection::LeftToRight, false), SyncAction::Skip);
        assert_eq!(sync_default_action("unknown", SyncDirection::BothWays, true), SyncAction::Skip);

        let diffs = vec![
            Difference { id: "a.txt".into(), kind: "onlyLeft".into(), left: Some(CompareItem { is_dir: false, is_link: false, size: 1, modified_ms: 0, path: "a.txt".into() }), right: None, left_path: "a.txt".into(), right_path: "a.txt".into(), note: None },
            Difference { id: "b.txt".into(), kind: "leftNewer".into(), left: Some(CompareItem { is_dir: false, is_link: false, size: 2, modified_ms: 9, path: "b.txt".into() }), right: Some(CompareItem { is_dir: false, is_link: false, size: 1, modified_ms: 0, path: "b.txt".into() }), left_path: "b.txt".into(), right_path: "b.txt".into(), note: None },
            Difference { id: "c".into(), kind: "kindsDiffer".into(), left: Some(CompareItem { is_dir: true, is_link: false, size: 0, modified_ms: 0, path: "c".into() }), right: Some(CompareItem { is_dir: false, is_link: false, size: 1, modified_ms: 0, path: "c".into() }), left_path: "c".into(), right_path: "c".into(), note: None },
            Difference { id: "d.txt".into(), kind: "unknown".into(), left: None, right: None, left_path: "d.txt".into(), right_path: "d.txt".into(), note: Some("nope".into()) },
        ];
        let mut actions = HashMap::new();
        actions.insert("a.txt".to_string(), SyncAction::CopyRight);
        actions.insert("b.txt".to_string(), SyncAction::CopyRight); // replace (both sides exist)
        actions.insert("c".to_string(), SyncAction::CopyRight); // kindsDiffer replace
        actions.insert("d.txt".to_string(), SyncAction::CopyRight); // illegal for unknown -> skipped
        let plan = sync_plan(&diffs, &actions, Path::new("/L"), Path::new("/R"));
        assert_eq!(plan.copy_to_right.len(), 1);
        assert_eq!(plan.replace_to_right.len(), 2);
        assert_eq!(plan.replaces_other_kind, 1);
        assert_eq!(plan.total(), 3);
    }

}
