//! Timings for the hot local paths:
//! `cargo test --release -p nexus-tests --test benchmarks -- --ignored --nocapture`

mod common;

use common::Harness;
use nexus_core::plan_offline;
use std::hint::black_box;
use std::time::Instant;

fn bench(name: &str, iterations: u32, mut f: impl FnMut()) {
    f(); // warm-up (compiles the lazy regexes)
    let started = Instant::now();
    for _ in 0..iterations {
        f();
    }
    println!("{name:<28} {:>10.2} us/op", started.elapsed().as_secs_f64() * 1e6 / f64::from(iterations));
}

#[tokio::test]
#[ignore = "benchmark: prints timings, checks nothing"]
async fn local_hot_paths() {
    let h = Harness::new("bench");
    bench("plan_offline (3 steps)", 5_000, || {
        black_box(plan_offline("open notepad, type hello, then close notepad"));
    });
    bench("validate_write", 2_000, || {
        black_box(h.security.validate_write("{workspace}/a/b.txt")).unwrap();
    });
    bench("audit insert (SQLite)", 500, || h.security.audit("bench", "bench", None, "ok", None));
    h.finish().await;
}
