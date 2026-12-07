//! `PyO3` Cursor wrapper for Python.
//!
//! Provides DB-API 2.0 compliant cursor.

use parking_lot::Mutex;
use pyo3::prelude::*;
use pyo3::types::{PyList, PySequence, PyTuple};

use crate::config::{DEFAULT_ARROW_BATCH_SIZE, PyArrowConfig};
use crate::connection::{ConnectionInner, SharedConnection};
use crate::cursor::params::{convert_to_serializable, convert_to_serializable_batch};
use crate::cursor::state::ColumnDescription;
use crate::error::PyHdbError;
use crate::reader::PyRecordBatchReader;
use crate::runtime::{InRuntime, block_on};
use crate::statement::{StatementOutcome, build_description};
use crate::types::hana_value_to_python;

/// Internal cursor state.
#[derive(Debug)]
pub enum CursorInner {
    /// Idle - no active result set.
    Idle,
    /// Single result set from `execute()`.
    SingleResultSet {
        result_set: InRuntime<hdbconnect_async::ResultSet>,
        description: Vec<ColumnDescription>,
    },
    /// Multiple return values from `callproc()`.
    MultipleReturnValues {
        return_values: InRuntime<Vec<hdbconnect_async::HdbReturnValue>>,
        current_index: usize,
        current_result_set: Option<InRuntime<hdbconnect_async::ResultSet>>,
        current_description: Option<Vec<ColumnDescription>>,
    },
}

/// Python Cursor class.
///
/// DB-API 2.0 compliant cursor object.
#[pyclass(name = "Cursor", module = "pyhdb_rs._core")]
#[derive(Debug)]
pub struct PyCursor {
    /// Shared connection reference.
    connection: SharedConnection,
    /// Internal cursor state.
    inner: Mutex<CursorInner>,
    /// Number of rows affected by last DML.
    #[pyo3(get)]
    rowcount: i64,
    /// Array size for fetchmany.
    #[pyo3(get, set)]
    arraysize: usize,
}

impl PyCursor {
    /// Create a new cursor from a shared connection.
    pub const fn new(connection: SharedConnection) -> Self {
        Self {
            connection,
            inner: Mutex::new(CursorInner::Idle),
            rowcount: -1,
            arraysize: 1,
        }
    }

    /// Discard the previous result before a new statement runs (PEP 249), so a
    /// failing statement cannot leave stale rows behind.
    fn reset(&mut self) {
        *self.inner.get_mut() = CursorInner::Idle;
        self.rowcount = -1;
    }

    /// Store what the server returned for the executed statement.
    fn apply(&mut self, outcome: StatementOutcome) {
        let state = match outcome {
            StatementOutcome::Rows(result_set) => CursorInner::SingleResultSet {
                description: build_description(&result_set),
                result_set,
            },
            StatementOutcome::RowCount(count) => {
                self.rowcount = count;
                CursorInner::Idle
            }
            StatementOutcome::Multiple(mut return_values) => {
                let (current_index, current_result_set) = take_result_set(&mut return_values, 0)
                    .map_or((0, None), |(i, rs)| (i, Some(rs)));
                CursorInner::MultipleReturnValues {
                    current_description: current_result_set.as_deref().map(build_description),
                    return_values,
                    current_index,
                    current_result_set,
                }
            }
        };
        *self.inner.get_mut() = state;
    }

    /// Run a statement on the shared connection, preparing it if it has parameters.
    fn run(&self, sql: &str, parameters: Option<&Bound<'_, PyAny>>) -> PyResult<StatementOutcome> {
        let params = parameters.map(convert_to_serializable).transpose()?;
        let mut conn_guard = self.connection.lock();
        let ConnectionInner::Connected(conn) = &mut *conn_guard else {
            return Err(PyHdbError::operational("connection is closed").into());
        };
        let outcome = block_on(async {
            let response = match &params {
                Some(params) => {
                    let mut stmt = InRuntime::new(conn.prepare(sql).await?);
                    stmt.execute(params).await?
                }
                None => conn.statement(sql).await?,
            };
            Ok::<_, hdbconnect_async::HdbError>(StatementOutcome::from(response))
        })
        .map_err(PyHdbError::from)?;
        drop(conn_guard);
        Ok(outcome)
    }
}

/// Take the first result set at or after `start`, with its index.
fn take_result_set(
    return_values: &mut [hdbconnect_async::HdbReturnValue],
    start: usize,
) -> Option<(usize, InRuntime<hdbconnect_async::ResultSet>)> {
    return_values
        .iter_mut()
        .enumerate()
        .skip(start)
        .find_map(|(i, value)| {
            if !matches!(value, hdbconnect_async::HdbReturnValue::ResultSet(_)) {
                return None;
            }
            std::mem::replace(value, hdbconnect_async::HdbReturnValue::Success)
                .into_result_set()
                .ok()
                .map(|rs| (i, InRuntime::new(rs)))
        })
}

/// Validate procedure name for safety and correctness.
fn validate_procedure_name(name: &str) -> PyResult<()> {
    if name.is_empty() {
        return Err(PyHdbError::programming("procedure name cannot be empty").into());
    }

    // Basic validation: allow alphanumeric, underscores, dots (for schema.procedure)
    // and reject SQL injection patterns
    let is_valid = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$' || c == '#');

    if !is_valid {
        return Err(PyHdbError::programming(format!("invalid procedure name: {name}")).into());
    }

    // Check for consecutive dots or starting/ending with dot
    if name.starts_with('.') || name.ends_with('.') || name.contains("..") {
        return Err(PyHdbError::programming(format!("invalid procedure name: {name}")).into());
    }

    Ok(())
}

/// Build CALL statement with appropriate number of placeholders.
fn build_call_statement(procname: &str, parameters: Option<&Bound<'_, PyAny>>) -> PyResult<String> {
    let param_count = match parameters {
        Some(params) => {
            let sequence = params.cast::<PySequence>()?;
            sequence.len()?
        }
        None => 0,
    };

    if param_count == 0 {
        Ok(format!("CALL {procname}()"))
    } else {
        let placeholders = vec!["?"; param_count].join(", ");
        Ok(format!("CALL {procname}({placeholders})"))
    }
}

#[pymethods]
impl PyCursor {
    /// Column descriptions from the last query.
    #[getter]
    fn description<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyList>>> {
        let guard = self.inner.lock();
        match &*guard {
            CursorInner::SingleResultSet { description, .. }
            | CursorInner::MultipleReturnValues {
                current_description: Some(description),
                ..
            } => {
                let desc_list: Vec<_> = description
                    .iter()
                    .map(|col| {
                        (
                            col.name.clone(),
                            col.type_code,
                            col.display_size,
                            col.internal_size,
                            col.precision,
                            col.scale,
                            col.nullable,
                        )
                    })
                    .collect();
                Ok(Some(PyList::new(py, desc_list)?))
            }
            CursorInner::Idle
            | CursorInner::MultipleReturnValues {
                current_description: None,
                ..
            } => Ok(None),
        }
    }

    /// Execute a SQL query with optional parameters.
    ///
    /// Parameters are passed as a tuple or list and bound to ? placeholders in the SQL.
    #[pyo3(signature = (sql, parameters=None))]
    fn execute(&mut self, sql: &str, parameters: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
        self.reset();
        let outcome = self.run(sql, parameters)?;
        self.apply(outcome);
        Ok(())
    }

    /// Execute a DML statement with optional batch parameters.
    ///
    /// For batch INSERT operations, accepts a sequence of parameter tuples/lists.
    #[pyo3(signature = (sql, seq_of_parameters=None))]
    fn executemany(
        &mut self,
        sql: &str,
        seq_of_parameters: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        self.reset();
        let Some(seq) = seq_of_parameters else {
            let outcome = self.run(sql, None)?;
            self.apply(outcome);
            return Ok(());
        };
        let param_batches = convert_to_serializable_batch(seq)?;
        let mut conn_guard = self.connection.lock();
        let ConnectionInner::Connected(conn) = &mut *conn_guard else {
            return Err(PyHdbError::operational("connection is closed").into());
        };
        let outcome = block_on(async {
            let mut stmt = InRuntime::new(conn.prepare(sql).await?);
            for params in &param_batches {
                stmt.add_batch(params)?;
            }
            let response = stmt.execute_batch().await?;
            Ok::<_, hdbconnect_async::HdbError>(StatementOutcome::from(response))
        })
        .map_err(PyHdbError::from)?;
        drop(conn_guard);
        self.apply(outcome);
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
        &mut self,
        py: Python<'py>,
        procname: &str,
        parameters: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.reset();
        validate_procedure_name(procname)?;
        let call_sql = build_call_statement(procname, parameters)?;
        let outcome = self.run(&call_sql, parameters)?;
        self.apply(outcome);

        // DB-API 2.0: return input parameters unchanged
        Ok(parameters.map(|p| p.clone().into_any().unbind().into_bound(py)))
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
    fn nextset(&self) -> bool {
        let mut guard = self.inner.lock();
        let CursorInner::MultipleReturnValues {
            return_values,
            current_index,
            current_result_set,
            current_description,
        } = &mut *guard
        else {
            return false;
        };

        // Drop current result set (discards remaining rows)
        *current_result_set = None;
        *current_description = None;

        if let Some((index, rs)) = take_result_set(return_values, *current_index + 1) {
            *current_index = index;
            *current_description = Some(build_description(&rs));
            *current_result_set = Some(rs);
            true
        } else {
            *guard = CursorInner::Idle;
            false
        }
    }

    /// Fetch one row from the result set.
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the lock guards the result set while rows are read"
    )]
    fn fetchone<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyTuple>>> {
        let mut guard = self.inner.lock();
        let result_set = match &mut *guard {
            CursorInner::SingleResultSet { result_set, .. }
            | CursorInner::MultipleReturnValues {
                current_result_set: Some(result_set),
                ..
            } => Some(result_set),
            CursorInner::Idle
            | CursorInner::MultipleReturnValues {
                current_result_set: None,
                ..
            } => None,
        };

        let rs = result_set.ok_or_else(no_result_set)?;
        match block_on(rs.next_row()) {
            Ok(Some(row)) => {
                let values = row_to_python(py, &row)?;
                Ok(Some(PyTuple::new(py, values)?))
            }
            Ok(None) => Ok(None),
            Err(e) => Err(PyHdbError::from(e).into()),
        }
    }

    /// Fetch multiple rows from the result set.
    #[pyo3(signature = (size=None))]
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the lock guards the result set while rows are read"
    )]
    fn fetchmany<'py>(&self, py: Python<'py>, size: Option<usize>) -> PyResult<Bound<'py, PyList>> {
        let size = size.unwrap_or(self.arraysize);
        let mut rows = Vec::with_capacity(size);

        let mut guard = self.inner.lock();
        let result_set = match &mut *guard {
            CursorInner::SingleResultSet { result_set, .. }
            | CursorInner::MultipleReturnValues {
                current_result_set: Some(result_set),
                ..
            } => Some(result_set),
            _ => None,
        };

        let rs = result_set.ok_or_else(no_result_set)?;
        for _ in 0..size {
            match block_on(rs.next_row()) {
                Ok(Some(row)) => {
                    let values = row_to_python(py, &row)?;
                    rows.push(PyTuple::new(py, values)?);
                }
                Ok(None) => break,
                Err(e) => return Err(PyHdbError::from(e).into()),
            }
        }

        PyList::new(py, rows)
    }

    /// Fetch all remaining rows from the result set.
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the lock guards the result set while rows are read"
    )]
    fn fetchall<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let mut rows = Vec::new();

        let mut guard = self.inner.lock();
        let result_set = match &mut *guard {
            CursorInner::SingleResultSet { result_set, .. }
            | CursorInner::MultipleReturnValues {
                current_result_set: Some(result_set),
                ..
            } => Some(result_set),
            _ => None,
        };

        let rs = result_set.ok_or_else(no_result_set)?;
        loop {
            match block_on(rs.next_row()) {
                Ok(Some(row)) => {
                    let values = row_to_python(py, &row)?;
                    rows.push(PyTuple::new(py, values)?);
                }
                Ok(None) => break,
                Err(e) => return Err(PyHdbError::from(e).into()),
            }
        }

        PyList::new(py, rows)
    }

    /// Close the cursor.
    fn close(&self) {
        *self.inner.lock() = CursorInner::Idle;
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
    /// df = pl.from_arrow(reader)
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
        let batch_size = config.map_or(DEFAULT_ARROW_BATCH_SIZE, PyArrowConfig::batch_size);

        // Extract result_set while holding lock briefly
        let result_set = {
            let mut guard = self.inner.lock();
            match std::mem::replace(&mut *guard, CursorInner::Idle) {
                CursorInner::SingleResultSet { result_set, .. }
                | CursorInner::MultipleReturnValues {
                    current_result_set: Some(result_set),
                    ..
                } => result_set,
                CursorInner::Idle
                | CursorInner::MultipleReturnValues {
                    current_result_set: None,
                    ..
                } => {
                    return Err(no_result_set());
                }
            }
        };

        // Release GIL for CPU-bound schema building and processor creation
        Ok(py.detach(|| PyRecordBatchReader::from_resultset(Some(result_set), batch_size)))
    }

    /// Execute a query and return Arrow `RecordBatchReader`.
    ///
    /// Args:
    ///     sql: SQL query string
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
    /// # With default config
    /// reader = cursor.execute_arrow("SELECT * FROM T")
    /// df = pl.from_arrow(reader)
    ///
    /// # With custom batch size
    /// config = ArrowConfig(batch_size=10000)
    /// reader = cursor.execute_arrow("SELECT * FROM T", config=config)
    /// ```
    #[pyo3(signature = (sql, config=None))]
    fn execute_arrow(
        &mut self,
        py: Python<'_>,
        sql: &str,
        config: Option<&PyArrowConfig>,
    ) -> PyResult<PyRecordBatchReader> {
        let batch_size = config.map_or(DEFAULT_ARROW_BATCH_SIZE, PyArrowConfig::batch_size);
        self.reset();
        let outcome = self.run(sql, None)?;
        if let StatementOutcome::RowCount(count) = outcome {
            self.rowcount = count;
        }
        let result_set = outcome.into_result_set()?;

        // Release GIL for CPU-bound schema building and processor creation
        Ok(py.detach(|| PyRecordBatchReader::from_resultset(result_set, batch_size)))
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
            self.rowcount, self.arraysize
        )
    }
}

/// Convert a HANA row to Python values.
fn row_to_python<'py>(
    py: Python<'py>,
    row: &hdbconnect_async::Row,
) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let mut values = Vec::with_capacity(row.len());

    for i in 0..row.len() {
        let value = &row[i];
        let py_value = hana_value_to_python(py, value)?;
        values.push(py_value);
    }

    Ok(values)
}

fn no_result_set() -> PyErr {
    PyHdbError::programming("no active result set").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_procedure_name_valid() {
        assert!(validate_procedure_name("MY_PROCEDURE").is_ok());
        assert!(validate_procedure_name("SCHEMA.PROCEDURE").is_ok());
        assert!(validate_procedure_name("_PROC_123").is_ok());
        assert!(validate_procedure_name("PROC$NAME").is_ok());
        assert!(validate_procedure_name("PROC#NAME").is_ok());
    }

    #[test]
    fn test_validate_procedure_name_empty() {
        let result = validate_procedure_name("");
        assert!(result.is_err());
    }

    #[test]
    fn test_validate_procedure_name_invalid_characters() {
        assert!(validate_procedure_name("PROC;DROP TABLE").is_err());
        assert!(validate_procedure_name("PROC'").is_err());
        assert!(validate_procedure_name("PROC--").is_err());
        assert!(validate_procedure_name("PROC()").is_err());
    }

    #[test]
    fn test_validate_procedure_name_invalid_dots() {
        assert!(validate_procedure_name(".PROC").is_err());
        assert!(validate_procedure_name("PROC.").is_err());
        assert!(validate_procedure_name("SCHEMA..PROC").is_err());
    }
}
