//! Aggregate counters for separate profiling builds. Times are CPU wall
//! times at application boundaries, not GPU execution or presentation times.
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

#[derive(Default, serde::Serialize)]
struct Sample {
    calls: u64,
    bytes: u64,
    total_ns: u128,
    max_ns: u128,
}

thread_local! {
    static SAMPLES: RefCell<BTreeMap<&'static str, Sample>> = RefCell::default();
}

pub static RENDER_CALLBACKS: AtomicU64 = AtomicU64::new(0);

pub fn count(name: &'static str, bytes: usize) {
    SAMPLES.with_borrow_mut(|samples| {
        let sample = samples.entry(name).or_default();
        sample.calls += 1;
        sample.bytes += bytes as u64;
    });
}

pub struct Scope(&'static str, Instant);

pub fn time(name: &'static str) -> Scope {
    Scope(name, Instant::now())
}

impl Drop for Scope {
    fn drop(&mut self) {
        let ns = self.1.elapsed().as_nanos();
        SAMPLES.with_borrow_mut(|samples| {
            let sample = samples.entry(self.0).or_default();
            sample.calls += 1;
            sample.total_ns += ns;
            sample.max_ns = sample.max_ns.max(ns);
        });
    }
}

pub fn report(phase: &str) {
    let samples = SAMPLES.with_borrow_mut(std::mem::take);
    crate::event(
        "diagnostics",
        &serde_json::json!({"phase": phase, "samples": samples,
            "mpv_render_callbacks": RENDER_CALLBACKS.swap(0, Ordering::Relaxed)}),
    );
}
