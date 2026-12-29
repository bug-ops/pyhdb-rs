import Hdb.Proofs.Calendar
import Hdb.Proofs.Rescale
import Hdb.Proofs.Scan

/-!
# Proofs: Temporal parsers (T2, T3)

The scanners read exactly what the ISO writers produce (`Hdb.Proofs.Scan`), so each parser
reduces to the day count of `Hdb.Proofs.daysFromCivilCorrect` and the range test of the `i64`
check. The inverse direction decomposes an accepted text into the date, time and fraction the
scanner read and rebuilds the text from them.
-/

namespace Hdb.Proofs
open Hdb.Model Hdb.Spec

/-- The date fields of a `CivilDate` fit the scanner's widths. -/
theorem CivilDate.fields_lt (d : CivilDate) :
    d.year < 10 ^ 4 ∧ d.month < 10 ^ 2 ∧ d.day < 10 ^ 2 := by
  have := monthLen_le d.year d.month
  have := d.day_le
  have := d.year_le
  have := d.month_le
  refine ⟨?_, ?_, ?_⟩ <;> omega

/-- The time fields of a `TimeOfDay` fit the scanner's widths. -/
theorem TimeOfDay.fields_lt (t : TimeOfDay) :
    t.hour < 10 ^ 2 ∧ t.minute < 10 ^ 2 ∧ t.second < 10 ^ 2 := by
  have := t.hour_le
  have := t.minute_le
  have := t.second_le
  refine ⟨?_, ?_, ?_⟩ <;> omega

/-- Rebuilding a date from its own fields. -/
theorem ofNat_self (d : CivilDate) : CivilDate.ofNat? d.year d.month d.day = some d := by
  unfold CivilDate.ofNat?
  split
  · rfl
  · rename_i hn
    exact absurd ⟨d.year_pos, d.year_le, d.month_pos, d.month_le, d.day_pos, d.day_le⟩ hn

/-- Rebuilding a time from its own fields. -/
theorem timeOfNat_self (t : TimeOfDay) : TimeOfDay.ofNat? t.hour t.minute t.second = some t := by
  unfold TimeOfDay.ofNat?
  split
  · rfl
  · rename_i hn
    exact absurd ⟨t.hour_le, t.minute_le, t.second_le⟩ hn

/-- A date built from fields has those fields. -/
theorem ofNat_inv {y m d : Nat} {date : CivilDate} (h : CivilDate.ofNat? y m d = some date) :
    date.year = y ∧ date.month = m ∧ date.day = d := by
  unfold CivilDate.ofNat? at h
  split at h
  · cases h; exact ⟨rfl, rfl, rfl⟩
  · cases h

/-- A time built from fields has those fields. -/
theorem timeOfNat_inv {h m s : Nat} {t : TimeOfDay} (ht : TimeOfDay.ofNat? h m s = some t) :
    t.hour = h ∧ t.minute = m ∧ t.second = s := by
  unfold TimeOfDay.ofNat? at ht
  split at ht
  · cases ht; exact ⟨rfl, rfl, rfl⟩
  · cases ht

/-- The ISO date text as the scanner's input shape. -/
theorem renderIsoDate_append (d : CivilDate) (rest : List Char) :
    renderIsoDate d ++ rest = padDigits 4 d.year ++ '-' :: (padDigits 2 d.month ++ '-' ::
      (padDigits 2 d.day ++ rest)) := by
  simp [renderIsoDate]

/-- The ISO time text as the scanner's input shape. -/
theorem renderIsoTime_append (t : TimeOfDay) (rest : List Char) :
    renderIsoTime t ++ rest = padDigits 2 t.hour ++ ':' :: (padDigits 2 t.minute ++ ':' ::
      (padDigits 2 t.second ++ rest)) := by
  simp [renderIsoTime]

/-- The scanner finds the date of a rendered date. -/
theorem scanDate_render (d : CivilDate) (rest : List Char) :
    scanDate (renderIsoDate d ++ rest) = some ((d.year, d.month, d.day), rest) := by
  obtain ⟨h1, h2, h3⟩ := CivilDate.fields_lt d
  rw [renderIsoDate_append]
  exact scanDate_pad _ _ _ _ h1 h2 h3

/-- The scanner finds the time of a rendered time. -/
theorem scanTime_render (t : TimeOfDay) (rest : List Char) :
    scanTime (renderIsoTime t ++ rest) = some ((t.hour, t.minute, t.second), rest) := by
  obtain ⟨h1, h2, h3⟩ := TimeOfDay.fields_lt t
  rw [renderIsoTime_append]
  exact scanTime_pad _ _ _ _ h1 h2 h3

/-- The scanner finds all three parts of a rendered datetime. -/
theorem scanDatetime_render (d : CivilDate) (t : TimeOfDay) (f : Option Nat)
    (hf : ∀ x, f = some x → x < 10 ^ 7) :
    scanDatetime (renderIsoSecondDate d t ++ fractionText f) =
      some ((d.year, d.month, d.day), (t.hour, t.minute, t.second), f) := by
  have hcs : renderIsoSecondDate d t ++ fractionText f =
      renderIsoDate d ++ 'T' :: (renderIsoTime t ++ fractionText f) := by
    simp [renderIsoSecondDate]
  rw [hcs]
  simp only [scanDatetime, scanDate_render, Option.bind_some, expectChar_self, scanTime_render,
    scanFraction_pad f hf]

/-- A scanned datetime is the written form of its parts. -/
theorem scanDatetime_inv {cs : List Char} {y m d h mi s : Nat} {f : Option Nat}
    (hs : scanDatetime cs = some ((y, m, d), (h, mi, s), f)) :
    y < 10 ^ 4 ∧ m < 10 ^ 2 ∧ d < 10 ^ 2 ∧ h < 10 ^ 2 ∧ mi < 10 ^ 2 ∧ s < 10 ^ 2 ∧
      (∀ x, f = some x → x < 10 ^ 7) ∧
      cs = padDigits 4 y ++ '-' :: (padDigits 2 m ++ '-' :: (padDigits 2 d ++ 'T' ::
        (padDigits 2 h ++ ':' :: (padDigits 2 mi ++ ':' :: (padDigits 2 s ++ fractionText f))))) := by
  unfold scanDatetime at hs
  obtain ⟨⟨dd, c1⟩, h1, hs⟩ := Option.bind_eq_some_iff.1 hs
  obtain ⟨c2, h2, hs⟩ := Option.bind_eq_some_iff.1 hs
  obtain ⟨⟨tt, c3⟩, h3, hs⟩ := Option.bind_eq_some_iff.1 hs
  obtain ⟨f1, h4, hs⟩ := Option.bind_eq_some_iff.1 hs
  simp only [Option.some.injEq, Prod.mk.injEq] at hs
  obtain ⟨rfl, rfl, rfl⟩ := hs
  obtain ⟨hy, hm, hd, hdc⟩ := scanDate_inv h1
  obtain ⟨hh, hmi, hs', htc⟩ := scanTime_inv h3
  obtain ⟨hf, hfc⟩ := scanFraction_inv h4
  refine ⟨hy, hm, hd, hh, hmi, hs', hf, ?_⟩
  rw [hdc, expectChar_inv h2, htc, hfc]


/-- A running total `P` that adds `len (n + 1)` at each step does not decrease. -/
theorem total_mono {len P : Nat → Nat} (hP : ∀ n, P (n + 1) = P n + len (n + 1)) {a b : Nat}
    (h : a ≤ b) : P a ≤ P b := by
  obtain ⟨c, rfl⟩ := Nat.exists_eq_add_of_le h
  induction c with
  | zero => exact Nat.le_refl _
  | succ c ih =>
    have := hP (a + c)
    rw [← Nat.add_assoc, this]
    have := ih (Nat.le_add_right a c)
    omega

/-- The walk over the years ends in the year holding day `k`, and keeps the running total. -/
theorem yearScan_spec {len P : Nat → Nat} (hP : ∀ n, P (n + 1) = P n + len (n + 1)) :
    ∀ (fuel y k : Nat), 1 ≤ y → P (y - 1) + k < P (y - 1 + fuel) →
      y ≤ (yearScan len fuel y k).1 ∧ (yearScan len fuel y k).1 < y + fuel ∧
      (yearScan len fuel y k).2 < len (yearScan len fuel y k).1 ∧
      P ((yearScan len fuel y k).1 - 1) + (yearScan len fuel y k).2 = P (y - 1) + k := by
  intro fuel
  induction fuel with
  | zero => intro y k _ h; simp only [Nat.add_zero] at h; exfalso; omega
  | succ fuel ih =>
    intro y k hy h
    obtain ⟨y', rfl⟩ : ∃ y', y = y' + 1 := ⟨y - 1, by omega⟩
    have hs := hP y'
    have e1 : y' + 1 - 1 = y' := by omega
    have e2 : y' + (fuel + 1) = y' + 1 + fuel := by omega
    rw [e1, e2] at h
    rw [e1]
    unfold yearScan
    by_cases hk : k < len (y' + 1)
    · simp only [hk, ↓reduceIte]
      exact ⟨Nat.le_refl _, by omega, trivial, by rw [e1]⟩
    · simp only [hk, ↓reduceIte]
      have e3 : y' + 1 + 1 - 1 = y' + 1 := by omega
      have h2 : P (y' + 1 + 1 - 1) + (k - len (y' + 1)) < P (y' + 1 + 1 - 1 + fuel) := by
        rw [e3]
        omega
      obtain ⟨a, b, c, d⟩ := ih (y' + 1 + 1) (k - len (y' + 1)) (by omega) h2
      rw [e3] at d
      refine ⟨by omega, by omega, c, ?_⟩
      rw [d]
      omega

/-- The month walk is the year walk. -/
theorem monthScan_eq (len : Nat → Nat) :
    ∀ fuel m k, monthScan len fuel m k = yearScan len fuel m k := by
  intro fuel
  induction fuel with
  | zero => intro m k; rfl
  | succ fuel ih => intro m k; simp only [monthScan, yearScan, ih]

/-- The label of day `k` is a valid label of the calendar and adds back up to `k`. -/
theorem labelFromOffset_spec {yl : Nat → Nat} {ml : Nat → Nat → Nat} {P : Nat → Nat}
    {Q : Nat → Nat → Nat} (hP : ∀ n, P (n + 1) = P n + yl (n + 1)) (hP0 : P 0 = 0)
    (hQ : ∀ y n, Q y (n + 1) = Q y n + ml y (n + 1)) (hQ0 : ∀ y, Q y 0 = 0)
    (hQ12 : ∀ y, Q y 12 = yl y) {k : Nat} (hk : k < P 9999) :
    ∃ y m d, labelFromOffset yl ml k = (y, m, d) ∧ 1 ≤ y ∧ y ≤ 9999 ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧
      d ≤ ml y m ∧ k = P (y - 1) + Q y (m - 1) + (d - 1) := by
  have hmono := total_mono hP (show 9999 ≤ 10000 by omega)
  obtain ⟨y1, y2, y3, y4⟩ := yearScan_spec hP 10000 1 k (Nat.le_refl _)
    (by simp only [Nat.sub_self, hP0, Nat.zero_add]; omega)
  simp only [Nat.sub_self, hP0, Nat.zero_add] at y4
  generalize hs : yearScan yl 10000 1 k = s at y1 y2 y3 y4
  obtain ⟨y, r⟩ := s
  simp only at y1 y2 y3 y4
  have hy9999 : y ≤ 9999 := by
    by_cases h : y ≤ 9999
    · exact h
    · have := total_mono hP (show 9999 ≤ y - 1 by omega)
      omega
  have hr : r < Q y 12 := by rw [hQ12]; exact y3
  obtain ⟨m1, m2, m3, m4⟩ := yearScan_spec (len := ml y) (hQ y) 12 1 r (Nat.le_refl _)
    (by simp only [Nat.sub_self, hQ0, Nat.zero_add]; omega)
  simp only [Nat.sub_self, hQ0, Nat.zero_add] at m4
  rw [← monthScan_eq] at m1 m2 m3 m4
  generalize hm : monthScan (ml y) 12 1 r = t at m1 m2 m3 m4
  obtain ⟨m, o⟩ := t
  simp only at m1 m2 m3 m4
  refine ⟨y, m, o + 1, ?_, y1, hy9999, m1, by omega, by omega, m3, ?_⟩
  · unfold labelFromOffset
    rw [hs]
    simp only [hm]
  · simp only [Nat.add_sub_cancel]
    omega

/-- The day count of a Gregorian date in closed form. -/
theorem refDays_closed (c : CivilDate) :
    refDays c = ((365 * (c.year - 1) + (c.year - 1) / 4 - (c.year - 1) / 100 +
        (c.year - 1) / 400 : Nat) : Int) +
      ((if c.month ≤ 2 then 31 * (c.month - 1) else 59 + (153 * (c.month - 3) + 2) / 5) +
        (if c.year % 4 = 0 ∧ (c.year % 100 ≠ 0 ∨ c.year % 400 = 0) ∧ 3 ≤ c.month then 1 else 0)
        : Nat) + c.day - 1 - 719162 := by
  unfold refDays
  rw [daysThroughMonth_closed c.year c.month c.month_pos c.month_le, daysThroughYear_closed]
  cases hb : isLeap c.year
  · have h' : ¬ (c.year % 4 = 0 ∧ (c.year % 100 ≠ 0 ∨ c.year % 400 = 0)) := fun hh => by
      have := (isLeap_iff _).2 hh
      rw [hb] at this
      cases this
    simp only [Bool.false_eq_true, false_and, ↓reduceIte]
    repeat' split
    all_goals omega
  · have h' := (isLeap_iff _).1 hb
    simp only [eq_self, true_and]
    repeat' split
    all_goals omega

/-- The day count of a Julian date in closed form. -/
theorem refJulianDays_closed (y m d : Nat) (hm1 : 1 ≤ m) (hm2 : m ≤ 12) :
    refJulianDays y m d = ((365 * (y - 1) + (y - 1) / 4 : Nat) : Int) +
      ((if m ≤ 2 then 31 * (m - 1) else 59 + (153 * (m - 3) + 2) / 5) +
        (if y % 4 = 0 ∧ 3 ≤ m then 1 else 0) : Nat) + d - 1 - 719164 := by
  unfold refJulianDays
  rw [daysThroughJulianMonth_closed y m hm1 hm2, daysThroughJulianYear_closed]

/-- The first day of the date range, as a number. -/
theorem refDays_firstDate : refDays firstDate = -719162 := by decide +kernel

/-- The last day of the date range, as a number. -/
theorem refDays_lastDate : refDays lastDate = 2932896 := by
  unfold refDays lastDate
  rw [daysThroughMonth_closed 9999 12 (by decide) (by decide), daysThroughYear_closed]
  have : ¬ isLeap 9999 = true := by decide
  simp only [this]
  decide

/-- The day of the calendar change, 1582-10-15. -/
theorem refDays_changeover :
    refDays ⟨1582, 10, 15, by decide, by decide, by decide, by decide, by decide, by decide⟩ =
      -141427 := by decide +kernel

/-- `minDay` is the first day of the date range. -/
theorem minDay_eq : minDay = refDays firstDate := by
  rw [refDays_firstDate]; rfl

/-- `maxDay` is the last day of the date range. -/
theorem maxDay_eq : maxDay = refDays lastDate := by
  rw [refDays_lastDate]; rfl

/-- Every Gregorian date lies in the date range. -/
theorem refDays_bounds (c : CivilDate) : -719162 ≤ refDays c ∧ refDays c ≤ 2932896 := by
  have := c.year_pos
  have := c.year_le
  have := c.month_pos
  have := c.month_le
  have := c.day_pos
  have := Nat.le_trans c.day_le (monthLen_le c.year c.month)
  rw [refDays_closed]
  constructor <;> (repeat' split) <;> omega

/-- A label is Julian exactly when it is not after 1582-10-04. -/
theorem julianLabel_iff {y m d : Nat} (hm : m < 10 ^ 2) (hd : d < 10 ^ 2) :
    isJulianLabel y m d = true ↔ labelKey y m d ≤ 15821004 := by
  simp only [isJulianLabel, labelKey, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq]
  omega

/-- The labels from 1582-10-15 on are the ones that are neither Julian nor in the gap. -/
theorem gregorianLabel_iff {y m d : Nat} (hm : m < 10 ^ 2) (hd : d < 10 ^ 2) :
    (isJulianLabel y m d = false ∧ isGapLabel y m d = false) ↔ 15821015 ≤ labelKey y m d := by
  simp only [isJulianLabel, isGapLabel, labelKey, Bool.or_eq_false_iff, Bool.and_eq_false_iff,
    decide_eq_false_iff_not]
  omega

/-- The scanner reads a label. -/
theorem scanDate_label {y m d : Nat} (hy : y < 10 ^ 4) (hm : m < 10 ^ 2) (hd : d < 10 ^ 2) :
    scanDate (renderLabel y m d) = some ((y, m, d), []) := by
  have := scanDate_pad y m d [] hy hm hd
  rw [List.append_nil] at this
  exact this

/-- A Julian label parses to its day, raised to the first day, if it exists. -/
theorem parseDate_label_julian {y m d : Nat} (hy : y < 10 ^ 4) (hm : m < 10 ^ 2) (hd : d < 10 ^ 2)
    (hj : isJulianLabel y m d = true) :
    parseDate (renderLabel y m d) =
      if 1 ≤ y ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧ d ≤ julianMonthLen y m then
        .ok (max minDay (daysFromJulian y m d))
      else .error .invalidDate := by
  simp only [parseDate, hybridDays, scanDate_label hy hm hd, hj, ↓reduceIte]

/-- A label in the gap is `invalidDate`. -/
theorem parseDate_label_gap {y m d : Nat} (hy : y < 10 ^ 4) (hm : m < 10 ^ 2) (hd : d < 10 ^ 2)
    (hj : isJulianLabel y m d = false) (hg : isGapLabel y m d = true) :
    parseDate (renderLabel y m d) = .error .invalidDate := by
  simp only [parseDate, hybridDays, scanDate_label hy hm hd, hj, hg, Bool.false_eq_true, ↓reduceIte]

/-- A Gregorian label that is not a date is `invalidDate`. -/
theorem parseDate_label_none {y m d : Nat} (hy : y < 10 ^ 4) (hm : m < 10 ^ 2) (hd : d < 10 ^ 2)
    (hj : isJulianLabel y m d = false) (hg : isGapLabel y m d = false)
    (ho : CivilDate.ofNat? y m d = none) :
    parseDate (renderLabel y m d) = .error .invalidDate := by
  simp only [parseDate, hybridDays, scanDate_label hy hm hd, hj, hg, ho, Bool.false_eq_true, ↓reduceIte]

/-- A date from 1582-10-15 on parses to its day count. -/
theorem parseDate_label_greg (c : CivilDate) (h : 15821015 ≤ labelKey c.year c.month c.day) :
    parseDate (renderLabel c.year c.month c.day) = .ok (refDays c) := by
  obtain ⟨hy, hm, hd⟩ := CivilDate.fields_lt c
  obtain ⟨hj, hg⟩ := (gregorianLabel_iff hm hd).2 h
  simp only [parseDate, hybridDays, scanDate_label hy hm hd, hj, hg, Bool.false_eq_true, ↓reduceIte,
    ofNat_self, Hdb.Proofs.daysFromCivilCorrect c]

/-- A rendered date from 1582-10-15 on parses to its day count: the scanner reads it and the
Gregorian branch applies. -/
theorem parseDate_render (d : CivilDate) (h : 15821015 ≤ labelKey d.year d.month d.day) :
    parseDate (renderIsoDate d) = .ok (refDays d) :=
  parseDate_label_greg d h

/-- A rendered time parses to its nanoseconds since midnight. -/
theorem parseTime_render (t : TimeOfDay) :
    parseTime (renderIsoTime t) = .ok (t.seconds * 1000000000) := by
  have h := scanTime_render t []
  rw [List.append_nil] at h
  simp only [parseTime, h, timeOfNat_self, nanosPerSecond]

/-- A rendered datetime parses to the exact nanosecond count, or `outOfRange`. -/
theorem parseDatetime_render (d : CivilDate) (t : TimeOfDay) (f : Option Nat)
    (hf : ∀ x, f = some x → x < 10 ^ 7) :
    parseDatetime (renderIsoSecondDate d t ++ fractionText f) =
      datetimeOutcome (exactNs d t (f.getD 0)) := by
  simp only [parseDatetime, scanDatetime_render d t f hf, ofNat_self, timeOfNat_self,
    Hdb.Proofs.daysFromCivilCorrect d]
  unfold datetimeOutcome exactNs nanosPerSecond
  have hfit : ∀ x, (fitsBits 64 x = true) = Fits 64 x := fun x => propext (fitsBits_iff 64 x)
  simp only [hfit, Int.natCast_mul]
  rfl

/-- FR-009-009: proof of `Hdb.Spec.parseRenderIsoDate`. -/
theorem parseRenderIsoDate : Hdb.Spec.parseRenderIsoDate := fun d h => parseDate_render d h

/-- FR-009-009: proof of `Hdb.Spec.parseRenderIsoTime`. -/
theorem parseRenderIsoTime : Hdb.Spec.parseRenderIsoTime := parseTime_render

/-- FR-009-009: proof of `Hdb.Spec.parseRenderIsoSecondDate`. -/
theorem parseRenderIsoSecondDate : Hdb.Spec.parseRenderIsoSecondDate := by
  intro d t
  have h := parseDatetime_render d t none (by simp)
  simpa [fractionText] using h

/-- FR-009-009: proof of `Hdb.Spec.parseRenderIsoLongDate`. -/
theorem parseRenderIsoLongDate : Hdb.Spec.parseRenderIsoLongDate := by
  intro d t f hf
  have h := parseDatetime_render d t (some f) (fun x hx => Option.some.inj hx ▸ hf)
  simpa [fractionText, renderIsoLongDate] using h

/-- The fields of a parsed date text: its label, and either the Julian reading or a Gregorian date. -/
theorem parseDate_ok_cases {cs : List Char} {n : Int} (h : parseDate cs = .ok n) :
    ∃ y m d : Nat, y < 10 ^ 4 ∧ m < 10 ^ 2 ∧ d < 10 ^ 2 ∧ cs = renderLabel y m d ∧
      ((isJulianLabel y m d = true ∧ 1 ≤ y ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧ d ≤ julianMonthLen y m ∧
          n = max minDay (daysFromJulian y m d)) ∨
        (isJulianLabel y m d = false ∧ isGapLabel y m d = false ∧
          ∃ c : CivilDate, c.year = y ∧ c.month = m ∧ c.day = d ∧ n = refDays c)) := by
  cases hs : scanDate cs with
  | none => simp [parseDate, hs] at h
  | some p =>
    obtain ⟨⟨y, m, d⟩, rest⟩ := p
    cases rest with
    | cons c cs' => simp [parseDate, hs] at h
    | nil =>
      obtain ⟨hy, hm, hd, hcs⟩ := scanDate_inv hs
      refine ⟨y, m, d, hy, hm, hd, by rw [hcs, renderLabel, List.append_nil], ?_⟩
      cases hj : isJulianLabel y m d
      · cases hg : isGapLabel y m d
        · cases ho : CivilDate.ofNat? y m d with
          | none => simp [parseDate, hybridDays, hs, hj, hg, ho] at h
          | some date =>
            obtain ⟨rfl, rfl, rfl⟩ := ofNat_inv ho
            refine Or.inr ⟨rfl, rfl, date, rfl, rfl, rfl, ?_⟩
            simp only [parseDate, hybridDays, hs, hj, hg, ho, Bool.false_eq_true, ↓reduceIte,
              Hdb.Proofs.daysFromCivilCorrect date, Except.ok.injEq] at h
            exact h.symm
        · simp [parseDate, hybridDays, hs, hj, hg] at h
      · by_cases hv : 1 ≤ y ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧ d ≤ julianMonthLen y m
        · simp only [parseDate, hybridDays, hs, hj, hv, and_self, ↓reduceIte, Except.ok.injEq] at h
          exact Or.inl ⟨rfl, hv.1, hv.2.1, hv.2.2.1, hv.2.2.2.1, hv.2.2.2.2, h.symm⟩
        · simp [parseDate, hybridDays, hs, hj, hv] at h

/-- FR-009-009: proof of `Hdb.Spec.parseDateOnlyRendered`. -/
theorem parseDateOnlyRendered : Hdb.Spec.parseDateOnlyRendered := by
  intro cs n h
  obtain ⟨y, m, d, hy, hm, hd, hcs, hc⟩ := parseDate_ok_cases h
  rcases hc with ⟨hj, h1, h2, h3, h4, h5, hn⟩ | ⟨hj, hg, c, rfl, rfl, rfl, hn⟩
  · refine ⟨y, m, d, refJulianDays y m d, hcs, Or.inl ⟨(julianLabel_iff hm hd).1 hj, h1, h2, h3,
      h4, h5, rfl⟩, ?_⟩
    rw [hn, daysFromJulian_correct y m d h1 h2 h3, minDay_eq]
  · refine ⟨c.year, c.month, c.day, refDays c, hcs, Or.inr ⟨c,
      (gregorianLabel_iff hm hd).1 ⟨hj, hg⟩, rfl, rfl, rfl, rfl⟩, ?_⟩
    rw [hn, refDays_firstDate]
    have := (refDays_bounds c).1
    omega

/-- FR-009-009: proof of `Hdb.Spec.parseDateRange`. -/
theorem parseDateRange : Hdb.Spec.parseDateRange := by
  intro cs n h
  obtain ⟨y, m, d, hy, hm, hd, hcs, hc⟩ := parseDate_ok_cases h
  rw [refDays_firstDate, refDays_lastDate]
  rcases hc with ⟨hj, h1, h2, h3, h4, h5, hn⟩ | ⟨hj, hg, c, rfl, rfl, rfl, hn⟩
  · have hk := (julianLabel_iff hm hd).1 hj
    unfold labelKey at hk
    rw [hn]
    unfold daysFromJulian minDay
    dsimp only
    omega
  · rw [hn]
    exact refDays_bounds c

/-- FR-009-009: proof of `Hdb.Spec.parseDateSaturates`. -/
theorem parseDateSaturates : Hdb.Spec.parseDateSaturates := by
  intro y m d n0 hI hlt
  rw [refDays_firstDate] at hlt ⊢
  rcases hI with ⟨hk, h1, h2, h3, h4, h5, hn⟩ | ⟨c, hk, rfl, rfl, rfl, hn⟩
  · have hy : y < 10 ^ 4 := by unfold labelKey at hk; omega
    have hm : m < 10 ^ 2 := by omega
    have hd : d < 10 ^ 2 := by have := julianMonthLen_le y m; omega
    have hj := (julianLabel_iff hm hd).2 hk
    have hc := hlt
    rw [hn, refJulianDays_closed y m d h2 h3] at hc
    refine ⟨?_, ?_⟩
    · rw [parseDate_label_julian hy hm hd hj]
      simp only [h1, h2, h3, h4, h5, and_self, ↓reduceIte]
      rw [daysFromJulian_correct y m d h1 h2 h3, ← hn]
      have : max minDay n0 = -719162 := by unfold minDay; omega
      rw [this]
    · repeat' split at hc
      all_goals omega
  · have := (refDays_bounds c).1
    omega

/-- FR-009-009: proof of `Hdb.Spec.parseDateInvalid`. -/
theorem parseDateInvalid : Hdb.Spec.parseDateInvalid := by
  intro y m d hy hm hd hno
  by_cases hj : isJulianLabel y m d = true
  · rw [parseDate_label_julian hy hm hd hj]
    by_cases hv : 1 ≤ y ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧ d ≤ julianMonthLen y m
    · exfalso
      exact hno ⟨refJulianDays y m d, Or.inl ⟨(julianLabel_iff hm hd).1 hj, hv.1, hv.2.1,
        hv.2.2.1, hv.2.2.2.1, hv.2.2.2.2, rfl⟩⟩
    · simp only [hv, ↓reduceIte]
  · have hj' : isJulianLabel y m d = false := by simpa using hj
    by_cases hg : isGapLabel y m d = true
    · exact parseDate_label_gap hy hm hd hj' hg
    · have hg' : isGapLabel y m d = false := by simpa using hg
      cases ho : CivilDate.ofNat? y m d with
      | none => exact parseDate_label_none hy hm hd hj' hg' ho
      | some c =>
        obtain ⟨e1, e2, e3⟩ := ofNat_inv ho
        exact absurd ⟨refDays c, Or.inr ⟨c, (gregorianLabel_iff hm hd).1 ⟨hj', hg'⟩, e1, e2, e3,
          rfl⟩⟩ hno

/-- A Gregorian date whose label precedes 1582-10-15 is before the calendar change. -/
theorem refDays_lt_changeover (c : CivilDate) (h : labelKey c.year c.month c.day < 15821015) :
    refDays c < -141427 := by
  have := c.year_pos
  have := c.month_pos
  have := c.month_le
  have := c.day_pos
  have := Nat.le_trans c.day_le (monthLen_le c.year c.month)
  rw [refDays_closed]
  unfold labelKey at h
  by_cases hy : c.year ≤ 1581
  · have hP := total_mono (len := yearLen) (P := daysThroughYear) (fun _ => rfl)
      (show c.year - 1 ≤ 1580 by omega)
    rw [daysThroughYear_closed, daysThroughYear_closed] at hP
    repeat' split
    all_goals omega
  · have hy' : c.year = 1582 := by omega
    repeat' split
    all_goals omega

/-- A Julian date whose label follows 1582-10-04 is after the last Julian day. -/
theorem refJulianDays_gt_changeover (y m d : Nat) (hy : 1 ≤ y) (hm1 : 1 ≤ m) (hm2 : m ≤ 12)
    (hd : 1 ≤ d) (hd2 : d ≤ 31) (h : 15821005 ≤ labelKey y m d) :
    -141428 < refJulianDays y m d := by
  rw [refJulianDays_closed y m d hm1 hm2]
  unfold labelKey at h
  by_cases hy2 : 1583 ≤ y
  · have hP := total_mono (len := julianYearLen) (P := daysThroughJulianYear) (fun _ => rfl)
      (show 1582 ≤ y - 1 by omega)
    rw [daysThroughJulianYear_closed, daysThroughJulianYear_closed] at hP
    repeat' split
    all_goals omega
  · have hy' : y = 1582 := by omega
    repeat' split
    all_goals omega

/-- The twelve Gregorian months add up to the year. -/
theorem daysThroughMonth_twelve (y : Nat) : daysThroughMonth y 12 = yearLen y := by
  cases hb : isLeap y <;> simp [daysThroughMonth, monthLen, yearLen, hb]

/-- The twelve Julian months add up to the Julian year. -/
theorem daysThroughJulianMonth_twelve (y : Nat) :
    daysThroughJulianMonth y 12 = julianYearLen y := by
  cases hb : isJulianLeap y <;> simp [daysThroughJulianMonth, julianMonthLen, julianYearLen, hb]

/-- The label of a day from 1582-10-15 on parses back to the day. -/
theorem parseDate_gregorian_label (n : Int) (h1 : -141427 ≤ n) (h2 : n ≤ 2932896) :
    parseDate (renderLabel (labelFromOffset yearLen monthLen (n + 719162).toNat).1
      (labelFromOffset yearLen monthLen (n + 719162).toNat).2.1
      (labelFromOffset yearLen monthLen (n + 719162).toNat).2.2) = .ok n := by
  obtain ⟨y, m, d, hlab, a1, a2, a3, a4, a5, a6, a7⟩ :=
    labelFromOffset_spec (yl := yearLen) (ml := monthLen) (P := daysThroughYear)
      (Q := daysThroughMonth) (fun _ => rfl) rfl (fun _ _ => rfl) (fun _ => rfl)
      daysThroughMonth_twelve (k := (n + 719162).toNat) (by rw [daysThroughYear_closed]; omega)
  rw [hlab]
  dsimp only
  have hr : refDays ⟨y, m, d, a1, a2, a3, a4, a5, a6⟩ = n := by
    unfold refDays
    dsimp only
    omega
  have hk : 15821015 ≤ labelKey y m d := by
    refine Classical.byContradiction fun hlt => ?_
    have := refDays_lt_changeover ⟨y, m, d, a1, a2, a3, a4, a5, a6⟩ (Nat.lt_of_not_le hlt)
    omega
  have := parseDate_label_greg ⟨y, m, d, a1, a2, a3, a4, a5, a6⟩ hk
  rw [hr] at this
  exact this

/-- The label of a day before 1582-10-15 parses back to the day. -/
theorem parseDate_julian_label (n : Int) (h1 : -719162 ≤ n) (h2 : n ≤ -141428) :
    parseDate (renderLabel (labelFromOffset julianYearLen julianMonthLen (n + 719164).toNat).1
      (labelFromOffset julianYearLen julianMonthLen (n + 719164).toNat).2.1
      (labelFromOffset julianYearLen julianMonthLen (n + 719164).toNat).2.2) = .ok n := by
  obtain ⟨y, m, d, hlab, a1, a2, a3, a4, a5, a6, a7⟩ :=
    labelFromOffset_spec (yl := julianYearLen) (ml := julianMonthLen)
      (P := daysThroughJulianYear) (Q := daysThroughJulianMonth) (fun _ => rfl) rfl
      (fun _ _ => rfl) (fun _ => rfl) daysThroughJulianMonth_twelve
      (k := (n + 719164).toNat) (by rw [daysThroughJulianYear_closed]; omega)
  rw [hlab]
  dsimp only
  have hr : refJulianDays y m d = n := by
    unfold refJulianDays
    omega
  have hm : m < 10 ^ 2 := by omega
  have hd : d < 10 ^ 2 := by have := julianMonthLen_le y m; omega
  have hj : isJulianLabel y m d = true := by
    refine (julianLabel_iff hm hd).2 ?_
    refine Classical.byContradiction fun hlt => ?_
    have := refJulianDays_gt_changeover y m d a1 a3 a4 a5 (by have := julianMonthLen_le y m; omega) (by omega)
    omega
  rw [parseDate_label_julian (by omega) hm hd hj]
  simp only [a1, a3, a4, a5, a6, and_self, ↓reduceIte]
  rw [daysFromJulian_correct y m d a1 a3 a4, hr]
  have : max minDay n = n := by unfold minDay; omega
  rw [this]

/-- FR-009-008: proof of `Hdb.Spec.civilFromDaysInverse`. -/
theorem civilFromDaysInverse : Hdb.Spec.civilFromDaysInverse := by
  intro n h1 h2
  rw [refDays_firstDate] at h1
  rw [refDays_lastDate] at h2
  unfold renderHybrid labelOfDay
  by_cases hc : refDays ⟨1582, 10, 15, by decide, by decide, by decide, by decide, by decide,
      by decide⟩ ≤ n
  · rw [refDays_changeover] at hc
    simp only [refDays_changeover, hc, ↓reduceIte]
    exact parseDate_gregorian_label n hc h2
  · rw [refDays_changeover] at hc
    simp only [refDays_changeover, hc, ↓reduceIte]
    exact parseDate_julian_label n h1 (by omega)

/-- FR-009-009: proof of `Hdb.Spec.parseTimeOnlyRendered`. -/
theorem parseTimeOnlyRendered : Hdb.Spec.parseTimeOnlyRendered := by
  intro cs n h
  cases hs : scanTime cs with
  | none => simp [parseTime, hs] at h
  | some p =>
    obtain ⟨⟨hh, m, s⟩, rest⟩ := p
    cases rest with
    | cons c cs' => simp [parseTime, hs] at h
    | nil =>
      cases ho : TimeOfDay.ofNat? hh m s with
      | none => simp [parseTime, hs, ho] at h
      | some t =>
        obtain ⟨rfl, rfl, rfl⟩ := timeOfNat_inv ho
        simp only [parseTime, hs, ho, nanosPerSecond] at h
        cases h
        obtain ⟨_, _, _, hcs⟩ := scanTime_inv hs
        exact ⟨t, by rw [hcs, ← renderIsoTime_append, List.append_nil], rfl⟩

/-- An accepted-or-range-rejected datetime text is the render of a date, time and fraction, and
the parser returns the outcome for its exact count. -/
theorem parseDatetime_inv (cs : List Char) (r : Except TemporalError Int)
    (h : parseDatetime cs = r) (h1 : r ≠ .error .malformed) (h2 : r ≠ .error .invalidDate)
    (h3 : r ≠ .error .invalidTime) :
    ∃ (d : CivilDate) (t : TimeOfDay) (f : Option Nat), (∀ x, f = some x → x < 10 ^ 7) ∧
      cs = renderIsoSecondDate d t ++ fractionText f ∧
      r = datetimeOutcome (exactNs d t (f.getD 0)) := by
  cases hs : scanDatetime cs with
  | none => simp [parseDatetime, hs] at h; exact absurd h.symm h1
  | some p =>
    obtain ⟨⟨y, m, d⟩, ⟨hh, mi, s⟩, f⟩ := p
    obtain ⟨_, _, _, _, _, _, hf, hcs⟩ := scanDatetime_inv hs
    cases hd : CivilDate.ofNat? y m d with
    | none => simp [parseDatetime, hs, hd] at h; exact absurd h.symm h2
    | some date =>
      cases ht : TimeOfDay.ofNat? hh mi s with
      | none => simp [parseDatetime, hs, hd, ht] at h; exact absurd h.symm h3
      | some t =>
        obtain ⟨rfl, rfl, rfl⟩ := ofNat_inv hd
        obtain ⟨rfl, rfl, rfl⟩ := timeOfNat_inv ht
        have hcs' : cs = renderIsoSecondDate date t ++ fractionText f := by
          rw [hcs]; simp [renderIsoSecondDate, renderIsoDate, renderIsoTime]
        refine ⟨date, t, f, hf, hcs', ?_⟩
        rw [← h, hcs', parseDatetime_render date t f hf]

/-- A datetime text is accepted only if it is an ISO render and the count fits. -/
theorem parseDatetime_ok (cs : List Char) (n : Int) (h : parseDatetime cs = .ok n) :
    Fits 64 n ∧ IsDatetimeRender cs n := by
  obtain ⟨d, t, f, hf, hcs, hr⟩ :=
    parseDatetime_inv cs _ h (by simp) (by simp) (by simp)
  unfold datetimeOutcome at hr
  split at hr
  · rename_i hfit
    cases hr
    refine ⟨hfit, ?_⟩
    cases f with
    | none =>
      left
      exact ⟨d, t, by simpa [fractionText] using hcs, rfl⟩
    | some x =>
      right
      exact ⟨d, t, x, hf x rfl, by simpa [fractionText, renderIsoLongDate] using hcs, rfl⟩
  · cases hr

/-- FR-009-009: proof of `Hdb.Spec.parseDatetimeOnlyRendered`. -/
theorem parseDatetimeOnlyRendered : Hdb.Spec.parseDatetimeOnlyRendered := parseDatetime_ok

/-- A rendered text with a count that does not fit is rejected as `outOfRange`. -/
theorem outOfRange_of_render (cs : List Char) (n : Int) (hr : IsDatetimeRender cs n)
    (hn : ¬ Fits 64 n) : parseDatetime cs = .error .outOfRange := by
  rcases hr with ⟨d, t, hcs, rfl⟩ | ⟨d, t, f, hf, hcs, rfl⟩
  · have := parseRenderIsoSecondDate d t
    rw [hcs, this]
    simp [datetimeOutcome, hn]
  · have := parseRenderIsoLongDate d t f hf
    rw [hcs, this]
    simp [datetimeOutcome, hn]

/-- FR-009-010: proof of `Hdb.Spec.parseDatetimeRange`. -/
theorem parseDatetimeRange : Hdb.Spec.parseDatetimeRange := by
  refine ⟨fun cs n h => (parseDatetime_ok cs n h).1, fun cs => ⟨?_, ?_⟩⟩
  · intro h
    obtain ⟨d, t, f, hf, hcs, hr⟩ :=
      parseDatetime_inv cs _ h (by simp) (by simp) (by simp)
    unfold datetimeOutcome at hr
    split at hr
    · cases hr
    · rename_i hfit
      refine ⟨exactNs d t (f.getD 0), ?_, hfit⟩
      cases f with
      | none =>
        left
        exact ⟨d, t, by simpa [fractionText] using hcs, rfl⟩
      | some x =>
        right
        exact ⟨d, t, x, hf x rfl, by simpa [fractionText, renderIsoLongDate] using hcs, rfl⟩
  · rintro ⟨n, hr, hn⟩
    exact outOfRange_of_render cs n hr hn

end Hdb.Proofs
