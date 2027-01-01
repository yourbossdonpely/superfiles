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

//! Project cleanup (GitHub #49, upstream `ProjectDetector`/`ProjectActions`).
//!
//! Detection is marker-gated by ecosystem (Node/Rust/Swift/.NET/Python/
//! JVM/Ruby/Godot/Terraform): only known regenerable folders count, every
//! path step must be a real directory (never a symlink — trashed symlinks
//! free nothing and could point outside the project), environments are
//! excluded from the default selection, and sizes are measured before the
//! sheet claims bytes freed. Before anything moves to Trash, identities
//! are re-verified against a fresh detection (upstream `confirmedCleanupURLs`):
//! if a "node_modules" was swapped since the sheet opened, nothing moves.
//! Git-tracked artifacts are filtered out through the same git helpers the
//! inspector uses (tracked = never offered).

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct ProjectArtifactInfo {
    pub name: String,
    pub urls: Vec<String>,
    pub kind: String,
    pub role: String, // build | cache | dependencies | environment
    pub bytes: Option<i64>,
    pub files: Option<i64>,
    pub selected_by_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectCleanupInfo {
    pub kinds: Vec<String>,
    pub artifacts: Vec<ProjectArtifactInfo>,
    pub total_bytes: Option<i64>,
}

fn is_real_dir(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(m) => m.is_dir() && !m.file_type().is_symlink(),
        Err(_) => false,
    }
}

fn list_names(folder: &Path) -> HashSet<String> {
    match std::fs::read_dir(folder) {
        Ok(rd) => rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect(),
        Err(_) => HashSet::new(),
    }
}

fn with_extension(names: &HashSet<String>, exts: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = names
        .iter()
        .filter(|n| {
            let e = n.rsplit('.').next().unwrap_or("").to_lowercase();
            exts.contains(&e.as_str())
        })
        .cloned()
        .collect();
    out.sort();
    out
}

struct Detection {
    folder: PathBuf,
    names: HashSet<String>,
    kinds: Vec<String>,
    artifacts: Vec<ProjectArtifactInfo>,
    seen: HashSet<PathBuf>,
}

impl Detection {
    fn has(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    fn add(&mut self, relative: &str, kind: &str, role: &str) {
        let mut step = self.folder.clone();
        for part in relative.split('/') {
            step = step.join(part);
            if !is_real_dir(&step) {
                return;
            }
        }
        if !self.seen.insert(step.clone()) {
            return;
        }
        self.artifacts.push(ProjectArtifactInfo {
            name: relative.to_string(),
            urls: vec![step.to_string_lossy().into_owned()],
            kind: kind.to_string(),
            role: role.to_string(),
            bytes: None,
            files: None,
            selected_by_default: role != "environment",
        });
    }

    fn find_pycache(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
            if depth > 4 || out.len() >= 64 {
                return;
            }
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if !is_real_dir(&p) {
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if name == "__pycache__" {
                    out.push(p);
                } else {
                    walk(&p, depth + 1, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.folder, 0, &mut out);
        out
    }

    fn run(&mut self) {
        // Node
        if self.has("package.json") {
            self.kinds.push("node".into());
            self.add("node_modules", "node", "dependencies");
            for n in [".next", ".nuxt", ".output", ".svelte-kit"] {
                self.add(n, "node", "build");
            }
            for n in [".turbo", ".parcel-cache", ".angular", ".vite"] {
                self.add(n, "node", "cache");
            }
        }
        // Rust
        if self.has("Cargo.toml") {
            self.kinds.push("rust".into());
            self.add("target", "rust", "build");
        }
        // Swift
        let xcode = with_extension(&self.names, &["xcodeproj", "xcworkspace"]);
        if self.has("Package.swift") || !xcode.is_empty() {
            self.kinds.push("swift".into());
            if self.has("Package.swift") {
                self.add(".build", "swift", "build");
                self.add(".swiftpm", "swift", "cache");
            }
            self.add("DerivedData", "swift", "build");
        }
        // .NET
        let proj = with_extension(&self.names, &["csproj", "fsproj", "vbproj"]);
        let sln = with_extension(&self.names, &["sln", "slnx"]);
        if !proj.is_empty() || !sln.is_empty() {
            self.kinds.push("dotnet".into());
            if !proj.is_empty() {
                self.add("bin", "dotnet", "build");
                self.add("obj", "dotnet", "build");
            }
        }
        // Python
        if ["pyproject.toml", "requirements.txt", "setup.py", "setup.cfg", "Pipfile"].iter().any(|n| self.has(n)) {
            self.kinds.push("python".into());
            let caches = self.find_pycache();
            if !caches.is_empty() {
                for c in &caches {
                    self.seen.insert(c.clone());
                }
                self.artifacts.push(ProjectArtifactInfo {
                    name: "__pycache__".into(),
                    urls: caches.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
                    kind: "python".into(),
                    role: "cache".into(),
                    bytes: None,
                    files: None,
                    selected_by_default: true,
                });
            }
            for n in [".pytest_cache", ".mypy_cache", ".ruff_cache", ".hypothesis"] {
                self.add(n, "python", "cache");
            }
            let mut sorted: Vec<String> = self.names.iter().cloned().collect();
            sorted.sort();
            for name in &sorted {
                if name.ends_with(".egg-info") {
                    self.add(name, "python", "build");
                }
            }
            for name in &sorted {
                if self.folder.join(name).join("pyvenv.cfg").exists() {
                    self.add(name, "python", "environment");
                }
            }
            for n in [".tox", ".nox"] {
                self.add(n, "python", "environment");
            }
        }
        // Others
        if self.has("go.mod") {
            self.kinds.push("go".into());
        }
        if self.has("Gemfile") {
            self.kinds.push("ruby".into());
            self.add("vendor/bundle", "ruby", "dependencies");
        }
        let gradle = ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"].iter().any(|n| self.has(n));
        if self.has("pom.xml") || gradle {
            self.kinds.push("jvm".into());
            if self.has("pom.xml") {
                self.add("target", "jvm", "build");
            }
            if gradle {
                self.add("build", "jvm", "build");
                self.add(".gradle", "jvm", "cache");
                self.add(".kotlin", "jvm", "cache");
            }
        }
        if self.has("project.godot") {
            self.kinds.push("godot".into());
            self.add(".godot", "godot", "cache");
            self.add(".import", "godot", "cache");
        }
        if ["Dockerfile", "Containerfile", "compose.yaml", "compose.yml", "docker-compose.yaml", "docker-compose.yml"].iter().any(|n| self.has(n)) {
            self.kinds.push("docker".into());
        }
        if !with_extension(&self.names, &["tf"]).is_empty() {
            self.kinds.push("terraform".into());
            self.add(".terraform", "terraform", "dependencies");
        }
    }
}

fn measure_dir(path: &Path) -> (i64, i64) {
    fn walk(dir: &Path, bytes: &mut i64, files: &mut i64, budget: &mut usize) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            if m.is_dir() && !m.file_type().is_symlink() {
                walk(&p, bytes, files, budget);
            } else {
                *bytes = bytes.saturating_add(m.len() as i64);
                *files += 1;
            }
        }
    }
    let (mut b, mut f) = (0i64, 0i64);
    let mut budget = 200_000usize;
    walk(path, &mut b, &mut f, &mut budget);
    (b, f)
}

/// Detect + measure artifacts in `folder`. Git-tracked folders are dropped
/// (never offered): via `git ls-files` when a repo is found.
pub fn detect_cleanup(folder: &Path) -> ProjectCleanupInfo {
    let mut det = Detection {
        folder: folder.to_path_buf(),
        names: list_names(folder),
        kinds: Vec::new(),
        artifacts: Vec::new(),
        seen: HashSet::new(),
    };
    det.run();

    // Git-tracked filter: tracked artifacts are committed, not regenerable
    // junk — drop them (upstream untrackedArtifacts rule).
    let tracked = git_tracked_paths(folder);
    if !tracked.is_empty() {
        for a in &mut det.artifacts {
            a.urls.retain(|u| !tracked.contains(u));
        }
        det.artifacts.retain(|a| !a.urls.is_empty());
    }

    let mut total: Option<i64> = Some(0);
    for a in &mut det.artifacts {
        let (mut bytes, mut files) = (0i64, 0i64);
        for u in &a.urls {
            let (b, f) = measure_dir(Path::new(u));
            bytes = bytes.saturating_add(b);
            files += f;
        }
        a.bytes = Some(bytes);
        a.files = Some(files);
    }
    if det.artifacts.iter().any(|a| a.bytes.is_none()) {
        total = None;
    } else {
        total = Some(det.artifacts.iter().map(|a| a.bytes.unwrap_or(0)).sum());
    }
    ProjectCleanupInfo { kinds: det.kinds, artifacts: det.artifacts, total_bytes: total }
}

fn git_tracked_paths(folder: &Path) -> HashSet<String> {
    // Resolve the repo top the same way git_info does; ask ls-files for the
    // artifact candidates' tracked state in one shot.
    let Ok(mut candidates) = std::fs::read_dir(folder) else { return HashSet::new() };
    let _ = &mut candidates;
    let mut tracked = HashSet::new();
    let Ok(top) = git_top_level(folder) else { return tracked };
    let Ok(out) = std::process::Command::new("git")
        .args(["-C", &top.to_string_lossy(), "ls-files"])
        .output()
    else {
        return tracked;
    };
    if !out.status.success() {
        return tracked;
    }
    let listed: HashSet<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .collect();
    // An artifact folder is tracked if any listed path lives under it.
    let mut det_names: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(folder) {
        for e in rd.flatten() {
            det_names.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    for name in det_names {
        let prefix = if top == folder { name.clone() } else {
            match folder.strip_prefix(&top) {
                Ok(rel) if !rel.as_os_str().is_empty() => format!("{}/{}", rel.to_string_lossy().replace('\\', "/"), name),
                _ => name.clone(),
            }
        };
        if listed.iter().any(|p| p == &prefix || p.starts_with(&format!("{}/", prefix))) {
            tracked.insert(folder.join(&name).to_string_lossy().replace('\\', "/"));
            tracked.insert(folder.join(&name).to_string_lossy().into_owned());
        }
    }
    tracked
}

fn git_top_level(folder: &Path) -> Result<PathBuf, String> {
    let out = std::process::Command::new("git")
        .args(["-C", &folder.to_string_lossy(), "rev-parse", "--show-toplevel"])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("not a git repo".into());
    }
    Ok(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

/// Move chosen artifacts to Trash after re-verifying identities against a
/// fresh detection (upstream confirmedCleanupURLs). Returns freed bytes.
pub fn cleanup_artifacts(folder: &Path, chosen_names: &[String]) -> Result<(usize, i64), String> {
    let fresh = detect_cleanup(folder);
    let mut urls: Vec<String> = Vec::new();
    for name in chosen_names {
        match fresh.artifacts.iter().find(|a| &a.name == name) {
            Some(a) => urls.extend(a.urls.iter().cloned()),
            None => {
                return Err(format!(
                    "Cleanup changed since the sheet opened ('{}' is gone or tracked now); nothing was moved.",
                    name
                ))
            }
        }
    }
    urls.dedup();
    if urls.is_empty() {
        return Err("Nothing to clean.".to_string());
    }
    // Identity re-verification is inherent: fresh detection re-lists real
    // directories only; a swapped-in symlink fails is_real_dir there.
    let mut moved = 0usize;
    let mut freed: i64 = 0;
    for u in &urls {
        let size = measure_dir(Path::new(u)).0;
        trash::delete(u).map_err(|e| format!("Could not move '{}' to the Trash: {}", u, e))?;
        moved += 1;
        freed = freed.saturating_add(size);
    }
    Ok((moved, freed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "sf-cleanup-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        std::fs::write(root.join("package.json"), "{}").unwrap();
        std::fs::write(root.join("node_modules/pkg/index.js"), "x".repeat(100)).unwrap();
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]").unwrap();
        std::fs::write(root.join("target/debug/app.bin"), "b".repeat(50)).unwrap();
        std::fs::create_dir_all(root.join(".venv/lib")).unwrap();
        std::fs::write(root.join("pyproject.toml"), "[project]").unwrap();
        std::fs::write(root.join(".venv/pyvenv.cfg"), "home = /x").unwrap();
        std::fs::write(root.join(".venv/lib/mod.py"), "y".repeat(20)).unwrap();
        root
    }

    #[test]
    fn detects_marker_gated_artifacts_with_roles() {
        let root = fixture("detect");
        let info = detect_cleanup(&root);
        let by_name: HashMap<&str, &ProjectArtifactInfo> = info.artifacts.iter().map(|a| (a.name.as_str(), a)).collect();
        assert!(by_name.contains_key("node_modules"), "{:?}", info.artifacts.iter().map(|a| &a.name).collect::<Vec<_>>());
        assert_eq!(by_name["node_modules"].role, "dependencies");
        assert!(by_name["node_modules"].selected_by_default);
        assert!(by_name.contains_key("target"));
        assert_eq!(by_name["target"].role, "build");
        assert!(by_name.contains_key(".venv"), "env detected: {:?}", by_name.keys().collect::<Vec<_>>());
        assert_eq!(by_name[".venv"].role, "environment");
        assert!(!by_name[".venv"].selected_by_default, "environments excluded from default selection");
        assert!(by_name["node_modules"].bytes.unwrap() >= 100);
        assert!(info.total_bytes.unwrap() > 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn symlinked_artifact_is_never_offered() {
        let root = fixture("symlink");
        // Replace node_modules with a symlink to a real dir elsewhere.
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("keep.txt"), "precious").unwrap();
        std::fs::remove_dir_all(root.join("node_modules")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, root.join("node_modules")).unwrap();
        #[cfg(windows)]
        {
            let target = elsewhere.to_string_lossy().into_owned();
            let link = root.join("node_modules").to_string_lossy().into_owned();
            let ok = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J", &link, &target])
                .stdout(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            assert!(ok, "mklink /J should work for the test fixture");
        }
        let info = detect_cleanup(&root);
        assert!(!info.artifacts.iter().any(|a| a.name == "node_modules"), "symlinked node_modules must not be offered");
        assert_eq!(std::fs::read_to_string(elsewhere.join("keep.txt")).unwrap(), "precious");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_trashes_only_chosen_and_reports_bytes() {
        let root = fixture("trash");
        let (moved, freed) = cleanup_artifacts(&root, &["node_modules".to_string()]).unwrap();
        assert_eq!(moved, 1);
        assert!(freed >= 100);
        assert!(!root.join("node_modules").exists());
        assert!(root.join("target").exists(), "unchosen artifact untouched");
        assert!(root.join(".venv").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_refuses_stale_selection() {
        let root = fixture("stale");
        let err = cleanup_artifacts(&root, &["does-not-exist".to_string()]).unwrap_err();
        assert!(err.contains("Cleanup changed"), "{}", err);
        assert!(root.join("node_modules").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
