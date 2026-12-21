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

/-- A rendered date parses to its day count. -/
theorem parseDate_render (d : CivilDate) : parseDate (renderIsoDate d) = .ok (refDays d) := by
  have h := scanDate_render d []
  rw [List.append_nil] at h
  simp only [parseDate, h, ofNat_self, Hdb.Proofs.daysFromCivilCorrect d]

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
theorem parseRenderIsoDate : Hdb.Spec.parseRenderIsoDate := parseDate_render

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

/-- FR-009-009: proof of `Hdb.Spec.parseDateOnlyRendered`. -/
theorem parseDateOnlyRendered : Hdb.Spec.parseDateOnlyRendered := by
  intro cs n h
  cases hs : scanDate cs with
  | none => simp [parseDate, hs] at h
  | some p =>
    obtain ⟨⟨y, m, d⟩, rest⟩ := p
    cases rest with
    | cons c cs' => simp [parseDate, hs] at h
    | nil =>
      cases ho : CivilDate.ofNat? y m d with
      | none => simp [parseDate, hs, ho] at h
      | some date =>
        obtain ⟨rfl, rfl, rfl⟩ := ofNat_inv ho
        simp only [parseDate, hs, ho, Hdb.Proofs.daysFromCivilCorrect date] at h
        cases h
        obtain ⟨_, _, _, hcs⟩ := scanDate_inv hs
        exact ⟨date, by rw [hcs, ← renderIsoDate_append, List.append_nil], rfl⟩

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
