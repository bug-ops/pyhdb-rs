//! Acceptance tests of the opt-in microsecond timestamp unit (spec 011, #473).

#![cfg(feature = "test-utils")]

use std::sync::Arc;

use arrow_schema::{DataType, Field, Schema, TimeUnit};
use hdbconnect_arrow::formal::parse_datetime_micros;
use hdbconnect_arrow::{
    ArrowTypeOptions, BatchConfig, HanaBatchProcessor, TimestampUnit, hana_type_to_arrow,
};
use hdbconnect_async::TypeId;

#[test]
fn test_hana_type_to_arrow_maps_timestamps_by_the_selected_unit() {
    let micros = ArrowTypeOptions::default().with_timestamp_unit(TimestampUnit::Microsecond);
    for type_id in [TypeId::LONGDATE, TypeId::SECONDDATE] {
        for (options, unit) in [
            (ArrowTypeOptions::default(), TimeUnit::Nanosecond),
            (micros, TimeUnit::Microsecond),
        ] {
            assert_eq!(
                hana_type_to_arrow(type_id, None, None, options).expect("mapped"),
                DataType::Timestamp(unit, None),
            );
        }
    }
}

#[test]
fn test_processor_accepts_only_nano_and_microsecond_timestamps_without_zone() {
    let processor = |data_type| {
        let schema = Schema::new(vec![Field::new("T", data_type, true)]);
        HanaBatchProcessor::new(Arc::new(schema), BatchConfig::default()).map(|_| ())
    };

    processor(DataType::Timestamp(TimeUnit::Microsecond, None)).expect("microsecond");
    processor(DataType::Timestamp(TimeUnit::Millisecond, None)).expect_err("millisecond");
    processor(DataType::Timestamp(
        TimeUnit::Microsecond,
        Some("UTC".into()),
    ))
    .expect_err("zoned");
}

#[test]
fn test_parse_datetime_micros_truncates_on_the_hybrid_calendar() {
    for (text, expected) in [
        ("9999-12-31T00:00:00", 253_402_214_400_000_000_i64),
        ("1969-12-31T23:59:59.9999999", -1),
        ("0001-01-01T00:00:00", -62_135_596_800_000_000),
    ] {
        assert_eq!(parse_datetime_micros(text).expect(text), expected, "{text}");
    }
    // Julian 1500-02-20 is the proleptic Gregorian instant 1500-03-01.
    assert_eq!(
        parse_datetime_micros("1500-02-20T12:00:00").expect("julian"),
        -14_826_628_800_000_000,
    );
    for text in [
        "1582-10-10T00:00:00",
        "0000-01-01T00:00:00",
        "2024-01-01 00:00:00",
    ] {
        parse_datetime_micros(text).expect_err(text);
    }
}
