//! Shared helpers of the temporal kernel acceptance tests: a naive proleptic-Gregorian reference
//! and edge-biased date strategies.

use proptest::prelude::*;

/// Centurial years in 100..=1500 that are Julian leap years but not Gregorian ones, so their
/// `YYYY-02-29` label exists only in hdbconnect's pre-1582 Julian rendering (A1, A2).
pub const JULIAN_ONLY_LEAP_YEARS: [u16; 12] = [
    100, 200, 300, 500, 600, 700, 900, 1000, 1100, 1300, 1400, 1500,
];

/// Days since 1970-01-01 of a Julian calendar label, counted on the proleptic Gregorian
/// calendar, by naive summation; Julian 0001-01-01 is day -719 164.
pub fn ref_julian_days(year: u16, month: u8, day: u8) -> i64 {
    let julian_len = |y: u16, m: u8| match m {
        2 if y.is_multiple_of(4) => 29,
        _ => i64::from(month_len(1, m)),
    };
    let mut days = 0_i64;
    for y in 1..year {
        days += if y.is_multiple_of(4) { 366 } else { 365 };
    }
    for m in 1..month {
        days += julian_len(year, m);
    }
    days + i64::from(day) - 1 - 719_164
}

/// Expected `parse_date` days of a valid label: Julian before 1582-10-15, Gregorian from it,
/// never below 0001-01-01.
pub fn ref_hybrid_days(year: u16, month: u8, day: u8) -> i64 {
    if (year, month, day) >= (1582, 10, 15) {
        ref_days(year, month, day)
    } else {
        ref_julian_days(year, month, day).max(-719_162)
    }
}

/// Nanoseconds per day.
pub const NANOS_PER_DAY: i128 = 86_400_000_000_000;

pub const fn is_leap(year: u16) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

pub const fn month_len(year: u16, month: u8) -> u8 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 by naive summation of year and month lengths.
pub fn ref_days(year: u16, month: u8, day: u8) -> i64 {
    let mut days = 0_i64;
    for y in 1..year {
        days += if is_leap(y) { 366 } else { 365 };
    }
    for m in 1..month {
        days += i64::from(month_len(year, m));
    }
    days + i64::from(day) - 1 - 719_162
}

/// Exact nanoseconds of a date and wall-clock time; the fraction counts 100 ns units.
pub fn exact_nanos(days: i64, seconds: i64, fraction_100ns: u32) -> i128 {
    i128::from(days) * NANOS_PER_DAY
        + i128::from(seconds) * 1_000_000_000
        + i128::from(fraction_100ns) * 100
}

/// Valid Gregorian `(year, month, day)` triples with years biased toward calendar and i64-ns edges.
pub fn civil_strategy() -> impl Strategy<Value = (u16, u8, u8)> {
    let years = [
        1_u16, 2, 4, 100, 400, 1500, 1582, 1583, 1600, 1677, 1678, 1900, 1969, 1970, 2000, 2024,
        2100, 2261, 2262, 2263, 9998, 9999,
    ];
    let year = prop_oneof![
        2 => proptest::sample::select(years.to_vec()),
        3 => 1_u16..=9999,
    ];
    (year, 1_u8..=12)
        .prop_flat_map(|(year, month)| (Just(year), Just(month), 1..=month_len(year, month)))
}
