//! JSON Lines protocol of the Lean oracle.
//!
//! A request line is `{"op": ..., "input": ...}`; the answer line is `{"ok": outcome}`
//! or `{"error": message}`. The `error` form reports a protocol or precondition failure
//! and always fails a test. Every integer travels as a decimal string, because mantissas
//! exceed what JSON numbers carry.

use std::fmt;

use bigdecimal::num_bigint::BigInt;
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

/// A decimal number `int * 10^-scale`, as `BigDecimal::new(m, s)` builds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecimalInput {
    /// Unscaled mantissa.
    #[serde(rename = "int")]
    pub mantissa: WireInt,
    /// Scale, an `i64`; the value is `int * 10^-scale`.
    pub scale: WireInt,
}

/// Input of an operation on decimal text; any string is allowed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextInput {
    /// Text to parse or shorten.
    pub text: String,
}

/// Layout of a fixed `DECIMAL` parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixedWidth {
    /// `FIXED8`, an `i64` of units.
    Fixed8,
    /// `FIXED12`, 96 bits of units.
    Fixed12,
    /// `FIXED16`, an `i128` of units.
    Fixed16,
}

impl FixedWidth {
    /// The largest unit count of the layout; the smallest is `-max - 1`.
    #[must_use]
    pub const fn max_units(self) -> i128 {
        match self {
            Self::Fixed8 => i64::MAX as i128,
            Self::Fixed12 => (1_i128 << 95) - 1,
            Self::Fixed16 => i128::MAX,
        }
    }
}

/// Input of `fit_fixed`: a number and the fixed layout of the parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FitFixedInput {
    /// The number to fit.
    #[serde(flatten)]
    pub number: DecimalInput,
    /// Layout of the parameter.
    pub width: FixedWidth,
    /// Fractional digits of the parameter.
    pub param_scale: i16,
}

/// One oracle operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", content = "input", rename_all = "snake_case")]
pub enum Request {
    /// `BigDecimal` parsing of decimal text.
    ParseDecimal(TextInput),
    /// One-pass shortening of long decimal text.
    Shortened(TextInput),
    /// Fit of a number to the floating `DECIMAL` layout.
    FitFloating(DecimalInput),
    /// Fit of a number to a fixed `DECIMAL` layout.
    FitFixed(FitFixedInput),
    /// What the driver sends, and the server reads, for a floating `DECIMAL`.
    DriverEncode(DecimalInput),
    /// Exact rescale of a mantissa.
    Rescale(RescaleInput),
    /// Half-even rounding of a mantissa.
    RoundHalfEven(RoundInput),
    /// Whole conversion of a decimal value into a column.
    Convert(ConvertInput),
    /// Strict temporal parsing.
    ParseTemporal(TemporalInput),
    /// Microsecond timestamp of a datetime label; any string is allowed.
    TimestampMicros(TextInput),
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
    /// The exponent of a floating `DECIMAL` is outside the wire range.
    ExponentRange,
}

/// How an accepted number is bound, short of a shorter text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// The text itself.
    AsIs,
    /// `"0"`.
    Zero,
}

/// Why a number must not be bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The text is not a finite number.
    NotANumber,
    /// The number does not fit the wire format.
    OutOfRange,
    /// The driver would send another number.
    Corrupted,
}

/// An integer or a decimal number, as the answer of an operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Number {
    /// A computed integer.
    Integer(WireInt),
    /// A parsed decimal number.
    Decimal(DecimalInput),
}

impl<T: Into<BigInt>> From<T> for Number {
    fn from(value: T) -> Self {
        Self::Integer(value.into().into())
    }
}

/// Result of one operation, identical on the Rust and the Lean side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The computed integer or the parsed decimal.
    Value(Number),
    /// No exact representation.
    Inexact(InexactKind),
    /// Rejected temporal text or number.
    Invalid(InvalidKind),
    /// The short text of a decimal text.
    Text(String),
    /// The number is bound as it is or as zero.
    Fit(Fit),
    /// The number is bound as this shorter text.
    Shortened(String),
    /// The number must not be bound.
    BindError(Refusal),
    /// The 16 bytes the driver writes.
    Wire([u8; 16]),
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
    fn test_decimal_request_and_reply_lines() {
        let request = Request::FitFixed(FitFixedInput {
            number: DecimalInput {
                mantissa: 15_i32.into(),
                scale: 1_i32.into(),
            },
            width: FixedWidth::Fixed12,
            param_scale: 2,
        });
        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            r#"{"op":"fit_fixed","input":{"int":"15","scale":"1","width":"fixed12","param_scale":2}}"#
        );
        let lines = [
            (r#"{"ok":{"fit":"as_is"}}"#, Outcome::Fit(Fit::AsIs)),
            (r#"{"ok":{"fit":"zero"}}"#, Outcome::Fit(Fit::Zero)),
            (
                r#"{"ok":{"shortened":"1e3"}}"#,
                Outcome::Shortened("1e3".to_owned()),
            ),
            (
                r#"{"ok":{"bind_error":"out_of_range"}}"#,
                Outcome::BindError(Refusal::OutOfRange),
            ),
            (
                r#"{"ok":{"text":"12e1"}}"#,
                Outcome::Text("12e1".to_owned()),
            ),
            (
                r#"{"ok":{"value":{"int":"-5","scale":"2"}}}"#,
                Outcome::Value(Number::Decimal(DecimalInput {
                    mantissa: (-5_i32).into(),
                    scale: 2_i32.into(),
                })),
            ),
            (
                r#"{"ok":{"wire":[1,0,0,0,0,0,0,0,0,0,0,0,0,0,2,3]}}"#,
                Outcome::Wire([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3]),
            ),
            (
                r#"{"ok":{"invalid":"exponent_range"}}"#,
                Outcome::Invalid(InvalidKind::ExponentRange),
            ),
        ];
        for (line, outcome) in lines {
            assert_eq!(
                serde_json::from_str::<Reply>(line).unwrap(),
                Reply::Ok(outcome),
                "{line}"
            );
        }
    }

    #[test]
    fn test_timestamp_micros_line_carries_the_text() {
        let request = Request::TimestampMicros(TextInput {
            text: "1970-01-01T00:00:00".to_owned(),
        });
        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            r#"{"op":"timestamp_micros","input":{"text":"1970-01-01T00:00:00"}}"#
        );
    }

    #[test]
    fn test_non_integer_string_is_rejected() {
        assert!(serde_json::from_str::<Reply>(r#"{"ok":{"value":"1.5"}}"#).is_err());
    }
}
