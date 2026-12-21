import Hdb.Spec.Temporal

/-!
# Proofs: Civil day count (T1)

`daysThroughYear` has the closed form `365 n + n/4 - n/100 + n/400`, proved by induction (never by
evaluating the year sum, which would exceed the recursion depth). The twelve months are then a
finite case split; every remaining goal is linear arithmetic with literal division, which `omega`
decides.
-/

namespace Hdb.Proofs
open Hdb.Model Hdb.Spec

/-- The leap-year rule as arithmetic. -/
theorem isLeap_iff (y : Nat) : isLeap y = true ↔ (y % 4 = 0 ∧ (y % 100 ≠ 0 ∨ y % 400 = 0)) := by
  unfold isLeap
  simp only [Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, bne_iff_ne, ne_eq]

/-- Days in the years `1` to `n` in closed form. -/
theorem daysThroughYear_closed (n : Nat) :
    daysThroughYear n = 365 * n + n / 4 - n / 100 + n / 400 := by
  induction n with
  | zero => rfl
  | succ n ih =>
    unfold daysThroughYear yearLen
    rw [ih]
    cases hb : isLeap (n + 1)
    · have h' : ¬ ((n + 1) % 4 = 0 ∧ ((n + 1) % 100 ≠ 0 ∨ (n + 1) % 400 = 0)) :=
        fun hh => by have := (isLeap_iff _).2 hh; rw [hb] at this; cases this
      simp only [Bool.false_eq_true, ↓reduceIte]
      omega
    · have := (isLeap_iff (n + 1)).1 hb
      simp only [↓reduceIte]
      omega

/-- A month has at most 31 days. -/
theorem monthLen_le (y m : Nat) : monthLen y m ≤ 31 := by
  unfold monthLen
  split <;> first | omega | (split <;> omega)

/-- Days before month `m`: the Hinnant `(153 mp + 2) / 5` offset from March, plus the leap day. -/
theorem daysThroughMonth_closed (y m : Nat) (h1 : 1 ≤ m) (h2 : m ≤ 12) :
    daysThroughMonth y (m - 1) =
      (if m ≤ 2 then 31 * (m - 1) else 59 + (153 * (m - 3) + 2) / 5) +
        (if isLeap y = true ∧ 3 ≤ m then 1 else 0) := by
  have hm : m = 1 ∨ m = 2 ∨ m = 3 ∨ m = 4 ∨ m = 5 ∨ m = 6 ∨ m = 7 ∨ m = 8 ∨ m = 9 ∨ m = 10 ∨
      m = 11 ∨ m = 12 := by omega
  cases hb : isLeap y <;>
  rcases hm with rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl <;>
    simp [daysThroughMonth, monthLen, hb]

/-- The era arithmetic of the Hinnant formula is the closed form of the year count. -/
theorem era_eq (y : Nat) :
    y / 400 * 146097 + (y % 400 * 365 + y % 400 / 4 - y % 400 / 100) =
      365 * y + y / 4 - y / 100 + y / 400 := by omega

/-- The era arithmetic plus a day offset, as an integer. -/
theorem era_cast (n x : Nat) :
    ((n / 400 * 146097 + (n % 400 * 365 + n % 400 / 4 - n % 400 / 100 + x) : Nat) : Int) =
      ((365 * n + n / 4 - n / 100 + n / 400 : Nat) : Int) + x := by omega

/-- Passing a leap year adds one day to the closed form. -/
theorem step_leap (y : Nat) (h : (y + 1) % 4 = 0 ∧ ((y + 1) % 100 ≠ 0 ∨ (y + 1) % 400 = 0)) :
    (y + 1) / 4 + y / 100 + (y + 1) / 400 = y / 4 + (y + 1) / 100 + y / 400 + 1 := by omega

/-- Passing a common year adds no leap day to the closed form. -/
theorem step_common (y : Nat)
    (h : ¬ ((y + 1) % 4 = 0 ∧ ((y + 1) % 100 ≠ 0 ∨ (y + 1) % 400 = 0))) :
    (y + 1) / 4 + y / 100 + (y + 1) / 400 = y / 4 + (y + 1) / 100 + y / 400 := by omega

/-- FR-009-008: the Hinnant day count equals the naive reference. -/
theorem daysFromCivilCorrect : Hdb.Spec.daysFromCivilCorrect := by
  intro d
  rcases d with ⟨year, month, day, h1, h2, h3, h4, h5, h6⟩
  have hd := Nat.le_trans h6 (monthLen_le year month)
  unfold daysFromCivil refDays
  rw [daysThroughMonth_closed year month h3 h4, daysThroughYear_closed]
  have hL := isLeap_iff year
  obtain ⟨y, rfl⟩ : ∃ y, year = y + 1 := ⟨year - 1, by omega⟩
  have e0 := era_eq y
  have e1 := era_eq (y + 1)
  dsimp only
  have cls : ((y + 1) % 4 = 0 ∧ ((y + 1) % 100 ≠ 0 ∨ (y + 1) % 400 = 0)) ∨
      ¬ ((y + 1) % 4 = 0 ∧ ((y + 1) % 100 ≠ 0 ∨ (y + 1) % 400 = 0)) := Classical.em _
  by_cases hm2 : month ≤ 2
  · have hm2' : ¬ month > 2 := by omega
    have hn3 : ¬ (isLeap (y + 1) = true ∧ 3 ≤ month) := fun h => by omega
    simp only [hm2, hm2', Nat.add_zero, ↓reduceIte, Nat.add_sub_cancel, hn3]
    split
    · clear hL cls e1 hn3 h6 hd
      simp only [Option.some.injEq]
      omega
    · rename_i hg
      exfalso
      apply hg
      clear hL cls e0 e1 hn3 h6
      repeat' apply And.intro
      all_goals omega
  · have hm2' : month > 2 := by omega
    simp only [hm2, hm2', ↓reduceIte, Nat.add_sub_cancel, show 3 ≤ month by omega, and_true]
    rcases cls with hc | hc
    · have hl := hL.2 hc
      have s0 := step_leap y hc
      simp only [hl, ↓reduceIte]
      split
      · clear hL e0 h6 hc hl hd
        simp only [Option.some.injEq]
        omega
      · rename_i hg
        exfalso
        apply hg
        clear hL e0 e1 h6 hc s0 hl
        repeat' apply And.intro
        all_goals omega
    · have hl : ¬ isLeap (y + 1) = true := fun h => hc (hL.1 h)
      have s0 := step_common y hc
      simp only [hl, Bool.false_eq_true, ↓reduceIte]
      split
      · clear hL e0 e1 h6 hc hl hd
        simp only [Option.some.injEq]
        rw [era_cast]
        omega
      · rename_i hg
        exfalso
        apply hg
        clear hL e0 e1 h6 hc s0 hl
        repeat' apply And.intro
        all_goals omega

/-- Days in the Julian years `1` to `n` in closed form. -/
theorem daysThroughJulianYear_closed (n : Nat) : daysThroughJulianYear n = 365 * n + n / 4 := by
  induction n with
  | zero => rfl
  | succ n ih =>
    unfold daysThroughJulianYear julianYearLen isJulianLeap
    rw [ih]
    by_cases h : (n + 1) % 4 = 0
    · simp only [h, decide_true, ↓reduceIte]
      omega
    · simp only [h, decide_false, Bool.false_eq_true, ↓reduceIte]
      omega

/-- A Julian month has at most 31 days. -/
theorem julianMonthLen_le (y m : Nat) : julianMonthLen y m ≤ 31 := by
  unfold julianMonthLen
  split <;> first | omega | (split <;> omega)

/-- Days before month `m` of a Julian year, in closed form; the leap day counts from March. -/
theorem daysThroughJulianMonth_closed (y m : Nat) (h1 : 1 ≤ m) (h2 : m ≤ 12) :
    daysThroughJulianMonth y (m - 1) =
      (if m ≤ 2 then 31 * (m - 1) else 59 + (153 * (m - 3) + 2) / 5) +
        (if y % 4 = 0 ∧ 3 ≤ m then 1 else 0) := by
  have hm : m = 1 ∨ m = 2 ∨ m = 3 ∨ m = 4 ∨ m = 5 ∨ m = 6 ∨ m = 7 ∨ m = 8 ∨ m = 9 ∨ m = 10 ∨
      m = 11 ∨ m = 12 := by omega
  by_cases hb : y % 4 = 0 <;>
  rcases hm with rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl | rfl <;>
    simp [daysThroughJulianMonth, julianMonthLen, isJulianLeap, hb]

/-- The Julian-day-number formula equals the naive reference on the Julian calendar. -/
theorem daysFromJulian_correct (y m d : Nat) (h1 : 1 ≤ y) (hm1 : 1 ≤ m) (hm2 : m ≤ 12) :
    daysFromJulian y m d = refJulianDays y m d := by
  unfold daysFromJulian refJulianDays
  rw [daysThroughJulianMonth_closed y m hm1 hm2, daysThroughJulianYear_closed]
  obtain ⟨y', rfl⟩ : ∃ y', y = y' + 1 := ⟨y - 1, by omega⟩
  dsimp only
  split <;> split <;> omega

end Hdb.Proofs
