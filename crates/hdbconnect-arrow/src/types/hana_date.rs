//! A calendar day as HANA stores it, counted on the proleptic Gregorian calendar.
//!
//! HANA prints a date before 1582-10-15 on the Julian calendar, so its label for a day
//! differs from the proleptic Gregorian one. [`HanaDate`] holds the day itself, which both
//! calendars share, and is the only crossing between the labels and the day count.

use std::str::FromStr;
use std::time::Duration;

pub use crate::kernels::temporal::TemporalError;
use crate::kernels::temporal::{MAX_DATE_DAYS, MIN_DATE_DAYS, parse_date, parse_datetime_label};

/// A day from 0001-01-01 to 9999-12-31 of the proleptic Gregorian calendar.
///
/// # Examples
///
/// ```
/// use hdbconnect_arrow::types::hana_date::HanaDate;
///
/// let date: HanaDate = "2023-12-30".parse().expect("a valid label");
/// assert_eq!(date.days(), 19_721);
/// assert_eq!(HanaDate::from_days(19_721), Some(date));
/// assert_eq!(HanaDate::from_days(HanaDate::MAX.days() + 1), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HanaDate(i32);

impl HanaDate {
    /// The proleptic Gregorian 0001-01-01.
    pub const MIN: Self = Self(MIN_DATE_DAYS);
    /// 9999-12-31.
    pub const MAX: Self = Self(MAX_DATE_DAYS);

    /// The day `days` after 1970-01-01, `None` outside [`Self::MIN`]..=[`Self::MAX`].
    #[must_use]
    pub const fn from_days(days: i32) -> Option<Self> {
        if days < MIN_DATE_DAYS || days > MAX_DATE_DAYS {
            return None;
        }
        Some(Self(days))
    }

    /// Days since 1970-01-01, negative before it.
    #[must_use]
    pub const fn days(self) -> i32 {
        self.0
    }

    /// Reads a `SECONDDATE` or `LONGDATE` label `YYYY-MM-DDTHH:MM:SS[.FFFFFFF]` into its day
    /// and the time of that day.
    ///
    /// The date part is read as by [`FromStr`], so the labels 0001-01-01 and 0001-01-02
    /// saturate to [`HanaDate::MIN`] and the time is kept. The time is below one day.
    ///
    /// # Errors
    ///
    /// [`TemporalError::Malformed`] outside the grammar, [`TemporalError::InvalidDate`] for
    /// a date that does not exist and [`TemporalError::InvalidTime`] for a time that does not.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// use hdbconnect_arrow::HanaDate;
    ///
    /// let (date, time) =
    ///     HanaDate::from_datetime_label("2023-12-30T01:02:03.1234567").expect("a valid label");
    /// assert_eq!(date.days(), 19_721);
    /// assert_eq!(time, Duration::new(3723, 123_456_700));
    /// ```
    pub fn from_datetime_label(label: &str) -> Result<(Self, Duration), TemporalError> {
        let (days, nanos) = parse_datetime_label(label)?;
        Ok((Self(days), Duration::from_nanos(nanos.unsigned_abs())))
    }
}

impl FromStr for HanaDate {
    type Err = TemporalError;

    /// Reads a `YYYY-MM-DD` label of HANA's hybrid calendar.
    ///
    /// The labels 0001-01-01 and 0001-01-02 read as [`HanaDate::MIN`]; a label in the
    /// 1582-10-05 to 1582-10-14 gap is [`TemporalError::InvalidDate`].
    fn from_str(label: &str) -> Result<Self, Self::Err> {
        parse_date(label).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_days_accepts_only_the_supported_range() {
        assert_eq!(HanaDate::from_days(-719_162), Some(HanaDate::MIN));
        assert_eq!(HanaDate::from_days(2_932_896), Some(HanaDate::MAX));
        assert_eq!(HanaDate::from_days(-719_163), None);
        assert_eq!(HanaDate::from_days(2_932_897), None);
    }

    #[test]
    fn test_from_datetime_label_saturates_the_date_and_keeps_the_time() {
        let (date, time) = HanaDate::from_datetime_label("0001-01-01T12:00:00").unwrap();
        assert_eq!(date, HanaDate::MIN);
        assert_eq!(time, Duration::from_hours(12));
        let (date, time) = HanaDate::from_datetime_label("1500-02-29T00:00:00.0000001").unwrap();
        assert_eq!(date.days(), -171_596);
        assert_eq!(time, Duration::from_nanos(100));
        assert_eq!(
            HanaDate::from_datetime_label("1582-10-10T00:00:00"),
            Err(TemporalError::InvalidDate)
        );
        assert_eq!(
            HanaDate::from_datetime_label("2023-12-30T24:00:00"),
            Err(TemporalError::InvalidTime)
        );
    }

    #[test]
    fn test_temporal_error_is_a_displayable_error() {
        let error: &dyn std::error::Error = &TemporalError::InvalidDate;
        assert_eq!(error.to_string(), "date does not exist");
    }

    #[test]
    fn test_from_str_reads_hybrid_labels() {
        for (label, days) in [
            ("0001-01-01", -719_162),
            ("0001-01-02", -719_162),
            ("0001-01-03", -719_162),
            ("0001-01-04", -719_161),
            ("1500-02-20", -171_605),
            ("1582-10-04", -141_428),
            ("1582-10-15", -141_427),
            ("1970-01-01", 0),
        ] {
            assert_eq!(
                label.parse::<HanaDate>().map(HanaDate::days),
                Ok(days),
                "{label}"
            );
        }
        assert_eq!(
            "1582-10-10".parse::<HanaDate>(),
            Err(TemporalError::InvalidDate)
        );
        assert_eq!(
            "1500-02-29".parse::<HanaDate>().map(HanaDate::days),
            Ok(-171_596)
        );
    }
}
