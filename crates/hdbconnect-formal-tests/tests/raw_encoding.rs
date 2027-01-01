//! The raw-integer encodings of `hdbconnect-session` against the `hdbconnect` text rendering.
//!
//! The ported upstream renderer must show the intended proleptic Gregorian instant for what
//! `daydate_raw`, `seconddate_raw` and `longdate_raw` of its `temporal` module bind. A formula
//! that drifts from the contract fails here.

use hdbconnect_arrow::HanaDate;
use hdbconnect_arrow::formal::{parse_date, parse_time};
use hdbconnect_formal_tests::upstream_render::{
    render_daydate, render_longdate, render_seconddate,
};
use hdbconnect_session::temporal::{DayTicks, daydate_raw, longdate_raw, seconddate_raw};

const SECONDS_PER_DAY: i64 = 86_400;
const TICKS_PER_DAY: i64 = 864_000_000_000;
const TICKS_PER_SECOND: i64 = 10_000_000;

#[expect(
    clippy::expect_used,
    reason = "every day of this test is within the range of a HanaDate"
)]
const fn hana_date(days: i32) -> HanaDate {
    HanaDate::from_days(days).expect("the day is within the range of a HanaDate")
}

#[expect(
    clippy::expect_used,
    reason = "every tick count of this test is within one day"
)]
const fn day_ticks(ticks: i64) -> DayTicks {
    DayTicks::new(ticks).expect("the ticks are within one day")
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
    let (first, last) = (HanaDate::MIN.days(), HanaDate::MAX.days());
    let edges = [first, first + 1, -171_605, -1, 0, 19_721, last - 1, last];
    let days = edges.into_iter().chain((first..=last).step_by(997));
    for day in days {
        let label = render_daydate(daydate_raw(hana_date(day)));
        assert_eq!(
            parse_date(&label),
            Ok(day),
            "DAYDATE day {day}, label {label}"
        );
        for seconds in [0, 1, 43_200, SECONDS_PER_DAY - 1] {
            let expected = format!("{label}T{}", clock(seconds));
            let got = render_seconddate(seconddate_raw(
                hana_date(day),
                day_ticks(seconds * TICKS_PER_SECOND),
            ));
            assert_eq!(got, expected, "SECONDDATE day {day}, second {seconds}");
            let (date, time) = got.split_once('T').expect("a datetime has a T");
            assert_eq!(parse_date(date), Ok(day));
            assert!(parse_time(time).is_ok());
        }
        for ticks in [0, 1, 1_234_560, TICKS_PER_DAY - 1] {
            let seconds = ticks / TICKS_PER_SECOND;
            let expected = format!("{label}T{}.{:07}", clock(seconds), ticks % TICKS_PER_SECOND);
            assert_eq!(
                render_longdate(longdate_raw(hana_date(day), day_ticks(ticks))),
                expected,
                "LONGDATE day {day}, ticks {ticks}"
            );
        }
    }
}

#[test]
fn encoded_reference_values_match_the_contract() {
    let day = hana_date(19_721);
    assert_eq!(daydate_raw(day), 738_886);
    assert_eq!(seconddate_raw(day, DayTicks::MIDNIGHT), 63_839_664_001);
    assert_eq!(
        longdate_raw(day, day_ticks(1_234_560)),
        638_396_640_001_234_561
    );
    assert_eq!(render_daydate(547_560), "1500-02-20");
    assert_eq!(render_daydate(daydate_raw(HanaDate::MIN)), "0001-01-03");
}
