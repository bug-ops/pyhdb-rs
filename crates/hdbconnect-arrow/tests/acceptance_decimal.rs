//! Acceptance tests: opt-in floating DECIMAL mapping (#363) and rounding (#347).
#![cfg(feature = "test-utils")]

use std::sync::Arc;

use arrow_array::{Array, Decimal128Array, Decimal256Array};
use arrow_schema::{DataType, Field, Schema};
use hdbconnect_arrow::{
    ArrowTypeOptions, BatchConfig, DecimalRounding, FloatingDecimalType, HanaBatchProcessor,
    MockRowBuilder, Result, hana_type_to_arrow,
};
use hdbconnect_async::TypeId;
use proptest::prelude::*;

/// Converts one floating DECIMAL column and returns the values as decimal strings.
#[expect(
    clippy::expect_used,
    reason = "test helper: a missing batch or a wrong column type must fail the test"
)]
fn convert(
    floating: FloatingDecimalType,
    rounding: DecimalRounding,
    values: &[&str],
) -> Result<Vec<String>> {
    let data_type = hana_type_to_arrow(
        TypeId::DECIMAL,
        Some(34),
        None,
        ArrowTypeOptions::default().with_floating(floating),
    )?;
    let schema = Arc::new(Schema::new(vec![Field::new("D", data_type.clone(), true)]));
    let config = BatchConfig::default().decimal_rounding(rounding);
    let mut processor = HanaBatchProcessor::new(schema, config)?;
    for value in values {
        processor.process_row_generic(&MockRowBuilder::new().decimal_str(value).build())?;
    }
    let batch = processor.flush()?.expect("rows were appended");
    let column = batch.column(0);
    Ok((0..column.len())
        .map(|row| match data_type {
            DataType::Decimal128(..) => column
                .as_any()
                .downcast_ref::<Decimal128Array>()
                .expect("decimal128 column")
                .value_as_string(row),
            _ => column
                .as_any()
                .downcast_ref::<Decimal256Array>()
                .expect("decimal256 column")
                .value_as_string(row),
        })
        .collect())
}

#[expect(
    clippy::expect_used,
    reason = "test helper: callers pass only scales in range"
)]
fn decimal128(scale: i8) -> FloatingDecimalType {
    FloatingDecimalType::decimal128(scale).expect("scale in range")
}

#[test]
fn test_floating_decimal_type_selects_the_arrow_type() {
    assert_eq!(
        FloatingDecimalType::default().data_type(),
        DataType::Decimal256(76, 38)
    );
    assert_eq!(decimal128(0).data_type(), DataType::Decimal128(38, 0));
    assert_eq!(decimal128(38).data_type(), DataType::Decimal128(38, 38));
    for scale in [-1, 39] {
        assert!(FloatingDecimalType::decimal128(scale).is_err(), "{scale}");
    }
}

#[test]
fn test_hana_type_to_arrow_floating_option_leaves_other_types_alone() {
    let floating = ArrowTypeOptions::default().with_floating(decimal128(4));
    assert_eq!(
        hana_type_to_arrow(TypeId::DECIMAL, Some(34), None, floating).unwrap(),
        DataType::Decimal128(38, 4)
    );
    assert_eq!(
        hana_type_to_arrow(TypeId::DECIMAL, Some(15), Some(2), floating).unwrap(),
        DataType::Decimal128(15, 2)
    );
    assert_eq!(
        hana_type_to_arrow(TypeId::INT, None, None, floating).unwrap(),
        DataType::Int32
    );
}

#[test]
fn test_default_rounding_is_exact() {
    assert!(convert(decimal128(2), DecimalRounding::default(), &["0.125"]).is_err());
    assert_eq!(
        convert(decimal128(2), DecimalRounding::default(), &["0.12"]).expect("exact"),
        ["0.12"]
    );
}

#[test]
fn test_half_even_rounds_ties_to_even() {
    let rounded = convert(
        decimal128(2),
        DecimalRounding::HalfEven,
        &["0.125", "0.135", "-0.125", "-0.135", "0.1251"],
    )
    .expect("rounded");
    assert_eq!(rounded, ["0.12", "0.14", "-0.12", "-0.14", "0.13"]);
}

#[test]
fn test_half_even_converts_a_full_mantissa_below_scale_38() {
    let value = "3333333333333333333333333333333333E-39";
    let default = FloatingDecimalType::default();
    assert!(convert(default, DecimalRounding::Exact, &[value]).is_err());
    let rounded = convert(default, DecimalRounding::HalfEven, &[value]).expect("rounded");
    assert_eq!(rounded, ["0.00000333333333333333333333333333333333"]);
}

#[test]
fn test_half_even_far_below_the_scale_is_zero() {
    let rounded = convert(
        decimal128(2),
        DecimalRounding::HalfEven,
        &["1E-6111", "-9E-6111"],
    )
    .expect("rounded");
    assert_eq!(rounded, ["0.00", "0.00"]);
}

#[test]
fn test_half_even_overflow_after_rounding_is_an_error() {
    let nines = "9".repeat(38);
    let value = format!("{nines}.5");
    assert!(convert(decimal128(0), DecimalRounding::HalfEven, &[&value]).is_err());
}

#[test]
fn test_half_even_applies_to_fixed_decimal_columns() {
    let schema = Arc::new(Schema::new(vec![Field::new(
        "D",
        DataType::Decimal128(10, 2),
        true,
    )]));
    let config = BatchConfig::default().decimal_rounding(DecimalRounding::HalfEven);
    let mut processor = HanaBatchProcessor::new(schema, config).expect("processor");
    processor
        .process_row_generic(&MockRowBuilder::new().decimal_str("1.005").build())
        .expect("rounded");
    let batch = processor.flush().expect("flush").expect("one row");
    let column = batch
        .column(0)
        .as_any()
        .downcast_ref::<Decimal128Array>()
        .expect("decimal128 column");
    assert_eq!(column.value(0), 100);
}

proptest! {
    #[test]
    fn test_half_even_error_is_at_most_half_a_unit(
        mantissa in -1_000_000_000_000_i64..1_000_000_000_000,
        digits in 0_u32..=12,
        scale in 0_u32..=6,
    ) {
        let value = format!("{mantissa}E-{digits}");
        let column = decimal128(i8::try_from(scale).expect("small scale"));
        let rounded = convert(column, DecimalRounding::HalfEven, &[&value]).expect("rounded");
        let unscaled: i128 = rounded[0].replace('.', "").parse().expect("digits");
        let mantissa = i128::from(mantissa);

        if digits <= scale {
            prop_assert_eq!(unscaled, mantissa * 10_i128.pow(scale - digits));
            let exact = convert(column, DecimalRounding::Exact, &[&value]).expect("exact");
            prop_assert_eq!(exact, rounded);
        } else {
            let unit = 10_i128.pow(digits - scale);
            let twice_error = (unscaled * unit - mantissa).abs() * 2;
            prop_assert!(twice_error <= unit, "{value} -> {}", rounded[0]);
            if twice_error == unit {
                prop_assert_eq!(unscaled % 2, 0, "tie of {} is not even", value);
            }
        }
    }
}
