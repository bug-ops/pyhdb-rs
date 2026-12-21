import Hdb.Model.Temporal
import Hdb.Spec.Decimal

/-!
# Temporal kernel statements (FR-009-008 to FR-009-010)

References are independent of the model: `refDays` sums year and month lengths one by one, and
the `renderIso*` functions write the ISO text of a valid value digit by digit.

The `renderIso*` functions are the ISO rendering, not hdbconnect's `Display`. Display (hdbconnect
0.33, spec assumptions A1 to A3) is the hybrid-calendar label of a day for dates (Julian up to
1582-10-04, Gregorian from 1582-10-15) and equals the ISO render for every timestamp and time,
except `SECONDTIME` raw 86401 (`24:00:00`, A3). Dates are read on the hybrid calendar:
`parseDate` returns the proleptic Gregorian day of the labelled day, so the date statements are
about labels (`IsHybridLabel`, `renderLabel`) and the Gregorian-era ISO round trip; the datetime
statements stay proleptic Gregorian. The `civilFromDays` inverse gives the pre-1582 coverage
against the model `parseDate` itself. Proofs live in `Hdb.Proofs`; this file is hashed and
approved, proofs are not.
-/

namespace Hdb.Spec
open Hdb.Model

/-- Number of days of `year`, 365 or 366. -/
def yearLen (year : Nat) : Nat := if isLeap year then 366 else 365

/-- Days in the years `1` to `n`, summed one year at a time. -/
def daysThroughYear : Nat → Nat
  | 0 => 0
  | n + 1 => daysThroughYear n + yearLen (n + 1)

/-- Days in the months `1` to `n` of `year`, summed one month at a time. -/
def daysThroughMonth (year : Nat) : Nat → Nat
  | 0 => 0
  | n + 1 => daysThroughMonth year n + monthLen year (n + 1)

/-- Days from 1970-01-01 to `d`: whole years before, whole months before, then the day, minus the
719162 days from 0001-01-01 to 1970-01-01. Naive summation, independent of the Hinnant formula. -/
def refDays (d : CivilDate) : Int :=
  (daysThroughYear (d.year - 1) : Int) + daysThroughMonth d.year (d.month - 1) + d.day - 1 - 719162

/-- 0001-01-01, the first valid date. -/
def firstDate : CivilDate := ⟨1, 1, 1, by decide, by decide, by decide, by decide, by decide, by decide⟩

/-- 9999-12-31, the last valid date. -/
def lastDate : CivilDate :=
  ⟨9999, 12, 31, by decide, by decide, by decide, by decide, by decide, by decide⟩

/-- Nanoseconds since the epoch of the wall-clock time `t` on date `d` plus `fraction100` units of
100 ns, without any width limit. -/
def exactNs (d : CivilDate) (t : TimeOfDay) (fraction100 : Nat) : Int :=
  refDays d * 86400 * 1000000000 + t.seconds * 1000000000 + (fraction100 * 100 : Nat)

/-- The decimal digit `n % 10` as a character. -/
def digitChar (n : Nat) : Char := Char.ofNat (48 + n % 10)

/-- The `width` low decimal digits of `n`, zero-padded. -/
def padDigits : Nat → Nat → List Char
  | 0, _ => []
  | w + 1, n => padDigits w (n / 10) ++ [digitChar n]

/-- ISO text `YYYY-MM-DD` of a valid date. -/
def renderIsoDate (d : CivilDate) : List Char :=
  padDigits 4 d.year ++ '-' :: (padDigits 2 d.month ++ '-' :: padDigits 2 d.day)

/-- ISO text `HH:MM:SS` of a valid time of day. -/
def renderIsoTime (t : TimeOfDay) : List Char :=
  padDigits 2 t.hour ++ ':' :: (padDigits 2 t.minute ++ ':' :: padDigits 2 t.second)

/-- ISO text `YYYY-MM-DDTHH:MM:SS` of a valid date and time. -/
def renderIsoSecondDate (d : CivilDate) (t : TimeOfDay) : List Char :=
  renderIsoDate d ++ 'T' :: renderIsoTime t

/-- ISO text `YYYY-MM-DDTHH:MM:SS.fffffff` with a seven-digit fraction `f`. -/
def renderIsoLongDate (d : CivilDate) (t : TimeOfDay) (f : Nat) : List Char :=
  renderIsoSecondDate d t ++ '.' :: padDigits 7 f

/-- Number of days of `year` of the Julian calendar, 365 or 366. -/
def julianYearLen (year : Nat) : Nat := if isJulianLeap year then 366 else 365

/-- Days in the Julian years `1` to `n`, summed one year at a time. -/
def daysThroughJulianYear : Nat → Nat
  | 0 => 0
  | n + 1 => daysThroughJulianYear n + julianYearLen (n + 1)

/-- Days in the months `1` to `n` of the Julian `year`, summed one month at a time. -/
def daysThroughJulianMonth (year : Nat) : Nat → Nat
  | 0 => 0
  | n + 1 => daysThroughJulianMonth year n + julianMonthLen year (n + 1)

/-- Days from 1970-01-01 to the Julian date `(year, month, day)`: whole Julian years before, whole
months before, then the day, minus the 719164 days from Julian 0001-01-01 to 1970-01-01. Julian
0001-01-03 is the proleptic Gregorian 0001-01-01 (day -719162), the two days that separate the
calendars in AD 1. Naive summation, independent of the Julian-day-number formula of the model. -/
def refJulianDays (year month day : Nat) : Int :=
  (daysThroughJulianYear (year - 1) : Int) + daysThroughJulianMonth year (month - 1) + day - 1
    - 719164

/-- The label `YYYY-MM-DD` as a number that orders labels: year, then month, then day. -/
def labelKey (year month day : Nat) : Nat := year * 10000 + month * 100 + day

/-- `n0` is the proleptic Gregorian day of the hybrid-calendar label `(year, month, day)` before
the saturation at the first day: a Julian label up to 1582-10-04 that exists in the Julian
calendar, or a Gregorian label from 1582-10-15 that exists in the Gregorian calendar. The ten
labels in between denote no day. -/
def IsHybridLabel (year month day : Nat) (n0 : Int) : Prop :=
  (labelKey year month day ≤ 15821004 ∧ 1 ≤ year ∧ 1 ≤ month ∧ month ≤ 12 ∧ 1 ≤ day ∧
      day ≤ julianMonthLen year month ∧ n0 = refJulianDays year month day) ∨
  (∃ c : CivilDate, 15821015 ≤ labelKey year month day ∧ c.year = year ∧ c.month = month ∧
      c.day = day ∧ n0 = refDays c)

/-- ISO-shaped text `YYYY-MM-DD` of a label, whether or not the date exists. -/
def renderLabel (year month day : Nat) : List Char :=
  padDigits 4 year ++ '-' :: (padDigits 2 month ++ '-' :: padDigits 2 day)

/-- The year holding day `k` of a calendar whose year `y` has `len y` days, counted from the first
day of year `1`, and the day within it, found by walking the years one at a time. `fuel` bounds
the walk; 10000 suffices for every year to 9999. -/
def yearScan (len : Nat → Nat) : Nat → Nat → Nat → Nat × Nat
  | 0, y, k => (y, k)
  | fuel + 1, y, k => if k < len y then (y, k) else yearScan len fuel (y + 1) (k - len y)

/-- The month holding day `k` of a year whose month `m` has `len m` days, and the day within it,
found by walking the months one at a time. -/
def monthScan (len : Nat → Nat) : Nat → Nat → Nat → Nat × Nat
  | 0, m, k => (m, k)
  | fuel + 1, m, k => if k < len m then (m, k) else monthScan len fuel (m + 1) (k - len m)

/-- The `(year, month, day)` of day `k` counted from the first day of year 1 in a calendar with the
given year and month lengths. -/
def labelFromOffset (yearLen : Nat → Nat) (monthLen : Nat → Nat → Nat) (k : Nat) :
    Nat × Nat × Nat :=
  let (year, rest) := yearScan yearLen 10000 1 k
  let (month, offset) := monthScan (monthLen year) 12 1 rest
  (year, month, offset + 1)

/-- The label HANA shows for the proleptic Gregorian day `n`: the Gregorian date from 1582-10-15,
the Julian date before. This is the `civilFromDays` of the date conversion, as a spec-side
function: it has no Rust counterpart and no oracle op. -/
def labelOfDay (n : Int) : Nat × Nat × Nat :=
  if refDays ⟨1582, 10, 15, by decide, by decide, by decide, by decide, by decide, by decide⟩ ≤ n then
    labelFromOffset yearLen monthLen (n + 719162).toNat
  else labelFromOffset julianYearLen julianMonthLen (n + 719164).toNat

/-- The text of the label `labelOfDay n`. -/
def renderHybrid (n : Int) : List Char :=
  match labelOfDay n with
  | (year, month, day) => renderLabel year month day

/-- `cs` is an ISO `SECONDDATE` or `LONGDATE` text whose exact nanosecond count is `n`. -/
def IsDatetimeRender (cs : List Char) (n : Int) : Prop :=
  (∃ (d : CivilDate) (t : TimeOfDay), cs = renderIsoSecondDate d t ∧ n = exactNs d t 0) ∨
  (∃ (d : CivilDate) (t : TimeOfDay) (f : Nat),
    f < 10 ^ 7 ∧ cs = renderIsoLongDate d t f ∧ n = exactNs d t f)

/-- The datetime parser's outcome for an exact count `n`: the count if it fits `i64`, else
`outOfRange`. -/
def datetimeOutcome (n : Int) : Except TemporalError Int :=
  if Fits 64 n then .ok n else .error .outOfRange

/-- FR-009-008: the number of days since 1970-01-01 is returned without wrapping for every
representable date, and equals the naive reference. A day of 0, a month above 12 or an impossible
date is unrepresentable in `CivilDate`, so it is not an input. -/
def daysFromCivilCorrect : Prop :=
  ∀ d : CivilDate, daysFromCivil d = some (refDays d)

/-- FR-009-008: every day a date value can hold is read back from the label HANA shows for it:
parsing the hybrid label of day `n` gives `n`, for every day from 0001-01-01 to 9999-12-31. This
states the pre-1582 days against the model `parseDate` itself. -/
def civilFromDaysInverse : Prop :=
  ∀ n : Int, refDays firstDate ≤ n → n ≤ refDays lastDate → parseDate (renderHybrid n) = .ok n

/-- FR-009-009: the ISO text of every valid date from 1582-10-15 on parses to its day count; from
that day the hybrid calendar is the Gregorian one, so the label is the ISO text. Earlier labels are
Julian and covered by `civilFromDaysInverse`. -/
def parseRenderIsoDate : Prop :=
  ∀ d : CivilDate, 15821015 ≤ labelKey d.year d.month d.day →
    parseDate (renderIsoDate d) = .ok (refDays d)

/-- FR-009-009: the ISO text of every valid time parses to its nanoseconds since midnight.
Display equals it except for `24:00:00` (A3), which is rejected. -/
def parseRenderIsoTime : Prop :=
  ∀ t : TimeOfDay, parseTime (renderIsoTime t) = .ok (t.seconds * 1000000000)

/-- FR-009-009 and FR-009-010: the ISO `SECONDDATE` text of every valid date and time parses to its
exact nanoseconds, or `outOfRange` when they do not fit `i64`. -/
def parseRenderIsoSecondDate : Prop :=
  ∀ (d : CivilDate) (t : TimeOfDay), parseDatetime (renderIsoSecondDate d t) = datetimeOutcome (exactNs d t 0)

/-- FR-009-009 and FR-009-010: the ISO `LONGDATE` text with a seven-digit fraction parses to its
exact nanoseconds, or `outOfRange` when they do not fit `i64`. -/
def parseRenderIsoLongDate : Prop :=
  ∀ (d : CivilDate) (t : TimeOfDay) (f : Nat), f < 10 ^ 7 →
    parseDatetime (renderIsoLongDate d t f) = datetimeOutcome (exactNs d t f)

/-- FR-009-009: a date text is accepted only if it is the text of a hybrid-calendar label that
denotes a day, and the result is the proleptic Gregorian day of that label, raised to the first day
`0001-01-01` for the two labels before it. -/
def parseDateOnlyRendered : Prop :=
  ∀ (cs : List Char) (n : Int), parseDate cs = .ok n →
    ∃ (year month day : Nat) (n0 : Int), cs = renderLabel year month day ∧
      IsHybridLabel year month day n0 ∧ n = max (refDays firstDate) n0

/-- FR-009-009: whenever a date is accepted it lies between 0001-01-01 and 9999-12-31, the days a
date value can hold. -/
def parseDateRange : Prop :=
  ∀ (cs : List Char) (n : Int), parseDate cs = .ok n →
    refDays firstDate ≤ n ∧ n ≤ refDays lastDate

/-- FR-009-009: a well-shaped label that denotes no day is `invalidDate`: the gap 1582-10-05 to
1582-10-14, year 0, month 0 or above 12, day 0 or past the month, a Julian date that does not
exist. It is neither accepted nor `malformed`. -/
def parseDateInvalid : Prop :=
  ∀ year month day : Nat, year < 10 ^ 4 → month < 10 ^ 2 → day < 10 ^ 2 →
    (¬ ∃ n0 : Int, IsHybridLabel year month day n0) →
      parseDate (renderLabel year month day) = .error .invalidDate

/-- FR-009-009: a label that denotes a day before the proleptic Gregorian 0001-01-01 reads as that
day, and the only such labels are 0001-01-01 and 0001-01-02 (HANA shows them for its empty date). -/
def parseDateSaturates : Prop :=
  ∀ (year month day : Nat) (n0 : Int), IsHybridLabel year month day n0 → n0 < refDays firstDate →
    parseDate (renderLabel year month day) = .ok (refDays firstDate) ∧
      year = 1 ∧ month = 1 ∧ day ≤ 2

/-- FR-009-009: a time text is accepted only if it is the ISO text of a valid time, with its
nanoseconds. -/
def parseTimeOnlyRendered : Prop :=
  ∀ (cs : List Char) (n : Int), parseTime cs = .ok n →
    ∃ t : TimeOfDay, cs = renderIsoTime t ∧ n = t.seconds * 1000000000

/-- FR-009-009 and FR-009-010: a datetime text is accepted only if it is an ISO `SECONDDATE` or
`LONGDATE` text (seven fraction digits, no sign, no space), and the result fits `i64`. -/
def parseDatetimeOnlyRendered : Prop :=
  ∀ (cs : List Char) (n : Int), parseDatetime cs = .ok n → Fits 64 n ∧ IsDatetimeRender cs n

/-- FR-009-010: whenever a datetime is accepted it fits `i64`, and `outOfRange` holds exactly when
the text is an ISO render whose exact nanosecond count does not fit `i64`. -/
def parseDatetimeRange : Prop :=
  (∀ (cs : List Char) (n : Int), parseDatetime cs = .ok n → Fits 64 n) ∧
  ∀ cs : List Char, parseDatetime cs = .error .outOfRange ↔ ∃ n, IsDatetimeRender cs n ∧ ¬ Fits 64 n

/-- 1970-01-01, the epoch. -/
def epochDate : CivilDate :=
  ⟨1970, 1, 1, by decide, by decide, by decide, by decide, by decide, by decide⟩

/-- 12:34:56. -/
def sampleTime : TimeOfDay := ⟨12, 34, 56, by decide, by decide, by decide⟩

/-- FR-009-008 is not vacuous: a date exists and the reference is anchored at 0001-01-01. -/
theorem daysFromCivilCorrect_witness :
    ∃ d : CivilDate, refDays d = -719162 ∧ daysFromCivil d = some (-719162) :=
  ⟨firstDate, by decide +kernel, by decide +kernel⟩

/-- FR-009-009 is not vacuous: the epoch date renders to `1970-01-01` and parses to day 0. -/
theorem parseRenderIsoDate_witness :
    renderIsoDate epochDate = "1970-01-01".toList ∧ parseDate "1970-01-01".toList = .ok 0 :=
  by decide +kernel

/-- FR-009-009 is not vacuous: 12:34:56 renders and parses to its nanoseconds. -/
theorem parseRenderIsoTime_witness :
    renderIsoTime sampleTime = "12:34:56".toList ∧
    parseTime "12:34:56".toList = .ok 45296000000000 :=
  by decide +kernel

/-- FR-009-009 is not vacuous: a `SECONDDATE` text parses to its nanoseconds. -/
theorem parseRenderIsoSecondDate_witness :
    renderIsoSecondDate epochDate sampleTime = "1970-01-01T12:34:56".toList ∧
    parseDatetime "1970-01-01T12:34:56".toList = .ok 45296000000000 :=
  by decide +kernel

/-- FR-009-009 is not vacuous: a `LONGDATE` text with a fraction parses to its nanoseconds. -/
theorem parseRenderIsoLongDate_witness :
    renderIsoLongDate epochDate sampleTime 1234567 = "1970-01-01T12:34:56.1234567".toList ∧
    parseDatetime "1970-01-01T12:34:56.1234567".toList = .ok 45296123456700 :=
  by decide +kernel

/-- FR-009-009 is not vacuous: a date text is accepted. -/
theorem parseDateOnlyRendered_witness : ∃ (cs : List Char) (n : Int), parseDate cs = .ok n :=
  ⟨"2024-02-29".toList, 19782, by decide +kernel⟩

/-- FR-009-009 is not vacuous: a time text is accepted. -/
theorem parseTimeOnlyRendered_witness : ∃ (cs : List Char) (n : Int), parseTime cs = .ok n :=
  ⟨"23:59:59".toList, 86399000000000, by decide +kernel⟩

/-- FR-009-009 is not vacuous: both datetime shapes are accepted. -/
theorem parseDatetimeOnlyRendered_witness :
    parseDatetime "1970-01-01T00:00:00".toList = .ok 0 ∧
    parseDatetime "1970-01-01T00:00:00.0000001".toList = .ok 100 :=
  by decide +kernel

/-- FR-009-010 is not vacuous: the last ISO nanosecond inside `i64` is accepted and the next
fraction digit is `outOfRange`. -/
theorem parseDatetimeRange_witness :
    parseDatetime "2262-04-11T23:47:16.8547758".toList = .ok 9223372036854775800 ∧
    parseDatetime "2262-04-11T23:47:16.8547759".toList = .error .outOfRange ∧
    parseDatetime "1677-09-21T00:12:43.1452242".toList = .ok (-9223372036854775800) ∧
    parseDatetime "1677-09-21T00:12:43.1452241".toList = .error .outOfRange :=
  by decide +kernel

/-- FR-009-009: `1500-02-29` exists in the Julian calendar and is accepted, `1501-02-29` is not a
date, and `1582-10-04` and `1582-10-15` are consecutive days (A2). -/
theorem julianLeapAccepted_witness :
    parseDate "1500-02-29".toList = .ok (-171596) ∧
    parseDate "1501-02-29".toList = .error .invalidDate ∧
    parseDate "1582-10-04".toList = .ok (-141428) ∧
    parseDate "1582-10-15".toList = .ok (-141427) :=
  by decide +kernel

/-- FR-009-009: the labels 1582-10-05 to 1582-10-14 denote no day, so they are `invalidDate`. -/
theorem gapRejected_witness :
    parseDate "1582-10-05".toList = .error .invalidDate ∧
    parseDate "1582-10-10".toList = .error .invalidDate ∧
    parseDate "1582-10-14".toList = .error .invalidDate :=
  by decide +kernel

/-- FR-009-009: 0001-01-01 and 0001-01-02 read as the first day, as does 0001-01-03 which is that
day; 0000-01-01 is `invalidDate`. -/
theorem saturationWitness :
    parseDate "0001-01-01".toList = .ok (-719162) ∧
    parseDate "0001-01-02".toList = .ok (-719162) ∧
    parseDate "0001-01-03".toList = .ok (-719162) ∧
    parseDate "0001-01-04".toList = .ok (-719161) ∧
    parseDate "0000-01-01".toList = .error .invalidDate :=
  by decide +kernel

/-- FR-009-009: the premise of `parseDateSaturates` is met: `0001-01-01` is a Julian label for the
day -719164, before the first day. -/
theorem parseDateSaturates_witness :
    (∃ n0 : Int, IsHybridLabel 1 1 1 n0 ∧ n0 < refDays firstDate) ∧
    parseDate (renderLabel 1 1 1) = .ok (refDays firstDate) :=
  ⟨⟨-719164, Or.inl (by decide +kernel), by decide +kernel⟩, by decide +kernel⟩

/-- FR-009-009: the premise of `parseDateInvalid` is met: the gap label `1582-10-10` is well
shaped, denotes no day, and is `invalidDate`. -/
theorem parseDateInvalid_witness :
    (¬ ∃ n0 : Int, IsHybridLabel 1582 10 10 n0) ∧
    parseDate (renderLabel 1582 10 10) = .error .invalidDate := by
  refine ⟨?_, by decide +kernel⟩
  rintro ⟨n0, h | ⟨c, h1, h2, h3, h4, _⟩⟩
  · exact absurd h.1 (by decide +kernel)
  · exact absurd h1 (by decide +kernel)

/-- FR-009-009: a date that parses lies in the day range, at both ends. -/
theorem parseDateRange_witness :
    parseDate "0001-01-03".toList = .ok (refDays firstDate) ∧
    parseDate "9999-12-31".toList = .ok (refDays lastDate) :=
  by decide +kernel

/-- FR-009-008: the labels of the first and last day, of a Julian leap day, and of both sides of
the calendar change parse back to their day. -/
theorem civilFromDaysInverse_witness :
    labelOfDay (-719162) = (1, 1, 3) ∧ labelOfDay (-171596) = (1500, 2, 29) ∧
    labelOfDay (-141428) = (1582, 10, 4) ∧ labelOfDay (-141427) = (1582, 10, 15) ∧
    labelOfDay 2932896 = (9999, 12, 31) ∧
    parseDate (renderHybrid (-171596)) = .ok (-171596) ∧
    parseDate (renderHybrid (-141428)) = .ok (-141428) :=
  by decide +kernel

/-- FR-009-009: `24:00:00` is `invalidTime` (A3, approved rejection). -/
theorem hour24Rejected_witness : parseTime "24:00:00".toList = .error .invalidTime := by decide +kernel

/-- FR-009-009: a non-digit fraction is `malformed`, never read as zero. -/
theorem fractionNonDigitRejected_witness :
    parseDatetime "1970-01-01T00:00:00.abcdefg".toList = .error .malformed :=
  by decide +kernel

/-- FR-009-009: a six-digit fraction is `malformed`. -/
theorem fractionSixDigitsRejected_witness :
    parseDatetime "1970-01-01T00:00:00.000000".toList = .error .malformed :=
  by decide +kernel

end Hdb.Spec
