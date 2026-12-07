//! Rust future to Python awaitable bridge that waits at exit for results being delivered.
//!
//! A tokio thread hands each result to the event loop by running Python code. The loop may
//! finish, and the interpreter start to finalize, while that thread is still in Python.
//! `CPython` before 3.14 then ends the thread with `pthread_exit`, which unwinds through Rust
//! frames and aborts the process on Linux. The bridge counts the deliveries in flight, and an
//! `atexit` hook waits for them before finalization starts.
//!
//! Not covered: a delivery that starts after the hook has run, such as one for a cancelled
//! future or for an event loop driven by a later `atexit` hook (#338), and one that outlasts
//! the bounded wait.
//!
//! The task locals live in this module, so `into_future` and `get_current_locals` of
//! `pyo3_async_runtimes::tokio` do not see them inside these futures.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use pyo3::prelude::*;
use pyo3_async_runtimes::TaskLocals;
use pyo3_async_runtimes::generic::{self, ContextExt, Runtime};
use pyo3_async_runtimes::tokio::get_runtime;
use tokio::task::{JoinError, JoinHandle};

/// Bound of the wait at exit, so that a stuck delivery cannot hang the interpreter.
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

static IN_FLIGHT: Deliveries = Deliveries::new();

/// Process that registered the exit hook.
static HOOK_PID: OnceLock<u32> = OnceLock::new();

tokio::task_local! {
    static TASK_LOCALS: TaskLocals;
}

struct Deliveries {
    count: Mutex<usize>,
    idle: Condvar,
}

impl Deliveries {
    const fn new() -> Self {
        Self {
            count: Mutex::new(0),
            idle: Condvar::new(),
        }
    }

    fn begin(&self) -> Delivery<'_> {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Delivery(self)
    }

    /// Returns `false` if deliveries are still in flight after `timeout`.
    fn wait_idle(&self, timeout: Duration) -> bool {
        let count = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        let (count, _) = self
            .idle
            .wait_timeout_while(count, timeout, |count| *count > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *count == 0
    }
}

struct Delivery<'a>(&'a Deliveries);

impl Drop for Delivery<'_> {
    fn drop(&mut self) {
        let mut count = self.0.count.lock().unwrap_or_else(PoisonError::into_inner);
        *count -= 1;
        if *count == 0 {
            self.0.idle.notify_all();
        }
    }
}

/// The tokio runtime of `pyo3-async-runtimes`, with its Python deliveries counted.
struct Bridge;

impl Runtime for Bridge {
    type JoinError = JoinError;
    type JoinHandle = JoinHandle<()>;

    fn spawn<F>(fut: F) -> Self::JoinHandle
    where
        F: Future<Output = ()> + Send + 'static,
    {
        get_runtime().spawn(fut)
    }

    // `generic::future_into_py` uses blocking tasks only to deliver results to Python.
    fn spawn_blocking<F>(f: F) -> Self::JoinHandle
    where
        F: FnOnce() + Send + 'static,
    {
        let delivery = IN_FLIGHT.begin();
        get_runtime().spawn_blocking(move || {
            let _delivery = delivery;
            f();
        })
    }
}

impl ContextExt for Bridge {
    fn scope<F, R>(locals: TaskLocals, fut: F) -> Pin<Box<dyn Future<Output = R> + Send>>
    where
        F: Future<Output = R> + Send + 'static,
    {
        Box::pin(TASK_LOCALS.scope(locals, fut))
    }

    fn get_task_locals() -> Option<TaskLocals> {
        TASK_LOCALS.try_with(TaskLocals::clone).ok()
    }
}

/// Convert a Rust future into a Python awaitable on the running event loop.
///
/// Use this instead of `pyo3_async_runtimes::tokio::future_into_py`, whose deliveries the
/// `atexit` hook cannot wait for.
pub fn future_into_py<F, T>(py: Python<'_>, fut: F) -> PyResult<Bound<'_, PyAny>>
where
    F: Future<Output = PyResult<T>> + Send + 'static,
    T: for<'py> IntoPyObject<'py> + Send + 'static,
{
    generic::future_into_py::<Bridge, F, T>(py, fut)
}

#[pyfunction]
fn wait_for_deliveries(py: Python<'_>) {
    // A forked child inherits the count, and maybe the locked mutex, but not the threads.
    if HOOK_PID.get() != Some(&std::process::id()) {
        return;
    }
    // Detached, because a delivery needs the GIL to finish.
    if !py.detach(|| IN_FLIGHT.wait_idle(EXIT_TIMEOUT)) {
        eprintln!(
            "pyhdb_rs: an async result is still being delivered after {EXIT_TIMEOUT:?}; \
             exiting anyway, which may abort the interpreter"
        );
    }
}

/// Register the `atexit` hook that waits for deliveries still running in Python.
pub fn register_exit_hook(py: Python<'_>) -> PyResult<()> {
    HOOK_PID.get_or_init(std::process::id);
    let hook = wrap_pyfunction!(wait_for_deliveries, py)?;
    py.import("atexit")?.call_method1("register", (hook,))?;
    Ok(())
}
