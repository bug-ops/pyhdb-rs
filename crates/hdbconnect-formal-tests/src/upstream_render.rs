//! Port of the temporal text rendering of `hdbconnect_impl` 0.33.0.
//!
//! The conversion kernels parse the text that `hdbconnect` prints for `DAYDATE`,
//! `SECONDTIME`, `SECONDDATE` and `LONGDATE` raw values. The raw-value constructors of
//! `hdbconnect` are `pub(crate)`, so this module reproduces the rendering to generate
//! realistic inputs, including the quirks the strict grammar must reject: the 12 Julian-only
//! `YYYY-02-29` labels and the hour `24` that SECONDTIME raw 86401 renders.
//!
//! Source: `hdbconnect_impl` 0.33.0, `src/types_impl/daydate.rs:43-75`,
//! `secondtime.rs:46-55`, `seconddate.rs:52-90` and `longdate.rs:50-90`,
//! <https://github.com/emabee/rust-hdbconnect>.
//!
//! Copyright (c) 2025 emabee
//!
//! Upstream is licensed `MIT OR Apache-2.0`, the same grant as this repository; see
//! `LICENSE-MIT` and `LICENSE-APACHE` at the repository root.
//!
//! Modified: extracted into free functions over raw values, the four calendar copies
//! merged into one `i64` implementation, and clippy expectations added; the arithmetic
//! is unchanged.

const ZEITENWENDE: i64 = 1_721_424;
const JGREG: i64 = 2_299_161;

const SECONDS_PER_MINUTE: i64 = 60;
const SECONDS_PER_HOUR: i64 = 3_600;
const SECONDS_PER_DAY: i64 = 86_400;
const FRACTIONS_PER_SECOND: i64 = 10_000_000;

/// Largest raw `DAYDATE` value that is not the NULL marker (`3_652_062`).
pub const DAYDATE_RAW_MAX: i32 = 3_652_061;
/// Largest raw `SECONDTIME` value that is not the NULL marker (`86_402`).
pub const SECONDTIME_RAW_MAX: u32 = 86_401;
/// Largest raw `SECONDDATE` value that is not the NULL marker (`315_538_070_401`).
pub const SECONDDATE_RAW_MAX: i64 = 315_538_070_400;
/// Largest raw `LONGDATE` value that is not the NULL marker (`3_155_380_704_000_000_001`).
pub const LONGDATE_RAW_MAX: i64 = 3_155_380_704_000_000_000;

/// Year, month and day of a day number counted from 0001-01-01, in the calendar of
/// `hdbconnect`: Julian before 1582-10-15, Gregorian from then on.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::suboptimal_flops,
    reason = "verbatim port of upstream float calendar arithmetic"
)]
fn year_month_day(datevalue: i64) -> (i32, u32, u32) {
    let julian = datevalue + ZEITENWENDE;
    let ja = if julian >= JGREG {
        let jalpha = (((julian - 1_867_216) as f64 - 0.25_f64) / 36_524.25_f64) as i64;
        julian + 1 + jalpha - ((0.25_f64 * jalpha as f64) as i64)
    } else {
        julian
    };

    let jb = ja + 1524;
    let jc = (6680_f64 + ((jb - 2_439_870) as f64 - 122.1_f64) / 365.25_f64) as i64;
    let jd = ((365 * jc) as f64 + (0.25_f64 * jc as f64)) as i64;
    let je = ((jb - jd) as f64 / 30.6001) as i64;

    let day = (jb - jd - ((30.6001 * je as f64) as i64)) as u32;
    let mut month = je as u32 - 1;
    let mut year = jc as i32 - 4715;

    if month > 12 {
        month -= 12;
    }
    if month > 2 {
        year -= 1;
    }
    if year <= 0 {
        year -= 1;
    }
    (year, month, day)
}

/// Raw `0` is the empty value and renders like raw `1`.
const fn zero_based(raw: i64) -> i64 {
    match raw {
        0 => 0,
        value => value - 1,
    }
}

fn render_date_part(datevalue: i64) -> String {
    let (year, month, day) = year_month_day(datevalue);
    format!("{year:04}-{month:02}-{day:02}")
}

fn render_time_part(second_of_day: i64) -> String {
    let hour = second_of_day / SECONDS_PER_HOUR;
    let minute = second_of_day % SECONDS_PER_HOUR / SECONDS_PER_MINUTE;
    let second = second_of_day % SECONDS_PER_MINUTE;
    format!("{hour:02}:{minute:02}:{second:02}")
}

/// Text of a `DAYDATE` raw value, `YYYY-MM-DD`.
#[must_use]
pub fn render_daydate(raw: i32) -> String {
    render_date_part(zero_based(i64::from(raw)))
}

/// Text of a `SECONDTIME` raw value, `HH:MM:SS`; raw 86401 renders hour 24.
#[must_use]
pub fn render_secondtime(raw: u32) -> String {
    render_time_part(zero_based(i64::from(raw)))
}

/// Date and time text of a zero-based second count since 0001-01-01T00:00:00.
fn render_second_count(value: i64) -> String {
    format!(
        "{}T{}",
        render_date_part(value.div_euclid(SECONDS_PER_DAY)),
        render_time_part(value.rem_euclid(SECONDS_PER_DAY))
    )
}

/// Text of a `SECONDDATE` raw value, `YYYY-MM-DDTHH:MM:SS`.
#[must_use]
pub fn render_seconddate(raw: i64) -> String {
    render_second_count(zero_based(raw))
}

/// Text of a `LONGDATE` raw value, `YYYY-MM-DDTHH:MM:SS.FFFFFFF`.
#[must_use]
pub fn render_longdate(raw: i64) -> String {
    let value = zero_based(raw);
    let fraction = value.rem_euclid(FRACTIONS_PER_SECOND);
    format!(
        "{}.{fraction:07}",
        render_second_count(value.div_euclid(FRACTIONS_PER_SECOND))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_known_values_render_like_upstream() {
        assert_eq!(render_daydate(0), "0001-01-01");
        assert_eq!(render_daydate(1), "0001-01-01");
        assert_eq!(render_daydate(719_165), "1970-01-01");
        assert_eq!(render_daydate(DAYDATE_RAW_MAX), "9999-12-31");
        assert_eq!(render_secondtime(0), "00:00:00");
        assert_eq!(render_secondtime(1), "00:00:00");
        assert_eq!(render_secondtime(86_400), "23:59:59");
        assert_eq!(render_secondtime(SECONDTIME_RAW_MAX), "24:00:00");
        assert_eq!(render_seconddate(1), "0001-01-01T00:00:00");
        assert_eq!(render_seconddate(SECONDDATE_RAW_MAX), "9999-12-31T23:59:59");
        assert_eq!(render_longdate(0), "0001-01-01T00:00:00.0000000");
        assert_eq!(
            render_longdate(LONGDATE_RAW_MAX),
            "9999-12-31T23:59:59.9999999"
        );
    }

    #[test]
    fn test_the_twelve_julian_only_labels_exist() {
        let gregorian_leap = |year: u32| {
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
        };
        let labels: Vec<String> = (1..=DAYDATE_RAW_MAX)
            .map(render_daydate)
            .filter(|text| text.ends_with("-02-29"))
            .filter(|text| {
                text.get(..4)
                    .and_then(|year| year.parse::<u32>().ok())
                    .is_some_and(|year| !gregorian_leap(year))
            })
            .collect();
        assert_eq!(labels.len(), 12, "{labels:?}");
    }
}
