import Hdb.Spec.TimestampMicros
import Hdb.Proofs.Temporal

/-!
# Proofs: Microsecond timestamps (spec 011 FR-003)

`hybridDays` is read off the `parseDate` theorems of 009, since `parseDate` of a written label is
`hybridDays` of its fields. A well-shaped text then reduces to the day and the time of day.
-/

namespace Hdb.Proofs
open Hdb.Model Hdb.Spec

/-- `parseDate` of a written label is `hybridDays` of its fields. -/
theorem parseDate_label {y m d : Nat} (hy : y < 10 ^ 4) (hm : m < 10 ^ 2) (hd : d < 10 ^ 2) :
    parseDate (renderLabel y m d) = hybridDays y m d := by
  simp only [parseDate, scanDate_label hy hm hd]

/-- A label of an existing day has fields that fit the scanner. -/
theorem hybridLabel_fields {y m d : Nat} {n0 : Int} (h : IsHybridLabel y m d n0) :
    y < 10 ^ 4 ∧ m < 10 ^ 2 ∧ d < 10 ^ 2 := by
  rcases h with ⟨hk, _, _, _, _, h5, _⟩ | ⟨c, _, rfl, rfl, rfl, _⟩
  · unfold labelKey at hk
    have := julianMonthLen_le y m
    omega
  · exact CivilDate.fields_lt c

/-- The day of an existing label, raised to the first day. -/
theorem hybridDays_label {y m d : Nat} {n0 : Int} (h : IsHybridLabel y m d n0) :
    hybridDays y m d = .ok (max (refDays firstDate) n0) := by
  obtain ⟨hy, hm, hd⟩ := hybridLabel_fields h
  rw [← parseDate_label hy hm hd]
  rcases h with ⟨hk, h1, h2, h3, h4, h5, hn⟩ | ⟨c, hk, rfl, rfl, rfl, hn⟩
  · rw [parseDate_label_julian hy hm hd ((julianLabel_iff hm hd).2 hk)]
    simp only [h1, h2, h3, h4, h5, and_self, ↓reduceIte]
    rw [daysFromJulian_correct y m d h1 h2 h3, ← hn, minDay_eq]
  · rw [parseDate_label_greg c hk, hn, refDays_firstDate]
    have := (refDays_bounds c).1
    congr 1
    omega

/-- A day `hybridDays` accepts is the day of an existing label, within the date range. -/
theorem hybridDays_ok {y m d : Nat} {days : Int} (hy : y < 10 ^ 4) (hm : m < 10 ^ 2)
    (hd : d < 10 ^ 2) (h : hybridDays y m d = .ok days) :
    (∃ n0, IsHybridLabel y m d n0 ∧ days = max (refDays firstDate) n0) ∧
      -719162 ≤ days ∧ days ≤ 2932896 := by
  rw [← parseDate_label hy hm hd] at h
  have hr := parseDateRange _ _ h
  rw [refDays_firstDate, refDays_lastDate] at hr
  refine ⟨?_, hr⟩
  by_cases hex : ∃ n0, IsHybridLabel y m d n0
  · obtain ⟨n0, hl⟩ := hex
    have := hybridDays_label hl
    rw [← parseDate_label hy hm hd, h] at this
    exact ⟨n0, hl, Except.ok.inj this⟩
  · rw [parseDateInvalid y m d hy hm hd hex] at h
    cases h

/-- `hybridDays` of scanned fields either succeeds or is `invalidDate`. -/
theorem hybridDays_cases {y m d : Nat} (hy : y < 10 ^ 4) (hm : m < 10 ^ 2) (hd : d < 10 ^ 2) :
    (∃ days, hybridDays y m d = .ok days) ∨ hybridDays y m d = .error .invalidDate := by
  by_cases h : ∃ n0, IsHybridLabel y m d n0
  · obtain ⟨n0, hl⟩ := h
    exact Or.inl ⟨_, hybridDays_label hl⟩
  · rw [← parseDate_label hy hm hd]
    exact Or.inr (parseDateInvalid y m d hy hm hd h)

/-- The written fraction of the statements is the scanner's. -/
theorem renderFraction_eq (f : Option Nat) : renderFraction f = fractionText f := by
  cases f <;> rfl

/-- The scanner reads every well-shaped text. -/
theorem scanDatetime_shape {y m d h mi s : Nat} {f : Option Nat} (hs : FitsShape y m d h mi s f) :
    scanDatetime (renderDatetime y m d h mi s f) = some ((y, m, d), (h, mi, s), f) := by
  obtain ⟨hy, hm, hd, hh, hmi, hss, hf⟩ := hs
  have hcs : renderDatetime y m d h mi s f =
      padDigits 4 y ++ '-' :: (padDigits 2 m ++ '-' :: (padDigits 2 d ++ 'T' ::
        (padDigits 2 h ++ ':' :: (padDigits 2 mi ++ ':' :: (padDigits 2 s ++ fractionText f))))) := by
    simp [renderDatetime, renderLabel, renderFraction_eq]
  rw [hcs]
  simp only [scanDatetime, scanDate_pad _ _ _ _ hy hm hd, Option.bind_some, expectChar_self,
    scanTime_pad _ _ _ _ hh hmi hss, scanFraction_pad f hf]

/-- What the scanner accepts is well shaped. -/
theorem shape_of_scan {cs : List Char} {y m d h mi s : Nat} {f : Option Nat}
    (hs : scanDatetime cs = some ((y, m, d), (h, mi, s), f)) :
    FitsShape y m d h mi s f ∧ cs = renderDatetime y m d h mi s f := by
  obtain ⟨hy, hm, hd, hh, hmi, hss, hf, hcs⟩ := scanDatetime_inv hs
  refine ⟨⟨hy, hm, hd, hh, hmi, hss, hf⟩, ?_⟩
  rw [hcs]
  simp [renderDatetime, renderLabel, renderFraction_eq]

/-- The parser on a well-shaped text of an existing day and time. -/
theorem parseTimestampMicros_ok {y m d : Nat} {n0 : Int} {t : TimeOfDay} {f : Option Nat}
    (hl : IsHybridLabel y m d n0) (hf : ∀ x, f = some x → x < 10 ^ 7) :
    ∃ v, parseTimestampMicros (renderDatetime y m d t.hour t.minute t.second f) = .ok v ∧
      IsMicrosOf (ticks100 n0 t f) v ∧
      -62135596800000000 ≤ v ∧ v ≤ 253402300799999999 ∧ Fits 64 v := by
  obtain ⟨hy, hm, hd⟩ := hybridLabel_fields hl
  obtain ⟨hh, hmi, hs⟩ := TimeOfDay.fields_lt t
  have hshape : FitsShape y m d t.hour t.minute t.second f := ⟨hy, hm, hd, hh, hmi, hs, hf⟩
  have hdays := hybridDays_label hl
  have hr := (hybridDays_ok hy hm hd hdays).2
  have hsec : 0 ≤ t.seconds ∧ t.seconds ≤ 86399 := by
    have := t.hour_le
    have := t.minute_le
    have := t.second_le
    unfold TimeOfDay.seconds
    omega
  have hfr : f.getD 0 < 10 ^ 7 := by
    cases f with
    | none => decide
    | some x => exact hf x rfl
  unfold ticks100 IsMicrosOf
  generalize hD : max (refDays firstDate) n0 = D at hdays hr ⊢
  generalize hv : D * 86400 * 1000000 +
    (t.seconds * 1000000000 + (f.getD 0 : Nat) * 100) / 1000 = v
  have hb : -62135596800000000 ≤ v ∧ v ≤ 253402300799999999 := by omega
  have hfit : Fits 64 v := by
    unfold Fits
    omega
  refine ⟨v, ?_, by omega, hb.1, hb.2, hfit⟩
  simp only [parseTimestampMicros, parseDatetimeLabel, scanDatetime_shape hshape, hdays,
    timeOfNat_self, nanosPerSecond, hv, (fitsBits_iff 64 v).2 hfit, ↓reduceIte]

/-- An existing day with a time out of range is `invalidTime`. -/
theorem timestampMicrosInvalidTime : Hdb.Spec.timestampMicrosInvalidTime := by
  intro y m d h mi s n0 f hshape hl ht
  have hn : TimeOfDay.ofNat? h mi s = none := by
    unfold TimeOfDay.ofNat?
    simp only [ht, ↓reduceDIte]
  simp only [parseTimestampMicros, parseDatetimeLabel, scanDatetime_shape hshape,
    hybridDays_label hl, hn]

/-- A label that denotes no day is `invalidDate`. -/
theorem timestampMicrosInvalidDate : Hdb.Spec.timestampMicrosInvalidDate := by
  intro y m d h mi s f hshape hno
  have hd : hybridDays y m d = .error .invalidDate := by
    rw [← parseDate_label hshape.1 hshape.2.1 hshape.2.2.1]
    exact parseDateInvalid y m d hshape.1 hshape.2.1 hshape.2.2.1 hno
  simp only [parseTimestampMicros, parseDatetimeLabel, scanDatetime_shape hshape, hd]

/-- Proof of `Hdb.Spec.timestampMicrosExact`. -/
theorem timestampMicrosExact : Hdb.Spec.timestampMicrosExact := by
  intro y m d n0 t f hl hf
  obtain ⟨v, h1, h2, _⟩ := parseTimestampMicros_ok (t := t) hl hf
  exact ⟨v, h1, h2⟩

/-- The outcome of a well-shaped text: an accepted label, or a date or time error. -/
theorem parseTimestampMicros_shape {y m d h mi s : Nat} {f : Option Nat}
    (hshape : FitsShape y m d h mi s f) :
    (∃ (n0 : Int) (t : TimeOfDay), IsHybridLabel y m d n0 ∧ t.hour = h ∧ t.minute = mi ∧
        t.second = s) ∨
      parseTimestampMicros (renderDatetime y m d h mi s f) = .error .invalidDate ∨
      parseTimestampMicros (renderDatetime y m d h mi s f) = .error .invalidTime := by
  by_cases hl : ∃ n0, IsHybridLabel y m d n0
  · obtain ⟨n0, hl⟩ := hl
    cases ht : TimeOfDay.ofNat? h mi s with
    | none =>
      refine Or.inr (Or.inr ?_)
      simp only [parseTimestampMicros, parseDatetimeLabel, scanDatetime_shape hshape,
        hybridDays_label hl, ht]
    | some t => exact Or.inl ⟨n0, t, hl, timeOfNat_inv ht⟩
  · exact Or.inr (Or.inl (timestampMicrosInvalidDate y m d h mi s f hshape hl))

/-- A text the scanner rejects is `malformed`. -/
theorem parseTimestampMicros_unscanned {cs : List Char} (h : scanDatetime cs = none) :
    parseTimestampMicros cs = .error .malformed := by
  simp only [parseTimestampMicros, parseDatetimeLabel, h]

/-- Every outcome of the parser: accepted with its label and bounds, or one of three errors. -/
theorem parseTimestampMicros_cases (cs : List Char) :
    (∃ (y m d : Nat) (n0 : Int) (t : TimeOfDay) (f : Option Nat) (v : Int),
        IsHybridLabel y m d n0 ∧ (∀ x, f = some x → x < 10 ^ 7) ∧
        cs = renderDatetime y m d t.hour t.minute t.second f ∧
        parseTimestampMicros cs = .ok v ∧ IsMicrosOf (ticks100 n0 t f) v ∧
        -62135596800000000 ≤ v ∧ v ≤ 253402300799999999 ∧ Fits 64 v) ∨
      (¬ IsDatetimeShape cs ∧ parseTimestampMicros cs = .error .malformed) ∨
      (IsDatetimeShape cs ∧ (parseTimestampMicros cs = .error .invalidDate ∨
        parseTimestampMicros cs = .error .invalidTime)) := by
  cases hs : scanDatetime cs with
  | none =>
    refine Or.inr (Or.inl ⟨?_, parseTimestampMicros_unscanned hs⟩)
    rintro ⟨y, m, d, h, mi, s, f, hshape, rfl⟩
    rw [scanDatetime_shape hshape] at hs
    cases hs
  | some p =>
    obtain ⟨⟨y, m, d⟩, ⟨h, mi, s⟩, f⟩ := p
    obtain ⟨hshape, rfl⟩ := shape_of_scan hs
    rcases parseTimestampMicros_shape hshape with ⟨n0, t, hl, rfl, rfl, rfl⟩ | he
    · have hf := hshape.2.2.2.2.2.2
      obtain ⟨v, h1, h2⟩ := parseTimestampMicros_ok (t := t) hl hf
      exact Or.inl ⟨y, m, d, n0, t, f, v, hl, hf, rfl, h1, h2⟩
    · exact Or.inr (Or.inr ⟨⟨y, m, d, h, mi, s, f, hshape, rfl⟩, he⟩)

/-- Proof of `Hdb.Spec.timestampMicrosOnlyLabels`. -/
theorem timestampMicrosOnlyLabels : Hdb.Spec.timestampMicrosOnlyLabels := by
  intro cs v hv
  rcases parseTimestampMicros_cases cs with
    ⟨y, m, d, n0, t, f, w, hl, hf, hcs, hw, hm, _⟩ | ⟨_, he⟩ | ⟨_, he | he⟩
  · rw [hv] at hw
    cases hw
    exact ⟨y, m, d, n0, t, f, hl, hf, hcs, hm⟩
  all_goals rw [hv] at he; cases he

/-- Proof of `Hdb.Spec.timestampMicrosRange`. -/
theorem timestampMicrosRange : Hdb.Spec.timestampMicrosRange := by
  refine ⟨fun cs v hv => ?_, fun cs hv => ?_⟩
  · rcases parseTimestampMicros_cases cs with
      ⟨_, _, _, _, _, _, w, _, _, _, hw, _, hb⟩ | ⟨_, he⟩ | ⟨_, he | he⟩
    · rw [hv] at hw
      cases hw
      exact hb
    all_goals rw [hv] at he; cases he
  · rcases parseTimestampMicros_cases cs with
      ⟨_, _, _, _, _, _, w, _, _, _, hw, _⟩ | ⟨_, he⟩ | ⟨_, he | he⟩
    all_goals simp [hv] at *

/-- Proof of `Hdb.Spec.timestampMicrosMalformed`. -/
theorem timestampMicrosMalformed : Hdb.Spec.timestampMicrosMalformed := by
  intro cs
  rcases parseTimestampMicros_cases cs with
    ⟨y, m, d, _, t, f, v, hl, hf, hcs, hw, _⟩ | ⟨hn, he⟩ | ⟨hs, he | he⟩
  · have hshape : IsDatetimeShape cs := by
      obtain ⟨hy, hm, hd⟩ := hybridLabel_fields hl
      obtain ⟨hh, hmi, hss⟩ := TimeOfDay.fields_lt t
      exact ⟨y, m, d, t.hour, t.minute, t.second, f, ⟨hy, hm, hd, hh, hmi, hss, hf⟩, hcs⟩
    simp [hw, hshape]
  · simp [he, hn]
  all_goals simp [he, hs]

end Hdb.Proofs
