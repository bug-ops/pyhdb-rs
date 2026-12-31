//! Statement responses as Python sees them, shared by the sync and async APIs.

use hdbconnect_async::ResultSet;
use hdbconnect_session::runtime::InRuntime;
use hdbconnect_session::statement::{RowCounts, StatementOutcome};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyList, PyTuple};

use crate::cursor::description::ColumnDescription;
use crate::error::PyHdbError;

/// The result set for Arrow export, `None` if the statement produced no rows.
///
/// The statement has already been applied, so DML and DDL are not errors here.
pub fn single_result_set(
    outcome: StatementOutcome,
) -> Result<Option<InRuntime<ResultSet>>, PyHdbError> {
    let mut result_sets = outcome.into_result_sets();
    if result_sets.len() > 1 {
        return Err(PyHdbError::programming(
            "statement returned several result sets; use Cursor.callproc()",
        ));
    }
    Ok(result_sets.pop())
}

/// The per-row counts of one batch and the tuple Python reads them as.
pub struct RowCountTuple {
    counts: RowCounts,
    tuple: PyOnceLock<Py<PyTuple>>,
}

impl From<RowCounts> for RowCountTuple {
    fn from(counts: RowCounts) -> Self {
        Self {
            counts,
            tuple: PyOnceLock::new(),
        }
    }
}

// `PyOnceLock` is not `Debug`.
impl std::fmt::Debug for RowCountTuple {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.counts.fmt(f)
    }
}

impl RowCountTuple {
    /// The counts as a Python tuple, built on the first read and then reused.
    pub fn tuple<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        self.tuple
            .get_or_try_init(py, || {
                PyTuple::new(py, self.counts.as_slice()).map(Bound::unbind)
            })
            .map(|tuple| tuple.bind(py).clone())
    }
}

/// Build DB-API column descriptions from result set metadata.
pub fn build_description(rs: &ResultSet) -> Vec<ColumnDescription> {
    rs.metadata()
        .iter()
        .map(|f| {
            let precision = f.precision();
            let scale = f.scale();
            ColumnDescription {
                name: f.columnname().to_string(),
                type_code: f.type_id() as i16,
                display_size: None,
                internal_size: None,
                precision: (precision > 0).then_some(precision),
                scale: (scale > 0).then_some(scale),
                nullable: f.is_nullable(),
            }
        })
        .collect()
}

/// `Cursor.description` as Python objects.
pub fn description_list<'py>(
    py: Python<'py>,
    columns: &[ColumnDescription],
) -> PyResult<Bound<'py, PyList>> {
    PyList::new(
        py,
        columns.iter().map(|col| {
            (
                col.name.as_str(),
                col.type_code,
                col.display_size,
                col.internal_size,
                col.precision,
                col.scale,
                col.nullable,
            )
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appended_chunks_are_read_as_one_tuple_which_is_reused() {
        let mut all = RowCounts::empty();
        all.append(RowCounts::new(&[1, 2], 2).unwrap());
        all.append(RowCounts::new(&[0], 1).unwrap());
        let all = RowCountTuple::from(all);
        Python::initialize();
        Python::attach(|py| {
            let first = all.tuple(py).unwrap();
            assert_eq!(first.extract::<Vec<u32>>().unwrap(), [1, 2, 0]);
            assert!(first.is(all.tuple(py).unwrap()));
        });
    }
}
