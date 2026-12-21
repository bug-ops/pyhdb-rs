//! Formally specified numeric and temporal kernels (#411), exposed for acceptance tests.

use arrow_buffer::i256;
use num_bigint::BigInt;

/// Reason an exact rescale is rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inexact {
    /// Nonzero digits would be dropped.
    ScaleLoss,
    /// The result does not fit the target width.
    Overflow,
}

/// Reason a temporal text is rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemporalError {
    /// The text does not match the strict grammar.
    Malformed,
    /// The date part is not a valid civil date.
    InvalidDate,
    /// The time part is not a valid time of day.
    InvalidTime,
    /// The value does not fit the target range.
    OutOfRange,
}

/// Validated proleptic Gregorian civil date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilDate {
    year: u16,
    month: u8,
    day: u8,
}

impl CivilDate {
    /// Returns the date, or `None` when it does not exist.
    #[must_use]
    pub const fn new(_year: u16, _month: u8, _day: u8) -> Option<Self> {
        todo!()
    }
}

/// Validated time of day with whole seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeOfDay {
    hour: u8,
    minute: u8,
    second: u8,
}

impl TimeOfDay {
    /// Returns the time, or `None` when a field is out of range.
    #[must_use]
    pub const fn new(_hour: u8, _minute: u8, _second: u8) -> Option<Self> {
        todo!()
    }

    /// Seconds since midnight.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        todo!()
    }
}

/// Days from 1970-01-01 to `date`.
#[must_use]
pub const fn days_from_civil(_date: CivilDate) -> i32 {
    todo!()
}

/// Rescales `mantissa` by `10^scale_diff` exactly.
///
/// # Errors
///
/// Returns [`Inexact`] when digits would be lost or the result overflows.
pub fn rescale_i128(_mantissa: i128, _scale_diff: i64) -> Result<i128, Inexact> {
    todo!()
}

/// Rescales a big mantissa exactly into `i128`.
///
/// # Errors
///
/// Returns [`Inexact`] when digits would be lost or the result overflows.
pub fn rescale_to_i128(_mantissa: &BigInt, _scale_diff: i64) -> Result<i128, Inexact> {
    todo!()
}

/// Rescales a big mantissa exactly into `i256`.
///
/// # Errors
///
/// Returns [`Inexact`] when digits would be lost or the result overflows.
pub fn rescale_to_i256(_mantissa: &BigInt, _scale_diff: i64) -> Result<i256, Inexact> {
    todo!()
}

/// Drops `dropped` decimal digits rounding half to even.
#[must_use]
pub fn round_half_even(_mantissa: &BigInt, _dropped: u64) -> BigInt {
    todo!()
}

/// Parses `YYYY-MM-DD` into days since the epoch.
///
/// # Errors
///
/// Returns [`TemporalError`] on a malformed or invalid date.
pub fn parse_date(_text: &str) -> Result<i32, TemporalError> {
    todo!()
}

/// Parses `HH:MM:SS` into nanoseconds since midnight.
///
/// # Errors
///
/// Returns [`TemporalError`] on a malformed or invalid time.
pub fn parse_time(_text: &str) -> Result<i64, TemporalError> {
    todo!()
}

/// Parses a datetime into nanoseconds since the epoch.
///
/// # Errors
///
/// Returns [`TemporalError`] on a malformed, invalid or out-of-range value.
pub fn parse_datetime(_text: &str) -> Result<i64, TemporalError> {
    todo!()
}
