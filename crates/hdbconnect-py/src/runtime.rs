//! Dedicated tokio runtime: sync bridge and teardown context for driver objects.
//!
//! `block_on` serves the sync Python API and must never be called from inside a
//! tokio worker thread. [`InRuntime`] serves both APIs.

use std::future::Future;
use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};
use std::sync::OnceLock;

use pyo3::Python;

static SYNC_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

#[expect(clippy::expect_used, reason = "nothing can work without a runtime")]
fn sync_rt() -> &'static tokio::runtime::Runtime {
    SYNC_RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to build sync tokio runtime")
    })
}

/// Run an async future to completion on the sync runtime.
///
/// Must only be called from Python main thread (non-tokio-worker).
pub(crate) fn block_on<F: Future>(f: F) -> F::Output {
    sync_rt().block_on(f)
}

/// Run a future of the sync API with the GIL released.
///
/// Every sync network call goes through this, so that other Python threads keep running
/// while one waits for the server.
pub(crate) fn blocking<F>(py: Python<'_>, f: F) -> F::Output
where
    F: Future + Send,
    F::Output: Send,
{
    py.detach(|| block_on(f))
}

/// Owns a driver value and drops it inside a tokio runtime context.
///
/// The `Drop` impls of the driver's connection, result set and statement call
/// `tokio::spawn`, which panics (aborting the interpreter) on a thread without a
/// runtime. Python releases objects on arbitrary threads, so every stored driver
/// value is wrapped in this type.
///
/// Drop always enters the sync runtime, also for objects of the async API: the
/// spawned cleanup only needs some live runtime to run on.
#[derive(Debug)]
pub struct InRuntime<T>(ManuallyDrop<T>);

impl<T> InRuntime<T> {
    /// Wrap a driver value.
    pub const fn new(value: T) -> Self {
        Self(ManuallyDrop::new(value))
    }
}

impl<T> Deref for InRuntime<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for InRuntime<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T> Drop for InRuntime<T> {
    #[expect(unsafe_code, reason = "the value must drop inside the runtime context")]
    fn drop(&mut self) {
        let _context = sync_rt().enter();
        // SAFETY: the value is dropped only here and never accessed afterwards.
        unsafe { ManuallyDrop::drop(&mut self.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SpawnsOnDrop;

    impl Drop for SpawnsOnDrop {
        fn drop(&mut self) {
            drop(tokio::spawn(async {}));
        }
    }

    #[test]
    fn drops_value_inside_runtime_context() {
        drop(InRuntime::new(SpawnsOnDrop));
    }
}
