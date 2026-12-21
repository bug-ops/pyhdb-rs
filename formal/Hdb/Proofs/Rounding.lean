import Hdb.Proofs.Basic

/-!
# Proofs: Half-even rounding (D3)

`divideHalfEven` and the big-integer branch of `roundHalfEven` are the same nearest-with-ties-to-even
rule on the truncating quotient (`rounds_of_tdiv`); past the bit length the result zero is nearest
because `2 * |m| < 2 ^ (bitLen + 1) <= 10 ^ k`.
-/

namespace Hdb.Proofs
open Hdb.Model Hdb.Spec

/-- The sign step used by `divideHalfEven` matches the sign of the mantissa. -/
theorem sign_cases (m : Int) : (m < 0 → m.sign = -1) ∧ (0 < m → m.sign = 1) :=
  ⟨Int.sign_eq_neg_one_of_neg, Int.sign_eq_one_of_pos⟩

/-- `divideHalfEven` rounds to nearest, ties to even. -/
theorem divideHalfEven_rounds (m : I128) (k : U64) (hk : k.val ≤ 38) :
    RoundsHalfEven m.val (10 ^ k.val) (divideHalfEven m k hk) := by
  unfold divideHalfEven
  exact rounds_of_tdiv m.val _ m.val.sign (Int.pow_pos (by decide)) (sign_cases _).1 (sign_cases _).2

/-- Past the bit length the nearest quotient of `m / 10^k` is zero. -/
theorem rounds_zero_of_bitLen (m : Int) (k : Nat) (hk : bitLen m < k) : RoundsHalfEven m (10 ^ k) 0 := by
  have hp : (0 : Int) < 10 ^ k := Int.pow_pos (by decide)
  by_cases hm : m = 0
  · subst hm
    unfold RoundsHalfEven
    simp
    omega
  · have h1 := natAbs_lt_two_pow_bitLen m hm
    have h2 : bitLen m + 1 ≤ k := by omega
    have h3 : 2 ^ (bitLen m + 1) ≤ 2 ^ k := Nat.pow_le_pow_right (by decide) h2
    have h4 : 2 ^ k ≤ 10 ^ k := Nat.pow_le_pow_left (by decide) _
    have h5 : 2 ^ (bitLen m + 1) = 2 * 2 ^ bitLen m := by rw [Nat.pow_succ]; omega
    have h6 : 2 * m.natAbs < 10 ^ k := by omega
    have h7 : ((10 : Int) ^ k) = ((10 ^ k : Nat) : Int) := by push_cast; rfl
    unfold RoundsHalfEven
    simp only [Int.zero_mul, Int.sub_zero]
    constructor
    · omega
    · intro h
      omega

/-- The big-integer branch rounds to nearest, ties to even. -/
theorem roundHalfEvenBig_rounds (m : Int) (k : U64) :
    RoundsHalfEven m (10 ^ k.val) (roundHalfEvenBig m k) := by
  have hp : (0 : Int) < 10 ^ k.val := Int.pow_pos (by decide)
  unfold roundHalfEvenBig
  split
  · have h := rounds_of_tdiv m (10 ^ k.val) (if m < 0 then -1 else 1) hp (by intro h; simp [h])
      (by intro h; simp [Int.not_lt.mpr (Int.le_of_lt h)])
    refine Eq.subst (motive := fun r => RoundsHalfEven m (10 ^ k.val) r) ?_ h
    dsimp only
    generalize (m.tmod (10 ^ k.val)).natAbs * 2 = tw
    generalize ((10 : Int) ^ k.val).natAbs = pa
    generalize m.tdiv (10 ^ k.val) = q
    by_cases c1 : tw > pa <;> by_cases c2 : tw = pa <;> by_cases c3 : q.tmod 2 = 0 <;>
      by_cases c4 : m < 0 <;> simp [c1, c2, c3, c4] <;> omega
  · rename_i hk
    exact rounds_zero_of_bitLen m k.val (by omega)

/-- FR-009-003: `round_half_even` returns the nearest integer, ties to even. -/
theorem roundHalfEven_rounds (m : Int) (k : U64) :
    RoundsHalfEven m (10 ^ k.val) (roundHalfEven m k) := by
  unfold roundHalfEven
  split
  · next small heq =>
    split
    · have := Bounded.val_of_ofInt? heq
      subst this
      exact divideHalfEven_rounds _ k _
    · exact roundHalfEvenBig_rounds m k
  · exact roundHalfEvenBig_rounds m k

/-- Two nearest quotients cannot differ with the smaller one on the left. -/
theorem rounds_unique_lt (m p q q' : Int) (hp : 0 < p) (h : RoundsHalfEven m p q)
    (h' : RoundsHalfEven m p q') (hlt : q < q') : False := by
  unfold RoundsHalfEven at h h'
  obtain ⟨h1, h2⟩ := h
  obtain ⟨h3, h4⟩ := h'
  have m1 := Int.mul_le_mul_of_nonneg_right (show q + 1 ≤ q' by omega) (Int.le_of_lt hp)
  rw [Int.add_mul, Int.one_mul] at m1
  by_cases hq : q' = q + 1
  · subst hq
    rw [Int.add_mul, Int.one_mul] at *
    have := h2 (by omega)
    have := h4 (by omega)
    omega
  · have m2 := Int.mul_le_mul_of_nonneg_right (show q + 2 ≤ q' by omega) (Int.le_of_lt hp)
    rw [Int.add_mul] at m2
    omega

/-- FR-009-003: nearest-with-ties-to-even has at most one solution. -/
theorem roundsHalfEvenUnique : Hdb.Spec.roundsHalfEvenUnique := by
  intro m p q q' hp h h'
  rcases Int.lt_trichotomy q q' with hlt | heq | hgt
  · exact (rounds_unique_lt m p q q' hp h h' hlt).elim
  · exact heq
  · exact (rounds_unique_lt m p q' q hp h' h hgt).elim

/-- FR-009-003: `round_half_even` returns the nearest integer, ties to even. -/
theorem roundHalfEvenNearest : Hdb.Spec.roundHalfEvenNearest := by
  intro m k _
  exact roundHalfEven_rounds m k

/-- FR-009-003: the floor-based reference rounds to nearest, ties to even. -/
theorem rheRoundsHalfEven : Hdb.Spec.rheRoundsHalfEven := by
  intro m p hp
  have h1 := Int.mul_ediv_add_emod m p
  have h2 := Int.emod_nonneg m (Int.ne_of_gt hp)
  have h3 := Int.emod_lt_of_pos m hp
  have e : (m / p) * p = p * (m / p) := Int.mul_comm _ _
  unfold rhe RoundsHalfEven
  generalize m / p = q at *
  generalize m % p = r at *
  split
  · omega
  · rename_i c
    split
    · rw [Int.add_mul, Int.one_mul]
      omega
    · split
      · omega
      · rw [Int.add_mul, Int.one_mul]
        omega

/-- `Bounded.ofInt?` on a bounded value returns it. -/
theorem Bounded.ofInt?_val {bits : Nat} (b : Bounded bits) : Bounded.ofInt? bits b.val = some b := by
  unfold Bounded.ofInt?
  simp [b.lo_le, b.le_hi]

/-- A nearest quotient of an `i128` by a positive divisor fits `i128`. -/
theorem fits128_of_rounds (m p q : Int) (hm : Fits 128 m) (hp : 0 < p)
    (h : RoundsHalfEven m p q) : Fits 128 q := by
  unfold RoundsHalfEven at h
  obtain ⟨h1, _⟩ := h
  have c : (2 : Int) ^ (128 - 1) = 170141183460469231731687303715884105728 := by decide
  unfold Fits at *
  rw [c] at hm ⊢
  obtain ⟨hm1, hm2⟩ := hm
  constructor
  · refine Int.le_of_not_gt fun hc => ?_
    have := Int.mul_le_mul_of_nonneg_right (show q ≤ -170141183460469231731687303715884105729 by omega)
      (Int.le_of_lt hp)
    omega
  · refine Int.lt_of_not_ge fun hc => ?_
    have := Int.mul_le_mul_of_nonneg_right (show 170141183460469231731687303715884105728 ≤ q by omega)
      (Int.le_of_lt hp)
    omega

/-- FR-009-003: the `i128` divider agrees with the big-integer one and fits `i128`. -/
theorem divideHalfEvenAgrees : Hdb.Spec.divideHalfEvenAgrees := by
  intro m k hk
  have heq : divideHalfEven m k hk = roundHalfEven m.val k := by
    unfold roundHalfEven
    rw [Bounded.ofInt?_val]
    simp only [hk, ↓reduceDIte]
  refine ⟨heq, ?_⟩
  have hm : Fits 128 m.val := by
    have := m.lo_le
    have := m.le_hi
    unfold Fits Bounded.lo Bounded.hi at *
    omega
  exact fits128_of_rounds _ _ _ hm (Int.pow_pos (by decide)) (divideHalfEven_rounds m k hk)

end Hdb.Proofs
