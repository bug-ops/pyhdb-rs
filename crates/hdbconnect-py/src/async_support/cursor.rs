//! Async cursor implementation for Python.
//!
//! Note: fetch methods raise `NotSupportedError`. Use `execute_arrow()` on connection.

use std::sync::Arc;

use hdbconnect_session::arrow_params::ArrowParameterStream;
use hdbconnect_session::params::{ParameterBatch, ParameterRow};
use hdbconnect_session::session::{Executed, Ingested, Session};
use hdbconnect_session::statement::{StatementOutcome, total_row_count};
use parking_lot::Mutex;
use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};

use super::future_into_py;
use super::session_source::PySessionSource;
use crate::cursor::description::ColumnDescription;
use crate::error::PyHdbError;
use crate::statement::{RowCountTuple, build_description, description_list};
use crate::types::FromPython;
use crate::types::arrow_params::ingest_statement;
use crate::utils::procedure_call;

/// What the cursor remembers about the last executed statement.
struct LastStatement {
    description: Option<Vec<ColumnDescription>>,
    rowcount: i64,
    per_row: Option<Arc<RowCountTuple>>,
}

impl Default for LastStatement {
    fn default() -> Self {
        Self {
            description: None,
            rowcount: -1,
            per_row: None,
        }
    }
}

/// Remember the outcome, discarding any result set so the statement can be reused.
fn settle(session: &Session, executed: Executed) -> LastStatement {
    let Executed {
        outcome,
        statement,
        per_row,
    } = executed;
    let last = match &outcome {
        StatementOutcome::Rows(result_set) => LastStatement {
            description: Some(build_description(result_set)),
            ..LastStatement::default()
        },
        StatementOutcome::RowCount(counts) => LastStatement {
            description: None,
            rowcount: total_row_count(counts),
            per_row: per_row.map(|counts| Arc::new(counts.into())),
        },
        StatementOutcome::Success | StatementOutcome::Multiple(_) => LastStatement::default(),
    };
    drop(outcome);
    if let Some(statement) = statement {
        session.check_in(statement);
    }
    last
}

/// Cursor of the async API.
#[pyclass(name = "AsyncCursor", module = "pyhdb_rs._core")]
pub struct AsyncPyCursor {
    source: PySessionSource,
    last: Arc<Mutex<LastStatement>>,
    #[pyo3(get, set)]
    arraysize: usize,
}

impl std::fmt::Debug for AsyncPyCursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncPyCursor")
            .field("rowcount", &self.last.lock().rowcount)
            .field("arraysize", &self.arraysize)
            .finish_non_exhaustive()
    }
}

impl AsyncPyCursor {
    pub(crate) fn new(source: PySessionSource) -> Self {
        Self {
            source,
            last: Arc::default(),
            arraysize: 1,
        }
    }

    fn reset(&self) {
        *self.last.lock() = LastStatement::default();
    }

    fn run<'py>(
        &self,
        py: Python<'py>,
        sql: String,
        parameters: Option<ParameterRow>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let last = Arc::clone(&self.last);
        self.source.run(py, |lease| async move {
            let executed = lease
                .session()
                .execute(&sql, parameters)
                .await
                .map_err(PyHdbError::from)?;
            *last.lock() = settle(lease.session(), executed);
            Ok(())
        })
    }
}

#[pymethods]
impl AsyncPyCursor {
    #[getter]
    fn rowcount(&self) -> i64 {
        self.last.lock().rowcount
    }

    /// Affected rows of each input row of the last batch; see `Cursor.rowcounts`.
    #[getter]
    fn rowcounts<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyTuple>>> {
        // Not under the lock: building the tuple can run Python code.
        let counts = self.last.lock().per_row.clone();
        counts.map(|counts| counts.tuple(py)).transpose()
    }

    #[getter]
    fn description<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyList>>> {
        let last = self.last.lock();
        last.description
            .as_deref()
            .map(|columns| description_list(py, columns))
            .transpose()
    }

    /// Execute a statement, binding `parameters` to its `?` placeholders.
    #[pyo3(signature = (sql, parameters=None))]
    fn execute<'py>(
        &self,
        py: Python<'py>,
        sql: String,
        parameters: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.reset();
        let row = parameters.map(ParameterRow::from_python).transpose()?;
        self.run(py, sql, row)
    }

    /// Execute a statement once per row of `seq_of_parameters`, as one batch.
    ///
    /// Without a sequence the statement is executed once. `rowcount` is the number of
    /// affected rows.
    #[pyo3(signature = (sql, seq_of_parameters=None))]
    fn executemany<'py>(
        &self,
        py: Python<'py>,
        sql: String,
        seq_of_parameters: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.reset();
        let Some(sequence) = seq_of_parameters else {
            return self.run(py, sql, None);
        };
        let batch = ParameterBatch::from_python(sequence)?;
        let last = Arc::clone(&self.last);
        self.source.run(py, |lease| async move {
            let executed = lease
                .session()
                .execute_batch(&sql, batch)
                .await
                .map_err(PyHdbError::from)?;
            *last.lock() = settle(lease.session(), executed);
            Ok(())
        })
    }

    /// Execute a DML statement once per row of Arrow data.
    ///
    /// Behaves like `Cursor.executemany_arrow`: rows are sent in chunks, and under
    /// autocommit each chunk commits on its own.
    ///
    /// Raises:
    ///     `NotSupportedError`: If a column has an unsupported Arrow type
    ///     `DataError`: If a value cannot be represented in HANA
    ///     `ProgrammingError`: If `data` is not Arrow data, the statement is not DML or the
    ///         column count differs
    fn executemany_arrow<'py>(
        &self,
        py: Python<'py>,
        sql: String,
        data: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.reset();
        let stream = ArrowParameterStream::from_python(data)?;
        let last = Arc::clone(&self.last);
        self.source.run(py, |lease| async move {
            let statement = ingest_statement(&sql)?;
            let Ingested { rowcount, per_row } = lease
                .session()
                .execute_arrow_batches(statement, stream)
                .await
                .map_err(PyHdbError::from)?;
            *last.lock() = LastStatement {
                description: None,
                rowcount,
                per_row: per_row.map(|counts| Arc::new(counts.into())),
            };
            Ok(())
        })
    }

    /// Call a stored database procedure.
    ///
    /// Resolves to the input parameters unchanged. Result sets are not accessible, so
    /// `description` stays `None`.
    ///
    /// Raises:
    ///     `ProgrammingError`: If the procedure name is invalid
    #[pyo3(signature = (procname, parameters=None))]
    fn callproc<'py>(
        &self,
        py: Python<'py>,
        procname: &str,
        parameters: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.reset();
        let (sql, row) = procedure_call(procname, parameters.as_ref())?;
        let inputs = parameters.map(Bound::unbind);
        let last = Arc::clone(&self.last);
        self.source.run(py, |lease| async move {
            let executed = lease
                .session()
                .execute(&sql, row)
                .await
                .map_err(PyHdbError::from)?;
            *last.lock() = LastStatement {
                description: None,
                ..settle(lease.session(), executed)
            };
            Ok(inputs)
        })
    }

    /// Skip to next result set.
    ///
    /// Returns:
    ///     False (multiple result sets are not supported)
    #[expect(
        clippy::unused_self,
        clippy::missing_const_for_fn,
        reason = "Python method"
    )]
    fn nextset(&self) -> bool {
        false
    }

    #[expect(clippy::unused_self, reason = "Python method")]
    fn fetchone(&self) -> PyResult<()> {
        Err(
            PyHdbError::not_supported("fetchone() not supported; use connection.execute_arrow()")
                .into(),
        )
    }

    #[expect(clippy::unused_self, reason = "Python method")]
    #[pyo3(signature = (size=None))]
    fn fetchmany(&self, size: Option<i64>) -> PyResult<()> {
        let _ = size;
        Err(
            PyHdbError::not_supported("fetchmany() not supported; use connection.execute_arrow()")
                .into(),
        )
    }

    #[expect(clippy::unused_self, reason = "Python method")]
    fn fetchall(&self) -> PyResult<()> {
        Err(
            PyHdbError::not_supported("fetchall() not supported; use connection.execute_arrow()")
                .into(),
        )
    }

    fn close(&self) {
        self.reset();
    }

    const fn __aiter__(slf: Py<Self>) -> Py<Self> {
        slf
    }

    // ASSUMPTION: iteration fails like `fetchone` rather than looking like an empty result.
    #[expect(clippy::unused_self, reason = "Python method")]
    fn __anext__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        future_into_py(py, async {
            Err::<(), _>(
                PyHdbError::not_supported(
                    "async iteration not supported; use connection.execute_arrow()",
                )
                .into(),
            )
        })
    }

    fn __aenter__(slf: Py<Self>, py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        future_into_py(py, async move { Ok(slf) })
    }

    fn __aexit__<'py>(
        &self,
        py: Python<'py>,
        _exc_type: Option<&Bound<'py, PyAny>>,
        _exc_val: Option<&Bound<'py, PyAny>>,
        _exc_tb: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.close();
        future_into_py(py, async move { Ok(false) })
    }

    fn __repr__(&self) -> String {
        format!(
            "AsyncCursor(rowcount={}, arraysize={})",
            self.rowcount(),
            self.arraysize
        )
    }
}
