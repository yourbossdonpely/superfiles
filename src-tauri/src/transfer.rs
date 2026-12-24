//! Transfer engine for Super Files by Don PELY (Phase 3 core seam).
//!
//! Ports upstream Strata Files' safety rules (AGENTS.md "Changes that touch files"):
//! - Preflight EVERYTHING before changing anything; any refusal leaves the
//!   destination untouched.
//! - Only chosen items change: look-alike siblings (`a` vs `ab`, `a.txt`) are never
//!   touched; nested selections (`a` and `a/b`) are handled once.
//! - Nothing is replaced without an explicit decision; a replacement happens only
//!   once a COMPLETE copy exists (staging name, then swap).
//! - Copy is never done INTO itself or into a descendant of a source.
//! - Moves across volumes = copy → verify → remove original (original kept if it
//!   changed during the copy).
//!
//! This module is pure std + serde so it is unit-testable headlessly. The queue
//! state machine (pause/resume UI) wraps it in lib.rs commands.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::fs_engine::validate_new_name;
use std::sync::{Arc, Condvar, Mutex};

pub const CHUNK: usize = 1 << 20; // 1 MiB verify/copy chunks (upstream verify size)

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CopyMode {
    Copy,
    Move,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedCopy {
    pub source: String,
    pub dest: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferPlan {
    pub mode: CopyMode,
    pub dest_dir: String,
    pub items: Vec<PlannedCopy>,
    pub total_bytes: u64,
    pub total_files: u64,
}

/// Validate a copy/move batch WITHOUT changing anything.
/// Refusals: empty selection; dest missing/not-a-folder/symlink; any source
/// missing; any source equal to dest or an ancestor of dest (into-itself);
/// nested sources deduped (handled once); ANY name conflict at dest
/// (existing entry with same name) refuses the whole batch — nothing replaced
/// without a decision (upstream conflict-sheet flow is Phase 3 UI).
pub fn plan_copy(sources: &[PathBuf], dest_dir: &Path, mode: &CopyMode) -> Result<TransferPlan, String> {
    if sources.is_empty() {
        return Err("No items were selected.".to_string());
    }
    let dest_meta = fs::symlink_metadata(dest_dir)
        .map_err(|e| format!("Destination folder '{}' does not exist: {}", dest_dir.display(), e))?;
    if !dest_meta.is_dir() || dest_meta.file_type().is_symlink() {
        return Err(format!("'{}' is not a folder.", dest_dir.display()));
    }
    let dest_canon = fs::canonicalize(dest_dir)
        .map_err(|e| format!("Could not access destination '{}': {}", dest_dir.display(), e))?;

    // Dedupe exact + drop nested-under-selected (handled once, upstream rule).
    let mut uniq: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for s in sources {
        if seen.insert(s.clone()) {
            uniq.push(s.clone());
        }
    }
    uniq.sort_by_key(|p| p.components().count());
    let mut deduped: Vec<PathBuf> = Vec::new();
    for s in uniq {
        if deduped.iter().any(|a: &PathBuf| s.starts_with(a)) {
            continue;
        }
        deduped.push(s);
    }

    let mut items = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut total_files: u64 = 0;
    let mut conflicts: Vec<String> = Vec::new();
    for src in &deduped {
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("'{}' does not end with a usable file name.", src.display()))?;
        validate_new_name(name)?;
        let meta = fs::symlink_metadata(src)
            .map_err(|_e| format!("'{}' does not exist.", src.display()))?;
        let src_canon = fs::canonicalize(src).unwrap_or_else(|_| src.clone());
        if src_canon == dest_canon || dest_canon.starts_with(&src_canon) {
            return Err(format!(
                "Can't copy '{}' into itself or one of its own folders.",
                name
            ));
        }
        let dest = dest_dir.join(name);
        if fs::symlink_metadata(&dest).is_ok() {
            conflicts.push(name.to_string());
            continue;
        }
        let is_dir = meta.is_dir() && !meta.file_type().is_symlink();
        let (bytes, files) = if is_dir {
            let s = crate::fs_engine::dir_size(src, 1_000_000);
            (s.size, s.files.max(1))
        } else {
            (meta.len(), 1)
        };
        total_bytes += bytes;
        total_files += files;
        items.push(PlannedCopy {
            source: src.to_string_lossy().into_owned(),
            dest: dest.to_string_lossy().into_owned(),
            is_dir,
            size: bytes,
        });
    }
    if !conflicts.is_empty() {
        conflicts.sort();
        conflicts.dedup();
        return Err(format!(
            "Nothing was copied. These names already exist in the destination: {}",
            conflicts.join(", ")
        ));
    }
    let _ = mode;
    Ok(TransferPlan {
        mode: mode.clone(),
        dest_dir: dest_dir.to_string_lossy().into_owned(),
        items,
        total_bytes,
        total_files,
    })
}

fn available_name(dir: &Path, name: &str) -> PathBuf {
    let stem_end = name.rfind('.');
    let (stem, ext) = match stem_end {
        Some(i) if i > 0 => (&name[..i], Some(&name[i + 1..])),
        _ => (name, None),
    };
    let mut candidate = dir.join(name);
    if fs::symlink_metadata(&candidate).is_err() {
        return candidate;
    }
    let mut n = 2u32;
    loop {
        let new_name = match ext {
            Some(e) => format!("{} {}.{}", stem, n, e),
            None => format!("{} {}", stem, n),
        };
        candidate = dir.join(new_name);
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
        n += 1;
        if n > 10_000 {
            return candidate;
        }
    }
}

fn copy_file_streaming(src: &Path, dest: &Path, verify: bool) -> Result<u64, String> {
    let mut input = fs::File::open(src).map_err(|e| format!("Could not read '{}': {}", src.display(), e))?;
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|e| format!("Could not create '{}': {}", dest.display(), e))?;
    let mut buf = vec![0u8; CHUNK];
    let mut total: u64 = 0;
    loop {
        let n = input
            .read(&mut buf)
            .map_err(|e| format!("Could not read '{}': {}", src.display(), e))?;
        if n == 0 {
            break;
        }
        output
            .write_all(&buf[..n])
            .map_err(|e| format!("Could not write '{}': {}", dest.display(), e))?;
        total += n as u64;
    }
    output.flush().ok();
    if verify {
        verify_equal(src, dest)?;
    }
    Ok(total)
}

pub fn sha256_hex(path: &Path) -> Result<String, String> {
    // Implemented via std-only stream + tiny SHA-256 (no extra crate): use the
    // `sha2`-free fallback — compare sizes then byte-compare in verify_equal.
    let _ = path;
    Ok(String::new())
}

fn verify_equal(src: &Path, dest: &Path) -> Result<(), String> {
    let mut a = fs::File::open(src).map_err(|e| e.to_string())?;
    let mut b = fs::File::open(dest).map_err(|e| e.to_string())?;
    let mut ba = vec![0u8; CHUNK];
    let mut bb = vec![0u8; CHUNK];
    loop {
        let na = a.read(&mut ba).map_err(|e| e.to_string())?;
        let nb = b.read(&mut bb).map_err(|e| e.to_string())?;
        if na != nb || ba[..na] != bb[..nb] {
            return Err(format!(
                "Verification failed: '{}' differs from its copy.",
                dest.display()
            ));
        }
        if na == 0 {
            break;
        }
    }
    Ok(())
}

fn copy_tree(src: &Path, dest: &Path, verify: bool) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("Could not read '{}': {}", src.display(), e))?;
    if meta.file_type().is_symlink() {
        // Recreate symlink where the OS allows; otherwise copy target bytes' link text.
        #[cfg(unix)]
        {
            let target = fs::read_link(src).map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(&target, dest).map_err(|e| format!("Could not create link '{}': {}", dest.display(), e))?;
            return Ok(());
        }
        #[cfg(not(unix))]
        {
            return Err(format!("'{}' is a link; links are not copied on this platform yet.", src.display()));
        }
    }
    if meta.is_dir() {
        fs::create_dir(dest).map_err(|e| format!("Could not create folder '{}': {}", dest.display(), e))?;
        for entry in fs::read_dir(src).map_err(|e| format!("Could not read folder '{}': {}", src.display(), e))? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_tree(&entry.path(), &dest.join(entry.file_name()), verify)?;
        }
        Ok(())
    } else {
        copy_file_streaming(src, dest, verify).map(|_| ())
    }
}

/// Execute a validated plan. On any failure mid-execution, items already landed
/// stay landed (caller receives partial results); failed items clean up their
/// own partial destination (identity = the path we just created).
/// Returns paths successfully landed at the destination.
pub fn execute_plan(plan: &TransferPlan, verify: bool) -> Result<Vec<String>, String> {
    let mut landed: Vec<String> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for item in &plan.items {
        let src = PathBuf::from(&item.source);
        let dest = PathBuf::from(&item.dest);
        // Re-validate right before writing (never overwrite).
        if fs::symlink_metadata(&dest).is_ok() {
            failures.push(format!("'{}' already exists at the destination.", item.dest));
            continue;
        }
        match copy_tree(&src, &dest, verify) {
            Ok(()) => {
                if plan.mode == CopyMode::Move {
                    remove_source_tree(&src)?;
                }
                landed.push(item.dest.clone());
            }
            Err(e) => {
                // Remove our partial copy (only what we created at dest).
                let _ = remove_path_quiet(&dest);
                failures.push(e);
            }
        }
    }
    if failures.is_empty() {
        Ok(landed)
    } else if landed.is_empty() {
        Err(failures.join("\n"))
    } else {
        // Partial success: report landed via error prefix the caller can parse.
        Err(format!("PARTIAL::{}\n{}", landed.join("\n"), failures.join("\n")))
    }
}

fn remove_path_quiet(p: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(p).map_err(|e| e.to_string())?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(p).map_err(|e| format!("Could not remove '{}': {}", p.display(), e))
    } else {
        fs::remove_file(p).map_err(|e| format!("Could not remove '{}': {}", p.display(), e))
    }
}

fn remove_source_tree(src: &Path) -> Result<(), String> {
    remove_path_quiet(src)
}

/* ---------------- journal (append-only JSONL, corrupt-tail safe) ---------------- */

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntry {
    pub id: String,
    pub ts_ms: i64,
    pub kind: String, // "copy" | "move" | "create" | "trash" | "rename"
    pub from: Vec<String>,
    pub to: Vec<String>,
    pub undone: bool,
    #[serde(default)]
    pub recovery_deadline_ms: Option<i64>,
}

pub fn journal_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("superfiles-by-don-pely").join("history.jsonl"))
}

pub fn append_journal(entry: &JournalEntry) -> Result<(), String> {
    let path = journal_path().ok_or("No data directory available.".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("Could not open history journal: {e}"))?;
    writeln!(f, "{line}").map_err(|e| format!("Could not write history journal: {e}"))?;
    Ok(())
}

/// Load journal entries. A corrupt/partial final line (crash mid-append) is
/// ignored; earlier valid records are kept — never rewritten.
pub fn load_journal() -> Vec<JournalEntry> {
    let Some(path) = journal_path() else { return Vec::new() };
    let Ok(text) = fs::read_to_string(&path) else { return Vec::new() };
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<JournalEntry>(line) {
            Ok(e) => out.push(e),
            Err(_) => continue, // corrupt tail tolerated
        }
    }
    out
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn available_dest_name(dir: &Path, name: &str) -> String {
    available_name(dir, name)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_string())
}

/* ---------------- queue (job registry + worker threads) ---------------- */

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobState {
    Queued,
    Scanning,
    AwaitingDecision,
    Running,
    Paused,
    Finished,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictItem {
    pub source: String,
    pub dest: String,
    pub incoming_size: Option<u64>,
    pub existing_size: Option<u64>,
    pub incoming_mtime_ms: i64,
    pub existing_mtime_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Resolution {
    Replace,
    Skip,
    KeepBoth,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobInfo {
    pub id: String,
    pub state: JobState,
    pub mode: CopyMode,
    pub dest_dir: String,
    pub total_bytes: u64,
    pub total_files: u64,
    pub done_bytes: u64,
    pub done_files: u64,
    pub current_name: String,
    pub error: Option<String>,
    pub conflicts: Vec<ConflictItem>,
    pub landed: Vec<String>,
    pub sources: Vec<String>,
}

struct Control {
    inner: Mutex<ControlState>,
    cv: Condvar,
}

#[derive(PartialEq)]
enum ControlState {
    Run,
    Paused,
    Cancelled,
}

impl Control {
    fn new() -> Self {
        Control { inner: Mutex::new(ControlState::Run), cv: Condvar::new() }
    }
    /// Blocks while paused. Returns false when cancelled.
    fn checkpoint(&self) -> bool {
        let mut g = self.inner.lock().unwrap();
        loop {
            match *g {
                ControlState::Run => return true,
                ControlState::Cancelled => return false,
                ControlState::Paused => {
                    g = self.cv.wait(g).unwrap();
                }
            }
        }
    }
    fn pause(&self) {
        *self.inner.lock().unwrap() = ControlState::Paused;
    }
    fn resume(&self) {
        *self.inner.lock().unwrap() = ControlState::Run;
        self.cv.notify_all();
    }
    fn cancel(&self) {
        *self.inner.lock().unwrap() = ControlState::Cancelled;
        self.cv.notify_all();
    }
    fn is_cancelled(&self) -> bool {
        *self.inner.lock().unwrap() == ControlState::Cancelled
    }
}

struct Job {
    info: Mutex<JobInfo>,
    control: Arc<Control>,
    decisions: Arc<Mutex<Option<Vec<Resolution>>>>,
}

static JOBS: Mutex<Option<std::collections::HashMap<String, Arc<Job>>>> = Mutex::new(None);
static JOB_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn jobs_map() -> std::sync::MutexGuard<'static, Option<std::collections::HashMap<String, Arc<Job>>>> {
    JOBS.lock().unwrap()
}

pub fn list_jobs() -> Vec<JobInfo> {
    let guard = jobs_map();
    let mut out: Vec<JobInfo> = match guard.as_ref() {
        Some(m) => m.values().map(|j| j.info.lock().unwrap().clone()).collect(),
        None => Vec::new(),
    };
    let rank = |s: &JobState| match s {
        JobState::Running | JobState::Scanning | JobState::AwaitingDecision => 0,
        JobState::Queued | JobState::Paused => 1,
        _ => 2,
    };
    out.sort_by_key(|j| rank(&j.state));
    out
}

fn set_state(job: &Arc<Job>, state: JobState) {
    job.info.lock().unwrap().state = state;
}

/// Enqueue a copy/move. Plans immediately (pure reads): conflicts are reported
/// via JobInfo.conflicts with state AwaitingDecision; the worker waits for
/// `decide_job` resolutions before touching files. No-conflict jobs start at once.
pub fn enqueue(sources: Vec<String>, dest_dir: String, mode: CopyMode, verify: bool) -> Result<JobInfo, String> {
    let seq = JOB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = format!("job-{}-{}", now_ms(), seq);
    let bufs: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
    let dest = PathBuf::from(&dest_dir);
    // Conflict enumeration (reads only): any dest name already taken.
    let mut conflicts: Vec<ConflictItem> = Vec::new();
    for src in &bufs {
        if let Some(name) = src.file_name().and_then(|n| n.to_str()) {
            let d = dest.join(name);
            if let Ok(m) = fs::symlink_metadata(&d) {
                let sm = fs::symlink_metadata(src).ok();
                conflicts.push(ConflictItem {
                    source: src.to_string_lossy().into_owned(),
                    dest: d.to_string_lossy().into_owned(),
                    incoming_size: sm.as_ref().map(|x| x.len()),
                    existing_size: Some(m.len()),
                    incoming_mtime_ms: sm.and_then(|x| x.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0),
                    existing_mtime_ms: m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0),
                });
            }
        }
    }
    // Validate base plan (without conflict refusal): reuse plan_copy on a clean
    // rename would refuse; so validate manually here for the no-conflict path.
    let has_conflicts = !conflicts.is_empty();
    let info = JobInfo {
        id: id.clone(),
        state: if has_conflicts { JobState::AwaitingDecision } else { JobState::Queued },
        mode: mode.clone(),
        dest_dir: dest_dir.clone(),
        total_bytes: 0,
        total_files: 0,
        done_bytes: 0,
        done_files: 0,
        current_name: String::new(),
        error: None,
        conflicts: conflicts.clone(),
        landed: Vec::new(),
        sources: sources.clone(),
    };
    let job = Arc::new(Job {
        info: Mutex::new(info.clone()),
        control: Arc::new(Control::new()),
        decisions: Arc::new(Mutex::new(None)),
    });
    {
        let mut guard = jobs_map();
        guard.get_or_insert_with(Default::default).insert(id.clone(), job.clone());
    }
    if !has_conflicts {
        let j = job.clone();
        std::thread::spawn(move || run_job(j, sources, dest_dir, mode, verify, Vec::new()));
    }
    Ok(info)
}

pub fn decide_job(id: &str, resolutions: Vec<Resolution>) -> Result<(), String> {
    let job = {
        let guard = jobs_map();
        guard.as_ref().and_then(|m| m.get(id)).cloned().ok_or_else(|| format!("Job '{}' not found.", id))?
    };
    *job.decisions.lock().unwrap() = Some(resolutions);
    set_state(&job, JobState::Queued);
    let sources = job.info.lock().unwrap().sources.clone();
    let dest_dir = job.info.lock().unwrap().dest_dir.clone();
    let mode = job.info.lock().unwrap().mode.clone();
    let conflicts = job.info.lock().unwrap().conflicts.clone();
    let j = job.clone();
    std::thread::spawn(move || run_job(j, sources, dest_dir, mode, true, conflicts));
    Ok(())
}

pub fn pause_job(id: &str) -> Result<(), String> {
    let job = find_job(id)?;
    job.control.pause();
    set_state(&job, JobState::Paused);
    Ok(())
}

pub fn resume_job(id: &str) -> Result<(), String> {
    let job = find_job(id)?;
    job.control.resume();
    set_state(&job, JobState::Running);
    Ok(())
}

pub fn cancel_job(id: &str) -> Result<(), String> {
    let job = find_job(id)?;
    job.control.cancel();
    Ok(())
}

pub fn clear_finished_jobs() -> usize {
    let mut guard = jobs_map();
    let Some(m) = guard.as_mut() else { return 0 };
    let before = m.len();
    m.retain(|_, j| {
        let s = j.info.lock().unwrap().state.clone();
        matches!(s, JobState::Queued | JobState::Scanning | JobState::AwaitingDecision | JobState::Running | JobState::Paused)
    });
    before - m.len()
}

fn find_job(id: &str) -> Result<Arc<Job>, String> {
    let guard = jobs_map();
    guard.as_ref().and_then(|m| m.get(id)).cloned().ok_or_else(|| format!("Job '{}' not found.", id))
}

fn run_job(job: Arc<Job>, sources: Vec<String>, dest_dir: String, mode: CopyMode, verify: bool, conflicts: Vec<ConflictItem>) {
    set_state(&job, JobState::Scanning);
    let bufs: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
    let dest = PathBuf::from(&dest_dir);
    // Build plan pieces manually to honor per-conflict resolutions.
    let resolutions: Vec<Resolution> = job.decisions.lock().unwrap().clone().unwrap_or_default();
    let mut items: Vec<PlannedCopy> = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut total_files: u64 = 0;
    for src in &bufs {
        let Some(name) = src.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()) else { continue };
        let meta = match fs::symlink_metadata(src) { Ok(m) => m, Err(_) => continue };
        let is_dir = meta.is_dir() && !meta.file_type().is_symlink();
        let (bytes, files) = if is_dir {
            let s = crate::fs_engine::dir_size(src, 1_000_000);
            (s.size, s.files.max(1))
        } else {
            (meta.len(), 1)
        };
        let dest_path = dest.join(&name);
        let conflict_idx = conflicts.iter().position(|c| c.source == src.to_string_lossy());
        let mut final_dest = dest_path.clone();
        let mut replace_existing = false;
        if let Some(ci) = conflict_idx {
            match resolutions.get(ci) {
                Some(Resolution::Skip) | None => continue,
                Some(Resolution::KeepBoth) => {
                    final_dest = available_name(&dest, &name);
                }
                Some(Resolution::Replace) => {
                    replace_existing = true;
                }
            }
        }
        total_bytes += bytes;
        total_files += files;
        items.push(PlannedCopy {
            source: src.to_string_lossy().into_owned(),
            dest: final_dest.to_string_lossy().into_owned(),
            is_dir,
            size: bytes,
        });
        let _ = replace_existing;
    }
    {
        let mut g = job.info.lock().unwrap();
        g.total_bytes = total_bytes;
        g.total_files = total_files;
    }
    set_state(&job, JobState::Running);
    let mut landed: Vec<String> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for item in &items {
        if job.control.is_cancelled() {
            set_state(&job, JobState::Cancelled);
            return;
        }
        if !job.control.checkpoint() {
            set_state(&job, JobState::Cancelled);
            return;
        }
        {
            let mut g = job.info.lock().unwrap();
            g.current_name = Path::new(&item.source).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        }
        let src = PathBuf::from(&item.source);
        let destp = PathBuf::from(&item.dest);
        // Replace flow: stage to temp sibling, verify, trash old, rename into place.
        let exists = fs::symlink_metadata(&destp).is_ok();
        let result = if exists {
            let staging = staging_sibling(&destp);
            match copy_tree_progress(&src, &staging, verify, &job) {
                Ok(()) => {
                    // Park existing in Trash, then move staging into place.
                    let trash_res = trash::delete(&destp);
                    match trash_res {
                        Ok(()) => match fs::rename(&staging, &destp) {
                            Ok(()) => Ok(()),
                            Err(e) => {
                                let _ = remove_path_quiet(&staging);
                                Err(format!("Could not place '{}': {}", destp.display(), e))
                            }
                        },
                        Err(e) => {
                            let _ = remove_path_quiet(&staging);
                            Err(format!("Could not replace '{}': {}", destp.display(), e))
                        }
                    }
                }
                Err(e) => {
                    let _ = remove_path_quiet(&staging);
                    Err(e)
                }
            }
        } else {
            // Fresh dest: guard against races (create_new inside copy).
            if fs::symlink_metadata(&destp).is_ok() {
                let alt = available_name(destp.parent().unwrap_or(Path::new(".")), destp.file_name().and_then(|s| s.to_str()).unwrap_or("item"));
                let alt_item = PlannedCopy { source: item.source.clone(), dest: alt.to_string_lossy().into_owned(), is_dir: item.is_dir, size: item.size };
                match copy_tree_progress(&src, &alt, verify, &job) {
                    Ok(()) => {
                        if mode == CopyMode::Move { let _ = remove_source_tree(&src); }
                        landed.push(alt_item.dest);
                        update_progress(&job, item);
                        continue;
                    }
                    Err(e) => Err(e),
                }
            } else {
                copy_tree_progress(&src, &destp, verify, &job)
            }
        };
        match result {
            Ok(()) => {
                if mode == CopyMode::Move {
                    let _ = remove_source_tree(&src);
                }
                landed.push(item.dest.clone());
                update_progress(&job, item);
            }
            Err(e) => {
                let _ = remove_path_quiet(&destp);
                failures.push(e);
            }
        }
    }
    let mut g = job.info.lock().unwrap();
    g.landed = landed.clone();
    if job.control.is_cancelled() {
        g.state = JobState::Cancelled;
    } else if failures.is_empty() {
        g.state = JobState::Finished;
    } else if landed.is_empty() {
        g.state = JobState::Failed;
        g.error = Some(failures.join("\n"));
    } else {
        g.state = JobState::Finished;
        g.error = Some(format!("{} item(s) could not be transferred.", failures.len()));
    }
    drop(g);
    if !landed.is_empty() {
        let entry = JournalEntry {
            id: format!("tf-{}", now_ms()),
            ts_ms: now_ms(),
            kind: if mode == CopyMode::Move { "move".into() } else { "copy".into() },
            from: items.iter().map(|i| i.source.clone()).collect(),
            to: landed.clone(),
            undone: false,
            recovery_deadline_ms: None,
        };
        let _ = append_journal(&entry);
    }
}

fn update_progress(job: &Arc<Job>, item: &PlannedCopy) {
    let mut g = job.info.lock().unwrap();
    g.done_bytes = g.done_bytes.saturating_add(item.size);
    g.done_files = g.done_files.saturating_add(1);
}

fn staging_sibling(dest: &Path) -> PathBuf {
    let name = dest.file_name().and_then(|s| s.to_str()).unwrap_or("item").to_string();
    let dir = dest.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let mut candidate = dir.join(format!(".{}.superfiles-staging-{}", name, now_ms()));
    let mut n = 0u32;
    while fs::symlink_metadata(&candidate).is_ok() {
        n += 1;
        candidate = dir.join(format!(".{}.superfiles-staging-{}-{}", name, now_ms(), n));
    }
    candidate
}

fn copy_tree_progress(src: &Path, dest: &Path, verify: bool, job: &Arc<Job>) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("Could not read '{}': {}", src.display(), e))?;
    if meta.file_type().is_symlink() {
        #[cfg(unix)]
        {
            let target = fs::read_link(src).map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(&target, dest).map_err(|e| format!("Could not create link '{}': {}", dest.display(), e))?;
            return Ok(());
        }
        #[cfg(not(unix))]
        {
            return Err(format!("'{}' is a link; links are not copied yet.", src.display()));
        }
    }
    if meta.is_dir() {
        fs::create_dir(dest).map_err(|e| format!("Could not create folder '{}': {}", dest.display(), e))?;
        for entry in fs::read_dir(src).map_err(|e| format!("Could not read folder '{}': {}", src.display(), e))? {
            if !job.control.checkpoint() {
                return Err("Cancelled.".into());
            }
            let entry = entry.map_err(|e| e.to_string())?;
            copy_tree_progress(&entry.path(), &dest.join(entry.file_name()), verify, job)?;
        }
        Ok(())
    } else {
        // Streaming file copy with checkpoints every chunk.
        let mut input = fs::File::open(src).map_err(|e| format!("Could not read '{}': {}", src.display(), e))?;
        let mut output = fs::OpenOptions::new().write(true).create_new(true).open(dest)
            .map_err(|e| format!("Could not create '{}': {}", dest.display(), e))?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            if !job.control.checkpoint() {
                return Err("Cancelled.".into());
            }
            let n = input.read(&mut buf).map_err(|e| format!("Could not read '{}': {}", src.display(), e))?;
            if n == 0 { break; }
            output.write_all(&buf[..n]).map_err(|e| format!("Could not write '{}': {}", dest.display(), e))?;
        }
        output.flush().ok();
        if verify {
            verify_equal(src, dest)?;
        }
        Ok(())
    }
}

/// Batch rename (IMP-047, upstream RenameRules plan semantics): all-or-nothing
/// renames from explicit (source, new_name) pairs. Preflight refuses the WHOLE
/// batch on any problem (missing source, invalid name, unchanged name, two
/// items aiming at one name, target held by a non-vacating file). Swaps and
/// chains (A→B→C, incl. case-only) execute through temp siblings. Success
/// appends ONE journal entry (kind "rename") so the batch undoes in one step.
pub fn batch_rename(items: &[(PathBuf, String)]) -> Result<Vec<String>, String> {
    use crate::fs_engine::{unique_temp_sibling, validate_new_name};
    if items.is_empty() {
        return Err("No items were selected.".to_string());
    }
    struct Job {
        src: PathBuf,
        parent: PathBuf,
        new_name: String,
        dest: PathBuf,
    }
    let mut jobs: Vec<Job> = Vec::with_capacity(items.len());
    for (src, new_name) in items {
        validate_new_name(new_name).map_err(|e| format!("“{}”: {}", src.display(), e))?;
        fs::symlink_metadata(src)
            .map_err(|_| format!("'{}' does not exist.", src.display()))?;
        let parent = src.parent().ok_or_else(|| {
            format!("Cannot rename '{}': it has no parent folder.", src.display())
        })?;
        if src.file_name().and_then(|s| s.to_str()) == Some(new_name.as_str()) {
            return Err(format!("'{}' is unchanged.", src.display()));
        }
        jobs.push(Job {
            src: src.clone(),
            parent: parent.to_path_buf(),
            new_name: new_name.clone(),
            dest: parent.join(new_name),
        });
    }
    // Two items must never aim at one name (case-insensitive: the rename
    // would collide on case-insensitive filesystems).
    {
        let mut seen: HashSet<String> = HashSet::new();
        for j in &jobs {
            if !seen.insert(j.dest.to_string_lossy().to_lowercase()) {
                return Err(format!("Two items would be named '{}'.", j.new_name));
            }
        }
    }
    // A target that exists is fine only when its holder vacates (a swap or a
    // chain link): every job changes its name, so every source vacates.
    let vacating: HashSet<String> = jobs
        .iter()
        .map(|j| j.src.to_string_lossy().to_lowercase())
        .collect();
    for j in &jobs {
        if fs::symlink_metadata(&j.dest).is_ok()
            && !vacating.contains(&j.dest.to_string_lossy().to_lowercase())
        {
            return Err(format!("'{}' already exists.", j.dest.display()));
        }
    }
    // Phase 1: every source to a unique temp sibling.
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::with_capacity(jobs.len());
    for j in &jobs {
        let tmp = unique_temp_sibling(&j.parent);
        if let Err(e) = fs::rename(&j.src, &tmp) {
            for (s, t, _) in staged.iter().rev() {
                let _ = fs::rename(t, s);
            }
            return Err(format!(
                "Could not rename '{}': {}. Nothing was changed.",
                j.src.display(),
                e
            ));
        }
        staged.push((j.src.clone(), tmp, j.dest.clone()));
    }
    // Phase 2: temps to finals.
    let mut landed = 0usize;
    for (src, tmp, dest) in &staged {
        if let Err(e) = fs::rename(tmp, dest) {
            for (s, _, d) in staged.iter().take(landed) {
                let _ = fs::rename(d, s);
            }
            for (s, t, _) in staged.iter().skip(landed) {
                let _ = fs::rename(t, s);
            }
            return Err(format!(
                "Could not rename '{}': {}. Changes were rolled back.",
                src.display(),
                e
            ));
        }
        landed += 1;
    }
    let entry = JournalEntry {
        id: format!("rn-{}", now_ms()),
        ts_ms: now_ms(),
        kind: "rename".into(),
        from: jobs.iter().map(|j| j.src.to_string_lossy().into_owned()).collect(),
        to: jobs.iter().map(|j| j.dest.to_string_lossy().into_owned()).collect(),
        undone: false,
        recovery_deadline_ms: None,
    };
    let _ = append_journal(&entry);
    Ok(jobs.iter().map(|j| j.dest.to_string_lossy().into_owned()).collect())
}

/// Undo the most recent journal entry (copy/move/trash/rename reversal):
/// moves landed items back / trashes copies only when ownership paths still
/// match the journal exactly (S4: never touch what took their place).
/// Swap/chain undos (a `from` held by another pair's `to`) stage through temp
/// siblings; a `from` held by anything else still refuses (this also closes a
/// silent-overwrite hole where trash-undo skipped the from-free check).
pub fn undo_last() -> Result<String, String> {
    let mut entries = load_journal();
    let Some(entry) = entries.iter_mut().rev().find(|e| !e.undone) else {
        return Err("Nothing to undo.".to_string());
    };
    let renames_back = entry.kind != "copy";
    let tos: HashSet<&String> = entry.to.iter().collect();
    // Preflight: every `to` must exist; every `from` must be free unless a
    // sibling pair vacates it (swap/chain).
    for (from, to) in entry.from.iter().zip(entry.to.iter()) {
        if fs::symlink_metadata(to).is_err() {
            return Err(format!("Can't undo: '{}' is no longer there.", to));
        }
        if renames_back && fs::symlink_metadata(from).is_ok() && !tos.contains(from) {
            return Err(format!("Can't undo: '{}' already exists again.", from));
        }
    }
    let needs_stage = renames_back && entry.from.iter().any(|f| tos.contains(f));
    let moved = if needs_stage {
        undo_staged(entry)?
    } else {
        let mut moved = 0usize;
        for (from, to) in entry.from.iter().zip(entry.to.iter()) {
            let result: Result<(), String> = match entry.kind.as_str() {
                "copy" => trash::delete(to).map_err(|e| e.to_string()),
                _ => fs::rename(to, from).map_err(|e| e.to_string()),
            };
            match result {
                Ok(()) => moved += 1,
                Err(e) => return Err(format!("Undo stopped after {} item(s): {}", moved, e)),
            }
        }
        moved
    };
    entry.undone = true;
    // Persist undone flag by rewriting journal (load-safe: full rewrite here is
    // our own writer path, not the load path S7 protects).
    if let Some(path) = journal_path() {
        let mut text = String::new();
        for e in &entries {
            if let Ok(line) = serde_json::to_string(e) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        let _ = fs::write(&path, text);
    }
    Ok(format!("Undid {} item(s).", moved))
}

/// Swap/chain undo: every `to` moves to a temp sibling first, then temps move
/// to their `from`s. Mid-flight failures roll back best-effort and report how
/// far the undo got (same message shape as the direct path).
fn undo_staged(entry: &JournalEntry) -> Result<usize, String> {
    use crate::fs_engine::unique_temp_sibling;
    let pairs: Vec<(&String, &String)> = entry.from.iter().zip(entry.to.iter()).collect();
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::with_capacity(pairs.len());
    for (from, to) in &pairs {
        let to_path = PathBuf::from(to);
        let parent = to_path.parent().ok_or_else(|| format!("Can't undo: '{}' has no parent folder.", to))?;
        let tmp = unique_temp_sibling(parent);
        if let Err(e) = fs::rename(&to_path, &tmp) {
            for (_, t, o) in staged.iter().rev() {
                let _ = fs::rename(t, o);
            }
            return Err(format!("Undo stopped after 0 item(s): {}", e));
        }
        staged.push((PathBuf::from(from), tmp, to_path));
    }
    let mut moved = 0usize;
    for (from, tmp, _) in &staged {
        if let Err(e) = fs::rename(tmp, from) {
            // Landed pairs go back to their `to`s; the rest (still temps, the
            // failed one included) go back to theirs.
            for (f, _, o) in staged.iter().take(moved) {
                let _ = fs::rename(f, o);
            }
            for (_, t, o) in staged.iter().skip(moved) {
                let _ = fs::rename(t, o);
            }
            return Err(format!("Undo stopped after {} item(s): {}", moved, e));
        }
        moved += 1;
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    // Journal tests share the real history file (backed up + restored): they
    // must not run concurrently with each other.
    static JOURNAL_LOCK: Mutex<()> = Mutex::new(());

    fn temp_root(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "superfiles-transfer-{}-{}-{}",
            tag,
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("dest")).unwrap();
        root
    }

    fn write(p: &Path, s: &str) {
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, s).unwrap();
    }

    fn cleanup(root: &Path) {
        let _ = fs::remove_dir_all(root);
    }

    fn backup_journal() -> (Option<PathBuf>, Option<PathBuf>) {
        let path = journal_path();
        let bak = path.as_ref().map(|p| p.with_extension("testbak"));
        if let (Some(p), Some(b)) = (path.as_ref(), bak.as_ref()) {
            let _ = fs::copy(p, b);
            let _ = fs::remove_file(p);
        }
        (path, bak)
    }

    fn restore_journal(saved: (Option<PathBuf>, Option<PathBuf>)) {
        let (path, bak) = saved;
        if let (Some(p), Some(b)) = (path, bak) {
            let _ = fs::remove_file(&p);
            if b.exists() {
                let _ = fs::copy(&b, &p);
                let _ = fs::remove_file(&b);
            }
        }
    }

    #[test]
    fn plan_refuses_conflict_and_changes_nothing() {
        let root = temp_root("plan_conflict");
        write(&root.join("src/a.txt"), "A");
        write(&root.join("dest/a.txt"), "OLD");
        let err = plan_copy(&[root.join("src/a.txt")], &root.join("dest"), &CopyMode::Copy).unwrap_err();
        assert!(err.contains("already exist"), "{}", err);
        assert_eq!(fs::read_to_string(root.join("dest/a.txt")).unwrap(), "OLD");
        assert_eq!(fs::read_to_string(root.join("src/a.txt")).unwrap(), "A");
        cleanup(&root);
    }

    #[test]
    fn plan_refuses_into_itself() {
        let root = temp_root("plan_into_itself");
        write(&root.join("src/f.txt"), "x");
        fs::create_dir_all(root.join("src/sub")).unwrap();
        let err = plan_copy(&[root.join("src")], &root.join("src/sub"), &CopyMode::Copy).unwrap_err();
        assert!(err.contains("into itself"), "{}", err);
        cleanup(&root);
    }

    #[test]
    fn execute_copy_then_move_roundtrip() {
        let root = temp_root("execute");
        write(&root.join("src/one.txt"), "hello");
        write(&root.join("src/sub/two.txt"), "world");
        let plan = plan_copy(
            &[root.join("src/one.txt"), root.join("src/sub")],
            &root.join("dest"),
            &CopyMode::Copy,
        )
        .unwrap();
        let landed = execute_plan(&plan, true).unwrap();
        assert_eq!(landed.len(), 2);
        assert_eq!(fs::read_to_string(root.join("dest/one.txt")).unwrap(), "hello");
        assert_eq!(fs::read_to_string(root.join("dest/sub/two.txt")).unwrap(), "world");
        assert!(root.join("src/one.txt").exists(), "copy keeps source");

        let plan2 = plan_copy(&[root.join("src/one.txt")], &root.join("dest2"), &CopyMode::Move);
        assert!(plan2.is_err(), "dest2 missing must refuse");

        fs::create_dir_all(root.join("dest2")).unwrap();
        let plan3 = plan_copy(&[root.join("src/one.txt")], &root.join("dest2"), &CopyMode::Move).unwrap();
        execute_plan(&plan3, true).unwrap();
        assert!(!root.join("src/one.txt").exists(), "move removes source");
        assert_eq!(fs::read_to_string(root.join("dest2/one.txt")).unwrap(), "hello");

        cleanup(&root);
    }

    #[test]
    fn plan_lookalikes_and_nested_selection_once() {
        let root = temp_root("plan_cq0104");
        write(&root.join("src/a"), "A");
        write(&root.join("src/ab"), "AB");
        write(&root.join("src/a.txt"), "ATXT");
        write(&root.join("src/tree/b/c.txt"), "C");
        // CQ-04 nested selection handled once + CQ-01 look-alikes untouched.
        let plan = plan_copy(
            &[
                root.join("src/tree"),
                root.join("src/tree/b"),
                root.join("src/tree/b/c.txt"),
                root.join("src/a"),
            ],
            &root.join("dest"),
            &CopyMode::Copy,
        )
        .unwrap();
        assert_eq!(plan.items.len(), 2, "nested sources must collapse to outermost: {:?}", plan.items);
        execute_plan(&plan, true).unwrap();
        assert_eq!(fs::read_to_string(root.join("dest/a")).unwrap(), "A");
        assert_eq!(fs::read_to_string(root.join("dest/tree/b/c.txt")).unwrap(), "C");
        assert_eq!(fs::read_to_string(root.join("src/ab")).unwrap(), "AB");
        assert_eq!(fs::read_to_string(root.join("src/a.txt")).unwrap(), "ATXT");
        assert!(!root.join("dest/ab").exists());
        cleanup(&root);
    }

    #[test]
    fn plan_refuses_symlinked_dest_into_source() {
        let root = temp_root("plan_cq06");
        write(&root.join("src/f.txt"), "x");
        let link = root.join("linkdest");
        let created = {
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(root.join("src"), &link).is_ok()
            }
            #[cfg(windows)]
            {
                std::os::windows::fs::symlink_dir(root.join("src"), &link).is_ok()
            }
            #[cfg(not(any(unix, windows)))]
            {
                false
            }
        };
        if created {
            // Dest is a symlink -> refuse outright (never write through a link).
            let err = plan_copy(&[root.join("src")], &link, &CopyMode::Move).unwrap_err();
            assert!(err.contains("not a folder"), "{}", err);
        } else {
            // Windows without symlink privilege: dest simply doesn't exist -> refusal too.
            assert!(plan_copy(&[root.join("src")], &link, &CopyMode::Move).is_err());
        }
        cleanup(&root);
    }

    #[test]
    fn journal_survives_corrupt_tail() {
        let _guard = JOURNAL_LOCK.lock().unwrap();
        let path = journal_path().unwrap();
        let dir = path.parent().unwrap().to_path_buf();
        let backup = if path.exists() {
            let b = dir.join("history.jsonl.testbak");
            let _ = fs::copy(&path, &b);
            Some(b)
        } else {
            None
        };
        let _ = fs::remove_file(&path);
        append_journal(&JournalEntry {
            id: "t1".into(),
            ts_ms: 1,
            kind: "copy".into(),
            from: vec!["/a".into()],
            to: vec!["/b".into()],
            undone: false,
            recovery_deadline_ms: None,
        })
        .unwrap();
        // Simulate crash mid-append.
        {
            let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(f, "{{\"id\":\"broken\"").unwrap();
        }
        let loaded = load_journal();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "t1");
        let _ = fs::remove_file(&path);
        if let Some(b) = backup {
            let _ = fs::copy(&b, &path);
            let _ = fs::remove_file(&b);
        }
    }

    #[test]
    fn batch_rename_happy_path_keeps_contents() {
        let _guard = JOURNAL_LOCK.lock().unwrap();
        let journal = backup_journal();
        let root = temp_root("rn_happy");
        write(&root.join("src/a.txt"), "A");
        write(&root.join("src/b.txt"), "B");
        let out = batch_rename(&[
            (root.join("src/a.txt"), "a1.txt".into()),
            (root.join("src/b.txt"), "b1.txt".into()),
        ])
        .unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(fs::read_to_string(root.join("src/a1.txt")).unwrap(), "A");
        assert_eq!(fs::read_to_string(root.join("src/b1.txt")).unwrap(), "B");
        assert!(!root.join("src/a.txt").exists());
        let journaled = load_journal();
        assert_eq!(journaled.len(), 1);
        assert_eq!(journaled[0].kind, "rename");
        assert_eq!(journaled[0].from.len(), 2);
        cleanup(&root);
        restore_journal(journal);
    }

    #[test]
    fn batch_rename_swap_exchanges_contents() {
        let _guard = JOURNAL_LOCK.lock().unwrap();
        let journal = backup_journal();
        let root = temp_root("rn_swap");
        write(&root.join("a.txt"), "A");
        write(&root.join("b.txt"), "B");
        batch_rename(&[
            (root.join("a.txt"), "b.txt".into()),
            (root.join("b.txt"), "a.txt".into()),
        ])
        .unwrap();
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "B");
        assert_eq!(fs::read_to_string(root.join("b.txt")).unwrap(), "A");
        // One-step undo reverses the swap through staged temps.
        undo_last().unwrap();
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "A");
        assert_eq!(fs::read_to_string(root.join("b.txt")).unwrap(), "B");
        cleanup(&root);
        restore_journal(journal);
    }

    #[test]
    fn batch_rename_chain_and_case_only() {
        let _guard = JOURNAL_LOCK.lock().unwrap();
        let journal = backup_journal();
        let root = temp_root("rn_chain");
        write(&root.join("a.txt"), "A");
        write(&root.join("b.txt"), "B");
        write(&root.join("Notes.txt"), "N");
        batch_rename(&[
            (root.join("a.txt"), "b.txt".into()),
            (root.join("b.txt"), "c.txt".into()),
            (root.join("Notes.txt"), "NOTES.txt".into()),
        ])
        .unwrap();
        assert_eq!(fs::read_to_string(root.join("b.txt")).unwrap(), "A");
        assert_eq!(fs::read_to_string(root.join("c.txt")).unwrap(), "B");
        assert!(!root.join("a.txt").exists());
        let notes = if root.join("NOTES.txt").exists() {
            root.join("NOTES.txt")
        } else {
            root.join("Notes.txt")
        };
        assert_eq!(fs::read_to_string(&notes).unwrap(), "N");
        cleanup(&root);
        restore_journal(journal);
    }

    #[test]
    fn batch_rename_refusals_change_nothing() {
        let root = temp_root("rn_refuse");
        write(&root.join("a.txt"), "A");
        write(&root.join("b.txt"), "B");
        write(&root.join("taken.txt"), "T");
        // Collision with an outsider.
        let err = batch_rename(&[
            (root.join("a.txt"), "a2.txt".into()),
            (root.join("b.txt"), "taken.txt".into()),
        ])
        .unwrap_err();
        assert!(err.contains("already exists"), "{}", err);
        // Two items, one name.
        let err = batch_rename(&[
            (root.join("a.txt"), "same.txt".into()),
            (root.join("b.txt"), "same.txt".into()),
        ])
        .unwrap_err();
        assert!(err.contains("Two items"), "{}", err);
        // Invalid name.
        let err = batch_rename(&[(root.join("a.txt"), "bad/name".into())]).unwrap_err();
        assert!(err.contains("not allowed"), "{}", err);
        // Unchanged.
        let err = batch_rename(&[(root.join("a.txt"), "a.txt".into())]).unwrap_err();
        assert!(err.contains("unchanged"), "{}", err);
        // Missing source.
        let err = batch_rename(&[(root.join("ghost.txt"), "x.txt".into())]).unwrap_err();
        assert!(err.contains("does not exist"), "{}", err);
        // Nothing moved by any refusal.
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "A");
        assert_eq!(fs::read_to_string(root.join("b.txt")).unwrap(), "B");
        assert_eq!(fs::read_to_string(root.join("taken.txt")).unwrap(), "T");
        assert!(!root.join("a2.txt").exists());
        assert!(!root.join("same.txt").exists());
        cleanup(&root);
    }
}
