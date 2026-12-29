//! Utilities for dhat heap profiling, enabled by the `profiling` feature.
//!
//! The library declares no global allocator: the binary that profiles declares
//! `dhat::Alloc` as its own, as `examples/heap_profile.rs` does.

/// Starts the dhat heap profiler.
///
/// The returned `Profiler` writes `dhat-heap.json` to the current working directory on drop.
/// It records allocations only when the global allocator of the program is `dhat::Alloc`.
#[must_use]
pub fn init() -> dhat::Profiler {
    dhat::Profiler::new_heap()
}
