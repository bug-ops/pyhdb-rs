//! Offline check of `HanaDate::from_datetime_label` against the ported `hdbconnect` decode.
//!
//! For a raw `SECONDDATE` or `LONGDATE` the label that `hdbconnect` renders must read back as
//! the day and time of day that the raw count denotes; days before 0001-01-01 saturate.

use std::time::Duration;

use hdbconnect_arrow::HanaDate;
use hdbconnect_formal_tests::upstream_render::{
    LONGDATE_RAW_MAX, SECONDDATE_RAW_MAX, render_longdate, render_seconddate,
};
use proptest::prelude::*;

const SECONDS_PER_DAY: i64 = 86_400;
const TICKS_PER_DAY: i64 = 864_000_000_000;
/// Offset between the day index counted from Julian 0001-01-01 and days since 1970.
const INDEX_OFFSET: i64 = 719_164;
const FIRST_DAY: i64 = -719_162;

/// Day and time of day of a raw count; raw 0 is the empty value and reads like raw 1.
fn expected(raw: i64, per_day: i64, nanos_per_unit: u64) -> (i32, Duration) {
    let count = if raw == 0 { 0 } else { raw - 1 };
    let (index, rest) = (count.div_euclid(per_day), count.rem_euclid(per_day));
    let days = i32::try_from((index - INDEX_OFFSET).max(FIRST_DAY))
        .unwrap_or_else(|_| panic!("a day in range"));
    let nanos =
        u64::try_from(rest).unwrap_or_else(|_| panic!("a positive remainder")) * nanos_per_unit;
    (days, Duration::from_nanos(nanos))
}

fn read(label: &str) -> (i32, Duration) {
    let (date, time) =
        HanaDate::from_datetime_label(label).unwrap_or_else(|error| panic!("{label}: {error}"));
    (date.days(), time)
}

fn raw_edges(max: i64, per_day: i64) -> Vec<i64> {
    let day_starts = [0, 1, 2, 3, 4, per_day, per_day + 1, per_day + 2];
    day_starts
        .into_iter()
        .chain([
            max,
            max - 1,
            max - per_day,
            719_165 * per_day,
            719_164 * per_day + 1,
        ])
        .collect()
}

#[test]
fn from_datetime_label_reads_the_edge_raws() {
    for raw in raw_edges(SECONDDATE_RAW_MAX, SECONDS_PER_DAY) {
        assert_eq!(
            read(&render_seconddate(raw)),
            expected(raw, SECONDS_PER_DAY, 1_000_000_000),
            "SECONDDATE {raw}"
        );
    }
    for raw in raw_edges(LONGDATE_RAW_MAX, TICKS_PER_DAY) {
        assert_eq!(
            read(&render_longdate(raw)),
            expected(raw, TICKS_PER_DAY, 100),
            "LONGDATE {raw}"
        );
    }
}

proptest! {
    #[test]
    fn from_datetime_label_reads_every_seconddate(raw in 0..=SECONDDATE_RAW_MAX) {
        prop_assert_eq!(
            read(&render_seconddate(raw)),
            expected(raw, SECONDS_PER_DAY, 1_000_000_000)
        );
    }

    #[test]
    fn from_datetime_label_reads_every_longdate(raw in 0..=LONGDATE_RAW_MAX) {
        prop_assert_eq!(read(&render_longdate(raw)), expected(raw, TICKS_PER_DAY, 100));
    }
}
