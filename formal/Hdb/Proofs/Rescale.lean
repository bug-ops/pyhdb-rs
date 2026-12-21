import Hdb.Proofs.Basic

/-!
# Proofs: Rescale kernels (D1, D2)

Every kernel is shown equal to `specRescale`. The shortcut lemmas are the proof's core: a nonzero
`i128` is below `10^39`, so no power of ten above `10^38` divides it, and a nonzero mantissa
times `10^e` with `e > 76` fits no width up to 256 bits.
-/

namespace Hdb.Proofs
open Hdb.Model Hdb.Spec

/-- Monotonicity of integer powers with a natural base at least one. -/
theorem int_pow_mono (b : Nat) (hb : 1 ≤ b) {m n : Nat} (h : m ≤ n) :
    ((b : Int)) ^ m ≤ (b : Int) ^ n := by
  exact_mod_cast Nat.pow_le_pow_right hb h

/-- The model's range test is the specification's `Fits`. -/
theorem fitsBits_iff (bits : Nat) (x : Int) : fitsBits bits x = true ↔ Fits bits x := by
  unfold fitsBits Fits Bounded.lo Bounded.hi
  simp only [decide_eq_true_eq]
  omega

/-- The model's narrowing is the specification's. -/
theorem narrowBits_eq (bits : Nat) (r : Int) : narrowBits bits r = narrowTo bits r := by
  unfold narrowBits narrowTo
  by_cases h : Fits bits r
  · simp [(fitsBits_iff bits r).2 h, h]
  · have : ¬ fitsBits bits r = true := fun h' => h ((fitsBits_iff bits r).1 h')
    simp [this, h]

/-- Widths up to 256 bits embed in 256 bits. -/
theorem fits_of_fits_le {bits : Nat} (hb : bits ≤ 256) {x : Int} (h : Fits bits x) : Fits 256 x := by
  unfold Fits at *
  have : (2 : Int) ^ (bits - 1) ≤ 2 ^ (256 - 1) :=
    int_pow_mono 2 (by decide) (by omega)
  omega

/-- A nonzero mantissa times a power of ten above the range of `bits` does not fit. -/
theorem not_fits_mul (bits : Nat) (m : Int) (e : Nat) (hm : m ≠ 0)
    (h : (2 : Int) ^ (bits - 1) < 10 ^ e) : ¬ Fits bits (m * 10 ^ e) := by
  intro hf
  have hp0 : (0 : Int) < 10 ^ e := Int.pow_pos (by decide)
  unfold Fits at hf
  by_cases hs : 0 < m
  · have := Int.mul_le_mul_of_nonneg_right (show 1 ≤ m by omega) (Int.le_of_lt hp0)
    omega
  · have := Int.mul_le_mul_of_nonneg_right (show m ≤ -1 by omega) (Int.le_of_lt hp0)
    omega

/-- A nonzero mantissa times `10^e` with `e >= 77` fits no width up to 256 bits. -/
theorem not_fits_big (bits : Nat) (hb : bits ≤ 256) (m : Int) (e : Nat) (hm : m ≠ 0) (he : 77 ≤ e) :
    ¬ Fits bits (m * 10 ^ e) := by
  refine not_fits_mul bits m e hm ?_
  have h1 : (2 : Int) ^ (bits - 1) ≤ 2 ^ (256 - 1) := int_pow_mono 2 (by decide) (by omega)
  have h2 : (10 : Int) ^ 77 ≤ 10 ^ e := int_pow_mono 10 (by decide) he
  have h3 : (2 : Int) ^ (256 - 1) < 10 ^ 77 := by decide
  omega

/-- A quotient exact over a positive divisor fits whenever the dividend does. -/
theorem fits_of_mul (bits : Nat) (q p m : Int) (hp : 0 < p) (h : q * p = m) (hm : Fits bits m) :
    Fits bits q := by
  unfold Fits at *
  generalize (2 : Int) ^ (bits - 1) = B at *
  obtain ⟨hm1, hm2⟩ := hm
  have hB : 0 ≤ B := by omega
  have h1 : B * 1 ≤ B * p := Int.mul_le_mul_of_nonneg_left (by omega) hB
  constructor
  · refine Int.le_of_not_gt fun hc => ?_
    have := Int.mul_le_mul_of_nonneg_right (show q ≤ -B - 1 by omega) (Int.le_of_lt hp)
    rw [Int.sub_mul, Int.neg_mul] at this
    omega
  · refine Int.lt_of_not_ge fun hc => ?_
    have := Int.mul_le_mul_of_nonneg_right (show B ≤ q by omega) (Int.le_of_lt hp)
    omega

/-- A nonzero mantissa below `2^127` in magnitude is not divisible by `10^e`, `e >= 39`. -/
theorem not_dvd_of_fits128 (m : Int) (e : Nat) (hm : m ≠ 0) (hf : Fits 128 m) (he : 39 ≤ e) :
    ¬ ((10 : Int) ^ e ∣ m) := by
  intro h
  have h1 := Int.natAbs_dvd_natAbs.2 h
  have h2 := Nat.le_of_dvd (by omega) h1
  have h3 : (10 : Int) ^ e = ((10 ^ e : Nat) : Int) := by push_cast; rfl
  have h4 : 10 ^ 39 ≤ 10 ^ e := Nat.pow_le_pow_right (by decide) he
  have h5 : ((10 : Int) ^ e).natAbs = 10 ^ e := by rw [h3]; exact Int.natAbs_natCast _
  rw [h5] at h2
  unfold Fits at hf
  have : (2 : Int) ^ (128 - 1) = 170141183460469231731687303715884105728 := by decide
  have h6 : (10 : Nat) ^ 39 = 1000000000000000000000000000000000000000 := by decide
  omega

/-- A bounded integer satisfies `Fits`. -/
theorem _root_.Hdb.Model.Bounded.fits {bits : Nat} (b : Bounded bits) : Fits bits b.val := by
  have := b.lo_le
  have := b.le_hi
  unfold Fits Bounded.lo Bounded.hi at *
  omega

/-- The `i128` kernel equals the specification. -/
theorem rescaleI128_eq (m : I128) (d : I64) : rescaleI128 m d = specRescale 128 m.val d.val := by
  have hf := m.fits
  unfold rescaleI128 specRescale
  by_cases hm : m.val = 0
  · have h0 : Fits 128 0 := by unfold Fits; decide
    simp [hm, exactRescale, narrowTo, h0]
  · simp only [hm, ↓reduceIte]
    by_cases hd : 0 ≤ d.val
    · have hn : d.val.natAbs = d.val.toNat := by omega
      simp only [hd, exactRescale, ↓reduceIte, hn]
      by_cases he : d.val.toNat ≤ 38
      · simp [he, narrowBits_eq]
      · have h39 : (2 : Int) ^ (128 - 1) < 10 ^ d.val.toNat := by
          have h1 : (10 : Int) ^ 39 ≤ 10 ^ d.val.toNat := int_pow_mono 10 (by decide) (by omega)
          have h2 : (2 : Int) ^ (128 - 1) < 10 ^ 39 := by decide
          omega
        have hnf := not_fits_mul 128 m.val _ hm h39
        simp [he, narrowTo, hnf]
    · have hn : d.val.natAbs = (-d.val).toNat := by omega
      simp only [hd, exactRescale, ↓reduceIte, hn]
      by_cases he : (-d.val).toNat ≤ 38
      · simp only [he, ↓reduceIte]
        by_cases ht : m.val.tmod (10 ^ (-d.val).toNat) = 0
        · have hdv := Int.dvd_of_tmod_eq_zero ht
          have hq : m.val.tdiv (10 ^ (-d.val).toNat) = m.val / 10 ^ (-d.val).toNat := by
            rw [Int.tdiv_eq_ediv]; simp [hdv]
          have hfq := fits_of_mul 128 (m.val / 10 ^ (-d.val).toNat) (10 ^ (-d.val).toNat) m.val
            (Int.pow_pos (by decide)) (Int.ediv_mul_cancel hdv) hf
          simp [ht, hq, hdv, narrowTo, hfq]
        · have hnd : ¬ ((10 : Int) ^ (-d.val).toNat ∣ m.val) := fun h => ht (Int.tmod_eq_zero_of_dvd h)
          simp [ht, hnd]
      · have hnd := not_dvd_of_fits128 m.val (-d.val).toNat hm hf (by omega)
        simp [he, hnd]

/-- Rescaling zero is zero. -/
theorem exactRescale_zero (d : Int) : exactRescale 0 d = some 0 := by
  unfold exactRescale
  by_cases h : 0 ≤ d <;> simp [h]

/-- A nonzero mantissa is not divisible by `10^a` when `a` exceeds its bit length. -/
theorem not_dvd_of_bitLen (m : Int) (a : Nat) (hm : m ≠ 0) (h : bitLen m < a) :
    ¬ ((10 : Int) ^ a ∣ m) := by
  intro hd
  have h1 := Int.natAbs_dvd_natAbs.2 hd
  have h2 := Nat.le_of_dvd (by omega) h1
  have h3 : ((10 : Int) ^ a).natAbs = 10 ^ a := by
    have : (10 : Int) ^ a = ((10 ^ a : Nat) : Int) := by push_cast; rfl
    rw [this]; exact Int.natAbs_natCast _
  rw [h3] at h2
  have h4 := natAbs_lt_two_pow_bitLen m hm
  have h5 : 2 ^ (bitLen m + 1) ≤ 2 ^ a := Nat.pow_le_pow_right (by decide) h
  have h6 : 2 ^ a ≤ 10 ^ a := Nat.pow_le_pow_left (by decide) _
  have h7 : 2 ^ (bitLen m + 1) = 2 * 2 ^ bitLen m := by rw [Nat.pow_succ]; omega
  omega

/-- The big-integer kernel is the exact value, or `overflow` past `10^76`. -/
theorem rescaleBig_char (m : Int) (d : I64) :
    rescaleBig m d =
      match exactRescale m d.val with
      | none => .error .scaleLoss
      | some r => if m = 0 ∨ d.val ≤ 76 then .ok r else .error .overflow := by
  unfold rescaleBig
  by_cases hm : m = 0
  · subst hm
    simp [exactRescale_zero]
  · simp only [hm, ↓reduceIte, false_or]
    by_cases hd : 0 ≤ d.val
    · have hn : d.val.natAbs = d.val.toNat := by omega
      simp only [hd, exactRescale, ↓reduceIte, hn]
      by_cases h : d.val.toNat ≤ 76
      · simp [h, show d.val ≤ 76 by omega]
      · simp [h, show ¬ d.val ≤ 76 by omega]
    · have hn : d.val.natAbs = (-d.val).toNat := by omega
      simp only [hd, exactRescale, ↓reduceIte, hn, show d.val ≤ 76 by omega]
      by_cases hb : (-d.val).toNat ≤ bitLen m
      · simp only [hb, ↓reduceIte]
        by_cases ht : m.tmod (10 ^ (-d.val).toNat) = 0
        · have hdv := Int.dvd_of_tmod_eq_zero ht
          have hq : m.tdiv (10 ^ (-d.val).toNat) = m / 10 ^ (-d.val).toNat := by
            rw [Int.tdiv_eq_ediv]; simp [hdv]
          simp [ht, hq, hdv]
        · have hnd : ¬ ((10 : Int) ^ (-d.val).toNat ∣ m) := fun h => ht (Int.tmod_eq_zero_of_dvd h)
          simp [ht, hnd]
      · have hnd := not_dvd_of_bitLen m (-d.val).toNat hm (by omega)
        simp [hb, hnd]

/-- FR-009-001: the big-integer kernel is sound. -/
theorem rescaleBigSound : Hdb.Spec.rescaleBigSound := by
  intro m d _
  rw [rescaleBig_char]
  refine ⟨?_, ?_, ?_⟩
  · intro r h
    split at h
    · cases h
    · rename_i r' hr
      split at h
      · cases h; exact hr
      · cases h
  · split <;> rename_i h
    · simp [h]
    · simp only [h]
      split <;> simp
  · intro h
    split at h
    · cases h
    · split at h
      · cases h
      · rename_i hc
        exact ⟨fun hm => hc (Or.inl hm), by omega⟩

/-- The big-integer kernel narrowed to a width up to 256 bits is the specification. -/
theorem big_bind_narrow (bits : Nat) (hb : bits ≤ 256) (m : Int) (d : I64) :
    (rescaleBig m d).bind (narrowTo bits) = specRescale bits m d.val := by
  rw [rescaleBig_char]
  unfold specRescale
  cases hx : exactRescale m d.val with
  | none => simp [Except.bind]
  | some r =>
    by_cases hc : m = 0 ∨ d.val ≤ 76
    · simp [Except.bind, hc]
    · have hm : m ≠ 0 := fun h => hc (Or.inl h)
      have hd : 0 ≤ d.val := by omega
      have hx' := hx
      unfold exactRescale at hx'
      simp only [hd, ↓reduceIte, Option.some.injEq] at hx'
      subst hx'
      have := not_fits_big bits hb m d.val.toNat hm (by omega)
      simp [Except.bind, hc, narrowTo, this]

/-- For a negative exponent an `i128` mantissa gives the same outcome in 128 and 256 bits. -/
theorem spec128_eq_256_neg (m : Int) (d : Int) (hf : Fits 128 m) (hd : d < 0) :
    specRescale 128 m d = specRescale 256 m d := by
  unfold specRescale exactRescale
  simp only [show ¬ 0 ≤ d by omega, ↓reduceIte]
  by_cases hdv : (10 : Int) ^ (-d).toNat ∣ m
  · have hq := fits_of_mul 128 (m / 10 ^ (-d).toNat) (10 ^ (-d).toNat) m (Int.pow_pos (by decide))
      (Int.ediv_mul_cancel hdv) hf
    have hq2 := fits_of_fits_le (by decide) hq
    simp [hdv, narrowTo, hq, hq2]
  · simp [hdv]

/-- FR-009-001: `rescale_i128` is the specification. -/
theorem rescaleI128Exact : Hdb.Spec.rescaleI128Exact := fun m d => rescaleI128_eq m d

/-- `rescale_to_i128` is the specification. -/
theorem rescaleToI128_eq (m : Int) (d : I64) : rescaleToI128 m d = specRescale 128 m d.val := by
  unfold rescaleToI128
  split
  · rename_i small heq
    have := Bounded.val_of_ofInt? heq
    subst this
    exact rescaleI128_eq small d
  · have : narrowBits 128 = narrowTo 128 := funext (narrowBits_eq 128)
    rw [this]
    exact big_bind_narrow 128 (by decide) m d

/-- FR-009-001: `rescale_to_i128` is the specification. -/
theorem rescaleToI128Exact : Hdb.Spec.rescaleToI128Exact := fun m d _ => rescaleToI128_eq m d

/-- `rescale_to_i256` is the specification. -/
theorem rescaleToI256_eq (m : Int) (d : I64) : rescaleToI256 m d = specRescale 256 m d.val := by
  unfold rescaleToI256
  split
  · rename_i small heq
    have := Bounded.val_of_ofInt? heq
    subst this
    by_cases h0 : small.val = 0
    · have h2 : Fits 256 0 := by unfold Fits; decide
      simp [h0, exactRescale_zero, specRescale, narrowTo, h2]
    · simp only [h0, ↓reduceIte]
      by_cases hd : 0 ≤ d.val
      · have hn : d.val.natAbs = d.val.toNat := by omega
        simp only [hd, ↓reduceIte, hn, specRescale, exactRescale]
        by_cases he : d.val.toNat ≤ 76
        · simp [he, narrowBits_eq]
        · have := not_fits_big 256 (by decide) small.val d.val.toNat h0 (by omega)
          simp [he, narrowTo, this]
      · simp only [hd, ↓reduceIte]
        rw [rescaleI128_eq]
        exact spec128_eq_256_neg _ _ small.fits (by omega)
  · have : narrowBits 256 = narrowTo 256 := funext (narrowBits_eq 256)
    rw [this]
    exact big_bind_narrow 256 (by decide) m d

/-- FR-009-001: `rescale_to_i256` is the specification. -/
theorem rescaleToI256Exact : Hdb.Spec.rescaleToI256Exact := fun m d _ => rescaleToI256_eq m d

/-- FR-009-002: the `i128` and big-integer paths agree. -/
theorem pathsAgree : Hdb.Spec.pathsAgree := by
  intro m d
  refine ⟨?_, ?_⟩
  · rw [big_bind_narrow 128 (by decide)]
    exact rescaleI128_eq m d
  · rw [big_bind_narrow 256 (by decide)]
    exact rescaleToI256_eq m.val d

end Hdb.Proofs
