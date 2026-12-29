//! Dedicated tokio runtime: sync bridge and teardown context for driver objects.
//!
//! `block_on` serves the sync Python API and must never be called from inside a
//! tokio worker thread. [`InRuntime`] serves both APIs.
//!
//! Every future that talks to the server runs under `contain`, so that a panic of the
//! driver reaches Python as an exception.

use std::cell::Cell;
use std::future::Future;
use std::mem::{DropGuard, ManuallyDrop};
use std::ops::{Deref, DerefMut};
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::OnceLock;
use std::task::Poll;

use pyo3::Python;

use crate::error::PyHdbError;

const INTERNAL_FAILURE: &str = "internal failure while handling the server reply";

std::thread_local! {
    /// Set while a panic of this thread is going to be turned into an exception.
    static CONTAINING: Cell<bool> = const { Cell::new(false) };
    /// Where the last such panic was raised.
    static ORIGIN: Cell<Option<String>> = const { Cell::new(None) };
}

/// Keep panics that [`contain`] turns into exceptions off stderr, noting where they arose.
///
/// The extension module has a panic hook of its own, so no other library is affected.
pub(crate) fn silence_contained_panics() {
    let report = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if CONTAINING.get() {
            // File name and line only: a panic message can quote data, and the path is
            // that of the build machine.
            ORIGIN.set(info.location().and_then(|location| {
                let file = Path::new(location.file()).file_name()?;
                Some(format!("{}:{}", file.display(), location.line()))
            }));
        } else {
            report(info);
        }
    }));
}

fn contained_panic() -> PyHdbError {
    PyHdbError::data(ORIGIN.take().map_or_else(
        || INTERNAL_FAILURE.to_string(),
        |origin| format!("{INTERNAL_FAILURE} ({origin})"),
    ))
}

/// Await `future`, turning a panic into a `DataError`.
///
/// The driver asserts on values it cannot represent, such as a date outside the HANA
/// range. Whatever `future` was working on is left halfway and must not be used again.
pub(crate) async fn contain<F: Future>(future: F) -> Result<F::Output, PyHdbError> {
    let mut future = std::pin::pin!(future);
    std::future::poll_fn(|cx| {
        let _containing = DropGuard::new(CONTAINING.replace(true), |before| CONTAINING.set(before));
        panic::catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(cx)))
            .map_or_else(|_| Poll::Ready(Err(contained_panic())), |poll| poll.map(Ok))
    })
    .await
}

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

/// Run an async future to completion on the sync runtime, containing its panics.
///
/// Must only be called from Python main thread (non-tokio-worker).
pub(crate) fn block_on<F: Future>(f: F) -> Result<F::Output, PyHdbError> {
    sync_rt().block_on(contain(f))
}

/// Run a future of the sync API with the GIL released.
///
/// Every sync network call goes through this, so that other Python threads keep running
/// while one waits for the server.
pub(crate) fn blocking<F>(py: Python<'_>, f: F) -> Result<F::Output, PyHdbError>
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

    #[test]
    fn a_panic_becomes_a_data_error_that_names_only_its_location() {
        silence_contained_panics();
        let outcome = block_on(async { panic!("driver assertion") });
        let Err(PyHdbError::Data(message)) = outcome else {
            panic!("expected a data error");
        };
        let origin = message.strip_prefix("internal failure while handling the server reply (");
        assert!(
            origin.is_some_and(|origin| origin.starts_with("runtime.rs:")),
            "{message}"
        );
        assert_eq!(block_on(async { 1 }).ok(), Some(1));
    }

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
