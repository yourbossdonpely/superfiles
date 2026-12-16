// Performance gate measurements (docs/QA_GATES.md) against the real Rust engine.
// Usage: cargo run --example bench --manifest-path src-tauri/Cargo.toml -- <fixture-root>
use std::path::PathBuf;
use std::time::Instant;
use superfiles_lib::fs_engine;

fn main() {
    let root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".100x/fixture"));

    let perf_dir = root.join("Performance").join("2000-files");
    let t = Instant::now();
    let entries = fs_engine::list_dir(&perf_dir, false).expect("list 2000-files");
    println!("PG-2 list_dir 2000 files: {} entries in {:.1} ms", entries.len(), t.elapsed().as_secs_f64() * 1000.0);

    let t = Instant::now();
    let size = fs_engine::dir_size(&root, 1_000_000);
    println!(
        "PG-3 dir_size fixture root: {} bytes, {} files, complete={} in {:.1} ms",
        size.size, size.files, size.complete, t.elapsed().as_secs_f64() * 1000.0
    );

    for (label, q) in [("PG-4 search component-042", "component-042"), ("PG-4 search file-1999", "file-1999")] {
        let t = Instant::now();
        let hits = fs_engine::search_names(&root, q, 500).expect("search");
        println!("{}: {} hits in {:.1} ms", label, hits.len(), t.elapsed().as_secs_f64() * 1000.0);
        for h in hits.iter().take(2) {
            println!("    {}", h.path);
        }
    }
}
