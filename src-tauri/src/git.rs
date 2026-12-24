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

//! Read-only Git helpers for the inspector and file badges (IMP-053, Git rows).
//!
//! Safety: browsing a repository never runs repository-configured programs.
//! Every git call uses `-c core.hooksPath` pointing at the null device and
//! `-c core.fsmonitor=false`, diffs pass `--no-ext-diff --no-textconv`, and git
//! runs with optional locks and terminal prompts off. Nothing here writes to the
//! repository.

use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const MAX_CHANGES: usize = 4000;
pub const MAX_DIFF_BYTES: usize = 300 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GitChange {
    /// Absolute path on disk (root joined with the repository-relative path).
    pub path: String,
    /// Repository-relative path with forward slashes (as git reports it).
    pub rel: String,
    /// Single badge letter: M A D R C U (untracked) ! (conflict).
    pub status: String,
    /// Raw two-character porcelain code (index + worktree).
    pub code: String,
    pub staged: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitInfo {
    pub root: String,
    pub branch: String,
    pub changes: Vec<GitChange>,
    pub total_changes: usize,
    pub truncated: bool,
}

fn hooks_null() -> String {
    if cfg!(windows) {
        "core.hooksPath=NUL".to_string()
    } else {
        "core.hooksPath=/dev/null".to_string()
    }
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", &hooks_null(), "-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false"])
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Walk up from `start` (folder or file) to the first folder holding `.git`.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    if !start.exists() {
        return None;
    }
    let mut cur = if start.is_file() {
        start.parent()?.to_path_buf()
    } else {
        start.to_path_buf()
    };
    for _ in 0..64 {
        if cur.join(".git").exists() {
            return Some(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

fn status_char(code: &str) -> char {
    if code == "??" {
        return 'U';
    }
    if code.contains('U') || code == "AA" || code == "DD" {
        return '!';
    }
    let idx = code.chars().next().unwrap_or(' ');
    let wt = code.chars().nth(1).unwrap_or(' ');
    let c = if wt != ' ' { wt } else { idx };
    match c {
        'M' => 'M',
        'A' => 'A',
        'D' => 'D',
        'R' => 'R',
        'C' => 'C',
        'T' => 'M',
        '?' => 'U',
        _ => 'M',
    }
}

/// Parse `git status --porcelain=v1 -z --untracked-files=all` output.
pub fn parse_porcelain(root: &Path, raw: &str) -> (Vec<GitChange>, usize, bool) {
    let mut out = Vec::new();
    let mut total = 0usize;
    let mut parts = raw.split('\0');
    while let Some(rec) = parts.next() {
        if rec.len() < 4 {
            continue;
        }
        let code = &rec[..2];
        let rel = &rec[3..];
        if rel.is_empty() {
            continue;
        }
        if code.starts_with('R') || code.starts_with('C') {
            // The next NUL record is the original path.
            let _ = parts.next();
        }
        total += 1;
        if out.len() >= MAX_CHANGES {
            continue;
        }
        let staged = code != "??" && code.chars().next().map(|c| c != ' ').unwrap_or(false);
        // Porcelain rel paths always use '/'; join component-wise so the absolute
        // path uses the OS separator consistently (Windows join("src/a.rs") would
        // otherwise mix '\' after the root with '/' inside, breaking compares).
        let abs = rel
            .split('/')
            .fold(root.to_path_buf(), |acc, comp| acc.join(comp));
        out.push(GitChange {
            path: abs.to_string_lossy().into_owned(),
            rel: rel.to_string(),
            status: status_char(code).to_string(),
            code: code.to_string(),
            staged,
        });
    }
    let truncated = total > out.len();
    (out, total, truncated)
}

/// Repository branch, root, and changed files for `path` (folder or file).
pub fn git_info(path: &Path) -> Option<GitInfo> {
    let root = find_root(path)?;
    let branch = git(&root, &["symbolic-ref", "--short", "HEAD"])
        .and_then(|s| {
            let t = s.trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        })
        .or_else(|| {
            git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).and_then(|s| {
                let t = s.trim().to_string();
                if t.is_empty() || t == "HEAD" {
                    None
                } else {
                    Some(t)
                }
            })
        })
        .unwrap_or_else(|| "detached".to_string());
    let raw = git(&root, &["status", "--porcelain=v1", "-z", "--untracked-files=all"]).unwrap_or_default();
    let (changes, total_changes, truncated) = parse_porcelain(&root, &raw);
    Some(GitInfo {
        root: root.to_string_lossy().into_owned(),
        branch,
        changes,
        total_changes,
        truncated,
    })
}

fn truncate_utf8(s: &mut String, max: usize) {
    if s.len() <= max {
        return;
    }
    let mut cut = max;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
    s.push_str("\n… (diff truncated)");
}

/// Unified text diff for one file inside its repository (or its full content
/// as added lines when the file is untracked). Errors when outside a repo.
pub fn git_diff(path: &Path) -> Result<String, String> {
    if !path.exists() {
        return Err("The file is not there any more.".to_string());
    }
    let root = find_root(path).ok_or_else(|| "Not inside a Git repository.".to_string())?;
    let rel = path
        .strip_prefix(&root)
        .map_err(|_| "The file is not inside the repository folder.".to_string())?;
    let rel_s = rel.to_string_lossy().replace('\\', "/");
    let mut text = git(
        &root,
        &["diff", "HEAD", "--no-ext-diff", "--no-textconv", "--no-color", "-U3", "--", &rel_s],
    )
    .unwrap_or_default();
    if text.trim().is_empty() {
        text = git(
            &root,
            &["diff", "--cached", "--no-ext-diff", "--no-textconv", "--no-color", "-U3", "--", &rel_s],
        )
        .unwrap_or_default();
    }
    if text.trim().is_empty() {
        text = git(
            &root,
            &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "-U3", "--", &rel_s],
        )
        .unwrap_or_default();
    }
    if text.trim().is_empty() {
        // Untracked (or unchanged binary): show content as added lines.
        let bytes = fs::read(path).map_err(|e| format!("Could not read the file: {e}"))?;
        let cap = bytes.len().min(MAX_DIFF_BYTES);
        let slice = &bytes[..cap];
        if slice.contains(&0) {
            return Ok("Binary file — no text diff.".to_string());
        }
        let body = String::from_utf8_lossy(slice);
        let mut lines: Vec<String> = body.split('\n').map(|l| format!("+{}", l)).collect();
        if bytes.len() > cap {
            lines.push("… (diff truncated)".to_string());
        }
        text = lines.join("\n");
    }
    truncate_utf8(&mut text, MAX_DIFF_BYTES);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_repo(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("sf-git-{}-{}-{}", tag, std::process::id(), nanos));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn run(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.email=test@example.com", "-c", "user.name=Test", "-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(ok, "git {:?} failed", args);
    }

    #[test]
    fn parses_porcelain_codes_and_renames() {
        let root = Path::new("/repo");
        let raw = " M src/a.rs\0?? notes.txt\0A  new.txt\0R  moved.txt\0old.txt\0 D gone.txt\0UU clash.txt\0";
        let (changes, total, truncated) = parse_porcelain(root, raw);
        assert_eq!(total, 6);
        assert!(!truncated);
        let by_rel = |r: &str| changes.iter().find(|c| c.rel == r).cloned().unwrap();
        let a = by_rel("src/a.rs");
        assert_eq!(a.status, "M");
        assert!(!a.staged);
        assert_eq!(
            a.path,
            root.join("src").join("a.rs").to_string_lossy(),
            "absolute path must use OS separators consistently"
        );
        let notes = by_rel("notes.txt");
        assert_eq!(notes.status, "U");
        assert!(!notes.staged);
        let added = by_rel("new.txt");
        assert_eq!(added.status, "A");
        assert!(added.staged);
        let moved = by_rel("moved.txt");
        assert_eq!(moved.status, "R");
        assert!(moved.staged);
        let gone = by_rel("gone.txt");
        assert_eq!(gone.status, "D");
        let clash = by_rel("clash.txt");
        assert_eq!(clash.status, "!");
    }

    #[test]
    fn status_char_mapping() {
        assert_eq!(status_char("??"), 'U');
        assert_eq!(status_char(" M"), 'M');
        assert_eq!(status_char("M "), 'M');
        assert_eq!(status_char("A "), 'A');
        assert_eq!(status_char(" D"), 'D');
        assert_eq!(status_char("R "), 'R');
        assert_eq!(status_char("UU"), '!');
        assert_eq!(status_char("T "), 'M');
    }

    #[test]
    fn find_root_walks_up_from_file() {
        let root = temp_repo("root");
        let sub = root.join("a").join("b");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        let file = sub.join("f.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(find_root(&file), Some(root.clone()));
        assert_eq!(find_root(&sub), Some(root.clone()));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn info_and_diff_against_real_repo() {
        if Command::new("git").arg("--version").output().is_err() {
            return; // git not installed on this machine
        }
        let dir = temp_repo("live");
        run(&dir, &["init", "-q", "-b", "main"]);
        let tracked = dir.join("hello.txt");
        fs::write(&tracked, "one\ntwo\n").unwrap();
        run(&dir, &["add", "-A"]);
        run(&dir, &["commit", "-q", "-m", "init"]);
        fs::write(&tracked, "one\nTWO\n").unwrap();
        let untracked = dir.join("new file.txt");
        fs::write(&untracked, "fresh\nline\n").unwrap();

        let info = git_info(&dir).expect("repo info");
        assert_eq!(info.branch, "main");
        assert_eq!(info.root, dir.to_string_lossy());
        let hello = info.changes.iter().find(|c| c.rel == "hello.txt").expect("hello change");
        assert_eq!(hello.status, "M");
        let newf = info.changes.iter().find(|c| c.rel == "new file.txt").expect("untracked change");
        assert_eq!(newf.status, "U");
        assert!(info.total_changes >= 2);

        let diff = git_diff(&tracked).expect("tracked diff");
        assert!(diff.contains("-two"), "diff should show removed line: {diff}");
        assert!(diff.contains("+TWO"), "diff should show added line: {diff}");
        let fresh = git_diff(&untracked).expect("untracked diff");
        assert!(fresh.contains("+fresh"));
        assert!(fresh.contains("+line"));

        let outside = std::env::temp_dir();
        if find_root(&outside).is_none() {
            assert!(git_diff(&outside.join("nope.txt")).is_err());
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
