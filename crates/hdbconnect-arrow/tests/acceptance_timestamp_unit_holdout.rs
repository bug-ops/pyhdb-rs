//! Holdout acceptance tests of the microsecond timestamp unit (#473, #474).

#![cfg(feature = "test-utils")]

use std::sync::Arc;

use arrow_schema::{DataType, Field, Schema};
use hdbconnect_arrow::formal::{CivilDate, days_from_civil, parse_datetime_micros};
use hdbconnect_arrow::{
    ArrowTypeOptions, BatchConfig, HanaBatchProcessor, MockRowBuilder, TimestampUnit,
    hana_type_to_arrow,
};
use hdbconnect_async::TypeId;
use proptest::prelude::*;

#[test]
fn test_hana_type_to_arrow_unit_leaves_date_and_time_types_unchanged() {
    let micros = ArrowTypeOptions::default().with_timestamp_unit(TimestampUnit::Microsecond);
    for type_id in [TypeId::DAYDATE, TypeId::SECONDTIME] {
        assert_eq!(
            hana_type_to_arrow(type_id, None, None, micros).expect("mapped"),
            hana_type_to_arrow(type_id, None, None, ArrowTypeOptions::default()).expect("mapped"),
        );
    }
}

#[test]
fn test_flush_after_a_failed_row_in_the_first_column_is_an_error() {
    let schema = Schema::new(vec![Field::new("ID", DataType::Int32, false)]);
    let mut processor =
        HanaBatchProcessor::new(Arc::new(schema), BatchConfig::default()).expect("processor");
    processor
        .process_row_generic(&MockRowBuilder::new().string("x").build())
        .expect_err("unconvertible row");
    processor.flush().expect_err("failed processor");
}

proptest! {
    #[test]
    fn test_parse_datetime_micros_floors_the_fraction_of_modern_dates(
        year in 1583_u16..=9999, month in 1_u8..=12, day in 1_u8..=28,
        hour in 0_i64..24, minute in 0_i64..60, second in 0_i64..60, ticks in 0_i64..10_000_000,
    ) {
        let text = format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{ticks:07}"
        );
        let date = CivilDate::new(year, month, day).expect("valid date");
        let days = i64::from(days_from_civil(date));
        let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
        prop_assert_eq!(parse_datetime_micros(&text).unwrap(), seconds * 1_000_000 + ticks / 10);
    }

    #[test]
    fn test_parse_datetime_micros_never_panics(text in "\\PC{0,40}") {
        let _ = parse_datetime_micros(&text);
    }
}
