//! The raw-integer encodings of `hdbconnect-py` against the `hdbconnect` text rendering.
//!
//! `hdbconnect-py` cannot be linked here, so this test restates the encoder formulas of
//! `types/temporal.rs` (`daydate_raw`, `seconddate_raw`, `longdate_raw`) and requires that the
//! ported upstream renderer shows the intended proleptic Gregorian instant for them. A formula
//! that drifts from the contract fails here; the crate's own unit tests pin the encoder to the
//! same constants.

use hdbconnect_arrow::formal::{parse_date, parse_time};
use hdbconnect_formal_tests::upstream_render::{
    render_daydate, render_longdate, render_seconddate,
};

const SECONDS_PER_DAY: i64 = 86_400;
const TICKS_PER_DAY: i64 = 864_000_000_000;
const TICKS_PER_SECOND: i64 = 10_000_000;
/// First and last day count the encoders accept: 0001-01-01 and 9999-12-31.
const DAYS: (i32, i32) = (-719_162, 2_932_896);

const fn daydate_raw(days: i32) -> i32 {
    days + 719_165
}

fn seconddate_raw(days: i32, seconds: i64) -> i64 {
    (i64::from(days) + 719_164) * SECONDS_PER_DAY + seconds + 1
}

fn longdate_raw(days: i32, ticks: i64) -> i64 {
    (i64::from(days) + 719_164) * TICKS_PER_DAY + ticks + 1
}

fn clock(seconds: i64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

#[test]
fn encoded_values_render_as_the_intended_instant() {
    let edges = [
        DAYS.0,
        DAYS.0 + 1,
        -171_605,
        -1,
        0,
        19_721,
        DAYS.1 - 1,
        DAYS.1,
    ];
    let days = edges.into_iter().chain((DAYS.0..=DAYS.1).step_by(997));
    for day in days {
        let label = render_daydate(daydate_raw(day));
        assert_eq!(
            parse_date(&label),
            Ok(day),
            "DAYDATE day {day}, label {label}"
        );
        for seconds in [0, 1, 43_200, SECONDS_PER_DAY - 1] {
            let expected = format!("{label}T{}", clock(seconds));
            let got = render_seconddate(seconddate_raw(day, seconds));
            assert_eq!(got, expected, "SECONDDATE day {day}, second {seconds}");
            let (date, time) = got.split_once('T').expect("a datetime has a T");
            assert_eq!(parse_date(date), Ok(day));
            assert!(parse_time(time).is_ok());
        }
        for ticks in [0, 1, 1_234_560, TICKS_PER_DAY - 1] {
            let seconds = ticks / TICKS_PER_SECOND;
            let expected = format!("{label}T{}.{:07}", clock(seconds), ticks % TICKS_PER_SECOND);
            assert_eq!(
                render_longdate(longdate_raw(day, ticks)),
                expected,
                "LONGDATE day {day}, ticks {ticks}"
            );
        }
    }
}

#[test]
fn encoded_reference_values_match_the_contract() {
    assert_eq!(daydate_raw(19_721), 738_886);
    assert_eq!(seconddate_raw(19_721, 0), 63_839_664_001);
    assert_eq!(longdate_raw(19_721, 1_234_560), 638_396_640_001_234_561);
    assert_eq!(render_daydate(547_560), "1500-02-20");
    assert_eq!(render_daydate(daydate_raw(-719_162)), "0001-01-03");
}
