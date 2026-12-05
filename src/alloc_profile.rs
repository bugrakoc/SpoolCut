//! Benchmark-only Rust allocator counters. Native libraries are outside this
//! allocator. Relaxed counters can differ slightly at concurrent snapshots.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

struct Counting;
#[global_allocator]
static ALLOCATOR: Counting = Counting;
static CALLS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);

fn allocated(size: usize) {
    CALLS.fetch_add(1, Relaxed);
    BYTES.fetch_add(size as u64, Relaxed);
    let live = LIVE.fetch_add(size as u64, Relaxed) + size as u64;
    PEAK.fetch_max(live, Relaxed);
}

// The wrapper delegates allocation, layout and pointer ownership to System.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: Forward the allocation layout and contract to System unchanged.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            allocated(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as u64, Relaxed);
        // SAFETY: Forward the caller's pointer and matching layout unchanged.
        unsafe { System.dealloc(ptr, layout) };
    }
}

/// Starts a measurement interval without resetting currently live bytes.
/// Existing allocations still contribute to the baseline and subsequent peak.
pub fn begin() {
    CALLS.store(0, Relaxed);
    BYTES.store(0, Relaxed);
    let live = LIVE.load(Relaxed);
    PEAK.store(live, Relaxed);
    tracing::info!(live_bytes = live, "rust_allocator_begin");
}

/// Emits an approximate snapshot of interval totals and live allocation bytes.
pub fn report() {
    tracing::info!(
        allocations = CALLS.load(Relaxed),
        allocated_bytes = BYTES.load(Relaxed),
        live_bytes = LIVE.load(Relaxed),
        peak_live_bytes = PEAK.load(Relaxed),
        "rust_allocator"
    );
}
