//! Date and time parameter values, and the raw integers HANA stores for them.
//!
//! A day is a [`HanaDate`], which counts days and carries no calendar label, so the label
//! HANA prints for a day before 1582-10-15 never enters a binding. `DAYDATE`, `SECONDDATE` and
//! `LONGDATE` parameters are bound as the integers the driver reads back
//! (`index = days since 1970-01-01 + 719_164`, where index 0 is HANA's 0001-01-01):
//!
//! - `DAYDATE`: `index + 1`
//! - `SECONDDATE`: `index * 86_400 + second of day + 1`
//! - `LONGDATE`: `index * 864_000_000_000 + 100 ns tick of day + 1`
//!
//! The date 0001-01-01 is the first day of the proleptic Gregorian calendar and binds
//! the `DAYDATE` raw value 3, which HANA shows as `0001-01-03` on its Julian calendar.

use arrow_array::temporal_conversions::date32_to_datetime;
use hdbconnect_arrow::HanaDate;

use super::refusal::BindRefusal;

/// Days from 0001-01-01 of the proleptic Gregorian calendar to 1970-01-01, plus the one that
/// HANA adds so that raw 0 can stand for the empty date.
const DAYDATE_RAW_OF_EPOCH: i32 = 719_165;
/// `datetime.date.toordinal()` of 1970-01-01.
pub const ORDINAL_OF_EPOCH: i32 = 719_163;

const SECONDS_PER_DAY: i64 = 86_400;
/// Nanoseconds in a tick of 100 ns.
pub const NANOS_PER_TICK: u32 = 100;
const TICKS_PER_SECOND: i64 = 10_000_000;
const TICKS_PER_MICROSECOND: i64 = 10;
const TICKS_PER_DAY: i64 = SECONDS_PER_DAY * TICKS_PER_SECOND;

/// Time of day in ticks of 100 ns, the resolution of `LONGDATE`; always within one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayTicks(i64);

impl DayTicks {
    /// The start of a day.
    pub const MIDNIGHT: Self = Self(0);

    /// `None` unless `ticks` is within one day.
    pub const fn new(ticks: i64) -> Option<Self> {
        if ticks < 0 || ticks >= TICKS_PER_DAY {
            return None;
        }
        Some(Self(ticks))
    }

    /// A wall clock time; `None` for a field outside its range.
    pub const fn from_clock(hour: u32, minute: u32, second: u32, microsecond: u32) -> Option<Self> {
        if hour >= 24 || minute >= 60 || second >= 60 || microsecond >= 1_000_000 {
            return None;
        }
        let seconds = (hour as i64 * 60 + minute as i64) * 60 + second as i64;
        Some(Self(
            seconds * TICKS_PER_SECOND + microsecond as i64 * TICKS_PER_MICROSECOND,
        ))
    }

    /// Ticks since midnight.
    pub const fn ticks(self) -> i64 {
        self.0
    }

    /// Whether the time has no fraction of a second.
    pub(crate) const fn is_whole_second(self) -> bool {
        self.0 % TICKS_PER_SECOND == 0
    }

    const fn whole_seconds(self) -> i64 {
        self.0 / TICKS_PER_SECOND
    }

    /// Hour, minute, second and microsecond; the last tick digit is cut off.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the ticks are within one day, so every field is small and not negative"
    )]
    pub const fn clock(self) -> (u32, u32, u32, u32) {
        let seconds = self.whole_seconds();
        let microsecond = (self.0 % TICKS_PER_SECOND) / TICKS_PER_MICROSECOND;
        (
            (seconds / 3_600) as u32,
            (seconds % 3_600 / 60) as u32,
            (seconds % 60) as u32,
            microsecond as u32,
        )
    }
}

/// Year, month and day of the proleptic Gregorian calendar.
///
/// Hinnant's `civil_from_days`, <https://howardhinnant.github.io/date_algorithms.html>: it
/// counts in eras of 400 years from 0000-03-01, so that the leap day ends each year.
pub const fn civil_date(date: HanaDate) -> (u32, u32, u32) {
    // A `HanaDate` is not before 0001-01-01, so the shifted count is not negative.
    let shifted = (date.days() + 719_468).cast_unsigned();
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_month + 2) / 5 + 1;
    let month = if march_month < 10 {
        march_month + 3
    } else {
        march_month - 9
    };
    let year = year_of_era + era * 400 + (month <= 2) as u32;
    (year, month, day)
}

/// HANA's `DAYDATE` raw value of a day, in `3..=3_652_061`.
pub const fn daydate_raw(date: HanaDate) -> i32 {
    date.days() + DAYDATE_RAW_OF_EPOCH
}

const fn day_index(date: HanaDate) -> i64 {
    date.days() as i64 + DAYDATE_RAW_OF_EPOCH as i64 - 1
}

/// HANA's `SECONDTIME` raw value, in `1..=86_400`; the sub-second part is cut off.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the seconds of a day are below 86_400"
)]
pub const fn secondtime_raw(time: DayTicks) -> i32 {
    time.whole_seconds() as i32 + 1
}

/// HANA's `SECONDDATE` raw value; the sub-second part of `time` is cut off.
pub const fn seconddate_raw(date: HanaDate, time: DayTicks) -> i64 {
    day_index(date) * SECONDS_PER_DAY + time.whole_seconds() + 1
}

/// HANA's `LONGDATE` raw value.
pub const fn longdate_raw(date: HanaDate, time: DayTicks) -> i64 {
    day_index(date) * TICKS_PER_DAY + time.ticks() + 1
}

/// `YYYY-MM-DD` of the proleptic Gregorian calendar, for character parameters.
pub fn iso_date(date: HanaDate) -> Result<String, BindRefusal> {
    date32_to_datetime(date.days())
        .map(|datetime| datetime.date().to_string())
        .ok_or(BindRefusal::DateOutOfRange)
}

/// `YYYY-MM-DDTHH:MM:SS[.FFFFFF[F]]` of the proleptic Gregorian calendar.
///
/// The fraction is left out when zero and has six digits unless the value is finer than a
/// microsecond, which is the ISO 8601 form host languages print themselves.
pub fn iso_datetime(date: HanaDate, time: DayTicks) -> Result<String, BindRefusal> {
    let (hour, minute, second, microsecond) = time.clock();
    let fraction = time.ticks() % TICKS_PER_SECOND;
    let mut text = format!("{}T{hour:02}:{minute:02}:{second:02}", iso_date(date)?);
    if fraction % TICKS_PER_MICROSECOND != 0 {
        text = format!("{text}.{fraction:07}");
    } else if fraction != 0 {
        text = format!("{text}.{microsecond:06}");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(days: i32) -> HanaDate {
        HanaDate::from_days(days).unwrap()
    }

    /// The day of a proleptic Gregorian label, counted without the code under test.
    fn gregorian(label: &str) -> HanaDate {
        let parts: Vec<i32> = label.split('-').map(|part| part.parse().unwrap()).collect();
        let (year, month, day) = (parts[0], parts[1], parts[2]);
        let before_year = |y: i32| (y - 1) * 365 + (y - 1) / 4 - (y - 1) / 100 + (y - 1) / 400;
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let lengths = [
            31,
            if leap { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        let before_month: i32 = lengths[..usize::try_from(month - 1).unwrap()].iter().sum();
        self::day(before_year(year) + before_month + day - 1 - 719_162)
    }

    #[test]
    fn civil_dates_follow_each_other_over_the_whole_range() {
        let mut expected = (1, 1, 1);
        for days in HanaDate::MIN.days()..=HanaDate::MAX.days() {
            assert_eq!(civil_date(day(days)), expected, "{days}");
            let (year, month, of_month) = expected;
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let length = match month {
                2 => 28 + u32::from(leap),
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            expected = match (month, of_month) {
                (12, 31) => (year + 1, 1, 1),
                _ if of_month == length => (year, month + 1, 1),
                _ => (year, month, of_month + 1),
            };
        }
        assert_eq!(expected, (10_000, 1, 1));
    }

    #[test]
    fn daydate_raw_values_follow_the_driver_decoding() {
        assert_eq!(daydate_raw(gregorian("2023-12-30")), 738_886);
        assert_eq!(daydate_raw(gregorian("1500-03-01")), 547_560);
        assert_eq!(daydate_raw(HanaDate::MIN), 3);
        assert_eq!(daydate_raw(HanaDate::MAX), 3_652_061);
    }

    #[test]
    fn longdate_and_seconddate_raw_values_follow_the_driver_decoding() {
        let date = gregorian("2023-12-30");
        let time = DayTicks::from_clock(0, 0, 0, 123_456).unwrap();
        assert_eq!(longdate_raw(date, time), 638_396_640_001_234_561);
        assert_eq!(seconddate_raw(date, time), 738_885 * 86_400 + 1);
        assert_eq!(
            seconddate_raw(HanaDate::MIN, DayTicks::MIDNIGHT),
            2 * 86_400 + 1
        );
        assert_eq!(
            longdate_raw(HanaDate::MAX, DayTicks::new(TICKS_PER_DAY - 1).unwrap()),
            3_652_060 * TICKS_PER_DAY + TICKS_PER_DAY
        );
    }

    #[test]
    fn secondtime_raw_counts_whole_seconds_from_one() {
        let raw = |h, m, s, us| secondtime_raw(DayTicks::from_clock(h, m, s, us).unwrap());
        assert_eq!(raw(0, 0, 0, 999_999), 1);
        assert_eq!(raw(1, 2, 3, 0), 3_723 + 1);
        assert_eq!(raw(23, 59, 59, 0), 86_400);
    }

    #[test]
    fn day_ticks_stay_within_one_day() {
        assert!(DayTicks::new(-1).is_none());
        assert!(DayTicks::new(TICKS_PER_DAY).is_none());
        assert!(DayTicks::from_clock(24, 0, 0, 0).is_none());
        assert_eq!(
            DayTicks::from_clock(23, 59, 59, 999_999).map(DayTicks::clock),
            Some((23, 59, 59, 999_999))
        );
    }

    #[test]
    fn character_parameters_take_the_proleptic_iso_text() {
        assert_eq!(iso_date(HanaDate::MIN).as_deref(), Ok("0001-01-01"));
        assert_eq!(iso_date(HanaDate::MAX).as_deref(), Ok("9999-12-31"));
        assert_eq!(
            iso_date(gregorian("1500-03-01")).as_deref(),
            Ok("1500-03-01")
        );
        let time = DayTicks::from_clock(1, 2, 3, 400_000).unwrap();
        assert_eq!(
            iso_datetime(gregorian("2023-12-30"), time).as_deref(),
            Ok("2023-12-30T01:02:03.400000")
        );
        let finer = DayTicks::new(37_230_000_001).unwrap();
        assert_eq!(
            iso_datetime(gregorian("2023-12-30"), finer).as_deref(),
            Ok("2023-12-30T01:02:03.0000001")
        );
        assert_eq!(
            iso_datetime(gregorian("2023-12-30"), DayTicks::MIDNIGHT).as_deref(),
            Ok("2023-12-30T00:00:00")
        );
    }
}
