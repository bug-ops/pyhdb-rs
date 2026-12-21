//! Holdout acceptance tests (#411, FR-009-008..010): same criteria as
//! `acceptance_kernels_temporal`, different cases. Move next to the visible tests (shares
//! `common/kernels_temporal.rs`).
#![cfg(feature = "test-utils")]

#[path = "common/kernels_temporal.rs"]
mod kernels_temporal;

use hdbconnect_arrow::formal::{
    CivilDate, TemporalError, days_from_civil, parse_date, parse_datetime, parse_time,
};
use kernels_temporal::{
    JULIAN_ONLY_LEAP_YEARS, civil_strategy, exact_nanos, month_len, ref_days, ref_hybrid_days,
    ref_julian_days,
};
use proptest::prelude::*;

const MALFORMED: TemporalError = TemporalError::Malformed;
const INVALID_DATE: TemporalError = TemporalError::InvalidDate;
const INVALID_TIME: TemporalError = TemporalError::InvalidTime;
const OUT_OF_RANGE: TemporalError = TemporalError::OutOfRange;

#[test]
fn test_parse_date_every_julian_only_leap_day_is_a_julian_label() {
    for year in JULIAN_ONLY_LEAP_YEARS {
        assert_eq!(
            parse_date(&format!("{year:04}-02-29")).map(i64::from),
            Ok(ref_julian_days(year, 2, 29)),
            "{year}"
        );
        assert!(parse_date(&format!("{year:04}-02-28")).is_ok(), "{year}");
        assert!(parse_date(&format!("{year:04}-03-01")).is_ok(), "{year}");
    }
}

#[test]
fn test_parse_datetime_every_julian_only_leap_day_is_invalid_date() {
    for year in JULIAN_ONLY_LEAP_YEARS {
        for suffix in ["T00:00:00", "T12:00:00.5000000"] {
            assert_eq!(
                parse_datetime(&format!("{year:04}-02-29{suffix}")),
                Err(INVALID_DATE),
                "{year}{suffix}"
            );
        }
    }
}

#[test]
fn test_parse_time_hour_24_is_rejected_in_every_form() {
    assert_eq!(parse_time("24:00:00"), Err(INVALID_TIME));
    assert_eq!(parse_time("24:59:59"), Err(INVALID_TIME));
    assert_eq!(parse_datetime("1970-01-01T24:00:00"), Err(INVALID_TIME));
    assert_eq!(
        parse_datetime("1970-01-01T24:00:00.0000000"),
        Err(INVALID_TIME)
    );
}

#[test]
fn test_parse_datetime_multibyte_character_at_any_position_is_malformed_without_panic() {
    let valid = "1970-01-01T00:00:00.1234567";
    for (index, original) in valid.char_indices() {
        for replacement in ['é', '日', '\u{1F600}'] {
            let mut mutated = String::from(valid);
            mutated.replace_range(index..index + original.len_utf8(), &replacement.to_string());
            assert_eq!(parse_datetime(&mutated), Err(MALFORMED), "{mutated:?}");
        }
    }
}

#[test]
fn test_parse_date_and_time_multibyte_character_at_any_position_is_malformed_without_panic() {
    for (valid, parse) in [
        (
            "1970-01-01",
            parse_date_as_i64 as fn(&str) -> Result<i64, TemporalError>,
        ),
        ("12:34:56", parse_time),
    ] {
        for (index, original) in valid.char_indices() {
            let mut mutated = String::from(valid);
            mutated.replace_range(index..index + original.len_utf8(), "é");
            assert_eq!(parse(&mutated), Err(MALFORMED), "{mutated:?}");
        }
    }
}

fn parse_date_as_i64(text: &str) -> Result<i64, TemporalError> {
    parse_date(text).map(i64::from)
}

#[test]
fn test_parse_date_every_gregorian_label_matches_the_running_day_count() {
    let mut expected = -141_427_i32;
    for year in 1582_u16..=9999 {
        for month in 1_u8..=12 {
            for day in 1..=month_len(year, month) {
                if (year, month, day) < (1582, 10, 15) {
                    continue;
                }
                let text = format!("{year:04}-{month:02}-{day:02}");
                assert_eq!(parse_date(&text), Ok(expected), "{text}");
                assert_eq!(
                    CivilDate::new(year, month, day).map(days_from_civil),
                    Some(expected),
                    "{text}"
                );
                expected += 1;
            }
        }
    }
    assert_eq!(expected, 2_932_897);
}

#[test]
fn test_parse_date_every_julian_label_matches_the_running_day_count_and_saturates() {
    let mut running = -719_164_i32;
    for year in 1_u16..=1582 {
        for month in 1_u8..=12 {
            let length = match month {
                2 if year.is_multiple_of(4) => 29,
                _ => month_len(1, month),
            };
            for day in 1..=length {
                if (year, month, day) > (1582, 10, 4) {
                    continue;
                }
                let text = format!("{year:04}-{month:02}-{day:02}");
                assert_eq!(parse_date(&text), Ok(running.max(-719_162)), "{text}");
                assert_eq!(
                    i64::from(running.max(-719_162)),
                    ref_hybrid_days(year, month, day)
                );
                running += 1;
            }
        }
    }
    assert_eq!(running, -141_427);
}

proptest! {
    #[test]
    fn test_parse_datetime_single_character_corruption_is_malformed(
        (year, month, day) in civil_strategy(),
        long_form in any::<bool>(),
        position in 0_usize..27,
        replacement in prop::sample::select(vec!['+', '-', ' ', 'a', '/', ':', '.', 'T', 'é']),
    ) {
        let mut text = format!("{year:04}-{month:02}-{day:02}T01:02:03");
        if long_form {
            text.push_str(".1234567");
        }
        let chars: Vec<char> = text.chars().collect();
        prop_assume!(position < chars.len());
        prop_assume!(chars[position] != replacement);
        let is_digit_slot = chars[position].is_ascii_digit();
        let breaks_shape = if is_digit_slot {
            !replacement.is_ascii_digit()
        } else {
            true
        };
        prop_assume!(breaks_shape);
        let mutated: String = chars
            .iter()
            .enumerate()
            .map(|(index, &c)| if index == position { replacement } else { c })
            .collect();
        prop_assert_eq!(parse_datetime(&mutated), Err(MALFORMED), "{:?}", mutated);
    }

    #[test]
    fn test_parse_datetime_truncation_or_extension_is_malformed(
        (year, month, day) in civil_strategy(),
        cut in 0_usize..19,
        extra in prop::sample::select(vec!["0", "00", "Z", ".", " ", ".12345678"]),
    ) {
        let text = format!("{year:04}-{month:02}-{day:02}T01:02:03");
        prop_assert_eq!(parse_datetime(&text[..cut]), Err(MALFORMED));
        prop_assert_eq!(parse_datetime(&format!("{text}{extra}")), Err(MALFORMED));
    }

    #[test]
    fn test_parse_datetime_matches_exact_i64_range_rule_near_the_nanosecond_limits(
        year in 1677_u16..=2262,
        month in 1_u8..=12,
        day_pick in 0_u8..31,
        second_of_day in 0_i64..86_400,
        fraction in 0_u32..10_000_000,
    ) {
        let day = 1 + day_pick % month_len(year, month);
        let hour = second_of_day / 3600;
        let minute = second_of_day % 3600 / 60;
        let second = second_of_day % 60;
        let text = format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fraction:07}"
        );
        let exact = exact_nanos(ref_days(year, month, day), second_of_day, fraction);
        prop_assert_eq!(
            parse_datetime(&text),
            i64::try_from(exact).map_err(|_| OUT_OF_RANGE)
        );
    }
}
