import Spec.Kernels

/-! # `divide_half_even` refines its model -/

open Aeneas Aeneas.Std Result
open hdbconnect_arrow

namespace Hdb.Extracted

/-- `divide_half_even` returns the model's quotient, without overflow. -/
theorem divideHalfEven_refines : divideHalfEvenRefines := by
  intro a p m k hk ha hp
  have hpos : 0 < p.val := by rw [hp]; positivity
  have hle : p.val ≤ 10 ^ 38 := by
    rw [hp]; exact pow_le_pow_right₀ (by decide) hk
  have hrem : (a.val.tmod p.val).natAbs < p.val.natAbs := by
    rw [Int.natAbs_tmod]; exact Nat.mod_lt _ (by omega)
  have hquot : (a.val.tdiv p.val).natAbs = a.val.natAbs / p.val.natAbs := Int.natAbs_tdiv _ _
  have hbounds := a.hBounds
  have haway : p.val.natAbs ≤ (a.val.tmod p.val).natAbs * 2 →
      (a.val.tdiv p.val).natAbs * 2 ≤ a.val.natAbs := by
    intro h
    have two : 2 ≤ p.val.natAbs := by
      by_contra hc
      have one : p.val = 1 := by omega
      rw [one] at h
      simp at h
    rw [hquot]
    calc a.val.natAbs / p.val.natAbs * 2 ≤ a.val.natAbs / 2 * 2 :=
          Nat.mul_le_mul_right _ (Nat.div_le_div_left two (by decide))
      _ ≤ a.val.natAbs := Nat.div_mul_le_self _ _
  have hsign : (if a.val > 0 then 1#i128 else if a.val = 0 then 0#i128 else (-1)#i128 : Std.I128).val
      = Int.sign a.val := by
    split
    · rename_i h; simp [Int.sign_eq_one_of_pos h]
    · split
      · rename_i h; simp [h]
      · rename_i h₁ h₂; simp [Int.sign_eq_neg_one_of_neg (by omega : a.val < 0)]
  have hmodel : Hdb.Model.divideHalfEven m k hk =
      if p.val.natAbs < (a.val.tmod p.val).natAbs * 2 ∨
          ((a.val.tmod p.val).natAbs * 2 = p.val.natAbs ∧ (a.val.tdiv p.val).tmod 2 ≠ 0)
      then a.val.tdiv p.val + a.val.sign else a.val.tdiv p.val := by
    simp only [Hdb.Model.divideHalfEven, ← ha, ← hp, gt_iff_lt]
  unfold kernels.decimal.divide_half_even core.num.I128.unsigned_abs core.num.I128.signum
  step as ⟨q, hq⟩
  step as ⟨i, hi⟩
  step as ⟨twice, htwice⟩
  have htw : twice.val = (a.val.tmod p.val).natAbs * 2 := by
    rw [htwice, ← hi]; simp
  have hs : -1 ≤ a.val.sign ∧ a.val.sign ≤ 1 := by
    rcases Int.sign_trichotomy a.val with h | h | h <;> omega
  have haq : a.val.natAbs ≤ 2 ^ 127 := by
    simp [IScalarTy.numBits] at hbounds; omega
  -- Both rounding branches move the quotient away from zero by one.
  have away : p.val.natAbs ≤ (a.val.tmod p.val).natAbs * 2 →
      (q + if a.val > 0 then 1#i128 else if a.val = 0 then 0#i128 else (-1)#i128 : Result Std.I128)
        ⦃ r => r.val = a.val.tdiv p.val + a.val.sign ⦄ := by
    intro h
    have := haway h
    rw [← hq] at this
    step as ⟨r, hr⟩
    · scalar_tac
    · scalar_tac
    · rw [hr, hsign, hq]
  split
  · rename_i hgt
    have : p.val.natAbs < (a.val.tmod p.val).natAbs * 2 := by
      rw [← htw]; simpa using hgt
    rw [hmodel, ite_eq_left (Or.inl this)]
    exact away (by omega)
  · rename_i hle'
    have hn : ¬ p.val.natAbs < (a.val.tmod p.val).natAbs * 2 := by
      rw [← htw]; simpa using hle'
    split
    · rename_i heq
      have : (a.val.tmod p.val).natAbs * 2 = p.val.natAbs := by
        rw [← htw, heq]; simp
      step as ⟨odd, hodd⟩
      split
      · rename_i h
        have : (a.val.tdiv p.val).tmod 2 ≠ 0 := by
          rw [← hq, ← hodd]; scalar_tac
        rw [hmodel, ite_eq_left (Or.inr ⟨by omega, this⟩)]
        exact away (by omega)
      · rename_i h
        have : (a.val.tdiv p.val).tmod 2 = 0 := by
          rw [← hq, ← hodd]; scalar_tac
        rw [hmodel, ite_eq_right (by omega)]; simp [hq]
    · rename_i hne
      have : (a.val.tmod p.val).natAbs * 2 ≠ p.val.natAbs := by
        rw [← htw]; intro h; apply hne; scalar_tac
      rw [hmodel, ite_eq_right (by omega)]; simp [hq]

end Hdb.Extracted
