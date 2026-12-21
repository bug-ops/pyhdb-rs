//! Strict temporal parsing and calendar arithmetic.
//!
//! The accepted grammar is exactly the ISO text that `hdbconnect` prints for HANA
//! temporal values: `YYYY-MM-DD`, `HH:MM:SS`, `YYYY-MM-DDTHH:MM:SS` and
//! `YYYY-MM-DDTHH:MM:SS.FFFFFFF` with exactly seven fraction digits, ASCII digits only.
//! Anything else is rejected instead of being normalized.
//!
//! Checks run in a fixed order, the same as in the formal model: the whole text shape
//! ([`TemporalError::Malformed`]), then the calendar date ([`TemporalError::InvalidDate`]),
//! then the time of day ([`TemporalError::InvalidTime`]), then the `i64` nanosecond range
//! ([`TemporalError::OutOfRange`]).

/// Unchecked year, month and day.
type DateShape = (u16, u8, u8);
/// Unchecked hour, minute and second.
type TimeShape = (u8, u8, u8);

const SHAPE_DATE_LEN: usize = 10;
const SHAPE_TIME_LEN: usize = 8;
const SHAPE_SECOND_DATE_LEN: usize = 19;
const SHAPE_LONG_DATE_LEN: usize = 27;
const SECONDS_PER_DAY: i128 = 86_400;
const NANOS_PER_SECOND: i128 = 1_000_000_000;
const NANOS_PER_FRACTION_UNIT: i128 = 100;

/// Why a temporal text was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemporalError {
    /// The text does not match the strict grammar.
    Malformed,
    /// The date fields are not a valid proleptic Gregorian date.
    InvalidDate,
    /// The time fields are not a valid time of day.
    InvalidTime,
    /// The value does not fit the nanosecond `i64` range.
    OutOfRange,
}

/// A proleptic Gregorian date with year 1 to 9999.
///
/// The fields are private, so day 0, month 13 and 30 February cannot be represented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilDate {
    year: i32,
    month: i32,
    day: i32,
}

const fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

const fn month_length(year: i32, month: i32) -> i32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl CivilDate {
    /// Returns the date, or `None` when the year is outside 1 to 9999 or the month and
    /// day do not exist in the proleptic Gregorian calendar.
    #[must_use]
    pub const fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let (year, month, day) = (year as i32, month as i32, day as i32);
        if year < 1 || year > 9999 || month < 1 || month > 12 {
            return None;
        }
        if day < 1 || day > month_length(year, month) {
            return None;
        }
        Some(Self { year, month, day })
    }
}

/// A time of day with whole seconds, 00:00:00 to 23:59:59.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeOfDay {
    hour: i64,
    minute: i64,
    second: i64,
}

impl TimeOfDay {
    /// Returns the time, or `None` when an hour above 23, a minute or a second above
    /// 59 is given. The leap second 60 and the hour 24 are rejected.
    #[must_use]
    pub const fn new(hour: u8, minute: u8, second: u8) -> Option<Self> {
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        Some(Self {
            hour: hour as i64,
            minute: minute as i64,
            second: second as i64,
        })
    }

    /// Seconds since midnight.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.hour * 3600 + self.minute * 60 + self.second
    }
}

/// Days from 1970-01-01 to `date`, negative before it.
///
/// Hinnant's `days_from_civil` over the validated [`CivilDate`], so no input can wrap.
#[must_use]
pub const fn days_from_civil(date: CivilDate) -> i32 {
    // Algorithm from https://howardhinnant.github.io/date_algorithms.html
    let year = if date.month <= 2 {
        date.year - 1
    } else {
        date.year
    };
    let era = year / 400;
    let year_of_era = year - era * 400;
    let shifted_month = if date.month > 2 {
        date.month - 3
    } else {
        date.month + 9
    };
    let day_of_year = (153 * shifted_month + 2) / 5 + date.day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn digit(byte: u8) -> Option<u32> {
    byte.checked_sub(b'0')
        .filter(|value| *value <= 9)
        .map(u32::from)
}

/// Value of a short run of ASCII digits, `None` if any byte is not a digit or the value
/// overflows `u32`.
fn digits(bytes: &[u8]) -> Option<u32> {
    bytes.iter().try_fold(0_u32, |value, &byte| {
        value.checked_mul(10)?.checked_add(digit(byte)?)
    })
}

/// Raw year, month and day of a `YYYY-MM-DD` shape; the calendar is not checked.
fn date_shape(bytes: &[u8]) -> Option<DateShape> {
    let [y0, y1, y2, y3, b'-', m0, m1, b'-', d0, d1] =
        *<&[u8; SHAPE_DATE_LEN]>::try_from(bytes).ok()?
    else {
        return None;
    };
    Some((
        u16::try_from(digits(&[y0, y1, y2, y3])?).ok()?,
        u8::try_from(digits(&[m0, m1])?).ok()?,
        u8::try_from(digits(&[d0, d1])?).ok()?,
    ))
}

/// Raw hour, minute and second of an `HH:MM:SS` shape; the ranges are not checked.
fn time_shape(bytes: &[u8]) -> Option<TimeShape> {
    let [h0, h1, b':', i0, i1, b':', s0, s1] = *<&[u8; SHAPE_TIME_LEN]>::try_from(bytes).ok()?
    else {
        return None;
    };
    Some((
        u8::try_from(digits(&[h0, h1])?).ok()?,
        u8::try_from(digits(&[i0, i1])?).ok()?,
        u8::try_from(digits(&[s0, s1])?).ok()?,
    ))
}

fn validated_date((year, month, day): DateShape) -> Result<CivilDate, TemporalError> {
    CivilDate::new(year, month, day).ok_or(TemporalError::InvalidDate)
}

fn validated_time((hour, minute, second): TimeShape) -> Result<TimeOfDay, TemporalError> {
    TimeOfDay::new(hour, minute, second).ok_or(TemporalError::InvalidTime)
}

/// Parses `YYYY-MM-DD` into days since 1970-01-01.
///
/// # Errors
///
/// [`TemporalError::Malformed`] for any text outside the grammar and
/// [`TemporalError::InvalidDate`] for a date that does not exist.
pub fn parse_date(text: &str) -> Result<i32, TemporalError> {
    let shape = date_shape(text.as_bytes()).ok_or(TemporalError::Malformed)?;
    validated_date(shape).map(days_from_civil)
}

/// Parses `HH:MM:SS` into nanoseconds since midnight.
///
/// # Errors
///
/// [`TemporalError::Malformed`] for any text outside the grammar and
/// [`TemporalError::InvalidTime`] for hour 24 or above, minute or second 60 or above.
pub fn parse_time(text: &str) -> Result<i64, TemporalError> {
    let shape = time_shape(text.as_bytes()).ok_or(TemporalError::Malformed)?;
    let time = validated_time(shape)?;
    Ok(time.seconds() * 1_000_000_000)
}

/// Parses `YYYY-MM-DDTHH:MM:SS` or `YYYY-MM-DDTHH:MM:SS.FFFFFFF` into nanoseconds
/// since 1970-01-01T00:00:00.
///
/// # Errors
///
/// [`TemporalError::Malformed`], [`TemporalError::InvalidDate`] and
/// [`TemporalError::InvalidTime`] as for the date and time parts, then
/// [`TemporalError::OutOfRange`] when the exact value does not fit `i64` nanoseconds
/// (before 1677-09-21T00:12:43.145224192 or after 2262-04-11T23:47:16.854775807).
pub fn parse_datetime(text: &str) -> Result<i64, TemporalError> {
    let bytes = text.as_bytes();
    let (date, time, fraction) = datetime_shape(bytes).ok_or(TemporalError::Malformed)?;
    let date = validated_date(date)?;
    let time = validated_time(time)?;
    let seconds = i128::from(days_from_civil(date)) * SECONDS_PER_DAY + i128::from(time.seconds());
    let nanos = seconds * NANOS_PER_SECOND + i128::from(fraction) * NANOS_PER_FRACTION_UNIT;
    i64::try_from(nanos).map_err(|_| TemporalError::OutOfRange)
}

/// Date shape, time shape and the 100 ns fraction units of a datetime text.
fn datetime_shape(bytes: &[u8]) -> Option<(DateShape, TimeShape, u32)> {
    let fraction = match bytes.len() {
        SHAPE_SECOND_DATE_LEN => 0,
        SHAPE_LONG_DATE_LEN => {
            if bytes.get(SHAPE_SECOND_DATE_LEN) != Some(&b'.') {
                return None;
            }
            digits(bytes.get(SHAPE_SECOND_DATE_LEN + 1..)?)?
        }
        _ => return None,
    };
    if bytes.get(SHAPE_DATE_LEN) != Some(&b'T') {
        return None;
    }
    let date = date_shape(bytes.get(..SHAPE_DATE_LEN)?)?;
    let time = time_shape(bytes.get(SHAPE_DATE_LEN + 1..SHAPE_SECOND_DATE_LEN)?)?;
    Some((date, time, fraction))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_date_rejects_what_the_old_parser_normalized() {
        for text in ["2026-02-30", "1500-02-29", "0000-01-01", "2024-01-00"] {
            assert_eq!(parse_date(text), Err(TemporalError::InvalidDate), "{text}");
        }
        assert_eq!(parse_date("0001-01-01"), Ok(-719_162));
        assert_eq!(parse_date("9999-12-31"), Ok(2_932_896));
    }

    #[test]
    fn test_parse_time_rejects_out_of_range_fields() {
        for text in ["24:00:00", "25:00:00", "00:60:00", "00:00:60"] {
            assert_eq!(parse_time(text), Err(TemporalError::InvalidTime), "{text}");
        }
        assert_eq!(parse_time("23:59:59"), Ok(86_399_000_000_000));
    }

    #[test]
    fn test_parse_datetime_rejects_loose_fractions_and_signs() {
        for text in [
            "1970-01-01T00:00:00.abcdefg",
            "1970-01-01T00:00:00.000000",
            "1970-01-01T00:00:00.00000000",
            "+970-01-01T00:00:00",
            "1970-01-01 00:00:00",
            "1970-01-01T00:00:00.é00000",
            "1970-01-01T00:00:00.00000é",
        ] {
            assert_eq!(
                parse_datetime(text),
                Err(TemporalError::Malformed),
                "{text}"
            );
        }
    }

    #[test]
    fn test_parse_datetime_checks_date_before_time_before_range() {
        assert_eq!(
            parse_datetime("2026-02-30T24:00:00"),
            Err(TemporalError::InvalidDate)
        );
        assert_eq!(
            parse_datetime("2026-01-01T24:00:00"),
            Err(TemporalError::InvalidTime)
        );
        assert_eq!(
            parse_datetime("9999-12-31T00:00:00"),
            Err(TemporalError::OutOfRange)
        );
    }

    #[test]
    fn test_parse_datetime_nanosecond_limits() {
        assert!(parse_datetime("2262-04-11T23:47:16.8547758").is_ok());
        assert_eq!(
            parse_datetime("2262-04-11T23:47:16.8547759"),
            Err(TemporalError::OutOfRange)
        );
        assert!(parse_datetime("1677-09-21T00:12:43.1452242").is_ok());
        assert_eq!(
            parse_datetime("1677-09-21T00:12:43.1452241"),
            Err(TemporalError::OutOfRange)
        );
    }
}
