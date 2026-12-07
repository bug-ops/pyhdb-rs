//! Interpretation of statement responses, shared by the sync and async APIs.

use hdbconnect_async::{HdbResponse, HdbReturnValue, ResultSet};

use crate::cursor::state::ColumnDescription;
use crate::error::PyHdbError;
use crate::runtime::InRuntime;

/// What the server returned for one executed statement.
#[derive(Debug)]
pub enum StatementOutcome {
    /// A query: exactly one result set.
    Rows(InRuntime<ResultSet>),
    /// DML (affected rows) or DDL (`-1`, as PEP 249 requires for "undetermined").
    RowCount(i64),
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
            HdbReturnValue::AffectedRows(counts) => Self::RowCount(total_row_count(&counts)),
            HdbReturnValue::Success => Self::RowCount(-1),
            other @ HdbReturnValue::OutputParameters(_) => {
                Self::Multiple(InRuntime::new(vec![other]))
            }
        }
    }
}

impl StatementOutcome {
    /// The result set for Arrow export, `None` if the statement produced no rows.
    ///
    /// The statement has already been applied, so DML and DDL are not errors here.
    pub fn into_result_set(self) -> Result<Option<InRuntime<ResultSet>>, PyHdbError> {
        match self {
            Self::Rows(rs) => Ok(Some(rs)),
            Self::RowCount(_) => Ok(None),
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

fn total_row_count(counts: &[usize]) -> i64 {
    i64::try_from(counts.iter().sum::<usize>()).unwrap_or(i64::MAX)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_affected_rows_of_a_batch() {
        assert_eq!(total_row_count(&[1, 1, 3]), 5);
        assert_eq!(total_row_count(&[]), 0);
    }
}
