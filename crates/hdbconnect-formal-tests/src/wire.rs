//! JSON Lines protocol of the Lean oracle.
//!
//! A request line is `{"op": ..., "input": ...}`; the answer line is `{"ok": outcome}`
//! or `{"error": message}`. The `error` form reports a protocol or precondition failure
//! and always fails a test. Every integer travels as a decimal string, because mantissas
//! exceed what JSON numbers carry.

use std::fmt;

use num_bigint::BigInt;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

/// An arbitrary-size integer that is written as a JSON decimal string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireInt(pub BigInt);

impl Serialize for WireInt {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for WireInt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse::<BigInt>()
            .map(Self)
            .map_err(|error| de::Error::custom(format!("not a decimal integer: {error}")))
    }
}

impl fmt::Display for WireInt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<T: Into<BigInt>> From<T> for WireInt {
    fn from(value: T) -> Self {
        Self(value.into())
    }
}

/// Which rescale kernel is evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RescaleKernel {
    /// `rescale_i128`, the i128 fast path; the mantissa must fit `i128`.
    I128,
    /// `rescale_to_i128`, the mantissa of any size.
    ToI128,
    /// `rescale_to_i256`, the mantissa of any size.
    ToI256,
}

/// Input of the exact rescale kernels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RescaleInput {
    /// Kernel under test.
    pub kernel: RescaleKernel,
    /// Unscaled mantissa.
    #[serde(rename = "m")]
    pub mantissa: WireInt,
    /// Scale difference, an `i64`.
    #[serde(rename = "d")]
    pub scale_diff: WireInt,
}

/// Input of `round_half_even`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundInput {
    /// Unscaled mantissa.
    #[serde(rename = "m")]
    pub mantissa: WireInt,
    /// Number of dropped decimal digits, a `u64`.
    #[serde(rename = "k")]
    pub dropped: WireInt,
}

/// Target column of a decimal conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    /// `Decimal128(precision, scale)` with `1 <= precision <= 38` and `scale <= precision`.
    Decimal128 {
        /// Total digits.
        precision: u8,
        /// Digits after the decimal point.
        scale: u8,
    },
    /// The floating-point column `Decimal256(76, 38)`.
    Decimal256,
}

/// Rounding mode of a decimal conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rounding {
    /// Reject digits finer than the column scale.
    Exact,
    /// Round them half to even.
    HalfEven,
}

/// Input of a whole decimal conversion `BigDecimal(m, e)` into a column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertInput {
    /// Target column.
    pub column: Column,
    /// Rounding mode.
    pub rounding: Rounding,
    /// Unscaled mantissa of the source value.
    #[serde(rename = "m")]
    pub mantissa: WireInt,
    /// Scale (exponent) of the source value, an `i64`.
    #[serde(rename = "e")]
    pub exponent: WireInt,
}

/// Which temporal parser is evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemporalKind {
    /// `parse_date`, days since the epoch.
    Date,
    /// `parse_time`, nanoseconds since midnight.
    Time,
    /// `parse_datetime`, nanoseconds since the epoch.
    Datetime,
}

/// Input of a temporal parser; any string is allowed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemporalInput {
    /// Parser under test.
    pub kind: TemporalKind,
    /// Text to parse.
    pub text: String,
}

/// One oracle operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", content = "input", rename_all = "snake_case")]
pub enum Request {
    /// Exact rescale of a mantissa.
    Rescale(RescaleInput),
    /// Half-even rounding of a mantissa.
    RoundHalfEven(RoundInput),
    /// Whole conversion of a decimal value into a column.
    Convert(ConvertInput),
    /// Strict temporal parsing.
    ParseTemporal(TemporalInput),
}

/// Why a value has no exact representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InexactKind {
    /// Nonzero digits would be dropped.
    ScaleLoss,
    /// The value does not fit the target.
    Overflow,
}

/// Which stage rejected a temporal text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InvalidKind {
    /// Wrong shape.
    Malformed,
    /// Date does not exist.
    Date,
    /// Time of day does not exist.
    Time,
    /// Outside the `i64` nanosecond range.
    Range,
}

/// Result of one operation, identical on the Rust and the Lean side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The computed integer.
    Value(WireInt),
    /// No exact representation.
    Inexact(InexactKind),
    /// Rejected temporal text.
    Invalid(InvalidKind),
}

/// Answer line of the oracle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    /// The operation ran.
    Ok(Outcome),
    /// Protocol or precondition failure.
    Error(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_request_line_uses_decimal_strings_and_snake_case_tags() {
        let request = Request::Rescale(RescaleInput {
            kernel: RescaleKernel::ToI256,
            mantissa: BigInt::from(2_u8).pow(200).into(),
            scale_diff: (-7_i64).into(),
        });
        let line = serde_json::to_string(&request).unwrap();
        assert_eq!(
            line,
            format!(
                r#"{{"op":"rescale","input":{{"kernel":"to_i256","m":"{}","d":"-7"}}}}"#,
                BigInt::from(2_u8).pow(200)
            )
        );
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), request);
    }

    #[test]
    fn test_convert_line_nests_the_column() {
        let request = Request::Convert(ConvertInput {
            column: Column::Decimal128 {
                precision: 5,
                scale: 2,
            },
            rounding: Rounding::HalfEven,
            mantissa: 1_i32.into(),
            exponent: 0_i32.into(),
        });
        let line = serde_json::to_string(&request).unwrap();
        assert_eq!(
            line,
            r#"{"op":"convert","input":{"column":{"decimal128":{"precision":5,"scale":2}},"rounding":"half_even","m":"1","e":"0"}}"#
        );
        let floating = serde_json::to_string(&Column::Decimal256).unwrap();
        assert_eq!(floating, r#""decimal256""#);
    }

    #[test]
    fn test_reply_lines_parse() {
        let ok: Reply = serde_json::from_str(r#"{"ok":{"value":"-12"}}"#).unwrap();
        assert_eq!(ok, Reply::Ok(Outcome::Value((-12_i32).into())));
        let inexact: Reply = serde_json::from_str(r#"{"ok":{"inexact":"scale_loss"}}"#).unwrap();
        assert_eq!(inexact, Reply::Ok(Outcome::Inexact(InexactKind::ScaleLoss)));
        let invalid: Reply = serde_json::from_str(r#"{"ok":{"invalid":"range"}}"#).unwrap();
        assert_eq!(invalid, Reply::Ok(Outcome::Invalid(InvalidKind::Range)));
        let error: Reply = serde_json::from_str(r#"{"error":"bad"}"#).unwrap();
        assert_eq!(error, Reply::Error("bad".to_owned()));
    }

    #[test]
    fn test_non_integer_string_is_rejected() {
        assert!(serde_json::from_str::<Reply>(r#"{"ok":{"value":"1.5"}}"#).is_err());
    }
}
