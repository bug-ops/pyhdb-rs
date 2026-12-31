//! Interpretation of statement responses.

use hdbconnect_async::{HdbResponse, HdbReturnValue, ResultSet};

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

    /// The result sets of the statement, in order; none for DML and DDL.
    ///
    /// The statement has already been applied, so a binding decides what several of them
    /// mean to its caller.
    pub fn into_result_sets(self) -> Vec<InRuntime<ResultSet>> {
        match self {
            Self::Rows(rs) => vec![rs],
            Self::RowCount(_) | Self::Success => Vec::new(),
            Self::Multiple(mut values) => std::mem::take(&mut *values)
                .into_iter()
                .filter_map(|value| value.into_result_set().ok())
                .map(InRuntime::new)
                .collect(),
        }
    }
}

/// The `rowcount` of a DML statement.
pub fn total_row_count(counts: &[usize]) -> i64 {
    i64::try_from(counts.iter().sum::<usize>()).unwrap_or(i64::MAX)
}

/// The affected rows of each input row of one batch.
///
/// # Examples
///
/// ```
/// use hdbconnect_session::statement::RowCounts;
///
/// let mut counts = RowCounts::new(&[1, 0], 2).ok_or("one count per row")?;
/// counts.append(RowCounts::new(&[3], 1).ok_or("one count per row")?);
/// assert_eq!(counts.as_slice(), [1, 0, 3]);
/// # Ok::<(), &str>(())
/// ```
pub struct RowCounts {
    /// The server sends an `i32`, so `u32` holds every count at half the size of `usize`.
    counts: Vec<u32>,
}

// The counts can be millions of values.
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
        Self { counts: Vec::new() }
    }

    /// `None` unless there is exactly one count for each of the `rows` input rows.
    pub fn new(counts: &[usize], rows: usize) -> Option<Self> {
        if counts.len() != rows {
            return None;
        }
        let counts = counts
            .iter()
            .map(|&count| u32::try_from(count).ok())
            .collect::<Option<_>>()?;
        Some(Self { counts })
    }

    /// Add the counts of the next chunk of the same batch.
    pub fn append(&mut self, next: Self) {
        self.counts.extend(next.counts);
    }

    /// Release the capacity left over from appending.
    pub fn shrink_to_fit(&mut self) {
        self.counts.shrink_to_fit();
    }

    /// One count per input row, in their order.
    pub fn as_slice(&self) -> &[u32] {
        &self.counts
    }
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
}
