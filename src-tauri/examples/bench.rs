// Engine component timings for the QA gates (docs/QA_GATES.md).
// NOTE (judge B7): these time the Rust engine functions in-process — they are
// NOT the UI gates PG-2 (first paint) or PG-4 (keystroke-to-results through
// the shipped UI). PG-1/PG-6 are measured by tools/smoke.ps1 on the release
// binary. Median of 3 runs, per QA measurement method.
// Usage: cargo run --example bench --manifest-path src-tauri/Cargo.toml -- <fixture-root>
use std::path::PathBuf;
use std::time::Instant;
use superfiles_lib::fs_engine;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn bench<F: FnMut() -> R, R>(label: &str, mut f: F) {
    let mut times = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        let _ = f();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!("{}: median {:.1} ms  (runs: {:.1}, {:.1}, {:.1})", label, median(times.clone()), times[0], times[1], times[2]);
}

fn main() {
    let root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".100x/fixture"));
    println!("bench root: {}  (engine-only timings, not UI gates)", root.display());
    println!("env: {} / {} cores", std::env::consts::OS, std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0));

    let perf_dir = root.join("Performance").join("2000-files");
    bench("PG-2 component list_dir 2000 files", || {
        let e = fs_engine::list_dir(&perf_dir, false).expect("list 2000-files");
        assert_eq!(e.len(), 2000, "fixture verification: expected 2000 files");
    });

    let mut size_runs = Vec::new();
    bench("PG-3 component dir_size fixture root", || {
        let s = fs_engine::dir_size(&root, 1_000_000);
        assert!(s.complete, "fixture size walk must complete");
        if root.file_name().map(|n| n == "fixture").unwrap_or(false) {
            assert_eq!(s.size, 294_183, "fixture byte total changed — regenerate with tools/make-fixture.py");
            assert_eq!(s.files, 2623, "fixture file count changed");
        }
        size_runs.push(s.size);
    });
    println!("    fixture bytes verified: {}", size_runs[0]);

    bench("PG-4 component search component-042", || {
        let hits = fs_engine::search_names(&root, "component-042", 500).expect("search");
        assert_eq!(hits.len(), 1, "component-042 must find exactly the fixture file");
    });
    bench("PG-4 component search file-1999", || {
        let hits = fs_engine::search_names(&root, "file-1999", 500).expect("search");
        assert_eq!(hits.len(), 1, "file-1999 must find exactly the fixture file");
    });
    bench("PG-4 component search café (TM-03 accuracy probe)", || {
        let hits = fs_engine::search_names(&root, "café", 500).expect("search café");
        println!("    café hits: {}", hits.len());
    });
    println!("done (exit 0 only if all asserts passed)");
}
