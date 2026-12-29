//! Interpretation of statement responses, shared by the sync and async APIs.

use hdbconnect_async::{HdbResponse, HdbReturnValue, ResultSet};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyList, PyTuple};

use crate::cursor::description::ColumnDescription;
use crate::error::PyHdbError;
use crate::runtime::InRuntime;

/// What the server returned for one executed statement.
#[derive(Debug)]
pub enum StatementOutcome {
    /// A query: exactly one result set.
    Rows(InRuntime<ResultSet>),
    /// DML: the affected rows, as many counts as the server sent.
    RowCount(Vec<usize>),
    /// DDL and other statements without a count.
    Success,
    /// Procedure calls: any mix of result sets, counts and output parameters.
    Multiple(InRuntime<Vec<HdbReturnValue>>),
}

impl From<HdbResponse> for StatementOutcome {
    fn from(response: HdbResponse) -> Self {
        let mut values: Vec<HdbReturnValue> = response.into_iter().collect();
        if values.len() != 1 {
            return Self::Multiple(InRuntime::new(values));
        }
        match values.remove(0) {
            HdbReturnValue::ResultSet(rs) => Self::Rows(InRuntime::new(rs)),
            HdbReturnValue::AffectedRows(counts) => Self::RowCount(counts),
            HdbReturnValue::Success => Self::Success,
            other @ HdbReturnValue::OutputParameters(_) => {
                Self::Multiple(InRuntime::new(vec![other]))
            }
        }
    }
}

impl StatementOutcome {
    /// Whether a result set is still to be read.
    pub fn has_result_set(&self) -> bool {
        match self {
            Self::Rows(_) => true,
            Self::RowCount(_) | Self::Success => false,
            Self::Multiple(values) => values
                .iter()
                .any(|value| matches!(value, HdbReturnValue::ResultSet(_))),
        }
    }

    /// One count for each input row of a batch of `rows` rows.
    pub fn row_counts(&self, rows: usize) -> Option<RowCounts> {
        match self {
            Self::RowCount(counts) => RowCounts::new(counts, rows),
            Self::Rows(_) | Self::Success | Self::Multiple(_) => None,
        }
    }

    /// The result set for Arrow export, `None` if the statement produced no rows.
    ///
    /// The statement has already been applied, so DML and DDL are not errors here.
    pub fn into_result_set(self) -> Result<Option<InRuntime<ResultSet>>, PyHdbError> {
        match self {
            Self::Rows(rs) => Ok(Some(rs)),
            Self::RowCount(_) | Self::Success => Ok(None),
            Self::Multiple(mut values) => {
                let mut result_sets = std::mem::take(&mut *values)
                    .into_iter()
                    .filter_map(|value| value.into_result_set().ok())
                    .map(InRuntime::new);
                let first = result_sets.next();
                if result_sets.count() > 0 {
                    return Err(PyHdbError::programming(
                        "statement returned several result sets; use Cursor.callproc()",
                    ));
                }
                Ok(first)
            }
        }
    }
}

/// The `rowcount` of a DML statement.
pub fn total_row_count(counts: &[usize]) -> i64 {
    i64::try_from(counts.iter().sum::<usize>()).unwrap_or(i64::MAX)
}

/// The affected rows of each input row of one batch.
pub struct RowCounts {
    /// The server sends an `i32`, so `u32` holds every count at half the size of `usize`.
    counts: Vec<u32>,
    tuple: PyOnceLock<Py<PyTuple>>,
}

// `PyOnceLock` is not `Debug`, and the counts can be millions of values.
impl std::fmt::Debug for RowCounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RowCounts")
            .field("rows", &self.counts.len())
            .finish_non_exhaustive()
    }
}

impl RowCounts {
    /// The counts of a batch without rows, to which chunks are appended.
    pub const fn empty() -> Self {
        Self {
            counts: Vec::new(),
            tuple: PyOnceLock::new(),
        }
    }

    /// `None` unless there is exactly one count for each of the `rows` input rows.
    fn new(counts: &[usize], rows: usize) -> Option<Self> {
        if counts.len() != rows {
            return None;
        }
        let counts = counts
            .iter()
            .map(|&count| u32::try_from(count).ok())
            .collect::<Option<_>>()?;
        Some(Self {
            counts,
            tuple: PyOnceLock::new(),
        })
    }

    /// Add the counts of the next chunk of the same batch.
    pub fn append(&mut self, next: Self) {
        self.counts.extend(next.counts);
    }

    /// Release the capacity left over from appending.
    pub fn shrink_to_fit(&mut self) {
        self.counts.shrink_to_fit();
    }

    /// The counts as a Python tuple, built on the first read and then reused.
    pub fn tuple<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        self.tuple
            .get_or_try_init(py, || PyTuple::new(py, &self.counts).map(Bound::unbind))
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
    fn sums_affected_rows_of_a_batch() {
        assert_eq!(total_row_count(&[1, 1, 3]), 5);
        assert_eq!(total_row_count(&[]), 0);
    }

    #[test]
    fn row_counts_need_exactly_one_count_per_row() {
        let counts = |sent: &[usize], rows| RowCounts::new(sent, rows).map(|c| c.counts);
        assert_eq!(counts(&[3, 0, 2], 3), Some(vec![3, 0, 2]));
        assert_eq!(counts(&[], 0), Some(vec![]));
        assert_eq!(counts(&[5], 2), None);
        assert_eq!(counts(&[1, 1], 1), None);
        assert_eq!(counts(&[], 1), None);
    }

    #[test]
    fn a_count_wider_than_the_wire_format_gives_no_row_counts() {
        let too_wide = usize::try_from(u64::from(u32::MAX) + 1).unwrap_or(usize::MAX);
        assert!(RowCounts::new(&[too_wide], 1).is_none());
    }

    #[test]
    fn appended_chunks_are_read_as_one_tuple_which_is_reused() {
        let mut all = RowCounts::empty();
        all.append(RowCounts::new(&[1, 2], 2).unwrap());
        all.append(RowCounts::new(&[0], 1).unwrap());
        Python::initialize();
        Python::attach(|py| {
            let first = all.tuple(py).unwrap();
            assert_eq!(first.extract::<Vec<u32>>().unwrap(), [1, 2, 0]);
            assert!(first.is(all.tuple(py).unwrap()));
        });
    }
}
