//! JavaScript values as statement parameters.
//!
//! Values are copied when a method is called, on the JavaScript thread.

use hdbconnect_arrow::HanaDate;
use hdbconnect_session::HanaError;
use hdbconnect_session::params::{ParameterRow, Precision, SqlValue};
use hdbconnect_session::temporal::DayTicks;
use napi::bindgen_prelude::{BigInt, FromNapiValue, JsValue, Uint8Array, Unknown};
use napi::{JsDate, JsString, ValueType};

use crate::options::MAX_SAFE_INTEGER;

const MILLIS_PER_DAY: i64 = 86_400_000;
const TICKS_PER_MILLI: i64 = 10_000;

/// The parameter values of one execution.
pub fn row(values: Vec<Unknown<'_>>) -> Result<ParameterRow, HanaError> {
    values
        .into_iter()
        .enumerate()
        .map(|(index, value)| sql_value(value).map_err(|refusal| refusal.describe(index + 1)))
        .collect::<Result<Vec<_>, _>>()
        .map(ParameterRow::from)
}

/// Why a value cannot be a parameter.
#[derive(Debug)]
enum Refusal {
    Unsupported,
    IntegerRange,
    IllFormedString,
    InvalidDate,
    DateRange,
    Unreadable(napi::Error),
}

impl Refusal {
    /// The error for the parameter at `position`; it never quotes the value.
    fn describe(self, position: usize) -> HanaError {
        let message = match self {
            Self::Unsupported => "a parameter must be null, a boolean, number, bigint, string, \
                                  Uint8Array or Date"
                .to_string(),
            Self::IntegerRange => "bigint is outside the 64-bit range".to_string(),
            Self::IllFormedString => "string is not well-formed UTF-16".to_string(),
            Self::InvalidDate => "Date is invalid".to_string(),
            Self::DateRange => "Date is outside the years 0001 to 9999".to_string(),
            Self::Unreadable(cause) => format!("value cannot be read: {}", cause.reason),
        };
        HanaError::data(format!("parameter {position}: {message}"))
    }
}

impl From<napi::Error> for Refusal {
    fn from(error: napi::Error) -> Self {
        Self::Unreadable(error)
    }
}

fn sql_value(value: Unknown<'_>) -> Result<SqlValue, Refusal> {
    match value.get_type()? {
        ValueType::Null => Ok(SqlValue::Null),
        ValueType::Boolean => Ok(SqlValue::Bool(bool::from_unknown(value)?)),
        ValueType::Number => Ok(number(f64::from_unknown(value)?)),
        ValueType::BigInt => {
            let (value, lossless) = BigInt::from_unknown(value)?.get_i64();
            lossless
                .then_some(SqlValue::Int(value))
                .ok_or(Refusal::IntegerRange)
        }
        ValueType::String => {
            let units = JsString::from_unknown(value)?.into_utf16()?;
            // The slice ends with the terminating NUL of the Node-API buffer.
            let units = units.as_slice();
            String::from_utf16(&units[..units.len().saturating_sub(1)])
                .map(SqlValue::String)
                .map_err(|_| Refusal::IllFormedString)
        }
        ValueType::Object if value.is_date()? => datetime(JsDate::from_unknown(value)?.value_of()?),
        ValueType::Object if value.is_typedarray()? => {
            let bytes = Uint8Array::from_unknown(value).map_err(|_| Refusal::Unsupported)?;
            Ok(SqlValue::Bytes(bytes.to_vec()))
        }
        ValueType::Undefined
        | ValueType::Symbol
        | ValueType::Object
        | ValueType::Function
        | ValueType::External
        | ValueType::Unknown => Err(Refusal::Unsupported),
    }
}

/// A safe integer binds as an integer, `-0` as 0; any other number as a float.
fn number(value: f64) -> SqlValue {
    #[expect(
        clippy::cast_precision_loss,
        reason = "MAX_SAFE_INTEGER is 2^53 - 1, which f64 holds exactly"
    )]
    let safe = value.fract() == 0.0 && value.abs() <= MAX_SAFE_INTEGER as f64;
    if safe {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "checked above to be a safe integer"
        )]
        let integer = value as i64;
        SqlValue::Int(integer)
    } else {
        SqlValue::Float(value)
    }
}

/// The UTC date and time of a `Date`, from its milliseconds since the epoch.
fn datetime(millis: f64) -> Result<SqlValue, Refusal> {
    if millis.is_nan() {
        return Err(Refusal::InvalidDate);
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a valid Date is an integer of at most 8.64e15 milliseconds"
    )]
    let millis = millis as i64;
    let days = i32::try_from(millis.div_euclid(MILLIS_PER_DAY)).map_err(|_| Refusal::DateRange)?;
    let date = HanaDate::from_days(days).ok_or(Refusal::DateRange)?;
    let time = DayTicks::new(millis.rem_euclid(MILLIS_PER_DAY) * TICKS_PER_MILLI)
        .ok_or(Refusal::DateRange)?;
    Ok(SqlValue::DateTime {
        date,
        time,
        precision: Precision::Refuse,
    })
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

    #[test]
    fn safe_integers_bind_as_integers_and_other_numbers_as_floats() {
        assert_matches!(number(-0.0), SqlValue::Int(0));
        assert_matches!(
            number(9_007_199_254_740_991.0),
            SqlValue::Int(9_007_199_254_740_991)
        );
        assert_matches!(number(9_007_199_254_740_992.0), SqlValue::Float(_));
        assert_matches!(number(1.5), SqlValue::Float(_));
        assert_matches!(number(f64::NAN), SqlValue::Float(value) if value.is_nan());
    }

    #[test]
    fn a_date_is_read_as_utc() {
        assert_matches!(
            datetime(-1.0),
            Ok(SqlValue::DateTime { date, time, precision: Precision::Refuse })
                if date.days() == -1 && time.ticks() == 863_999_990_000
        );
        assert_matches!(datetime(f64::NAN), Err(Refusal::InvalidDate));
        assert_matches!(datetime(8.64e15), Err(Refusal::DateRange));
    }
}
