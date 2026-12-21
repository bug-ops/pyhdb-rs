import Hdb.Model.Bounded

/-!
# Civil dates and times of day

Mirror of `CivilDate`, `TimeOfDay` and `days_from_civil` in
`hdbconnect-arrow/src/kernels/temporal.rs`. Invalid values are unrepresentable: a day of 0, a
month above 12, February 30 or an hour of 24 cannot be built.
-/

namespace Hdb.Model

/-- Gregorian leap-year rule. -/
def isLeap (year : Nat) : Bool := year % 4 = 0 && (year % 100 != 0 || year % 400 = 0)

/-- Number of days of `month` (1 to 12) in `year`. -/
def monthLen (year month : Nat) : Nat :=
  match month with
  | 2 => if isLeap year then 29 else 28
  | 4 | 6 | 9 | 11 => 30
  | _ => 31

/-- A valid proleptic Gregorian date with a year in 1 to 9999. -/
structure CivilDate where
  /-- Year, 1 to 9999. -/
  year : Nat
  /-- Month, 1 to 12. -/
  month : Nat
  /-- Day of the month, 1 to the length of the month. -/
  day : Nat
  /-- The year is at least 1. -/
  year_pos : 1 ≤ year
  /-- The year is at most 9999. -/
  year_le : year ≤ 9999
  /-- The month is at least 1. -/
  month_pos : 1 ≤ month
  /-- The month is at most 12. -/
  month_le : month ≤ 12
  /-- The day is at least 1. -/
  day_pos : 1 ≤ day
  /-- The day does not exceed the length of the month. -/
  day_le : day ≤ monthLen year month

/-- The date, or `none` when it does not exist. -/
def CivilDate.ofNat? (year month day : Nat) : Option CivilDate :=
  if h : 1 ≤ year ∧ year ≤ 9999 ∧ 1 ≤ month ∧ month ≤ 12 ∧ 1 ≤ day ∧ day ≤ monthLen year month then
    some ⟨year, month, day, h.1, h.2.1, h.2.2.1, h.2.2.2.1, h.2.2.2.2.1, h.2.2.2.2.2⟩
  else none

/-- A valid time of day with whole seconds. -/
structure TimeOfDay where
  /-- Hour, 0 to 23. -/
  hour : Nat
  /-- Minute, 0 to 59. -/
  minute : Nat
  /-- Second, 0 to 59. -/
  second : Nat
  /-- The hour is at most 23. -/
  hour_le : hour ≤ 23
  /-- The minute is at most 59. -/
  minute_le : minute ≤ 59
  /-- The second is at most 59. -/
  second_le : second ≤ 59

/-- The time, or `none` when a field is out of range. -/
def TimeOfDay.ofNat? (hour minute second : Nat) : Option TimeOfDay :=
  if h : hour ≤ 23 ∧ minute ≤ 59 ∧ second ≤ 59 then some ⟨hour, minute, second, h.1, h.2.1, h.2.2⟩
  else none

/-- Seconds since midnight. -/
def TimeOfDay.seconds (t : TimeOfDay) : Int := (t.hour * 3600 + t.minute * 60 + t.second : Nat)

/-- Days from 1970-01-01 to `d` by Howard Hinnant's algorithm, as in Rust's `i32` code. Year,
month and day are at least 1 here, so every intermediate except the final result is a natural
number; each one is checked against the `i32` range in the order Rust evaluates it, and `none`
stands for an overflow, which the statements prove cannot happen. The last subtraction is formed
in `Int` because results before 1970 are negative. -/
def daysFromCivil (d : CivilDate) : Option Int :=
  let y := d.year + (if d.month ≤ 2 then 0 else 1) - 1
  let era := y / 400
  let yoe := y % 400
  let mp := if d.month > 2 then d.month - 3 else d.month + 9
  let doyRaw := (153 * mp + 2) / 5
  let doy := doyRaw + d.day - 1
  let doeA := yoe * 365
  let doeB := doeA + yoe / 4
  let doe := doeB - yoe / 100 + doy
  let eraDays := era * 146097
  if y < 2 ^ 31 ∧ era < 2 ^ 31 ∧ yoe < 2 ^ 31 ∧ mp < 2 ^ 31 ∧ 153 * mp < 2 ^ 31
      ∧ 153 * mp + 2 < 2 ^ 31 ∧ doyRaw + d.day < 2 ^ 31 ∧ doeA < 2 ^ 31 ∧ doeB < 2 ^ 31
      ∧ doe < 2 ^ 31 ∧ eraDays < 2 ^ 31 ∧ eraDays + doe < 2 ^ 31 then
    some ((eraDays + doe : Nat) - 719468 : Int)
  else none

/-- Julian leap-year rule, used by HANA's labels before 1582-10-15. -/
def isJulianLeap (year : Nat) : Bool := year % 4 = 0

/-- Number of days of `month` (1 to 12) in `year` of the Julian calendar. -/
def julianMonthLen (year month : Nat) : Nat :=
  match month with
  | 2 => if isJulianLeap year then 29 else 28
  | 4 | 6 | 9 | 11 => 30
  | _ => 31

/-- The label `(year, month, day)` is a Julian one: it is not after 1582-10-04, the last day before
the calendar change. -/
def isJulianLabel (year month day : Nat) : Bool :=
  year < 1582 || (year = 1582 && (month < 10 || (month = 10 && day ≤ 4)))

/-- The label lies in the ten days 1582-10-05 to 1582-10-14 that no day carries. -/
def isGapLabel (year month day : Nat) : Bool :=
  year = 1582 && month = 10 && 5 ≤ day && day ≤ 14

/-- Days from 1970-01-01 to the Julian date `(year, month, day)`, by the Julian-day-number formula.
Only called for a valid label before 1582-10-05, where every intermediate is below 10^7. -/
def daysFromJulian (year month day : Nat) : Int :=
  let a := (14 - month) / 12
  let yy := year + 4800 - a
  let mm := month + 12 * a - 3
  ((day + (153 * mm + 2) / 5 + 365 * yy + yy / 4 : Nat) : Int) - 32083 - 2440588

/-- The first day a date value can denote, 0001-01-01 of the proleptic Gregorian calendar. -/
def minDay : Int := -719162

/-- The last day a date value can denote, 9999-12-31. -/
def maxDay : Int := 2932896

end Hdb.Model
