//! Acceptance tests (#411, FR-009-008..010): the strict temporal grammar, exact days and
//! nanoseconds of every rendered value, and the i64-nanosecond range rule.
#![cfg(feature = "test-utils")]

#[path = "common/kernels_temporal.rs"]
mod kernels_temporal;

use hdbconnect_arrow::formal::{
    CivilDate, TemporalError, TimeOfDay, days_from_civil, parse_date, parse_datetime, parse_time,
};
use kernels_temporal::{
    JULIAN_ONLY_LEAP_YEARS, civil_strategy, exact_nanos, ref_days, ref_hybrid_days, ref_julian_days,
};
use proptest::prelude::*;

const MALFORMED: TemporalError = TemporalError::Malformed;
const INVALID_DATE: TemporalError = TemporalError::InvalidDate;
const INVALID_TIME: TemporalError = TemporalError::InvalidTime;
const OUT_OF_RANGE: TemporalError = TemporalError::OutOfRange;

const fn civil(year: u16, month: u8, day: u8) -> Option<CivilDate> {
    CivilDate::new(year, month, day)
}

#[test]
fn test_civil_date_new_accepts_calendar_boundaries() {
    for (year, month, day) in [
        (1, 1, 1),
        (9999, 12, 31),
        (2000, 2, 29),
        (2024, 2, 29),
        (2025, 2, 28),
        (1600, 2, 29),
    ] {
        assert!(civil(year, month, day).is_some(), "{year}-{month}-{day}");
    }
}

#[test]
fn test_civil_date_new_rejects_fields_outside_the_calendar() {
    for (year, month, day) in [
        (2026, 3, 0),
        (2026, 1, 0),
        (2026, 0, 1),
        (2026, 13, 1),
        (0, 1, 1),
        (10_000, 1, 1),
        (u16::MAX, 1, 1),
        (2026, 2, 30),
        (2026, 2, 29),
        (2026, 4, 31),
        (1900, 2, 29),
        (2100, 2, 29),
        (1500, 2, 29),
    ] {
        assert!(civil(year, month, day).is_none(), "{year}-{month}-{day}");
    }
}

#[test]
fn test_civil_date_new_rejects_every_julian_only_leap_day() {
    for year in JULIAN_ONLY_LEAP_YEARS {
        assert!(civil(year, 2, 29).is_none(), "{year}-02-29");
        assert!(civil(year, 2, 28).is_some(), "{year}-02-28");
    }
}

#[test]
fn test_time_of_day_new_accepts_the_last_second_and_rejects_the_rest() {
    assert_eq!(TimeOfDay::new(0, 0, 0).map(TimeOfDay::seconds), Some(0));
    assert_eq!(
        TimeOfDay::new(23, 59, 59).map(TimeOfDay::seconds),
        Some(86_399)
    );
    for (hour, minute, second) in [
        (24, 0, 0),
        (25, 0, 0),
        (0, 60, 0),
        (0, 0, 60),
        (255, 255, 255),
    ] {
        assert!(
            TimeOfDay::new(hour, minute, second).is_none(),
            "{hour}:{minute}:{second}"
        );
    }
}

#[test]
fn test_days_from_civil_known_anchor_days() {
    for ((year, month, day), expected) in [
        ((1970, 1, 1), 0_i32),
        ((1970, 1, 2), 1),
        ((1969, 12, 31), -1),
        ((2000, 2, 29), 11_016),
        ((2000, 3, 1), 11_017),
        ((1, 1, 1), -719_162),
        ((9999, 12, 31), 2_932_896),
    ] {
        let date = civil(year, month, day);
        assert_eq!(
            date.map(days_from_civil),
            Some(expected),
            "{year}-{month}-{day}"
        );
    }
}

#[test]
fn test_days_from_civil_leap_day_is_followed_by_march_first() {
    let leap = civil(2024, 2, 29).map(days_from_civil);
    let march = civil(2024, 3, 1).map(days_from_civil);
    assert_eq!(march, leap.map(|days| days + 1));
    let february_28 = civil(2025, 2, 28).map(days_from_civil);
    let march_2025 = civil(2025, 3, 1).map(days_from_civil);
    assert_eq!(march_2025, february_28.map(|days| days + 1));
}

#[test]
fn test_parse_date_valid_dates_return_exact_days() {
    assert_eq!(parse_date("1970-01-01"), Ok(0));
    assert_eq!(parse_date("1969-12-31"), Ok(-1));
    assert_eq!(parse_date("2000-02-29"), Ok(11_016));
    assert_eq!(parse_date("0001-01-01"), Ok(-719_162));
    assert_eq!(parse_date("9999-12-31"), Ok(2_932_896));
}

#[test]
fn test_parse_date_non_grammar_text_is_malformed() {
    for text in [
        "",
        "2026-1-01",
        "2026-01-1",
        "26-01-01",
        "20260-01-01",
        "2026/01/01",
        "2026-01-01 ",
        " 2026-01-01",
        "+026-01-01",
        "-026-01-01",
        "2026-+1-01",
        "2026-01-0a",
        "2026-01-01T00:00:00",
        "20é-01-01",
        "２０２６-01-01",
    ] {
        assert_eq!(parse_date(text), Err(MALFORMED), "{text:?}");
    }
}

#[test]
fn test_parse_date_fields_outside_the_calendar_are_invalid_date() {
    for text in [
        "2026-02-30",
        "2026-02-29",
        "2026-04-31",
        "2026-01-00",
        "2026-00-10",
        "2026-13-01",
        "0000-01-01",
        "1900-02-29",
        "2100-02-29",
    ] {
        assert_eq!(parse_date(text), Err(INVALID_DATE), "{text}");
    }
}

#[test]
fn test_parse_date_julian_only_leap_day_1500_is_a_julian_label() {
    assert_eq!(
        parse_date("1500-02-29").map(i64::from),
        Ok(ref_julian_days(1500, 2, 29))
    );
    assert_eq!(
        parse_date("1500-03-01"),
        parse_date("1500-02-29").map(|d| d + 1)
    );
    assert_eq!(
        parse_date("1500-02-28").map(i64::from),
        Ok(ref_julian_days(1500, 2, 28))
    );
    assert_eq!(
        parse_date("1600-02-29").map(i64::from),
        Ok(ref_days(1600, 2, 29))
    );
}

#[test]
fn test_parse_time_valid_times_return_exact_nanoseconds() {
    assert_eq!(parse_time("00:00:00"), Ok(0));
    assert_eq!(parse_time("00:00:01"), Ok(1_000_000_000));
    assert_eq!(parse_time("12:34:56"), Ok(45_296_000_000_000));
    assert_eq!(parse_time("23:59:59"), Ok(86_399_000_000_000));
}

#[test]
fn test_parse_time_non_grammar_text_is_malformed() {
    for text in [
        "",
        "1:00:00",
        "01:0:00",
        "12:00",
        "12:00:00.123",
        "12:00:00.0000000",
        "12-00-00",
        "+1:00:00",
        "-1:00:00",
        "12:00:0a",
        " 12:00:00",
        "12:00:00 ",
        "1é:00:00",
    ] {
        assert_eq!(parse_time(text), Err(MALFORMED), "{text:?}");
    }
}

#[test]
fn test_parse_time_fields_outside_the_clock_are_invalid_time() {
    for text in [
        "24:00:00", "25:00:00", "99:00:00", "12:60:00", "12:00:60", "23:59:60",
    ] {
        assert_eq!(parse_time(text), Err(INVALID_TIME), "{text}");
    }
}

#[test]
fn test_parse_datetime_valid_values_return_exact_nanoseconds() {
    assert_eq!(parse_datetime("1970-01-01T00:00:00"), Ok(0));
    assert_eq!(parse_datetime("1970-01-01T00:00:00.0000000"), Ok(0));
    assert_eq!(parse_datetime("1970-01-01T00:00:00.0000001"), Ok(100));
    assert_eq!(
        parse_datetime("1970-01-01T00:00:01.5000000"),
        Ok(1_500_000_000)
    );
    assert_eq!(
        parse_datetime("1970-01-02T00:00:00"),
        Ok(86_400_000_000_000)
    );
    assert_eq!(parse_datetime("1969-12-31T23:59:59.9999999"), Ok(-100));
    assert_eq!(
        parse_datetime("2000-02-29T12:34:56.1234567"),
        Ok(951_827_696_123_456_700)
    );
}

#[test]
fn test_parse_datetime_fraction_must_be_exactly_seven_ascii_digits() {
    for text in [
        "1970-01-01T00:00:00.abcdefg",
        "1970-01-01T00:00:00.000000a",
        "1970-01-01T00:00:00.+000000",
        "1970-01-01T00:00:00.000000",
        "1970-01-01T00:00:00.00000000",
        "1970-01-01T00:00:00.",
        "1970-01-01T00:00:00.1",
        "1970-01-01T00:00:00,0000000",
        "1970-01-01T00:00:00.ééé0",
    ] {
        assert_eq!(parse_datetime(text), Err(MALFORMED), "{text:?}");
    }
}

#[test]
fn test_parse_datetime_separator_and_shape_violations_are_malformed() {
    for text in [
        "",
        "1970-01-01",
        "1970-01-01 00:00:00",
        "1970-01-01t00:00:00",
        "1970-01-01T0:00:00",
        "1970-01-01T00:00",
        "1970-01-01T00:00:00Z",
        "+970-01-01T00:00:00",
        " 1970-01-01T00:00:00",
    ] {
        assert_eq!(parse_datetime(text), Err(MALFORMED), "{text:?}");
    }
}

#[test]
fn test_parse_datetime_checks_shape_then_date_then_time_then_range() {
    assert_eq!(parse_datetime("2026-02-30T25:00:00"), Err(INVALID_DATE));
    assert_eq!(parse_datetime("0000-01-01T25:00:00"), Err(INVALID_DATE));
    assert_eq!(parse_datetime("2026-01-01T25:00:00"), Err(INVALID_TIME));
    assert_eq!(parse_datetime("2026-01-01T24:00:00"), Err(INVALID_TIME));
    assert_eq!(parse_datetime("2026-01-01T00:60:00"), Err(INVALID_TIME));
    assert_eq!(parse_datetime("1500-02-29T00:00:00"), Err(INVALID_DATE));
    assert_eq!(
        parse_datetime("2026-02-30T00:00:00.abcdefg"),
        Err(MALFORMED)
    );
    assert_eq!(parse_datetime("0001-01-01T00:00:00"), Err(OUT_OF_RANGE));
}

#[test]
fn test_parse_datetime_lower_i64_nanosecond_edge_is_exact() {
    assert_eq!(
        parse_datetime("1677-09-21T00:12:43.1452242"),
        Ok(-9_223_372_036_854_775_800)
    );
    assert_eq!(
        parse_datetime("1677-09-21T00:12:43.1452241"),
        Err(OUT_OF_RANGE)
    );
    assert_eq!(
        parse_datetime("1677-09-21T00:12:43.0000000"),
        Err(OUT_OF_RANGE)
    );
    assert_eq!(
        parse_datetime("1677-09-20T23:59:59.9999999"),
        Err(OUT_OF_RANGE)
    );
    assert!(parse_datetime("1677-09-21T00:12:44.0000000").is_ok());
}

#[test]
fn test_parse_datetime_upper_i64_nanosecond_edge_is_exact() {
    assert_eq!(
        parse_datetime("2262-04-11T23:47:16.8547758"),
        Ok(9_223_372_036_854_775_800)
    );
    assert_eq!(
        parse_datetime("2262-04-11T23:47:16.8547759"),
        Err(OUT_OF_RANGE)
    );
    assert_eq!(parse_datetime("2262-04-11T23:47:17"), Err(OUT_OF_RANGE));
    assert_eq!(parse_datetime("2262-04-12T00:00:00"), Err(OUT_OF_RANGE));
    assert_eq!(
        parse_datetime("9999-12-31T23:59:59.9999999"),
        Err(OUT_OF_RANGE)
    );
}

proptest! {
    #[test]
    fn test_parse_date_rendered_value_returns_the_exact_day_count(
        (year, month, day) in civil_strategy(),
    ) {
        let text = format!("{year:04}-{month:02}-{day:02}");
        prop_assert_eq!(
            civil(year, month, day).map(days_from_civil).map(i64::from),
            Some(ref_days(year, month, day))
        );
        if (1582, 10, 5) <= (year, month, day) && (year, month, day) <= (1582, 10, 14) {
            prop_assert_eq!(parse_date(&text), Err(INVALID_DATE));
        } else {
            prop_assert_eq!(parse_date(&text).map(i64::from), Ok(ref_hybrid_days(year, month, day)));
        }
    }

    #[test]
    fn test_parse_time_rendered_value_returns_the_exact_nanoseconds(
        hour in 0_i64..=23, minute in 0_i64..=59, second in 0_i64..=59,
    ) {
        let text = format!("{hour:02}:{minute:02}:{second:02}");
        let seconds = hour * 3600 + minute * 60 + second;
        prop_assert_eq!(parse_time(&text), Ok(seconds * 1_000_000_000));
    }

    #[test]
    fn test_parse_datetime_rendered_value_returns_exact_nanoseconds_or_out_of_range(
        (year, month, day) in civil_strategy(),
        hour in 0_i64..=23, minute in 0_i64..=59, second in 0_i64..=59,
        fraction in prop::option::of(0_u32..10_000_000),
    ) {
        let suffix = fraction.map_or_else(String::new, |units| format!(".{units:07}"));
        let text = format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{suffix}"
        );
        let exact = exact_nanos(
            ref_days(year, month, day),
            hour * 3600 + minute * 60 + second,
            fraction.unwrap_or(0),
        );
        let expected = i64::try_from(exact).map_err(|_| OUT_OF_RANGE);
        prop_assert_eq!(parse_datetime(&text), expected);
    }
}
