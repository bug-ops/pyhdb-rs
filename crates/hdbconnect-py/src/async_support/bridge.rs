//! Rust future to Python awaitable bridge that waits at exit for results being delivered.
//!
//! A tokio thread hands each result to the event loop by running Python code. The loop may
//! finish, and the interpreter start to finalize, while that thread is still in Python.
//! `CPython` before 3.14 then ends the thread with `pthread_exit`, which unwinds through Rust
//! frames and aborts the process on Linux. The bridge counts the deliveries in flight, and an
//! `atexit` hook waits for them before finalization starts.
//!
//! After that wait the gate is closed: a later result is discarded without entering Python,
//! and a new submission fails. Not covered: a delivery that outlasts the bounded wait.
//!
//! The task locals live in this module, so `into_future` and `get_current_locals` of
//! `pyo3_async_runtimes::tokio` do not see them inside these futures.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use hdbconnect_session::runtime::contain;
use pyo3::prelude::*;
use pyo3_async_runtimes::TaskLocals;
use pyo3_async_runtimes::generic::{self, ContextExt, Runtime};
use pyo3_async_runtimes::tokio::get_runtime;
use tokio::task::{JoinError, JoinHandle};

use crate::error::PyHdbError;

/// Bound of the wait at exit, so that a stuck delivery cannot hang the interpreter.
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

static IN_FLIGHT: Deliveries = Deliveries::new();

/// Process that registered the exit hook.
static HOOK_PID: OnceLock<u32> = OnceLock::new();

tokio::task_local! {
    static TASK_LOCALS: TaskLocals;
}

#[derive(Default)]
struct Gate {
    in_flight: usize,
    closed: bool,
}

struct Deliveries {
    gate: Mutex<Gate>,
    idle: Condvar,
}

impl Deliveries {
    const fn new() -> Self {
        Self {
            gate: Mutex::new(Gate {
                in_flight: 0,
                closed: false,
            }),
            idle: Condvar::new(),
        }
    }

    fn gate(&self) -> std::sync::MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_closed(&self) -> bool {
        self.gate().closed
    }

    /// `None` once the gate is closed.
    fn begin(&self) -> Option<Delivery<'_>> {
        let mut gate = self.gate();
        if gate.closed {
            return None;
        }
        gate.in_flight += 1;
        drop(gate);
        Some(Delivery(self))
    }

    /// Wait for the deliveries in flight, then close the gate.
    ///
    /// Returns `false` if deliveries are still in flight after `timeout`.
    fn close(&self, timeout: Duration) -> bool {
        let (mut gate, _) = self
            .idle
            .wait_timeout_while(self.gate(), timeout, |gate| gate.in_flight > 0)
            .unwrap_or_else(PoisonError::into_inner);
        gate.closed = true;
        gate.in_flight == 0
    }
}

struct Delivery<'a>(&'a Deliveries);

impl Drop for Delivery<'_> {
    fn drop(&mut self) {
        let mut gate = self.0.gate();
        gate.in_flight -= 1;
        if gate.in_flight == 0 {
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
        let Some(delivery) = IN_FLIGHT.begin() else {
            // Dropping the closure would release Python objects during finalization.
            std::mem::forget(f);
            return get_runtime().spawn(async {});
        };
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
/// `atexit` hook cannot wait for. A panic of `fut` is raised as `DataError`.
pub fn future_into_py<F, T>(py: Python<'_>, fut: F) -> PyResult<Bound<'_, PyAny>>
where
    F: Future<Output = PyResult<T>> + Send + 'static,
    T: for<'py> IntoPyObject<'py> + Send + 'static,
{
    if IN_FLIGHT.is_closed() {
        return Err(PyHdbError::operational("interpreter is shutting down").into());
    }
    generic::future_into_py::<Bridge, _, T>(py, async move {
        contain(fut).await.map_err(PyHdbError::from)?
    })
}

#[pyfunction]
fn wait_for_deliveries(py: Python<'_>) {
    // A forked child inherits the count, and maybe the locked mutex, but not the threads.
    if HOOK_PID.get() != Some(&std::process::id()) {
        return;
    }
    // Detached, because a delivery needs the GIL to finish.
    if !py.detach(|| IN_FLIGHT.close(EXIT_TIMEOUT)) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_waits_for_deliveries_and_rejects_later_ones() {
        let deliveries = Deliveries::new();
        let delivery = deliveries.begin();
        assert!(delivery.is_some());
        drop(delivery);
        assert!(deliveries.close(Duration::ZERO));
        assert!(deliveries.is_closed());
        assert!(deliveries.begin().is_none());
    }

    #[test]
    fn closing_times_out_but_still_closes() {
        let deliveries = Deliveries::new();
        let delivery = deliveries.begin();
        assert!(!deliveries.close(Duration::ZERO));
        assert!(deliveries.begin().is_none());
        drop(delivery);
    }
}
