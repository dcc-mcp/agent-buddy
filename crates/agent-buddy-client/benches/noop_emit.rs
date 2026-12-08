//! Micro-benchmark verifying `< 2 ns` headless no-op latency on `BuddyClient`.

use std::hint::black_box;
use std::time::Instant;

use agent_buddy_client::BuddyClient;
use agent_buddy_protocol::{BuddyEvent, BuddyStatus};

fn bench_case<F: FnMut()>(name: &str, iters: u64, mut f: F) -> f64 {
    // Warm up (also settles any initial background reconnect trigger on disconnected clients).
    for _ in 0..10_000 {
        f();
    }
    // Take best of 5 samples to filter out single-sample OS scheduler preemptions on shared CI VMs
    // while strictly enforcing the < 2.0 ns/op fast-path budget.
    let samples = 5u64;
    let sample_iters = (iters / samples).max(1);
    let mut best_ns = f64::INFINITY;
    let mut best_elapsed_ns = 0.0f64;
    for _ in 0..samples {
        let start = Instant::now();
        for _ in 0..sample_iters {
            f();
        }
        let elapsed_ns = start.elapsed().as_nanos() as f64;
        let ns_per_op = elapsed_ns / sample_iters as f64;
        if ns_per_op < best_ns {
            best_ns = ns_per_op;
            best_elapsed_ns = elapsed_ns;
        }
    }
    println!(
        "{name}: {best_ns:.3} ns/op (best of {samples}x{sample_iters} iters in {best_elapsed_ns:.0} ns)"
    );
    best_ns
}

fn main() {
    let iters = 50_000_000u64;

    let noop = BuddyClient::noop();
    let noop_ns = bench_case("BuddyClient::noop().emit_with", iters, || {
        let ok = noop.emit_with(|| BuddyEvent::Status {
            session: black_box("bench".to_owned()),
            status: BuddyStatus::Busy,
            detail: None,
            progress: None,
            target: None,
        });
        black_box(ok);
    });

    let disconnected = BuddyClient::try_connect_to(r"\\.\pipe\agent-buddy-bench-absent-9999");
    let disc_ns = bench_case("BuddyClient::try_connect(absent).emit_with", iters, || {
        let ok = disconnected.emit_with(|| BuddyEvent::Status {
            session: black_box("bench".to_owned()),
            status: BuddyStatus::Search,
            detail: None,
            progress: None,
            target: None,
        });
        black_box(ok);
    });

    assert!(
        noop_ns < 2.0,
        "noop emit_with exceeded 2.0 ns budget: {noop_ns:.3} ns/op"
    );
    assert!(
        disc_ns < 2.0,
        "disconnected emit_with exceeded 2.0 ns budget: {disc_ns:.3} ns/op"
    );
}
