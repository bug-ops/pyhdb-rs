//! Evaluation of a [`Request`] with the Rust kernels and builders.
//!
//! Rescaling, rounding and temporal parsing call the `formal` re-exports of
//! `hdbconnect-arrow`; the whole decimal conversion goes through the public builder API
//! so that the comparison covers the shell around the kernels as well.

use std::str::FromStr;

use arrow_array::{Array, Decimal128Array, Decimal256Array};
use bigdecimal::BigDecimal;
use bigdecimal::num_bigint::BigInt;
use hdbconnect_arrow::builders::{
    Decimal128BuilderWrapper, Decimal256BuilderWrapper, DecimalConfig,
};
use hdbconnect_arrow::formal::{
    DecimalBindError, DecimalFit, Inexact, TemporalError, fit_fixed, fit_floating, parse_date,
    parse_datetime, parse_datetime_micros, parse_time, rescale_i128, rescale_to_i128,
    rescale_to_i256, round_half_even, shortened,
};
use hdbconnect_arrow::{ArrowConversionError, DecimalRounding, HanaCompatibleBuilder};
use hdbconnect_async::HdbValue;
use num_traits::ToPrimitive;

use crate::upstream_wire_decimal::big_decimal_to_wire_decimal;
use crate::wire::{
    Column, ConvertInput, DecimalInput, Fit, InexactKind, InvalidKind, Number, Outcome, Refusal,
    Request, RescaleInput, RescaleKernel, RoundInput, Rounding, TemporalInput, TemporalKind,
    TextInput, WireInt,
};

/// A request whose input violates the documented preconditions of an operation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("precondition violated: {0}")]
pub struct Precondition(pub String);

impl Precondition {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Evaluates `request` with the Rust implementation.
///
/// # Errors
///
/// [`Precondition`] when an integer is outside its documented range, e.g. a scale
/// difference that is not an `i64`, or when the builders fail for a reason other than
/// an inexact value.
pub fn evaluate(request: &Request) -> Result<Outcome, Precondition> {
    match request {
        Request::Rescale(input) => rescale(input),
        Request::RoundHalfEven(input) => round(input),
        Request::Convert(input) => convert(input),
        Request::ParseTemporal(input) => parse_temporal(input),
        Request::TimestampMicros(input) => {
            parse_datetime_micros(&input.text).map_or_else(invalid, |instant| Ok(value(instant)))
        }
        Request::ParseDecimal(input) => Ok(parse_decimal(input)),
        Request::DriverEncode(input) => driver_encode(input),
        Request::Shortened(input) => Ok(shortened(&input.text)
            .map_or(Outcome::BindError(Refusal::NotANumber), |short| {
                Outcome::Text(short.into_owned())
            })),
        Request::FitFloating(input) => fit_outcome(&fit_floating(&big_decimal(input)?)),
        Request::FitFixed(input) => fit_outcome(&fit_fixed(
            &big_decimal(&input.number)?,
            input.width.max_units(),
            input.param_scale,
        )),
    }
}

fn fit_outcome(result: &Result<DecimalFit, DecimalBindError>) -> Result<Outcome, Precondition> {
    Ok(match result {
        Ok(DecimalFit::AsIs) => Outcome::Fit(Fit::AsIs),
        Ok(DecimalFit::Zero) => Outcome::Fit(Fit::Zero),
        Ok(DecimalFit::Shortened(text)) => Outcome::Shortened(text.clone()),
        Err(DecimalBindError::NotANumber) => Outcome::BindError(Refusal::NotANumber),
        Err(DecimalBindError::OutOfRange) => Outcome::BindError(Refusal::OutOfRange),
        Err(DecimalBindError::Corrupted) => Outcome::BindError(Refusal::Corrupted),
        Ok(_) | Err(_) => return Err(Precondition::new("unknown decimal fit variant")),
    })
}

fn big_decimal(input: &DecimalInput) -> Result<BigDecimal, Precondition> {
    Ok(BigDecimal::new(
        input.mantissa.0.clone(),
        as_i64("s", &input.scale)?,
    ))
}

fn parse_decimal(input: &TextInput) -> Outcome {
    BigDecimal::from_str(&input.text).map_or(Outcome::BindError(Refusal::NotANumber), |number| {
        let (mantissa, scale) = number.into_bigint_and_exponent();
        Outcome::Value(Number::Decimal(DecimalInput {
            mantissa: mantissa.into(),
            scale: scale.into(),
        }))
    })
}

fn driver_encode(input: &DecimalInput) -> Result<Outcome, Precondition> {
    Ok(big_decimal_to_wire_decimal(&big_decimal(input)?)
        .map_or(Outcome::Invalid(InvalidKind::ExponentRange), Outcome::Wire))
}

fn value(number: impl Into<BigInt>) -> Outcome {
    Outcome::Value(Number::Integer(WireInt(number.into())))
}

const fn inexact(error: Inexact) -> Outcome {
    Outcome::Inexact(match error {
        Inexact::ScaleLoss => InexactKind::ScaleLoss,
        Inexact::Overflow => InexactKind::Overflow,
    })
}

fn outcome<T: Into<BigInt>>(result: Result<T, Inexact>) -> Outcome {
    result.map_or_else(inexact, value)
}

fn as_i64(name: &str, number: &WireInt) -> Result<i64, Precondition> {
    number
        .0
        .to_i64()
        .ok_or_else(|| Precondition::new(format!("{name} is not an i64")))
}

fn rescale(input: &RescaleInput) -> Result<Outcome, Precondition> {
    let scale_diff = as_i64("d", &input.scale_diff)?;
    let mantissa = &input.mantissa.0;
    Ok(match input.kernel {
        RescaleKernel::I128 => {
            let small = mantissa
                .to_i128()
                .ok_or_else(|| Precondition::new("m is not an i128 for kernel i128"))?;
            outcome(rescale_i128(small, scale_diff))
        }
        RescaleKernel::ToI128 => outcome(rescale_to_i128(mantissa, scale_diff)),
        RescaleKernel::ToI256 => outcome(
            rescale_to_i256(mantissa, scale_diff)
                .map(|wide| BigInt::from_signed_bytes_le(&wide.to_le_bytes())),
        ),
    })
}

fn round(input: &RoundInput) -> Result<Outcome, Precondition> {
    let dropped = input
        .dropped
        .0
        .to_u64()
        .ok_or_else(|| Precondition::new("k is not a u64"))?;
    Ok(value(round_half_even(&input.mantissa.0, dropped)))
}

fn convert(input: &ConvertInput) -> Result<Outcome, Precondition> {
    let exponent = as_i64("e", &input.exponent)?;
    let decimal = HdbValue::DECIMAL(BigDecimal::new(input.mantissa.0.clone(), exponent));
    let rounding = match input.rounding {
        Rounding::Exact => DecimalRounding::Exact,
        Rounding::HalfEven => DecimalRounding::HalfEven,
    };
    let converted = match input.column {
        Column::Decimal128 { precision, scale } => {
            let scale =
                i8::try_from(scale).map_err(|_| Precondition::new("scale does not fit an i8"))?;
            let config = DecimalConfig::new(precision, scale)
                .map_err(|error| Precondition::new(error.to_string()))?;
            let mut builder = Decimal128BuilderWrapper::new(1, config).with_rounding(rounding);
            builder.append_hana_value(&decimal).map(|()| {
                let array = builder.finish();
                array
                    .as_any()
                    .downcast_ref::<Decimal128Array>()
                    .map(|array| BigInt::from(array.value(0)))
            })
        }
        Column::Decimal256 => {
            let mut builder = Decimal256BuilderWrapper::new(1).with_rounding(rounding);
            builder.append_hana_value(&decimal).map(|()| {
                let array = builder.finish();
                array
                    .as_any()
                    .downcast_ref::<Decimal256Array>()
                    .map(|array| BigInt::from_signed_bytes_le(&array.value(0).to_le_bytes()))
            })
        }
    };
    match converted {
        Ok(Some(number)) => Ok(value(number)),
        Ok(None) => Err(Precondition::new(
            "builder produced an unexpected array type",
        )),
        Err(error) => classify(&error),
    }
}

fn classify(error: &ArrowConversionError) -> Result<Outcome, Precondition> {
    if error.is_decimal_scale_loss() {
        Ok(Outcome::Inexact(InexactKind::ScaleLoss))
    } else if error.is_decimal_overflow() {
        Ok(Outcome::Inexact(InexactKind::Overflow))
    } else {
        Err(Precondition::new(format!(
            "unexpected builder error: {error}"
        )))
    }
}

fn invalid(error: TemporalError) -> Result<Outcome, Precondition> {
    Ok(Outcome::Invalid(match error {
        TemporalError::Malformed => InvalidKind::Malformed,
        TemporalError::InvalidDate => InvalidKind::Date,
        TemporalError::InvalidTime => InvalidKind::Time,
        TemporalError::OutOfRange => InvalidKind::Range,
        _ => return Err(Precondition::new("unknown temporal error variant")),
    }))
}

fn parse_temporal(input: &TemporalInput) -> Result<Outcome, Precondition> {
    let text = input.text.as_str();
    match input.kind {
        TemporalKind::Date => parse_date(text).map_or_else(invalid, |days| Ok(value(days))),
        TemporalKind::Time => parse_time(text).map_or_else(invalid, |time| Ok(value(time))),
        TemporalKind::Datetime => {
            parse_datetime(text).map_or_else(invalid, |instant| Ok(value(instant)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert_request(column: Column, rounding: Rounding, m: i64, e: i64) -> Request {
        Request::Convert(ConvertInput {
            column,
            rounding,
            mantissa: m.into(),
            exponent: e.into(),
        })
    }

    #[test]
    fn test_convert_goes_through_the_builders() {
        let column = Column::Decimal128 {
            precision: 5,
            scale: 2,
        };
        assert_eq!(
            evaluate(&convert_request(column, Rounding::Exact, 99_999, 2)),
            Ok(value(99_999))
        );
        assert_eq!(
            evaluate(&convert_request(column, Rounding::Exact, 100_000, 2)),
            Ok(Outcome::Inexact(InexactKind::Overflow))
        );
        assert_eq!(
            evaluate(&convert_request(column, Rounding::Exact, 1, 3)),
            Ok(Outcome::Inexact(InexactKind::ScaleLoss))
        );
        assert_eq!(
            evaluate(&convert_request(column, Rounding::HalfEven, 125, 3)),
            Ok(value(12))
        );
        assert_eq!(
            evaluate(&convert_request(Column::Decimal256, Rounding::Exact, 5, 1)),
            Ok(value(BigInt::from(5) * BigInt::from(10_u8).pow(37)))
        );
    }

    #[test]
    fn test_rescale_to_i256_returns_wide_values() {
        let request = Request::Rescale(RescaleInput {
            kernel: RescaleKernel::ToI256,
            mantissa: 1_i32.into(),
            scale_diff: 76_i32.into(),
        });
        assert_eq!(evaluate(&request), Ok(value(BigInt::from(10_u8).pow(76))));
    }

    #[test]
    fn test_out_of_range_inputs_are_preconditions() {
        let too_wide = Request::Rescale(RescaleInput {
            kernel: RescaleKernel::I128,
            mantissa: BigInt::from(2_u8).pow(127).into(),
            scale_diff: 0_i32.into(),
        });
        assert!(evaluate(&too_wide).is_err());
        let wide_diff = Request::Rescale(RescaleInput {
            kernel: RescaleKernel::ToI128,
            mantissa: 1_i32.into(),
            scale_diff: BigInt::from(2_u8).pow(64).into(),
        });
        assert!(evaluate(&wide_diff).is_err());
    }

    #[test]
    fn test_timestamp_micros_drops_the_seventh_digit_toward_the_past() {
        let micros = |text: &str| {
            evaluate(&Request::TimestampMicros(TextInput {
                text: text.to_owned(),
            }))
        };
        assert_eq!(micros("1969-12-31T23:59:59.9999999"), Ok(value(-1)));
        assert_eq!(micros("1970-01-01T00:00:00.0000019"), Ok(value(1)));
        assert_eq!(
            micros("1582-10-10T00:00:00"),
            Ok(Outcome::Invalid(InvalidKind::Date))
        );
    }

    #[test]
    fn test_temporal_outcomes_use_the_oracle_vocabulary() {
        let parse = |kind, text: &str| {
            evaluate(&Request::ParseTemporal(TemporalInput {
                kind,
                text: text.to_owned(),
            }))
        };
        assert_eq!(parse(TemporalKind::Date, "1970-01-02"), Ok(value(1)));
        assert_eq!(parse(TemporalKind::Date, "1500-02-29"), Ok(value(-171_596)));
        assert_eq!(
            parse(TemporalKind::Date, "1582-10-10"),
            Ok(Outcome::Invalid(InvalidKind::Date))
        );
        assert_eq!(
            parse(TemporalKind::Time, "24:00:00"),
            Ok(Outcome::Invalid(InvalidKind::Time))
        );
        assert_eq!(
            parse(TemporalKind::Datetime, "9999-12-31T00:00:00"),
            Ok(Outcome::Invalid(InvalidKind::Range))
        );
        assert_eq!(
            parse(TemporalKind::Datetime, "x"),
            Ok(Outcome::Invalid(InvalidKind::Malformed))
        );
    }
}
