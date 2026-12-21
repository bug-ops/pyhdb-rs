import Hdb.Proofs.Basic
import Hdb.Spec.DecimalParameter

/-!
# Proofs: fit of a number to a fixed `DECIMAL` parameter (D7)

`fitFixed` computes the units with `withScale` and decides by the digit count; the statement
decides by the cut units `u` of `TruncatesTo`. The proof shows that `withScale` is the one cut
(`withScale_truncates`, `truncatesTo_unique`), that the digit count `d = digits + scale - number
scale` bounds `u` from below (`units_lower`) and, when it is not positive, makes it vanish
(`units_zero`), and that `10^39` exceeds every width.
-/

namespace Hdb.Proofs.FitFixed
open Hdb.Model Hdb.Spec

/-- A positive number has a digit count `q + 1` with `10^q ≤ n < 10^(q+1)`. -/
theorem digitCountAux_spec (fuel n : Nat) (h1 : 1 ≤ n) (h2 : n ≤ fuel) :
    ∃ q : Nat, digitCountAux fuel n = q + 1 ∧ 10 ^ q ≤ n ∧ n < 10 ^ (q + 1) := by
  induction fuel generalizing n with
  | zero => omega
  | succ f ih =>
    unfold digitCountAux
    by_cases h : n < 10
    · simp only [h, ite_true]
      exact ⟨0, rfl, by simpa using h1, by simpa using h⟩
    · simp only [h, ite_false]
      obtain ⟨q, hq, hl, hu⟩ := ih (n / 10) (by omega) (by omega)
      refine ⟨q + 1, by omega, ?_, ?_⟩
      · rw [Nat.pow_succ]; omega
      · rw [Nat.pow_succ (10) (q + 1)]; rw [Nat.pow_succ] at hu; omega

/-- The digit count of a nonzero integer is `q + 1` with `10^q ≤ |m| < 10^(q+1)`. -/
theorem digitCount_spec (m : Int) (hm : m ≠ 0) :
    ∃ q : Nat, digitCount m = q + 1 ∧ 10 ^ q ≤ m.natAbs ∧ m.natAbs < 10 ^ (q + 1) :=
  digitCountAux_spec _ _ (by omega) (Nat.le_refl _)

/-- Two cut quotients of the same magnitude agree. -/
theorem quot_unique (a p x y : Nat) (h1 : x * p ≤ a) (h2 : a < (x + 1) * p)
    (h3 : y * p ≤ a) (h4 : a < (y + 1) * p) : x = y := by
  rcases Nat.lt_trichotomy x y with h | h | h
  · have := Nat.mul_le_mul_right p (show x + 1 ≤ y by omega)
    omega
  · exact h
  · have := Nat.mul_le_mul_right p (show y + 1 ≤ x by omega)
    omega

/-- `withScale` is a cut of the number to the scale, in the sense of `TruncatesTo`. -/
theorem withScale_truncates (m s k : Int) : TruncatesTo m s k (withScale m s k) := by
  by_cases hm : m = 0
  · subst hm
    unfold TruncatesTo withScale
    by_cases h : s ≤ k
    · simp [h]
    · have : 0 < (10 : Nat) ^ (s - k).toNat := Nat.pow_pos (by omega)
      simp [h, this]
  · unfold TruncatesTo withScale
    by_cases h : s ≤ k
    · by_cases h2 : s < k
      · simp [hm, h, h2]
      · have : s = k := by omega
        subst this
        simp [hm]
    · have h2 : ¬ s < k := by omega
      simp only [hm, h, h2, ite_false]
      have hp : (0 : Int) < 10 ^ (s - k).toNat := Int.pow_pos (by decide)
      have hN : 0 < 10 ^ (s - k).toNat := Nat.pow_pos (by omega)
      have habs : (m.tdiv (10 ^ (s - k).toNat)).natAbs = m.natAbs / 10 ^ (s - k).toNat := by
        have := Int.natAbs_tdiv m (10 ^ (s - k).toNat)
        rw [Int.natAbs_pow] at this
        exact this
      have hd := Nat.div_add_mod m.natAbs (10 ^ (s - k).toNat)
      have hl := Nat.mod_lt m.natAbs hN
      refine ⟨?_, ?_, ?_⟩
      · rw [habs]; exact Nat.div_mul_le_self _ _
      · rw [habs]
        have : m.natAbs / 10 ^ (s - k).toNat * 10 ^ (s - k).toNat + m.natAbs % 10 ^ (s - k).toNat
            = m.natAbs := by rw [Nat.mul_comm]; exact hd
        rw [Nat.add_mul, Nat.one_mul]
        omega
      · by_cases hm0 : 0 < m
        · have := Int.tdiv_nonneg (Int.le_of_lt hm0) (Int.le_of_lt hp)
          omega
        · have hn : 0 ≤ -m := by omega
          have := Int.tdiv_nonneg hn (Int.le_of_lt hp)
          rw [Int.neg_tdiv] at this
          omega

/-- A cut of a number to a scale is unique. -/
theorem truncatesTo_unique {m s k u v : Int} (hu : TruncatesTo m s k u)
    (hv : TruncatesTo m s k v) : u = v := by
  unfold TruncatesTo at hu hv
  by_cases h : s ≤ k
  · simp only [h, ite_true] at hu hv
    omega
  · simp only [h, ite_false] at hu hv
    have hN : 0 < 10 ^ (s - k).toNat := Nat.pow_pos (by omega)
    have := quot_unique m.natAbs _ u.natAbs v.natAbs hu.1 hu.2.1 hv.1 hv.2.1
    omega

/-- The units of a cut are at least `10^(d-1)` when the digit count `d = digits + k - s` is
positive. -/
theorem units_lower {m s k u : Int} (hm : m ≠ 0) (hu : TruncatesTo m s k u)
    (hd : 1 ≤ (digitCount m : Int) + k - s) :
    10 ^ ((digitCount m : Int) + k - s - 1).toNat ≤ u.natAbs := by
  obtain ⟨q, hq, hl, hh⟩ := digitCount_spec m hm
  rw [hq] at hd ⊢
  unfold TruncatesTo at hu
  by_cases h : s ≤ k
  · simp only [h, ite_true] at hu
    subst hu
    rw [Int.natAbs_mul, Int.natAbs_pow]
    have e : ((q + 1 : Nat) : Int) + k - s - 1 = (q : Int) + (k - s) := by omega
    rw [e]
    have e2 : ((q : Int) + (k - s)).toNat = q + (k - s).toNat := by omega
    rw [e2, Nat.pow_add]
    exact Nat.mul_le_mul hl (by simp)
  · simp only [h, ite_false] at hu
    obtain ⟨h1, h2, _⟩ := hu
    have hN : 0 < 10 ^ (s - k).toNat := Nat.pow_pos (by omega)
    have e : ((q + 1 : Nat) : Int) + k - s - 1 = (q : Int) - (s - k) := by omega
    rw [e]
    have e2 : ((q : Int) - (s - k)).toNat + (s - k).toNat = q := by omega
    have h3 : 10 ^ q = 10 ^ ((q : Int) - (s - k)).toNat * 10 ^ (s - k).toNat := by
      rw [← Nat.pow_add, e2]
    rw [h3] at hl
    have : 10 ^ ((q : Int) - (s - k)).toNat * 10 ^ (s - k).toNat <
        (u.natAbs + 1) * 10 ^ (s - k).toNat := by omega
    have := Nat.lt_of_mul_lt_mul_right this
    omega

/-- A cut of a number with a non-positive digit count `d = digits + k - s` is zero. -/
theorem units_zero {m s k u : Int} (hm : m ≠ 0) (hu : TruncatesTo m s k u)
    (hd : (digitCount m : Int) + k - s ≤ 0) : u = 0 := by
  obtain ⟨q, hq, hl, hh⟩ := digitCount_spec m hm
  rw [hq] at hd
  unfold TruncatesTo at hu
  by_cases h : s ≤ k
  · omega
  · simp only [h, ite_false] at hu
    obtain ⟨h1, _, _⟩ := hu
    have hN : 0 < 10 ^ (s - k).toNat := Nat.pow_pos (by omega)
    have hle : 10 ^ (q + 1) ≤ 10 ^ (s - k).toNat := Nat.pow_le_pow_right (by omega) (by omega)
    refine Classical.byContradiction fun hne => ?_
    have : 1 * 10 ^ (s - k).toNat ≤ u.natAbs * 10 ^ (s - k).toNat :=
      Nat.mul_le_mul_right _ (by omega)
    omega

/-- A width holds only numbers below `2^127` in magnitude. -/
theorem fixedFits_lt (width : FixedWidth) (u : Int) (h : FixedFits width u) :
    u.natAbs ≤ 2 ^ 127 := by
  unfold FixedFits at h
  cases width <;> simp only [FixedWidth.max] at h <;> omega

/-- FR-009-007: proof of `Hdb.Spec.fitFixedRange`. -/
theorem fitFixedRange : Hdb.Spec.fitFixedRange := by
  intro n width scale
  refine ⟨⟨_, withScale_truncates n.int n.scale.val scale.val⟩, fun u hu => ?_⟩
  have hw := truncatesTo_unique hu (withScale_truncates n.int n.scale.val scale.val)
  by_cases hm : n.int = 0
  · simp [fitFixed, hm]
  · subst hw
    unfold fitFixed
    simp only [hm, ite_false]
    by_cases h39 : (digitCount n.int : Int) + scale.val - n.scale.val > fixedDigits
    · simp only [h39, ite_true]
      have hl := units_lower hm hu (by unfold fixedDigits at h39; omega)
      have hp : 10 ^ 39 ≤ 10 ^ (((digitCount n.int : Int) + scale.val - n.scale.val) - 1).toNat :=
        Nat.pow_le_pow_right (by omega) (by unfold fixedDigits at h39; omega)
      have hne : withScale n.int n.scale.val scale.val ≠ 0 := by
        intro h0; rw [h0] at hl; simp at hl
      have : ¬ FixedFits width (withScale n.int n.scale.val scale.val) := fun hf => by
        have := fixedFits_lt width _ hf
        omega
      simp [hne, this]
    · simp only [h39, ite_false]
      by_cases h0 : (digitCount n.int : Int) + scale.val - n.scale.val ≤ 0
      · simp only [h0, ite_true]
        simp [units_zero hm hu h0]
      · simp only [h0, ite_false]
        have hl := units_lower hm hu (by omega)
        have hne : withScale n.int n.scale.val scale.val ≠ 0 := by
          intro h0; rw [h0] at hl; simp at hl
        simp only [hne, ite_false]
        unfold FixedFits
        rfl

end Hdb.Proofs.FitFixed
