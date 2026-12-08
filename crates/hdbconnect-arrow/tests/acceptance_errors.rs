//! Acceptance tests: conversion errors carry no row data (#362) and type categories (#349).

use hdbconnect_arrow::builders::{
    BinaryBuilderWrapper, BooleanBuilderWrapper, Date32BuilderWrapper, Decimal128BuilderWrapper,
    Decimal256BuilderWrapper, DecimalConfig, Float64BuilderWrapper, Int32BuilderWrapper,
    LargeBinaryBuilderWrapper, LargeStringBuilderWrapper, StringBuilderWrapper,
    Time64NanosecondBuilderWrapper, TimestampNanosecondBuilderWrapper,
};
use hdbconnect_arrow::{FromHanaValue, HanaCompatibleBuilder, Result, TypeCategory};
use hdbconnect_async::{HdbValue, TypeId};

const SECRET: &str = "secret";
const NUMBER: i32 = 12345;

fn assert_redacted<T>(site: &str, result: Result<T>) -> Option<String> {
    let message = result.err()?.to_string();
    (message.contains(SECRET) || message.contains("12345")).then(|| format!("{site}: {message}"))
}

fn append(builder: &mut dyn HanaCompatibleBuilder, value: &HdbValue<'static>) -> Result<()> {
    builder.append_hana_value(value)
}

#[test]
fn test_append_hana_value_mismatch_does_not_echo_the_value() {
    let text = HdbValue::STRING(SECRET.to_string());
    let number = HdbValue::INT(NUMBER);
    let config = DecimalConfig::new(10, 2).expect("valid decimal config");
    let mut builders: Vec<(&str, Box<dyn HanaCompatibleBuilder>, &HdbValue<'static>)> = vec![
        ("boolean", Box::new(BooleanBuilderWrapper::new(1)), &text),
        ("int32", Box::new(Int32BuilderWrapper::new(1)), &text),
        ("float64", Box::new(Float64BuilderWrapper::new(1)), &text),
        ("date32", Box::new(Date32BuilderWrapper::new(1)), &text),
        (
            "time64",
            Box::new(Time64NanosecondBuilderWrapper::new(1)),
            &text,
        ),
        (
            "timestamp",
            Box::new(TimestampNanosecondBuilderWrapper::new(1)),
            &text,
        ),
        (
            "decimal128",
            Box::new(Decimal128BuilderWrapper::new(1, config)),
            &text,
        ),
        (
            "decimal256",
            Box::new(Decimal256BuilderWrapper::new(1)),
            &text,
        ),
        ("utf8", Box::new(StringBuilderWrapper::new(1, 16)), &number),
        (
            "large_utf8",
            Box::new(LargeStringBuilderWrapper::new(1, 16)),
            &number,
        ),
        (
            "binary",
            Box::new(BinaryBuilderWrapper::new(1, 16)),
            &number,
        ),
        (
            "large_binary",
            Box::new(LargeBinaryBuilderWrapper::new(1, 16)),
            &number,
        ),
    ];

    let leaks: Vec<String> = builders
        .iter_mut()
        .filter_map(|(site, builder, value)| assert_redacted(site, append(builder.as_mut(), value)))
        .collect();

    assert!(
        leaks.is_empty(),
        "row data in errors:\n{}",
        leaks.join("\n")
    );
}

#[test]
fn test_from_hana_mismatch_does_not_echo_the_value() {
    let text = HdbValue::STRING(SECRET.to_string());
    let number = HdbValue::INT(NUMBER);

    let leaks: Vec<String> = [
        assert_redacted("i8", i8::from_hana(&text)),
        assert_redacted("i16", i16::from_hana(&text)),
        assert_redacted("i32", i32::from_hana(&text)),
        assert_redacted("i64", i64::from_hana(&text)),
        assert_redacted("f32", f32::from_hana(&text)),
        assert_redacted("f64", f64::from_hana(&text)),
        assert_redacted("bool", bool::from_hana(&text)),
        assert_redacted("bytes", Vec::<u8>::from_hana(&number)),
    ]
    .into_iter()
    .flatten()
    .collect();

    assert!(
        leaks.is_empty(),
        "row data in errors:\n{}",
        leaks.join("\n")
    );
}

#[test]
fn test_from_type_id_matches_the_arrow_mapping() {
    assert_eq!(
        TypeCategory::from_type_id(TypeId::NSTRING),
        TypeCategory::String
    );
    assert_eq!(
        TypeCategory::from_type_id(TypeId::BSTRING),
        TypeCategory::Binary
    );
    assert_eq!(
        TypeCategory::from_type_id(TypeId::BINTEXT),
        TypeCategory::Lob
    );
}
