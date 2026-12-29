import Hdb.Model.Calendar

/-!
# Strict temporal parsers

Mirror of `parse_date`, `parse_time` and `parse_datetime` in
`hdbconnect-arrow/src/kernels/temporal.rs`. `parseDate` and `parseDatetimeLabel` read a label of HANA's
hybrid calendar; `parseDatetime` stays proleptic Gregorian (every pre-1582 timestamp is out of `i64` nanoseconds
anyway). The grammar is the `Display` language of hdbconnect
0.33: `DDDD-DD-DD`, `DD:DD:DD`, `<date>T<time>` and `<date>T<time>.DDDDDDD` with ASCII digits
only. The check order is: whole shape (`malformed`), date (`invalidDate`), time (`invalidTime`),
range (`outOfRange`). Parsers read a `List Char` and are structurally recursive, so the kernel
reduces them.
-/

namespace Hdb.Model

/-- Why a temporal text is rejected. -/
inductive TemporalError where
  /-- The text does not match the strict grammar. -/
  | malformed
  /-- The date part is not a valid civil date. -/
  | invalidDate
  /-- The time part is not a valid time of day. -/
  | invalidTime
  /-- The value does not fit the target range. -/
  | outOfRange
  deriving DecidableEq, Repr

/-- The value of an ASCII digit. -/
def digitVal? (c : Char) : Option Nat :=
  if '0' ≤ c ∧ c ≤ '9' then some (c.toNat - '0'.toNat) else none

/-- Reads exactly `n` ASCII digits onto the accumulator `acc`. -/
def takeDigits : Nat → Nat → List Char → Option (Nat × List Char)
  | 0, acc, cs => some (acc, cs)
  | _ + 1, _, [] => none
  | n + 1, acc, c :: cs => (digitVal? c).bind fun v => takeDigits n (acc * 10 + v) cs

/-- Consumes the character `ch`. -/
def expectChar (ch : Char) : List Char → Option (List Char)
  | [] => none
  | c :: cs => if c = ch then some cs else none

/-- Reads `DDDD-DD-DD`: year, month, day and the rest. -/
def scanDate (cs : List Char) : Option ((Nat × Nat × Nat) × List Char) :=
  (takeDigits 4 0 cs).bind fun (y, cs) =>
  (expectChar '-' cs).bind fun cs =>
  (takeDigits 2 0 cs).bind fun (m, cs) =>
  (expectChar '-' cs).bind fun cs =>
  (takeDigits 2 0 cs).bind fun (d, cs) => some ((y, m, d), cs)

/-- Reads `DD:DD:DD`: hour, minute, second and the rest. -/
def scanTime (cs : List Char) : Option ((Nat × Nat × Nat) × List Char) :=
  (takeDigits 2 0 cs).bind fun (h, cs) =>
  (expectChar ':' cs).bind fun cs =>
  (takeDigits 2 0 cs).bind fun (m, cs) =>
  (expectChar ':' cs).bind fun cs =>
  (takeDigits 2 0 cs).bind fun (s, cs) => some ((h, m, s), cs)

/-- Reads the optional fraction `.DDDDDDD` (exactly seven digits) and requires the end. -/
def scanFraction : List Char → Option (Option Nat)
  | [] => some none
  | '.' :: cs =>
    (takeDigits 7 0 cs).bind fun (f, rest) => if rest = [] then some (some f) else none
  | _ => none

/-- Reads a whole datetime text: date, time and the optional seven-digit fraction. -/
def scanDatetime (cs : List Char) : Option ((Nat × Nat × Nat) × (Nat × Nat × Nat) × Option Nat) :=
  (scanDate cs).bind fun (d, cs) =>
  (expectChar 'T' cs).bind fun cs =>
  (scanTime cs).bind fun (t, cs) =>
  (scanFraction cs).bind fun f => some (d, t, f)

/-- Nanoseconds per second. -/
def nanosPerSecond : Int := 1000000000

/-- The days since 1970-01-01 of the proleptic Gregorian calendar of a date label of HANA's hybrid
calendar: Julian up to 1582-10-04, Gregorian from 1582-10-15, the ten days between are
`invalidDate`. A label before 0001-01-01 of that calendar (0001-01-01 and 0001-01-02) reads as
`minDay`, so an accepted result lies in `minDay` to `maxDay`. -/
def hybridDays (y m d : Nat) : Except TemporalError Int :=
  if isJulianLabel y m d then
    if 1 ≤ y ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧ d ≤ julianMonthLen y m then
      .ok (max minDay (daysFromJulian y m d))
    else .error .invalidDate
  else if isGapLabel y m d then .error .invalidDate
  else
    match CivilDate.ofNat? y m d with
    | none => .error .invalidDate
    | some date => match daysFromCivil date with
      | some days => .ok days
      | none => .error .outOfRange

/-- Parses a date label `YYYY-MM-DD` into the days `hybridDays` gives it. -/
def parseDate (cs : List Char) : Except TemporalError Int :=
  match scanDate cs with
  | some ((y, m, d), []) => hybridDays y m d
  | _ => .error .malformed

/-- Parses a time into nanoseconds since midnight. -/
def parseTime (cs : List Char) : Except TemporalError Int :=
  match scanTime cs with
  | some ((h, m, s), []) =>
    match TimeOfDay.ofNat? h m s with
    | none => .error .invalidTime
    | some t => .ok (t.seconds * nanosPerSecond)
  | _ => .error .malformed

/-- Parses a datetime into nanoseconds since the epoch; the fraction counts 100 ns units. -/
def parseDatetime (cs : List Char) : Except TemporalError Int :=
  match scanDatetime cs with
  | none => .error .malformed
  | some ((y, m, d), (h, mi, s), f) =>
    match CivilDate.ofNat? y m d with
    | none => .error .invalidDate
    | some date =>
      match TimeOfDay.ofNat? h mi s with
      | none => .error .invalidTime
      | some t =>
        match daysFromCivil date with
        | none => .error .outOfRange
        | some days =>
          let ns := days * 86400 * nanosPerSecond + t.seconds * nanosPerSecond
            + (f.getD 0 : Nat) * 100
          if fitsBits 64 ns then .ok ns else .error .outOfRange

/-- Mirror of `parse_datetime_label`: the days of the date label on the hybrid calendar and the
nanoseconds since midnight. -/
def parseDatetimeLabel (cs : List Char) : Except TemporalError (Int × Int) :=
  match scanDatetime cs with
  | none => .error .malformed
  | some ((y, m, d), (h, mi, s), f) =>
    match hybridDays y m d with
    | .error e => .error e
    | .ok days =>
      match TimeOfDay.ofNat? h mi s with
      | none => .error .invalidTime
      | some t => .ok (days, t.seconds * nanosPerSecond + (f.getD 0 : Nat) * 100)

/-- Parses a `SECONDDATE` or `LONGDATE` label into microseconds since 1970-01-01T00:00:00,
dropping the seventh fraction digit. The day is read by `parseDatetimeLabel`; the time of day is
never negative, so the division rounds toward the earlier instant also before 1970. -/
def parseTimestampMicros (cs : List Char) : Except TemporalError Int :=
  match parseDatetimeLabel cs with
  | .error e => .error e
  | .ok (days, nanos) =>
    let us := days * 86400 * 1000000 + nanos / 1000
    if fitsBits 64 us then .ok us else .error .outOfRange

end Hdb.Model
