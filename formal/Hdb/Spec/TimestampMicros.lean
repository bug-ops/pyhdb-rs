import Hdb.Spec.Temporal

/-!
# Microsecond timestamp statements (spec 011 FR-003)

A text is described by its raw fields (`renderDatetime`), its day by `IsHybridLabel` and its
instant by `ticks100`, a count of 100 ns units; none of them calls the parser under test. The
result is characterized as the floor of `ticks100 / 10` by two inequalities.
-/

namespace Hdb.Spec
open Hdb.Model

/-- The optional fraction `.DDDDDDD`. -/
def renderFraction : Option Nat → List Char
  | none => []
  | some f => '.' :: padDigits 7 f

/-- The text `YYYY-MM-DDTHH:MM:SS[.FFFFFFF]` of raw fields, whether or not they exist. -/
def renderDatetime (year month day hour minute second : Nat) (f : Option Nat) : List Char :=
  renderLabel year month day ++ 'T' ::
    (padDigits 2 hour ++ ':' :: (padDigits 2 minute ++ ':' ::
      (padDigits 2 second ++ renderFraction f)))

/-- Every field fits its digit count, so `renderDatetime` writes it unchanged. -/
def FitsShape (year month day hour minute second : Nat) (f : Option Nat) : Prop :=
  year < 10 ^ 4 ∧ month < 10 ^ 2 ∧ day < 10 ^ 2 ∧ hour < 10 ^ 2 ∧ minute < 10 ^ 2 ∧
    second < 10 ^ 2 ∧ ∀ x, f = some x → x < 10 ^ 7

/-- The text has the strict `SECONDDATE` or `LONGDATE` shape. -/
def IsDatetimeShape (cs : List Char) : Prop :=
  ∃ (year month day hour minute second : Nat) (f : Option Nat),
    FitsShape year month day hour minute second f ∧
      cs = renderDatetime year month day hour minute second f

/-- 100 ns units since 1970-01-01T00:00:00 of the time `t` plus the fraction on the day of a label
whose unsaturated day is `n0`; a day before 0001-01-01 counts as 0001-01-01, as for `DAYDATE`. -/
def ticks100 (n0 : Int) (t : TimeOfDay) (f : Option Nat) : Int :=
  (max (refDays firstDate) n0 * 86400 + t.seconds) * 10000000 + (f.getD 0 : Nat)

/-- `v` microseconds is `ticks` units of 100 ns rounded toward the earlier instant. -/
def IsMicrosOf (ticks v : Int) : Prop := 10 * v ≤ ticks ∧ ticks < 10 * v + 10

/-- FR-003: every label of an existing day with an existing time converts, and the result is the
microsecond at or before the named instant, also before 1970. -/
def timestampMicrosExact : Prop :=
  ∀ (year month day : Nat) (n0 : Int) (t : TimeOfDay) (f : Option Nat),
    IsHybridLabel year month day n0 → (∀ x, f = some x → x < 10 ^ 7) →
    ∃ v, parseTimestampMicros (renderDatetime year month day t.hour t.minute t.second f) = .ok v ∧
      IsMicrosOf (ticks100 n0 t f) v

/-- FR-003: nothing else is accepted: an accepted text is the label of an existing day with an
existing time, and the result is its microsecond. -/
def timestampMicrosOnlyLabels : Prop :=
  ∀ (cs : List Char) (v : Int), parseTimestampMicros cs = .ok v →
    ∃ (year month day : Nat) (n0 : Int) (t : TimeOfDay) (f : Option Nat),
      IsHybridLabel year month day n0 ∧ (∀ x, f = some x → x < 10 ^ 7) ∧
      cs = renderDatetime year month day t.hour t.minute t.second f ∧
      IsMicrosOf (ticks100 n0 t f) v

/-- FR-003: no `i64` overflow: every result lies between 0001-01-01T00:00:00 and
9999-12-31T23:59:59.999999, and no text is `outOfRange`. -/
def timestampMicrosRange : Prop :=
  (∀ (cs : List Char) (v : Int), parseTimestampMicros cs = .ok v →
    -62135596800000000 ≤ v ∧ v ≤ 253402300799999999 ∧ Fits 64 v) ∧
  ∀ cs : List Char, parseTimestampMicros cs ≠ .error .outOfRange

/-- FR-003: a text is `malformed` exactly when it is outside the strict grammar. -/
def timestampMicrosMalformed : Prop :=
  ∀ cs : List Char, parseTimestampMicros cs = .error .malformed ↔ ¬ IsDatetimeShape cs

/-- FR-003: a well-shaped label that denotes no day (gap, year 0, non-existent date of either
calendar) is `invalidDate`, whatever its time. -/
def timestampMicrosInvalidDate : Prop :=
  ∀ (year month day hour minute second : Nat) (f : Option Nat),
    FitsShape year month day hour minute second f →
    (¬ ∃ n0 : Int, IsHybridLabel year month day n0) →
    parseTimestampMicros (renderDatetime year month day hour minute second f) = .error .invalidDate

/-- FR-003: an existing day with an hour above 23 or a minute or second above 59 is
`invalidTime`. -/
def timestampMicrosInvalidTime : Prop :=
  ∀ (year month day hour minute second : Nat) (n0 : Int) (f : Option Nat),
    FitsShape year month day hour minute second f → IsHybridLabel year month day n0 →
    ¬ (hour ≤ 23 ∧ minute ≤ 59 ∧ second ≤ 59) →
    parseTimestampMicros (renderDatetime year month day hour minute second f) = .error .invalidTime

/-- FR-003 is not vacuous: the last day, the first day with both saturating labels, a `LONGDATE`
just before the epoch (floor, not truncation toward zero) and the Julian label 1500-02-20, which
is the instant of proleptic 1500-03-01. -/
theorem timestampMicrosExact_witness :
    parseTimestampMicros "9999-12-31T23:59:59.9999999".toList = .ok 253402300799999999 ∧
    parseTimestampMicros "9999-12-31T00:00:00".toList = .ok 253402214400000000 ∧
    parseTimestampMicros "0001-01-01T00:00:00".toList = .ok (-62135596800000000) ∧
    parseTimestampMicros "0001-01-02T00:00:00".toList = .ok (-62135596800000000) ∧
    parseTimestampMicros "1969-12-31T23:59:59.9999999".toList = .ok (-1) ∧
    parseTimestampMicros "1500-02-20T12:00:00".toList =
      .ok ((refDays ⟨1500, 3, 1, by decide, by decide, by decide, by decide, by decide, by decide⟩
        * 86400 + 43200) * 1000000) :=
  by decide +kernel

/-- FR-003: the premise of `timestampMicrosExact` is met by a Julian label. -/
theorem timestampMicrosLabel_witness : ∃ n0 : Int, IsHybridLabel 1 1 1 n0 :=
  ⟨-719164, Or.inl (by decide +kernel)⟩

/-- FR-003: the range bounds are reached and a text is accepted. -/
theorem timestampMicrosRange_witness :
    parseTimestampMicros "0001-01-03T00:00:00".toList = .ok (-62135596800000000) ∧
    parseTimestampMicros "9999-12-31T23:59:59.9999990".toList = .ok 253402300799999999 :=
  by decide +kernel

/-- FR-003: both error classes of the date and time parts and the grammar occur. -/
theorem timestampMicrosErrors_witness :
    parseTimestampMicros "1582-10-10T00:00:00".toList = .error .invalidDate ∧
    parseTimestampMicros "0000-01-01T00:00:00".toList = .error .invalidDate ∧
    parseTimestampMicros "1501-02-29T00:00:00".toList = .error .invalidDate ∧
    parseTimestampMicros "1970-01-01T24:00:00".toList = .error .invalidTime ∧
    parseTimestampMicros "1970-01-01 00:00:00".toList = .error .malformed ∧
    parseTimestampMicros "1970-01-01T00:00:00.000000".toList = .error .malformed :=
  by decide +kernel

/-- FR-003: the premise of `timestampMicrosInvalidDate` is met by a gap label. -/
theorem timestampMicrosInvalidDate_witness : ¬ ∃ n0 : Int, IsHybridLabel 1582 10 10 n0 :=
  parseDateInvalid_witness.1

end Hdb.Spec
