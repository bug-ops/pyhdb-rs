import Hdb.Model.Temporal
import Hdb.Spec.Decimal

/-!
# Temporal kernel statements (FR-009-008 to FR-009-010)

References are independent of the model: `refDays` sums year and month lengths one by one, and
the `renderIso*` functions write the ISO text of a valid value digit by digit.

The `renderIso*` functions are the ISO rendering, not hdbconnect's `Display`. Display (hdbconnect
0.33, spec assumptions A1 and A2) equals the ISO render for every raw value except the 12
Julian-only labels `YYYY-02-29` (centurial years 100 to 1500) and `SECONDTIME` raw 86401
(`24:00:00`, A3). So every round-trip statement quantifies over valid ISO values, not over every
string Display can print; the excluded inputs are rejected and pinned by the `*Rejected` witnesses.
Proofs live in `Hdb.Proofs`; this file is hashed and approved, proofs are not.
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

/-- FR-009-009: the ISO text of every valid date parses to its day count. Display equals this ISO
text except for the 12 Julian-only labels (A1, A2), which are not valid dates and are rejected. -/
def parseRenderIsoDate : Prop :=
  ∀ d : CivilDate, parseDate (renderIsoDate d) = .ok (refDays d)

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

/-- FR-009-009: a date text is accepted only if it is the ISO text of a valid date, with its day
count. -/
def parseDateOnlyRendered : Prop :=
  ∀ (cs : List Char) (n : Int), parseDate cs = .ok n →
    ∃ d : CivilDate, cs = renderIsoDate d ∧ n = refDays d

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

/-- 0001-01-01, the first valid date. -/
def firstDate : CivilDate := ⟨1, 1, 1, by decide, by decide, by decide, by decide, by decide, by decide⟩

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

/-- FR-009-009: a pre-1582 `1500-02-29`, which exists only as a Julian label, is `invalidDate`
(A2, approved rejection). -/
theorem julianLeapRejected_witness :
    parseDate "1500-02-29".toList = .error .invalidDate :=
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
