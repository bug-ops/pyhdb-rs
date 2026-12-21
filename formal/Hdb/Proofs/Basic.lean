import Hdb.Spec.Decimal

/-!
# Shared lemmas for the proofs

Facts about truncating division, bit length and powers of ten that several proofs use.
-/

namespace Hdb.Proofs
open Hdb.Model Hdb.Spec

/-- Truncating division and remainder by a positive divisor. -/
theorem tdiv_tmod_facts (m p : Int) (hp : 0 < p) :
    p * m.tdiv p + m.tmod p = m ∧ (0 ≤ m → 0 ≤ m.tmod p ∧ m.tmod p < p) ∧
    (m < 0 → -p < m.tmod p ∧ m.tmod p ≤ 0) := by
  have h1 := Int.mul_tdiv_add_tmod m p
  have h2 := Int.tmod_lt_of_pos m hp
  refine ⟨h1, fun h => ⟨Int.tmod_nonneg p h, h2⟩, fun h => ?_⟩
  have e := @Int.tmod_eq_emod m p
  have n0 := Int.emod_nonneg m (Int.ne_of_gt hp)
  have n1 := Int.emod_lt_of_pos m hp
  have hn : ¬ (0 ≤ m) := by omega
  by_cases hd : p ∣ m
  · have := Int.tmod_eq_zero_of_dvd hd
    omega
  · simp [hn, hd] at e
    have : p.natAbs = p := by omega
    omega

/-- Parity through truncating remainder. -/
theorem tmod_two_ne_zero_iff (q : Int) : q.tmod 2 ≠ 0 ↔ q % 2 ≠ 0 := by
  have e := @Int.tmod_eq_emod q 2
  by_cases h : 0 ≤ q ∨ (2 : Int) ∣ q
  · simp only [h, ite_true] at e
    omega
  · simp only [h, ite_false] at e
    omega

/-- The magnitude of a nonzero integer is below `2 ^ bitLen`. -/
theorem natAbs_lt_two_pow_bitLen (m : Int) (hm : m ≠ 0) : m.natAbs < 2 ^ bitLen m := by
  unfold bitLen
  simp only [hm, ite_false]
  exact Nat.lt_log2_self

/-- `bitLen` is zero only for zero. -/
theorem bitLen_pos (m : Int) (hm : m ≠ 0) : 0 < bitLen m := by
  unfold bitLen
  simp only [hm, ite_false]
  omega

/-- Rounding the truncating quotient by one step toward `m`'s sign when the remainder is above
half, or exactly half and the quotient odd, yields a nearest quotient with ties to even. -/
theorem rounds_of_tdiv (m p sg : Int) (hp : 0 < p) (hneg : m < 0 → sg = -1)
    (hpos : 0 < m → sg = 1) :
    RoundsHalfEven m p
      (if (m.tmod p).natAbs * 2 > p.natAbs ∨ ((m.tmod p).natAbs * 2 = p.natAbs ∧ (m.tdiv p).tmod 2 ≠ 0)
        then m.tdiv p + sg else m.tdiv p) := by
  obtain ⟨h1, h2, h3⟩ := tdiv_tmod_facts m p hp
  have hpa : (p.natAbs : Int) = p := by omega
  have par := tmod_two_ne_zero_iff (m.tdiv p)
  have hz : m = 0 → m.tmod p = 0 := by
    intro h
    subst h
    simp
  generalize m.tdiv p = q at *
  generalize m.tmod p = r at *
  unfold RoundsHalfEven
  have e1 : q * p = p * q := Int.mul_comm _ _
  by_cases hm : m < 0
  · have hs := hneg hm
    obtain ⟨a, b⟩ := h3 hm
    subst hs
    split
    · rw [Int.add_mul, Int.neg_mul, Int.one_mul]
      omega
    · omega
  · by_cases hm0 : m = 0
    · subst hm0
      have := hz rfl
      split <;> omega
    · have hs := hpos (by omega)
      obtain ⟨a, b⟩ := h2 (by omega)
      subst hs
      split
      · rw [Int.add_mul, Int.one_mul]
        omega
      · omega

/-- `Bounded.ofInt?` keeps the value. -/
theorem Bounded.val_of_ofInt? {bits : Nat} {x : Int} {b : Bounded bits}
    (h : Bounded.ofInt? bits x = some b) : b.val = x := by
  unfold Bounded.ofInt? at h
  split at h
  · cases h; rfl
  · cases h

/-- `Bounded.ofInt?` succeeds exactly on in-range values. -/
theorem Bounded.ofInt?_eq_none {bits : Nat} {x : Int} (h : Bounded.ofInt? bits x = none) :
    ¬ (Bounded.lo bits ≤ x ∧ x ≤ Bounded.hi bits) := by
  unfold Bounded.ofInt? at h
  split at h
  · cases h
  · assumption

end Hdb.Proofs
