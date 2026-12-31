//! `PyO3` Cursor wrapper for Python.
//!
//! Provides DB-API 2.0 compliant cursor.

use std::sync::Arc;

use hdbconnect_async::Row;
use hdbconnect_session::arrow_params::ArrowParameterStream;
use hdbconnect_session::params::{ParameterBatch, ParameterRow};
use hdbconnect_session::runtime::InRuntime;
use hdbconnect_session::session::{
    Executed, Ingested, OpenResult, Session, SlotHandle, no_result_set,
};
use hdbconnect_session::statement::{StatementOutcome, total_row_count};
use parking_lot::Mutex;
use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};

use crate::config::PyArrowConfig;
use crate::cursor::description::ColumnDescription;
use crate::error::PyHdbError;
use crate::reader::PyRecordBatchReader;
use crate::runtime::blocking;
use crate::statement::{RowCountTuple, build_description, description_list, single_result_set};
use crate::types::arrow_params::ingest_statement;
use crate::types::{FromPython, hana_value_to_python};
use crate::utils::procedure_call;

/// Rows `fetchmany` and `fetchall` read before converting them, to bound peak memory.
const CONVERSION_CHUNK: usize = 1000;

/// The unread results of the last statement.
#[derive(Debug, Clone)]
struct Results {
    slot: Arc<SlotHandle>,
    /// Whether a procedure produced them, which makes `nextset` meaningful.
    from_procedure: bool,
}

#[derive(Debug)]
struct CursorData {
    results: Option<Results>,
    description: Option<Vec<ColumnDescription>>,
    rowcount: i64,
    per_row: Option<Arc<RowCountTuple>>,
}

impl CursorData {
    const fn empty() -> Self {
        Self {
            results: None,
            description: None,
            rowcount: -1,
            per_row: None,
        }
    }
}

/// Python Cursor class.
///
/// DB-API 2.0 compliant cursor object.
#[pyclass(name = "Cursor", module = "pyhdb_rs._core")]
#[derive(Debug)]
pub struct PyCursor {
    session: Arc<Session>,
    data: Mutex<CursorData>,
    /// Array size for fetchmany.
    #[pyo3(get, set)]
    arraysize: usize,
}

impl PyCursor {
    pub(crate) const fn new(session: Arc<Session>) -> Self {
        Self {
            session,
            data: Mutex::new(CursorData::empty()),
            arraysize: 1,
        }
    }

    /// Discard the previous result before a new statement runs (PEP 249), so a
    /// failing statement cannot leave stale rows behind.
    fn reset(&self) {
        let previous = std::mem::replace(&mut *self.data.lock(), CursorData::empty());
        drop(previous);
    }

    /// Store what the server returned for the executed statement.
    fn apply(&self, executed: Executed) -> Result<(), PyHdbError> {
        let Executed {
            outcome,
            statement,
            per_row,
        } = executed;
        let (open, from_procedure) = match outcome {
            StatementOutcome::Rows(result_set) => (OpenResult::rows(result_set, statement), false),
            StatementOutcome::RowCount(counts) => {
                let mut data = self.data.lock();
                data.rowcount = total_row_count(&counts);
                data.per_row = per_row.map(|counts| Arc::new(counts.into()));
                drop(data);
                return Ok(());
            }
            StatementOutcome::Success => return Ok(()),
            StatementOutcome::Multiple(values) => (OpenResult::multiple(values, statement), true),
        };
        let description = open.current().map(build_description);
        if description.is_none() {
            return Ok(());
        }
        let slot = Arc::new(self.session.open_result(open).map_err(PyHdbError::from)?);
        let data = CursorData {
            results: Some(Results {
                slot,
                from_procedure,
            }),
            description,
            rowcount: -1,
            per_row: None,
        };
        let previous = std::mem::replace(&mut *self.data.lock(), data);
        drop(previous);
        Ok(())
    }

    fn run(&self, py: Python<'_>, sql: &str, parameters: Option<ParameterRow>) -> PyResult<()> {
        let executed =
            blocking(py, self.session.execute(sql, parameters))?.map_err(PyHdbError::from)?;
        self.apply(executed)?;
        Ok(())
    }

    fn results(&self) -> Result<Results, PyHdbError> {
        self.session.ensure_open()?;
        Ok(self.data.lock().results.clone().ok_or_else(no_result_set)?)
    }

    /// Read rows with the GIL released, converting and freeing them chunk by chunk.
    fn fetch_rows<'py>(&self, py: Python<'py>, limit: usize) -> PyResult<Vec<Bound<'py, PyTuple>>> {
        let slot = self.results()?.slot;
        let mut tuples = Vec::new();
        loop {
            let wanted = (limit - tuples.len()).min(CONVERSION_CHUNK);
            let rows: InRuntime<Vec<Row>> =
                py.detach(|| slot.fetch(wanted)).map_err(PyHdbError::from)?;
            for row in rows.iter() {
                tuples.push(row_to_python(py, row)?);
            }
            if rows.len() < wanted || tuples.len() == limit {
                return Ok(tuples);
            }
        }
    }
}

#[pymethods]
impl PyCursor {
    /// Number of rows affected by the last DML, `-1` if undetermined.
    #[getter]
    fn rowcount(&self) -> i64 {
        self.data.lock().rowcount
    }

    /// Affected rows of each input row of the last batch, in input order.
    ///
    /// Set by a successful `executemany` or `executemany_arrow`, where the counts add up
    /// to `rowcount`; empty Arrow data gives `()`. `None` before any batch, after any other
    /// statement, after a failure, and when the server did not send exactly one count per
    /// row. A count of 0 means that the row changed nothing or that the server did not say.
    /// The tuple is built on the first read and then reused. Until the next statement the
    /// cursor keeps 4 bytes per input row, and at least 8 more once read, which matters for
    /// very large Arrow data.
    #[getter]
    fn rowcounts<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyTuple>>> {
        // Not under the lock: building the tuple can run Python code.
        let counts = self.data.lock().per_row.clone();
        counts.map(|counts| counts.tuple(py)).transpose()
    }

    /// Column descriptions from the last query.
    #[getter]
    fn description<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyList>>> {
        self.data
            .lock()
            .description
            .as_deref()
            .map(|columns| description_list(py, columns))
            .transpose()
    }

    /// Execute a SQL query with optional parameters.
    ///
    /// Parameters are passed as a tuple or list and bound to ? placeholders in the SQL.
    /// Parameterized statements are prepared once and reused.
    #[pyo3(signature = (sql, parameters=None))]
    fn execute(
        &self,
        py: Python<'_>,
        sql: &str,
        parameters: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        self.reset();
        let row = parameters.map(ParameterRow::from_python).transpose()?;
        self.run(py, sql, row)
    }

    /// Execute a DML statement with optional batch parameters.
    ///
    /// For batch INSERT operations, accepts a sequence of parameter tuples/lists.
    #[pyo3(signature = (sql, seq_of_parameters=None))]
    fn executemany(
        &self,
        py: Python<'_>,
        sql: &str,
        seq_of_parameters: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        self.reset();
        let Some(sequence) = seq_of_parameters else {
            return self.run(py, sql, None);
        };
        let batch = ParameterBatch::from_python(sequence)?;
        let executed =
            blocking(py, self.session.execute_batch(sql, batch))?.map_err(PyHdbError::from)?;
        self.apply(executed)?;
        Ok(())
    }

    /// Execute a DML statement once per row of Arrow data.
    ///
    /// Columns bind to the `?` placeholders in order. Rows are sent in chunks of at most
    /// 10,000 rows or 16 MiB of converted values; under autocommit each chunk commits on
    /// its own, so turn autocommit off to apply all rows or none. `rowcount` is the number
    /// of affected rows and `rowcounts` has the count of each row. Integer columns are refused for
    /// date and time parameters. Dictionary columns are bound as their values. An integer or float
    /// column value that a `DOUBLE` or `REAL` parameter cannot hold exactly raises `DataError`;
    /// decimal and text values are rounded to the nearest float, and raise `DataError` when out of
    /// their range. A float bound to a `DECIMAL` parameter is sent as its shortest round-trip
    /// text; NaN and infinity raise `DataError`.
    ///
    /// Args:
    ///     sql: INSERT, UPSERT, REPLACE, UPDATE, DELETE or MERGE statement
    ///     data: Object with `__arrow_c_stream__` or `__arrow_c_array__` (`PyArrow`, Polars,
    ///         pandas 2.2+)
    ///
    /// Raises:
    ///     `NotSupportedError`: If a column has an unsupported Arrow type
    ///     `DataError`: If a value cannot be represented in HANA
    ///     `ProgrammingError`: If `data` is not Arrow data, the statement is not DML or the
    ///         column count differs
    ///
    /// Example:
    /// ```python
    /// cursor.executemany_arrow("INSERT INTO T VALUES (?, ?)", polars_frame)
    /// ```
    fn executemany_arrow(
        &self,
        py: Python<'_>,
        sql: &str,
        data: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        self.reset();
        let stream = ArrowParameterStream::from_python(data)?;
        let statement = ingest_statement(sql)?;
        let Ingested { rowcount, per_row } =
            blocking(py, self.session.execute_arrow_batches(statement, stream))?
                .map_err(PyHdbError::from)?;
        let mut data = self.data.lock();
        data.rowcount = rowcount;
        data.per_row = per_row.map(|counts| Arc::new(counts.into()));
        drop(data);
        Ok(())
    }

    /// Call a stored database procedure.
    ///
    /// DB-API 2.0 compliant stored procedure execution with multiple result sets support.
    ///
    /// Args:
    ///     procname: Procedure name (schema.procedure or procedure)
    ///     parameters: Optional sequence of input parameters
    ///
    /// Returns:
    ///     Input parameters unchanged (per DB-API 2.0 spec)
    ///
    /// Example:
    /// ```python
    /// # Procedure: CREATE PROCEDURE GET_USER(IN user_id INT)
    /// result = cursor.callproc("GET_USER", [123])
    /// row = cursor.fetchone()  # Get output from first result set
    ///
    /// # For procedures returning multiple result sets:
    /// cursor.callproc("MULTI_RESULT_PROC")
    /// first_results = cursor.fetchall()
    /// if cursor.nextset():
    ///     second_results = cursor.fetchall()
    /// ```
    #[pyo3(signature = (procname, parameters=None))]
    fn callproc<'py>(
        &self,
        py: Python<'py>,
        procname: &str,
        parameters: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.reset();
        let (sql, row) = procedure_call(procname, parameters.as_ref())?;
        self.run(py, &sql, row)?;
        // DB-API 2.0: return input parameters unchanged
        Ok(parameters)
    }

    /// Skip to next result set from a stored procedure.
    ///
    /// DB-API 2.0 optional extension for multiple result sets.
    ///
    /// Returns:
    ///     True if there is another result set, False otherwise
    ///
    /// Example:
    /// ```python
    /// cursor.callproc("MULTI_RESULT_PROC")
    /// first_results = cursor.fetchall()
    ///
    /// if cursor.nextset():
    ///     second_results = cursor.fetchall()
    ///
    /// if cursor.nextset():
    ///     third_results = cursor.fetchall()
    /// ```
    fn nextset(&self, py: Python<'_>) -> PyResult<bool> {
        self.session.ensure_open().map_err(PyHdbError::from)?;
        let Some(results) = self.data.lock().results.clone() else {
            return Ok(false);
        };
        if !results.from_procedure {
            return Ok(false);
        }
        let description = py.detach(|| {
            results.slot.with(|open| {
                open.advance();
                open.current().map(build_description)
            })
        });
        let description = description.map_err(PyHdbError::from)?;
        let more = description.is_some();
        let mut data = self.data.lock();
        data.description = description;
        let consumed = if more { None } else { data.results.take() };
        drop(data);
        drop(consumed);
        Ok(more)
    }

    /// Fetch one row from the result set.
    fn fetchone<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyTuple>>> {
        let slot = self.results()?.slot;
        if let Some(row) = slot.buffered_row() {
            return row_to_python(py, &*row.map_err(PyHdbError::from)?).map(Some);
        }
        let row = py.detach(|| slot.fetch_one()).map_err(PyHdbError::from)?;
        row.as_ref().map(|row| row_to_python(py, row)).transpose()
    }

    /// Fetch up to `size` rows (default: `arraysize`) from the result set.
    #[pyo3(signature = (size=None))]
    fn fetchmany<'py>(&self, py: Python<'py>, size: Option<i64>) -> PyResult<Bound<'py, PyList>> {
        let size = match size {
            Some(size) => usize::try_from(size)
                .map_err(|_| PyHdbError::programming("fetchmany size must not be negative"))?,
            None => self.arraysize,
        };
        PyList::new(py, self.fetch_rows(py, size)?)
    }

    /// Fetch all remaining rows from the result set.
    fn fetchall<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        PyList::new(py, self.fetch_rows(py, usize::MAX)?)
    }

    /// Close the cursor.
    fn close(&self) {
        self.reset();
    }

    /// Get results as Arrow `RecordBatchReader`.
    ///
    /// Args:
    ///     config: Optional Arrow configuration (`batch_size`, etc.)
    ///
    /// Returns:
    ///     `RecordBatchReader` for streaming results
    ///
    /// Example:
    /// ```python
    /// from pyhdb_rs import ArrowConfig
    /// import polars as pl
    ///
    /// cursor.execute("SELECT * FROM T")
    ///
    /// # With default config
    /// reader = cursor.fetch_arrow()
    /// df = pl.DataFrame(reader)
    ///
    /// # With custom batch size
    /// config = ArrowConfig(batch_size=10000)
    /// reader = cursor.fetch_arrow(config=config)
    /// ```
    #[pyo3(signature = (config=None))]
    fn fetch_arrow(
        &self,
        py: Python<'_>,
        config: Option<&PyArrowConfig>,
    ) -> PyResult<PyRecordBatchReader> {
        let Results { slot, .. } = self.results()?;
        {
            let mut data = self.data.lock();
            data.results = None;
            data.description = None;
        }
        let config = PyArrowConfig::reader_config(config);
        Ok(py.detach(|| PyRecordBatchReader::from_slot(slot, config))?)
    }

    /// Execute a query and return Arrow `RecordBatchReader`.
    ///
    /// Args:
    ///     sql: SQL query string
    ///     config: Optional Arrow configuration (`batch_size`, etc.)
    ///     parameters: Values for the `?` placeholders, bound as by `execute`
    ///
    /// Returns:
    ///     `RecordBatchReader` for streaming results
    ///
    /// Example:
    /// ```python
    /// from pyhdb_rs import ArrowConfig
    /// import polars as pl
    ///
    /// # With default config
    /// reader = cursor.execute_arrow("SELECT * FROM T")
    /// df = pl.DataFrame(reader)
    ///
    /// # With custom batch size
    /// config = ArrowConfig(batch_size=10000)
    /// reader = cursor.execute_arrow("SELECT * FROM T", config=config)
    ///
    /// reader = cursor.execute_arrow("SELECT * FROM T WHERE ID = ?", parameters=[1])
    /// ```
    #[pyo3(signature = (sql, config=None, *, parameters=None))]
    fn execute_arrow(
        &self,
        py: Python<'_>,
        sql: &str,
        config: Option<&PyArrowConfig>,
        parameters: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<PyRecordBatchReader> {
        self.reset();
        let row = parameters.map(ParameterRow::from_python).transpose()?;
        let Executed {
            outcome, statement, ..
        } = blocking(py, self.session.execute(sql, row))?.map_err(PyHdbError::from)?;
        if let StatementOutcome::RowCount(counts) = &outcome {
            self.data.lock().rowcount = total_row_count(counts);
        }
        let Some(result_set) = single_result_set(outcome)? else {
            return Ok(PyRecordBatchReader::empty());
        };
        let slot = self
            .session
            .open_result(OpenResult::rows(result_set, statement))
            .map_err(PyHdbError::from)?;
        Ok(PyRecordBatchReader::from_slot(
            Arc::new(slot),
            PyArrowConfig::reader_config(config),
        )?)
    }

    // Iterator protocol
    const fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyTuple>>> {
        self.fetchone(py)
    }

    // Context manager protocol
    const fn __enter__(slf: Py<Self>) -> Py<Self> {
        slf
    }

    fn __exit__(
        &self,
        _exc_type: Option<&Bound<'_, PyAny>>,
        _exc_val: Option<&Bound<'_, PyAny>>,
        _exc_tb: Option<&Bound<'_, PyAny>>,
    ) -> bool {
        self.close();
        false
    }

    fn __repr__(&self) -> String {
        format!(
            "Cursor(rowcount={}, arraysize={})",
            self.rowcount(),
            self.arraysize
        )
    }
}

/// Convert a HANA row to a Python tuple.
fn row_to_python<'py>(py: Python<'py>, row: &Row) -> PyResult<Bound<'py, PyTuple>> {
    let values = (0..row.len())
        .map(|i| hana_value_to_python(py, &row[i]))
        .collect::<PyResult<Vec<_>>>()?;
    PyTuple::new(py, values)
}
