import Hdb.Proofs.FitFixed
import Hdb.Proofs.Shortened
import Hdb.Spec.DecimalParameter

/-!
# Proofs: fit of a number to a floating `DECIMAL` parameter (D6)

`fitFloating` and `driverEncode` both strip trailing zeros and then cut digits one at a time until
the mantissa has at most 113 bits; the proofs compare the two loops through `Cuts`, the number of
digits cut. With `(m0, z)` the stripped mantissa and the zeros stripped, `Intact` holds exactly when
the exponent is in the wire range and `|m0| < 2^112` (`intact_iff`), and the result of `fitFloating`
is read off the case of the cut count (`fit_eq`). The shortened cases use the finest cut `J` with
at most 112 bits (`finest_of`).
-/

namespace Hdb.Proofs.FitFloating
open Hdb.Model Hdb.Spec Hdb.Proofs.FitFixed

/-! ## Arithmetic -/

/-- Truncating division composes. -/
theorem tdiv_tdiv (m p q : Int) (hp : 0 < p) (_hq : 0 < q) :
    Int.tdiv (Int.tdiv m p) q = Int.tdiv m (p * q) := by
  have key : ∀ a : Int, 0 ≤ a → Int.tdiv (Int.tdiv a p) q = Int.tdiv a (p * q) := by
    intro a ha
    have h1 : 0 ≤ a / p := Int.ediv_nonneg ha (by omega)
    rw [Int.tdiv_eq_ediv_of_nonneg ha, Int.tdiv_eq_ediv_of_nonneg h1,
      Int.tdiv_eq_ediv_of_nonneg ha, Int.ediv_ediv_of_nonneg (by omega)]
  by_cases hm : 0 ≤ m
  · exact key m hm
  · have := key (-m) (by omega)
    simp only [Int.neg_tdiv] at this
    exact Int.neg_inj.mp this

/-- The magnitude of a power-of-ten cut is the natural quotient. -/
theorem natAbs_tdiv_pow (m : Int) (i : Nat) : (Int.tdiv m (10 ^ i)).natAbs = m.natAbs / 10 ^ i := by
  rw [Int.natAbs_tdiv, Int.natAbs_pow]
  rfl

/-- Repeated cuts compose. -/
theorem tdiv_pow_succ (m : Int) (i : Nat) :
    Int.tdiv (Int.tdiv m (10 ^ i)) 10 = Int.tdiv m (10 ^ (i + 1)) := by
  rw [tdiv_tdiv _ _ _ (Int.pow_pos (by decide)) (by decide), Int.pow_succ]

/-- A cut by one digit of a value below `2^b` is below `2^(b-1)` (when `b` is positive). -/
theorem bitLen_le_iff (x : Int) (b : Nat) : bitLen x ≤ b ↔ x.natAbs < 2 ^ b := by
  unfold bitLen
  by_cases hx : x = 0
  · subst hx
    have : 0 < 2 ^ b := Nat.pow_pos (by decide)
    simp [this]
  · have hn : x.natAbs ≠ 0 := by omega
    have := @Nat.log2_lt x.natAbs b hn
    simp only [hx, ite_false]
    omega

/-- A magnitude of at least `2^b` means a bit length above `b`. -/
theorem lt_bitLen_iff (x : Int) (b : Nat) : b < bitLen x ↔ 2 ^ b ≤ x.natAbs := by
  have := bitLen_le_iff x b
  omega

/-! ## Digit counts -/

/-- A digit count is determined by the bounds. -/
theorem digitCount_eq (m : Int) (hm : m ≠ 0) (q : Nat) (h1 : 10 ^ q ≤ m.natAbs)
    (h2 : m.natAbs < 10 ^ (q + 1)) : digitCount m = q + 1 := by
  obtain ⟨q', hq, hl, hh⟩ := digitCount_spec m hm
  rw [hq]
  have a : q' ≤ q := by
    refine Nat.le_of_not_gt fun h => ?_
    have := Nat.pow_le_pow_right (show 0 < 10 by decide) (show q + 1 ≤ q' by omega)
    omega
  have b : q ≤ q' := by
    refine Nat.le_of_not_gt fun h => ?_
    have := Nat.pow_le_pow_right (show 0 < 10 by decide) (show q' + 1 ≤ q by omega)
    omega
  omega

/-- Appending `z` zeros adds `z` digits. -/
theorem digitCount_mul_pow (a : Int) (z : Nat) (ha : a ≠ 0) :
    digitCount (a * 10 ^ z) = digitCount a + z := by
  obtain ⟨q, hq, hl, hh⟩ := digitCount_spec a ha
  have hz : 0 < 10 ^ z := Nat.pow_pos (by decide)
  have hne : a * 10 ^ z ≠ 0 := Int.mul_ne_zero ha (Int.pow_ne_zero (by decide))
  have habs : (a * 10 ^ z).natAbs = a.natAbs * 10 ^ z := by
    rw [Int.natAbs_mul, Int.natAbs_pow]
    rfl
  have := digitCount_eq (a * 10 ^ z) hne (q + z) (by
    rw [habs, Nat.pow_add]; exact Nat.mul_le_mul_right _ hl) (by
    rw [habs, show q + z + 1 = (q + 1) + z by omega, Nat.pow_add]
    exact Nat.mul_lt_mul_of_pos_right hh hz)
  omega

/-- Cutting `J` digits off a number with more than `J` digits removes `J` digits. -/
theorem digitCount_cut (m : Int) (J : Nat) (hm : m ≠ 0) (hu : Int.tdiv m (10 ^ J) ≠ 0) :
    digitCount (Int.tdiv m (10 ^ J)) + J = digitCount m := by
  obtain ⟨q, hq, hl, hh⟩ := digitCount_spec m hm
  have hp : 0 < 10 ^ J := Nat.pow_pos (by decide)
  have habs := natAbs_tdiv_pow m J
  have hpos : 0 < m.natAbs / 10 ^ J := by
    have := Int.natAbs_pos.mpr hu
    rw [habs] at this
    exact this
  have hJ : J ≤ q := by
    refine Nat.le_of_not_gt fun h => ?_
    have h1 : m.natAbs < 10 ^ J := by
      have := Nat.pow_le_pow_right (show 0 < 10 by decide) (show q + 1 ≤ J by omega)
      omega
    have := Nat.div_eq_of_lt h1
    omega
  have e : 10 ^ q = 10 ^ (q - J) * 10 ^ J := by rw [← Nat.pow_add]; congr 1; omega
  have e2 : 10 ^ (q + 1) = 10 ^ (q - J + 1) * 10 ^ J := by rw [← Nat.pow_add]; congr 1; omega
  have := digitCount_eq (Int.tdiv m (10 ^ J)) hu (q - J) (by
    rw [habs, Nat.le_div_iff_mul_le hp, ← e]; exact hl) (by
    rw [habs, Nat.div_lt_iff_lt_mul hp, ← e2]; exact hh)
  omega

/-! ## Stripping trailing zeros -/

/-- The loop of `stripZeros` removes `z` zeros and nothing else. -/
theorem stripAux_spec (fuel : Nat) (m e : Int) (h : m.natAbs ≤ fuel) :
    ∃ (m' : Int) (z : Nat), stripAux fuel m e = (m', e + z) ∧ m = m' * 10 ^ z ∧
      (m ≠ 0 → Int.tmod m' 10 ≠ 0) := by
  induction fuel generalizing m e with
  | zero => exact ⟨m, 0, by simp [stripAux], by simp, fun _ => by omega⟩
  | succ f ih =>
    unfold stripAux
    by_cases hc : m ≠ 0 ∧ Int.tmod m 10 = 0
    · simp only [hc, ne_eq, not_false_eq_true, and_self, ite_true]
      have hdvd : (10 : Int) ∣ m := Int.dvd_of_tmod_eq_zero hc.2
      have hlt : (Int.tdiv m 10).natAbs ≤ f := by
        have : (Int.tdiv m 10).natAbs = m.natAbs / 10 := by
          have := natAbs_tdiv_pow m 1
          simpa using this
        have h1 : 0 < m.natAbs := Int.natAbs_pos.mpr hc.1
        omega
      obtain ⟨m', z, h1, h2, h3⟩ := ih (Int.tdiv m 10) (e + 1) hlt
      refine ⟨m', z + 1, ?_, ?_, fun hm => h3 ?_⟩
      · rw [h1]; simp only [Prod.mk.injEq, true_and]; rw [Int.natCast_succ, Int.add_assoc, Int.add_comm 1 (z : Int)]
      · have := Int.tdiv_mul_cancel hdvd
        rw [Int.pow_succ, ← Int.mul_assoc, ← h2, this]
      · intro h0
        have := Int.tdiv_mul_cancel hdvd
        rw [h0] at this
        exact hc.1 (by omega)
    · simp only [hc, ite_false]
      refine ⟨m, 0, by simp, by simp, fun hm => ?_⟩
      intro h0
      exact hc ⟨hm, h0⟩

/-- `stripZeros` removes `z` zeros and leaves a mantissa that is not divisible by ten. -/
theorem stripZeros_spec (m e : Int) :
    ∃ (m' : Int) (z : Nat), stripZeros m e = (m', e + z) ∧ m = m' * 10 ^ z ∧
      (m ≠ 0 → Int.tmod m' 10 ≠ 0) :=
  stripAux_spec _ m e (Nat.le_refl _)

/-- A mantissa that is already stripped is left alone. -/
theorem stripZeros_stripped (m e : Int) (h : m ≠ 0 → Int.tmod m 10 ≠ 0) : stripZeros m e = (m, e) := by
  unfold stripZeros
  cases hn : m.natAbs with
  | zero => simp [stripAux]
  | succ k =>
    have : m ≠ 0 := by omega
    simp [stripAux, h this]

/-! ## The cutting loops -/

/-- After `j` digits are cut, `t` more is the least number that brings the magnitude `N` below
`2^113`: the loops of the driver and of `fitFloating` stop there. -/
def Cuts (N j t : Nat) : Prop :=
  N / 10 ^ (j + t) < 2 ^ 113 ∧ ∀ i, i < t → 2 ^ 113 ≤ N / 10 ^ (j + i)

/-- The least number of cuts is unique. -/
theorem cuts_unique {N j t t' : Nat} (h : Cuts N j t) (h' : Cuts N j t') : t = t' := by
  rcases Nat.lt_trichotomy t t' with c | c | c
  · exact absurd (h'.2 t c) (Nat.not_le.mpr h.1)
  · exact c
  · exact absurd (h.2 t' c) (Nat.not_le.mpr h'.1)

/-- A cut by one digit removes at least one bit of a non-zero value. -/
theorem bitLen_tdiv_ten_lt (x : Int) (h : 0 < bitLen x) : bitLen (Int.tdiv x 10) < bitLen x := by
  have hx : x ≠ 0 := by
    intro h0
    subst h0
    simp [bitLen] at h
  have h1 := natAbs_lt_two_pow_bitLen x hx
  obtain ⟨b, hb⟩ : ∃ b, bitLen x = b + 1 := ⟨bitLen x - 1, by omega⟩
  have hd : (Int.tdiv x 10).natAbs = x.natAbs / 10 := by
    have := natAbs_tdiv_pow x 1
    simpa using this
  have : bitLen (Int.tdiv x 10) ≤ b := by
    rw [bitLen_le_iff, hd, Nat.div_lt_iff_lt_mul (by decide)]
    rw [hb, Nat.pow_succ] at h1
    omega
  omega

/-- The loop of the driver cuts digits until the mantissa has at most 113 bits. -/
theorem truncateAux_spec (fuel : Nat) (m x e : Int) (j : Nat) (hx : x = Int.tdiv m (10 ^ j))
    (h : bitLen x ≤ fuel) :
    ∃ t : Nat, truncateAux fuel x e = (Int.tdiv m (10 ^ (j + t)), e + t) ∧ Cuts m.natAbs j t := by
  induction fuel generalizing x e j with
  | zero =>
    have h0 := (bitLen_le_iff x 0).mp h
    have hd := natAbs_tdiv_pow m j
    refine ⟨0, ?_, ?_⟩
    · simp [truncateAux, hx]
    · refine ⟨?_, fun i hi => by omega⟩
      rw [Nat.add_zero, ← hd, ← hx]
      have : 2 ^ 0 ≤ 2 ^ 113 := Nat.pow_le_pow_right (by decide) (by decide)
      omega
  | succ f ih =>
    unfold truncateAux
    by_cases c : bitLen x > mantissaBits
    · simp only [c, ite_true]
      have hpos : 0 < bitLen x := by unfold mantissaBits at c; omega
      have hlt := bitLen_tdiv_ten_lt x hpos
      have hx' : Int.tdiv x 10 = Int.tdiv m (10 ^ (j + 1)) := by rw [hx, tdiv_pow_succ]
      obtain ⟨t, h1, h2, h3⟩ := ih (Int.tdiv x 10) (e + 1) (j + 1) hx' (by omega)
      refine ⟨t + 1, ?_, ?_, ?_⟩
      · rw [h1, show j + 1 + t = j + (t + 1) by omega, Int.natCast_succ, Int.add_assoc,
          Int.add_comm 1 (t : Int)]
      · rw [← show j + 1 + t = j + (t + 1) by omega]; exact h2
      · intro i hi
        cases i with
        | zero =>
          have := (lt_bitLen_iff x 113).mp (by unfold mantissaBits at c; omega)
          rw [hx, natAbs_tdiv_pow] at this
          simpa using this
        | succ i' =>
          have := h3 i' (by omega)
          rw [show j + (i' + 1) = j + 1 + i' by omega]; exact this
    · simp only [c, ite_false]
      refine ⟨0, by simp [hx], ?_, fun i hi => by omega⟩
      have := (bitLen_le_iff x 113).mp (by unfold mantissaBits at c; omega)
      rw [hx, natAbs_tdiv_pow] at this
      simpa using this

/-- Cutting `j` digits is `withScale` at the scale `s - j`. -/
theorem withScale_down (m s scale : Int) (j : Nat) (hs : scale = s - j) :
    withScale m s scale = Int.tdiv m (10 ^ j) := by
  unfold withScale
  by_cases hm : m = 0
  · simp [hm]
  · have : ¬ s < scale := by omega
    have e : (s - scale).toNat = j := by omega
    simp [hm, this, e]

/-- The loop of `fitFloating` cuts digits until the mantissa has at most 113 bits. -/
theorem shrinkScale_spec (m s : Int) (fuel j : Nat) (scale : Int) (hs : scale = s - j)
    (h : bitLen (Int.tdiv m (10 ^ j)) ≤ fuel) :
    ∃ t : Nat, shrinkScale m s fuel scale = s - ((j + t : Nat) : Int) ∧ Cuts m.natAbs j t := by
  induction fuel generalizing j scale with
  | zero =>
    have h0 := (bitLen_le_iff _ 0).mp h
    rw [natAbs_tdiv_pow] at h0
    refine ⟨0, ?_, ?_, fun i hi => by omega⟩
    · simp [shrinkScale, hs]
    · have : 2 ^ 0 ≤ 2 ^ 113 := Nat.pow_le_pow_right (by decide) (by decide)
      simpa using (by omega : m.natAbs / 10 ^ j < 2 ^ 113)
  | succ f ih =>
    unfold shrinkScale
    rw [withScale_down m s scale j hs]
    by_cases c : bitLen (Int.tdiv m (10 ^ j)) > mantissaBits
    · simp only [c, ite_true]
      have hpos : 0 < bitLen (Int.tdiv m (10 ^ j)) := by unfold mantissaBits at c; omega
      have hlt := bitLen_tdiv_ten_lt (Int.tdiv m (10 ^ j)) hpos
      rw [tdiv_pow_succ] at hlt
      obtain ⟨t, h1, h2, h3⟩ := ih (j + 1) (scale - 1) (by omega) (by omega)
      refine ⟨t + 1, ?_, ?_, ?_⟩
      · rw [h1, show j + 1 + t = j + (t + 1) by omega]
      · rw [← show j + 1 + t = j + (t + 1) by omega]; exact h2
      · intro i hi
        cases i with
        | zero =>
          have := (lt_bitLen_iff (Int.tdiv m (10 ^ j)) 113).mp (by unfold mantissaBits at c; omega)
          rw [natAbs_tdiv_pow] at this
          simpa using this
        | succ i' =>
          have := h3 i' (by omega)
          rw [show j + (i' + 1) = j + 1 + i' by omega]; exact this
    · simp only [c, ite_false]
      refine ⟨0, by simp [hs], ?_, fun i hi => by omega⟩
      have := (bitLen_le_iff (Int.tdiv m (10 ^ j)) 113).mp (by unfold mantissaBits at c; omega)
      rw [natAbs_tdiv_pow] at this
      simpa using this

/-! ## Stripped numbers and cuts -/

/-- Trailing zeros of the mantissa do not change a cut. -/
theorem withScale_strip (m0 : Int) (z : Nat) (s k : Int) :
    withScale (m0 * 10 ^ z) s k = withScale m0 (s - z) k := by
  by_cases hm : m0 = 0
  · subst hm; simp [withScale]
  have hM : m0 * 10 ^ z ≠ 0 := Int.mul_ne_zero hm (Int.pow_ne_zero (by decide))
  have hp : ∀ i : Nat, (10 : Int) ^ i ≠ 0 := fun i => Int.pow_ne_zero (by decide)
  unfold withScale
  simp only [hm, hM, ite_false]
  by_cases h1 : s < k
  · have h2 : s - z < k := by omega
    simp only [h1, h2, ite_true]
    have : (k - (s - z)).toNat = (k - s).toNat + z := by omega
    rw [this, Int.pow_add, Int.mul_assoc, Int.mul_comm (10 ^ z)]
  · simp only [h1, ite_false]
    by_cases h2 : s - z < k
    · simp only [h2, ite_true]
      have e : m0 * 10 ^ z = (m0 * 10 ^ (k - (s - z)).toNat) * 10 ^ (s - k).toNat := by
        rw [Int.mul_assoc, ← Int.pow_add]
        congr 2
        omega
      rw [e, Int.mul_tdiv_cancel _ (hp _)]
    · simp only [h2, ite_false]
      have e : (10 : Int) ^ (s - k).toNat = 10 ^ z * 10 ^ (s - z - k).toNat := by
        rw [← Int.pow_add]
        congr 1
        omega
      rw [e, ← tdiv_tdiv _ _ _ (Int.pow_pos (by decide)) (Int.pow_pos (by decide)),
        Int.mul_tdiv_cancel _ (hp _)]

/-! ## The driver -/

/-- What the driver does with a number whose stripped mantissa is `m0` after `z` zeros: it cuts `t`
digits, and sends the result exactly when the exponent is in the wire range. -/
theorem driver_char (n : Dec) (m0 : Int) (z : Nat)
    (hz : stripZeros n.int (-n.scale.val) = (m0, -n.scale.val + z)) :
    ∃ t : Nat, Cuts m0.natAbs 0 t ∧
      (driverEncode n = .error .exponentOutOfRange ↔ ¬ InWireExponent (-n.scale.val + z + t)) ∧
      (InWireExponent (-n.scale.val + z + t) → ∃ w : Wire, driverEncode n = .ok w ∧
        w.mantissa = m0.natAbs / 10 ^ t ∧ w.exponent = -n.scale.val + z + t ∧
        w.negative = decide (Int.tdiv m0 (10 ^ t) < 0)) := by
  obtain ⟨t, h1, h2⟩ := truncateAux_spec (bitLen m0) m0 m0 (-n.scale.val + z) 0 (by simp)
    (Nat.le_refl _)
  simp only [Nat.zero_add] at h1 h2
  have hlt : (Int.tdiv m0 (10 ^ t)).natAbs < 2 ^ 113 := by
    rw [natAbs_tdiv_pow]; simpa using h2.1
  have hmid : driverEncode n = if h : InWireExponent (-n.scale.val + z + t) ∧
      (Int.tdiv m0 (10 ^ t)).natAbs < 2 ^ 113 then
      .ok ⟨decide (Int.tdiv m0 (10 ^ t) < 0), (Int.tdiv m0 (10 ^ t)).natAbs, h.2,
        -n.scale.val + z + t⟩ else .error .exponentOutOfRange := by
    unfold driverEncode
    rw [hz]
    dsimp only
    rw [h1]
  refine ⟨t, by simpa using h2, ?_, ?_⟩
  · rw [hmid]
    split
    · rename_i hh
      simp [hh.1]
    · rename_i hh
      have : ¬ InWireExponent (-n.scale.val + z + t) := fun h => hh ⟨h, hlt⟩
      simp [this]
  · intro hw
    refine ⟨⟨decide (Int.tdiv m0 (10 ^ t) < 0), (Int.tdiv m0 (10 ^ t)).natAbs, hlt,
      -n.scale.val + z + t⟩, ?_, ?_, ?_, ?_⟩
    · rw [hmid]
      split
      · rfl
      · rename_i hh
        exact absurd ⟨hw, hlt⟩ hh
    · exact natAbs_tdiv_pow m0 t
    · rfl
    · rfl

/-- `Intact` holds exactly when the stripped mantissa has at most 112 bits and its exponent is in
the wire range. -/
theorem intact_iff (n : Dec) (m0 : Int) (z : Nat) (hM : n.int = m0 * 10 ^ z)
    (hs : n.int ≠ 0 → Int.tmod m0 10 ≠ 0)
    (hz : stripZeros n.int (-n.scale.val) = (m0, -n.scale.val + z)) :
    Intact n ↔ InWireExponent (-n.scale.val + z) ∧ m0.natAbs < 2 ^ 112 := by
  obtain ⟨t, hc, hE, hW⟩ := driver_char n m0 z hz
  have hp : (10 : Int) ^ z ≠ 0 := Int.pow_ne_zero (by decide)
  constructor
  · rintro ⟨w, hw, hsame⟩
    have hin : InWireExponent (-n.scale.val + z + t) := by
      refine Classical.byContradiction fun h => ?_
      have := hE.mpr h
      rw [this] at hw
      cases hw
    obtain ⟨w', hw', hm, he, hn⟩ := hW hin
    rw [hw] at hw'
    cases hw'
    have hSame := hsame
    unfold SameNumber Wire.arrives at hSame
    rw [he] at hSame
    simp only [Int.neg_add, Int.neg_neg] at hSame
    have hle : n.scale.val + -↑z + -↑t ≤ n.scale.val := by omega
    simp only [hle, ite_true] at hSame
    have hexp : (n.scale.val - (n.scale.val + -↑z + -↑t)).toNat = z + t := by omega
    rw [hexp] at hSame
    have hmag : (if w.negative = true then -((w.mantissa % 2 ^ 112 : Nat) : Int)
        else ((w.mantissa % 2 ^ 112 : Nat) : Int)).natAbs = w.mantissa % 2 ^ 112 := by
      split
      · rw [Int.natAbs_neg]; rfl
      · rfl
    generalize (if w.negative = true then -((w.mantissa % 2 ^ 112 : Nat) : Int)
        else ((w.mantissa % 2 ^ 112 : Nat) : Int)) = m1 at hSame hmag
    rw [hM, Int.pow_add] at hSame
    have hmul : m1 * 10 ^ t = m0 := by
      refine Int.eq_of_mul_eq_mul_right hp ?_
      rw [← hSame]
      ac_rfl
    have ht0 : t = 0 := by
      refine Classical.byContradiction fun hne => ?_
      have h113 := hc.2 0 (by omega)
      have hm0 : m0 ≠ 0 := by
        intro h0
        rw [h0] at h113
        simp at h113
      have hn0 : n.int ≠ 0 := by
        rw [hM]; exact Int.mul_ne_zero hm0 hp
      obtain ⟨t', rfl⟩ : ∃ t', t = t' + 1 := ⟨t - 1, by omega⟩
      have hd : (10 : Int) ∣ m0 := ⟨m1 * 10 ^ t', by rw [← hmul, Int.pow_succ]; ac_rfl⟩
      exact hs hn0 (Int.tmod_eq_zero_of_dvd hd)
    subst ht0
    simp only [Int.pow_zero, Int.mul_one] at hmul
    subst hmul
    have := Nat.mod_lt w.mantissa (show 0 < 2 ^ 112 by decide)
    refine ⟨by simpa using hin, by omega⟩
  · rintro ⟨hin, hlt⟩
    have ht0 : t = 0 := by
      refine Classical.byContradiction fun hne => ?_
      have h113 := hc.2 0 (by omega)
      have : 2 ^ 112 ≤ 2 ^ 113 := Nat.pow_le_pow_right (by decide) (by decide)
      simp at h113
      omega
    subst ht0
    obtain ⟨w, hw, hm, he, hn⟩ := hW (by simpa using hin)
    refine ⟨w, hw, ?_⟩
    unfold SameNumber Wire.arrives
    rw [he]
    have hle : -(-n.scale.val + ↑z + ↑(0 : Nat)) ≤ n.scale.val := by omega
    have hexp : (n.scale.val - -(-n.scale.val + ↑z + ↑(0 : Nat))).toNat = z := by omega
    dsimp only
    simp only [Int.natCast_zero, Int.add_zero] at hle hexp ⊢
    simp only [hle, ite_true]
    rw [hexp, hM]
    simp only [Nat.pow_zero, Nat.div_one] at hm hn
    rw [hm] at *
    rw [Nat.mod_eq_of_lt hlt]
    have : (if w.negative = true then -((m0.natAbs : Nat) : Int) else ((m0.natAbs : Nat) : Int)) = m0 := by
      rw [hn]
      by_cases h0 : m0 < 0 <;> simp [h0] <;> omega
    rw [this]

/-! ## `fitFloating` -/

/-- The digits above the 35 that fit are cut in any case: fewer cuts leave at least `2^113`. -/
theorem excess_cuts (m0 : Int) (hm : m0 ≠ 0) (i : Nat) (hi : i < digitCount m0 - mantissaDigits) :
    2 ^ 113 ≤ m0.natAbs / 10 ^ i := by
  obtain ⟨q, hq, hl, _⟩ := digitCount_spec m0 hm
  unfold mantissaDigits at hi
  rw [hq] at hi
  rw [Nat.le_div_iff_mul_le (Nat.pow_pos (by decide))]
  have h1 : 2 ^ 113 ≤ 10 ^ 35 := by decide
  have h2 : 10 ^ (35 + i) ≤ 10 ^ q := Nat.pow_le_pow_right (by decide) (by omega)
  rw [Nat.pow_add] at h2
  have := Nat.mul_le_mul_right (10 ^ i) h1
  omega

/-- The first loop of `fitFloating` stops at the cut count of the driver. -/
theorem scale1_eq (m0 s0 : Int) (hm : m0 ≠ 0) :
    ∃ t : Nat, Cuts m0.natAbs 0 t ∧
      shrinkScale m0 s0 (bitLen (withScale m0 s0 (s0 - ((digitCount m0 - mantissaDigits : Nat) : Int))))
        (s0 - ((digitCount m0 - mantissaDigits : Nat) : Int)) = s0 - t := by
  have hw := withScale_down m0 s0 (s0 - ((digitCount m0 - mantissaDigits : Nat) : Int))
    (digitCount m0 - mantissaDigits) rfl
  rw [hw]
  obtain ⟨t', h1, h2, h3⟩ := shrinkScale_spec m0 s0 _ (digitCount m0 - mantissaDigits) _ rfl
    (Nat.le_refl _)
  refine ⟨digitCount m0 - mantissaDigits + t', ⟨?_, ?_⟩, h1⟩
  · simpa using h2
  · intro i hi
    by_cases c : i < digitCount m0 - mantissaDigits
    · simpa using excess_cuts m0 hm i c
    · have := h3 (i - (digitCount m0 - mantissaDigits)) (by omega)
      rw [show digitCount m0 - mantissaDigits + (i - (digitCount m0 - mantissaDigits)) = i by omega]
        at this
      simpa using this

/-- The result of `fitFloating` for a non-zero number whose range was checked, from the stripped
mantissa `m0`, its scale `s0` and the number `t` of digits cut. -/
def core (m0 s0 : Int) (t : Nat) : Except BindError Fit :=
  if 112 < bitLen (Int.tdiv m0 (10 ^ t)) then
    if t = 0 then .error (if InWireExponent (-s0) then .corrupted else .outOfRange)
    else shortenedFit m0 s0 (s0 - t - 1)
  else if t = 0 then (if InWireExponent (-s0) then .ok .asIs else .error .outOfRange)
  else shortenedFit m0 s0 (s0 - t)

/-- `fitFloating` of a non-zero number checks the range, then follows `core`. -/
theorem fit_eq (n : Dec) (hM : n.int ≠ 0) (m0 : Int) (z : Nat) (hMeq : n.int = m0 * 10 ^ z)
    (hz : stripZeros n.int (-n.scale.val) = (m0, -n.scale.val + z)) :
    ∃ t : Nat, Cuts m0.natAbs 0 t ∧
      fitFloating n = if -6143 ≤ (digitCount n.int : Int) - 1 - n.scale.val ∧
          (digitCount n.int : Int) - 1 - n.scale.val ≤ 6144 + mantissaDigits
        then core m0 (n.scale.val - z) t else .error .outOfRange := by
  have hm0 : m0 ≠ 0 := by
    intro h0; rw [h0] at hMeq; simp at hMeq; exact hM hMeq
  obtain ⟨t, hc, hsc⟩ := scale1_eq m0 (n.scale.val - z) hm0
  refine ⟨t, hc, ?_⟩
  have hnorm : normalizeDec n.int n.scale.val = (m0, n.scale.val - z) := by
    unfold normalizeDec
    simp only [hM, ite_false, hz]
    congr 1
    omega
  unfold fitFloating
  simp only [hM, ite_false]
  simp only [hnorm, hsc, withScale_down m0 (n.scale.val - z) _ t rfl]
  by_cases hr : -6143 ≤ (digitCount n.int : Int) - 1 - n.scale.val ∧
      (digitCount n.int : Int) - 1 - n.scale.val ≤ 6144 + mantissaDigits
  · simp only [hr]
    have hcut : (n.scale.val - ↑z - ↑t < n.scale.val - ↑z) ↔ t ≠ 0 := by omega
    unfold core intactBits
    by_cases ht : t = 0
    · simp only [ht, gt_iff_lt]
      simp
    · simp only [gt_iff_lt, hcut]
      simp [ht]
  · simp [hr]

/-- `shortenedFit` never binds the number as it is. -/
theorem shortenedFit_ne_asIs (m s sc : Int) : shortenedFit m s sc ≠ .ok .asIs := by
  unfold shortenedFit
  split
  split <;> simp

/-- `shortenedFit` never replaces the number by zero. -/
theorem shortenedFit_ne_zero (m s sc : Int) : shortenedFit m s sc ≠ .ok .zero := by
  unfold shortenedFit
  split
  split <;> simp

/-- `shortenedFit` never refuses a number as no number or as corrupted. -/
theorem shortenedFit_error (m s sc : Int) (e : BindError) (h : shortenedFit m s sc = .error e) :
    e = .outOfRange := by
  unfold shortenedFit at h
  split at h
  split at h <;> simp_all

/-- A shortened text of `shortenedFit` is the text of the stripped cut, whose exponent is in the
wire range. -/
theorem shortenedFit_ok (m s sc : Int) (x : List Char) (h : shortenedFit m s sc = .ok (.shortened x)) :
    ∃ m' s' : Int, normalizeDec (withScale m s sc) sc = (m', s') ∧ InWireExponent (-s') ∧
      x = renderSci m' (-s') := by
  unfold shortenedFit at h
  split at h
  rename_i m' s' hn
  split at h
  · rename_i hw
    cases h
    exact ⟨m', s', hn, hw, rfl⟩
  · cases h

/-- The converse of `shortenedFit_ok`. -/
theorem shortenedFit_of (m s sc m' s' : Int) (hn : normalizeDec (withScale m s sc) sc = (m', s'))
    (hw : InWireExponent (-s')) : shortenedFit m s sc = .ok (.shortened (renderSci m' (-s'))) := by
  unfold shortenedFit
  rw [hn]
  simp [hw]

/-- `core` binds the number as it is exactly when nothing is cut, the exponent is in range and the
mantissa has at most 112 bits. -/
theorem core_asIs (m0 s0 : Int) (t : Nat) (hc : Cuts m0.natAbs 0 t) :
    core m0 s0 t = .ok .asIs ↔ t = 0 ∧ InWireExponent (-s0) ∧ m0.natAbs < 2 ^ 112 := by
  have hb : 112 < bitLen (Int.tdiv m0 (10 ^ t)) ↔ 2 ^ 112 ≤ m0.natAbs / 10 ^ t := by
    rw [lt_bitLen_iff, natAbs_tdiv_pow]
  unfold core
  by_cases ht : t = 0
  · subst ht
    simp only [hb, Nat.pow_zero, Nat.div_one, ite_true]
    by_cases h1 : 2 ^ 112 ≤ m0.natAbs <;> by_cases h2 : InWireExponent (-s0) <;> simp [h1, h2]
    omega
  · constructor
    · intro h
      exfalso
      by_cases b : 112 < bitLen (Int.tdiv m0 (10 ^ t))
      · simp [ht, b] at h
        exact shortenedFit_ne_asIs _ _ _ h
      · simp [ht, b] at h
        exact shortenedFit_ne_asIs _ _ _ h
    · intro h; exact absurd h.1 ht

/-- `core` refuses the number as corrupted exactly when nothing is cut, the exponent is in range and
the mantissa has 113 bits. -/
theorem core_corrupted (m0 s0 : Int) (t : Nat) (hc : Cuts m0.natAbs 0 t) :
    core m0 s0 t = .error .corrupted ↔ t = 0 ∧ InWireExponent (-s0) ∧ 2 ^ 112 ≤ m0.natAbs := by
  have hb : 112 < bitLen (Int.tdiv m0 (10 ^ t)) ↔ 2 ^ 112 ≤ m0.natAbs / 10 ^ t := by
    rw [lt_bitLen_iff, natAbs_tdiv_pow]
  unfold core
  by_cases ht : t = 0
  · subst ht
    simp only [hb, Nat.pow_zero, Nat.div_one, ite_true]
    by_cases h1 : 2 ^ 112 ≤ m0.natAbs <;> by_cases h2 : InWireExponent (-s0) <;> simp [h1, h2]
  · constructor
    · intro h
      exfalso
      by_cases b : 112 < bitLen (Int.tdiv m0 (10 ^ t))
      · simp [ht, b] at h
        cases shortenedFit_error _ _ _ _ h
      · simp [ht, b] at h
        cases shortenedFit_error _ _ _ _ h
    · intro h; exact absurd h.1 ht

/-- `core` never replaces the number by zero. -/
theorem core_ne_zero (m0 s0 : Int) (t : Nat) : core m0 s0 t ≠ .ok .zero := by
  unfold core
  split <;> split <;> first
    | exact shortenedFit_ne_zero _ _ _
    | (split <;> simp)

/-- `core` never refuses the number as no number. -/
theorem core_ne_notANumber (m0 s0 : Int) (t : Nat) : core m0 s0 t ≠ .error .notANumber := by
  intro h
  unfold core at h
  split at h <;> split at h
  · split at h <;> simp at h
  · have := shortenedFit_error _ _ _ _ h
    cases this
  · split at h <;> simp at h
  · have := shortenedFit_error _ _ _ _ h
    cases this

/-- The cut count `J` of the finest cut with at most 112 bits: a cut of `J` digits has at most 112
bits and one of fewer digits has more. -/
def Min112 (N J : Nat) : Prop := N / 10 ^ J < 2 ^ 112 ∧ ∀ i, i < J → 2 ^ 112 ≤ N / 10 ^ i

/-- When digits are cut, `core` is the shortened fit of the finest cut with at most 112 bits. -/
theorem core_eq_short (m0 s0 : Int) (t : Nat) (hc : Cuts m0.natAbs 0 t) (ht : 1 ≤ t) :
    ∃ J : Nat, 1 ≤ J ∧ Min112 m0.natAbs J ∧ core m0 s0 t = shortenedFit m0 s0 (s0 - J) := by
  have hb : 112 < bitLen (Int.tdiv m0 (10 ^ t)) ↔ 2 ^ 112 ≤ m0.natAbs / 10 ^ t := by
    rw [lt_bitLen_iff, natAbs_tdiv_pow]
  have h2 : (2 : Nat) ^ 113 ≤ 10 * 2 ^ 112 := by decide
  by_cases b : 2 ^ 112 ≤ m0.natAbs / 10 ^ t
  · refine ⟨t + 1, by omega, ⟨?_, ?_⟩, ?_⟩
    · have e : m0.natAbs / 10 ^ (t + 1) = m0.natAbs / 10 ^ t / 10 := by
        rw [Nat.pow_succ, Nat.div_div_eq_div_mul]
      rw [e, Nat.div_lt_iff_lt_mul (by decide : 0 < 10)]
      have := hc.1
      simp only [Nat.zero_add] at this
      omega
    · intro i hi
      by_cases c : i < t
      · have := hc.2 i c
        simp only [Nat.zero_add] at this
        have h3 : (2 : Nat) ^ 112 ≤ 2 ^ 113 := Nat.pow_le_pow_right (by decide) (by decide)
        omega
      · have : i = t := by omega
        subst this; exact b
    · unfold core
      simp only [hb.mpr b, ite_true, show ¬ t = 0 by omega, ite_false]
      congr 1
      omega
  · refine ⟨t, ht, ⟨by omega, fun i hi => ?_⟩, ?_⟩
    · have := hc.2 i hi
      simp only [Nat.zero_add] at this
      have h3 : (2 : Nat) ^ 112 ≤ 2 ^ 113 := Nat.pow_le_pow_right (by decide) (by decide)
      omega
    · unfold core
      simp only [hb, b, show ¬ t = 0 by omega, ite_false]

/-- The stripped mantissa and the zeros removed, as `stripZeros` returns them. -/
theorem strip_data (n : Dec) :
    ∃ (m0 : Int) (z : Nat), n.int = m0 * 10 ^ z ∧ (n.int ≠ 0 → Int.tmod m0 10 ≠ 0) ∧
      stripZeros n.int (-n.scale.val) = (m0, -n.scale.val + z) := by
  obtain ⟨m0, z, h1, h2, h3⟩ := stripZeros_spec n.int (-n.scale.val)
  exact ⟨m0, z, h2, h3, h1⟩

/-- A number below `2^113` after stripping passes the range check when its exponent is in the wire
range. -/
theorem range_ok (n : Dec) (m0 : Int) (z : Nat) (hm0 : m0 ≠ 0) (hMeq : n.int = m0 * 10 ^ z)
    (hN : m0.natAbs < 2 ^ 113) (hin : InWireExponent (-n.scale.val + z)) :
    -6143 ≤ (digitCount n.int : Int) - 1 - n.scale.val ∧
      (digitCount n.int : Int) - 1 - n.scale.val ≤ 6144 + mantissaDigits := by
  obtain ⟨q, hq, hl, _⟩ := digitCount_spec m0 hm0
  have hdc : digitCount n.int = digitCount m0 + z := by
    rw [hMeq]; exact digitCount_mul_pow m0 z hm0
  have hq35 : q < 35 := by
    refine Nat.lt_of_not_ge fun h => ?_
    have := Nat.pow_le_pow_right (show 0 < 10 by decide) h
    have h2 : 2 ^ 113 ≤ 10 ^ 35 := by decide
    omega
  unfold InWireExponent at hin
  unfold mantissaDigits
  rw [hdc, hq]
  push_cast
  omega

/-- A stripped mantissa below `2^113` is sent without cuts: the driver succeeds exactly when the
exponent is in the wire range. -/
theorem driver_small (n : Dec) (m0 : Int) (z : Nat)
    (hz : stripZeros n.int (-n.scale.val) = (m0, -n.scale.val + z)) (hN : m0.natAbs < 2 ^ 113) :
    (driverEncode n = .error .exponentOutOfRange ↔ ¬ InWireExponent (-n.scale.val + z)) ∧
      ((∃ w : Wire, driverEncode n = .ok w) ↔ InWireExponent (-n.scale.val + z)) := by
  obtain ⟨t, hc, hE, hW⟩ := driver_char n m0 z hz
  have ht : t = 0 := by
    refine Classical.byContradiction fun hne => ?_
    have := hc.2 0 (by omega)
    simp only [Nat.add_zero, Nat.pow_zero, Nat.div_one] at this
    omega
  subst ht
  simp only [Int.natCast_zero, Int.add_zero] at hE hW
  refine ⟨hE, ?_⟩
  constructor
  · rintro ⟨w, hw⟩
    refine Classical.byContradiction fun h => ?_
    rw [hE.mpr h] at hw
    cases hw
  · intro h
    obtain ⟨w, hw, _⟩ := hW h
    exact ⟨w, hw⟩

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingAsIs`. -/
theorem fitFloatingAsIs : Hdb.Spec.fitFloatingAsIs := by
  intro n
  by_cases hM : n.int = 0
  · have hI := intact_iff n 0 0 (by simp [hM]) (fun h => absurd hM h)
      (by rw [hM]; simp [stripZeros, stripAux])
    rw [hI]
    unfold fitFloating
    simp only [hM, ite_true]
    by_cases h : InWireExponent (-n.scale.val) <;> simp [h]
  · obtain ⟨m0, z, hMeq, hs, hz⟩ := strip_data n
    obtain ⟨t, hc, hfit⟩ := fit_eq n hM m0 z hMeq hz
    have hm0 : m0 ≠ 0 := by
      intro h0; rw [h0] at hMeq; simp at hMeq; exact hM hMeq
    rw [hfit, intact_iff n m0 z hMeq hs hz]
    have e : -(n.scale.val - (z : Int)) = -n.scale.val + z := by omega
    by_cases hr : -6143 ≤ (digitCount n.int : Int) - 1 - n.scale.val ∧
        (digitCount n.int : Int) - 1 - n.scale.val ≤ 6144 + mantissaDigits
    · simp only [hr, and_self, ite_true]
      rw [core_asIs _ _ _ hc, e]
      constructor
      · rintro ⟨_, h1, h2⟩; exact ⟨h1, h2⟩
      · rintro ⟨h1, h2⟩
        refine ⟨?_, h1, h2⟩
        refine Classical.byContradiction fun hne => ?_
        have := hc.2 0 (by omega)
        have h3 : 2 ^ 112 ≤ 2 ^ 113 := Nat.pow_le_pow_right (by decide) (by decide)
        simp only [Nat.add_zero, Nat.pow_zero, Nat.div_one] at this
        omega
    · simp only [hr, ite_false]
      constructor
      · intro h; cases h
      · rintro ⟨h1, h2⟩
        exact absurd (range_ok n m0 z hm0 hMeq (by
          have h3 : 2 ^ 112 ≤ 2 ^ 113 := Nat.pow_le_pow_right (by decide) (by decide)
          omega) h1) hr

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingNeverNotANumber`. -/
theorem fitFloatingNeverNotANumber : Hdb.Spec.fitFloatingNeverNotANumber := by
  intro n h
  by_cases hM : n.int = 0
  · unfold fitFloating at h
    simp only [hM, ite_true] at h
    split at h <;> cases h
  · obtain ⟨m0, z, hMeq, _, hz⟩ := strip_data n
    obtain ⟨t, hc, hfit⟩ := fit_eq n hM m0 z hMeq hz
    rw [hfit] at h
    split at h
    · exact core_ne_notANumber _ _ _ h
    · cases h

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingZero`. -/
theorem fitFloatingZero : Hdb.Spec.fitFloatingZero := by
  intro n
  by_cases hM : n.int = 0
  · have hz : stripZeros n.int (-n.scale.val) = (0, -n.scale.val + ((0 : Nat) : Int)) := by
      rw [hM]; simp [stripZeros, stripAux]
    have hd := driver_small n 0 0 hz (by decide)
    simp only [Int.natCast_zero, Int.add_zero] at hd
    rw [hd.1]
    unfold fitFloating
    simp only [hM, ite_true]
    by_cases h : InWireExponent (-n.scale.val) <;> simp [h]
  · obtain ⟨m0, z, hMeq, _, hz⟩ := strip_data n
    obtain ⟨t, hc, hfit⟩ := fit_eq n hM m0 z hMeq hz
    rw [hfit]
    constructor
    · intro h
      split at h
      · exact absurd h (core_ne_zero _ _ _)
      · cases h
    · rintro ⟨h, _⟩
      exact absurd h hM

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingCorrupted`. -/
theorem fitFloatingCorrupted : Hdb.Spec.fitFloatingCorrupted := by
  intro n
  by_cases hM : n.int = 0
  · have hz : stripZeros n.int (-n.scale.val) = (0, -n.scale.val + ((0 : Nat) : Int)) := by
      rw [hM]; simp [stripZeros, stripAux]
    have hd := driver_small n 0 0 hz (by decide)
    have hI := intact_iff n 0 0 (by simp [hM]) (fun h => absurd hM h) hz
    unfold fitFloating
    simp only [hM, ite_true]
    constructor
    · intro h
      split at h <;> cases h
    · rintro ⟨_, hok, hni⟩
      exact absurd (hI.mpr ⟨by simpa using hd.2.mp hok, by decide⟩) hni
  · obtain ⟨m0, z, hMeq, hs, hz⟩ := strip_data n
    obtain ⟨t, hc, hfit⟩ := fit_eq n hM m0 z hMeq hz
    have hm0 : m0 ≠ 0 := by
      intro h0; rw [h0] at hMeq; simp at hMeq; exact hM hMeq
    have hTr : DriverTruncates n ↔ 2 ^ 113 ≤ m0.natAbs := by
      unfold DriverTruncates; rw [hz]
    rw [hfit, hTr, intact_iff n m0 z hMeq hs hz]
    have e : -(n.scale.val - (z : Int)) = -n.scale.val + z := by omega
    by_cases hr : -6143 ≤ (digitCount n.int : Int) - 1 - n.scale.val ∧
        (digitCount n.int : Int) - 1 - n.scale.val ≤ 6144 + mantissaDigits
    · simp only [hr, and_self, ite_true]
      rw [core_corrupted _ _ _ hc, e]
      constructor
      · rintro ⟨ht, h1, h2⟩
        subst ht
        have := hc.1
        simp only [Nat.add_zero, Nat.pow_zero, Nat.div_one] at this
        have hlt : m0.natAbs < 2 ^ 113 := this
        refine ⟨by omega, ?_, fun h => by omega⟩
        exact (driver_small n m0 z hz hlt).2.mpr h1
      · rintro ⟨h1, ⟨w, hw⟩, h3⟩
        have hlt : m0.natAbs < 2 ^ 113 := by omega
        have hin := ((driver_small n m0 z hz hlt).2).mp ⟨w, hw⟩
        refine ⟨?_, hin, ?_⟩
        · refine Classical.byContradiction fun hne => ?_
          have := hc.2 0 (by omega)
          simp only [Nat.add_zero, Nat.pow_zero, Nat.div_one] at this
          omega
        · refine Classical.byContradiction fun hne => h3 ⟨hin, by omega⟩
    · simp only [hr, ite_false]
      constructor
      · intro h
        cases h
      · rintro ⟨h1, ⟨w, hw⟩, _⟩
        have hlt : m0.natAbs < 2 ^ 113 := by omega
        exact absurd (range_ok n m0 z hm0 hMeq hlt
          (((driver_small n m0 z hz hlt).2).mp ⟨w, hw⟩)) hr

/-- A shortened result needs digits to be cut. -/
theorem core_short_t (m0 s0 : Int) (t : Nat) (x : List Char)
    (h : core m0 s0 t = .ok (.shortened x)) : 1 ≤ t := by
  refine Nat.pos_of_ne_zero fun ht => ?_
  subst ht
  unfold core at h
  simp only [ite_true] at h
  split at h <;> split at h <;> cases h

/-- A cut with at most 112 bits has a non-zero magnitude. -/
theorem min112_pos {N J : Nat} (h : Min112 N J) (hJ : 1 ≤ J) : 1 ≤ N / 10 ^ J := by
  obtain ⟨J', rfl⟩ : ∃ J', J = J' + 1 := ⟨J - 1, by omega⟩
  have := h.2 J' (by omega)
  have e : N / 10 ^ (J' + 1) = N / 10 ^ J' / 10 := by
    rw [Nat.pow_succ, Nat.div_div_eq_div_mul]
  rw [e, Nat.le_div_iff_mul_le (by decide)]
  have h2 : (10 : Nat) ≤ 2 ^ 112 := by decide
  omega

/-- The finest cut with at most 112 bits: `J` digits are cut, and any finer cut has more bits. -/
theorem finest_of (n : Dec) (m0 : Int) (z : Nat) (hm0 : m0 ≠ 0) (hMeq : n.int = m0 * 10 ^ z)
    (J : Nat) (hJ : 1 ≤ J) (hmin : Min112 m0.natAbs J) :
    FinestIntactCut n (n.scale.val - z - J) (Int.tdiv m0 (10 ^ J)) := by
  have hw : withScale n.int n.scale.val (n.scale.val - z - J) = Int.tdiv m0 (10 ^ J) := by
    rw [hMeq, withScale_strip]
    exact withScale_down m0 (n.scale.val - z) _ J rfl
  refine ⟨?_, ?_, ?_⟩
  · rw [← hw]; exact withScale_truncates _ _ _
  · rw [bitLen_le_iff, natAbs_tdiv_pow]; exact hmin.1
  · intro k' u' hk htr
    have hu' := truncatesTo_unique htr (withScale_truncates n.int n.scale.val k')
    rw [hu', hMeq, withScale_strip, lt_bitLen_iff]
    have h0 := hmin.2 0 hJ
    simp only [Nat.pow_zero, Nat.div_one] at h0
    unfold withScale
    simp only [hm0, ite_false]
    by_cases h : n.scale.val - z < k'
    · simp only [h, ite_true]
      rw [Int.natAbs_mul, Int.natAbs_pow]
      have : 0 < (10 : Int).natAbs ^ (k' - (n.scale.val - z)).toNat := Nat.pow_pos (by decide)
      have := Nat.le_mul_of_pos_right m0.natAbs this
      omega
    · simp only [h, ite_false]
      rw [natAbs_tdiv_pow]
      exact hmin.2 _ (by omega)

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingShortenedSound`. -/
theorem fitFloatingShortenedSound : Hdb.Spec.fitFloatingShortenedSound := by
  intro n x h
  by_cases hM : n.int = 0
  · unfold fitFloating at h
    simp only [hM, ite_true] at h
    split at h <;> cases h
  obtain ⟨m0, z, hMeq, hs, hz⟩ := strip_data n
  obtain ⟨t, hc, hfit⟩ := fit_eq n hM m0 z hMeq hz
  have hm0 : m0 ≠ 0 := by
    intro h0; rw [h0] at hMeq; simp at hMeq; exact hM hMeq
  rw [hfit] at h
  have hr' : -6143 ≤ (digitCount n.int : Int) - 1 - n.scale.val ∧
      (digitCount n.int : Int) - 1 - n.scale.val ≤ 6144 + mantissaDigits := by
    refine Classical.byContradiction fun hn => ?_
    simp only [hn, ite_false] at h
    cases h
  simp only [hr', and_self, ite_true] at h
  have ht1 := core_short_t _ _ _ _ h
  obtain ⟨J, hJ, hmin, hcs⟩ := core_eq_short m0 (n.scale.val - z) t hc ht1
  rw [hcs] at h
  have hTr : DriverTruncates n := by
    unfold DriverTruncates
    rw [hz]
    have := hc.2 0 ht1
    simpa using this
  refine ⟨hTr, ?_⟩
  obtain ⟨m', s', hn, hw, hx⟩ := shortenedFit_ok _ _ _ _ h
  rw [withScale_down m0 (n.scale.val - z) _ J rfl] at hn
  have hu0 : Int.tdiv m0 (10 ^ J) ≠ 0 := by
    intro h0
    have := min112_pos hmin hJ
    rw [← natAbs_tdiv_pow, h0] at this
    simp at this
  obtain ⟨u0, z2, hz2, hu2, hs2⟩ := stripZeros_spec (Int.tdiv m0 (10 ^ J))
    (-(n.scale.val - z - J))
  unfold normalizeDec at hn
  simp only [hu0, ite_false, hz2, Prod.mk.injEq] at hn
  obtain ⟨rfl, rfl⟩ := hn
  have hlo : Bounded.lo 64 ≤ -(-(n.scale.val - ↑z - ↑J) + ↑z2) := by
    unfold Bounded.lo
    unfold InWireExponent at hw
    have : (2 : Int) ^ (64 - 1) = 9223372036854775808 := by decide
    omega
  have hhi : -(-(n.scale.val - ↑z - ↑J) + ↑z2) ≤ Bounded.hi 64 := by
    unfold Bounded.hi
    unfold InWireExponent at hw
    have : (2 : Int) ^ (64 - 1) = 9223372036854775808 := by decide
    omega
  have hmag : u0.natAbs < 2 ^ 112 := by
    have h1 : (Int.tdiv m0 (10 ^ J)).natAbs = u0.natAbs * 10 ^ z2 := by
      rw [hu2, Int.natAbs_mul, Int.natAbs_pow]; rfl
    have h2 := hmin.1
    rw [← natAbs_tdiv_pow] at h2
    have : 0 < 10 ^ z2 := Nat.pow_pos (by decide)
    have := Nat.le_mul_of_pos_right u0.natAbs this
    omega
  refine ⟨⟨u0, ⟨_, hlo, hhi⟩⟩, n.scale.val - z - J, Int.tdiv m0 (10 ^ J),
    finest_of n m0 z hm0 hMeq J hJ hmin, ?_, ?_, ?_⟩
  · rw [hx]
    exact Hdb.Proofs.Shortened.renderSciParses u0 ⟨_, hlo, hhi⟩
  · show SameNumber u0 _ _ _
    unfold SameNumber
    have hle : -(-(n.scale.val - ↑z - ↑J) + ↑z2) ≤ n.scale.val - ↑z - ↑J := by omega
    have hex : (n.scale.val - ↑z - ↑J - -(-(n.scale.val - ↑z - ↑J) + ↑z2)).toNat = z2 := by omega
    simp only [hle, ite_true, hex]
    exact hu2.symm
  · have hI := intact_iff ⟨u0, ⟨_, hlo, hhi⟩⟩ u0 0 (by simp)
      (fun _ => hs2 hu0) (by
        show stripZeros u0 _ = _
        rw [stripZeros_stripped u0 _ (fun _ => hs2 hu0)]
        simp)
    exact hI.mpr ⟨by simpa using hw, hmag⟩

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingShortenedComplete`. -/
theorem fitFloatingShortenedComplete : Hdb.Spec.fitFloatingShortenedComplete := by
  intro n hdt
  obtain ⟨m0, z, hMeq, hs, hz⟩ := strip_data n
  have hTr : 2 ^ 113 ≤ m0.natAbs := by
    unfold DriverTruncates at hdt; rw [hz] at hdt; exact hdt
  have hm0 : m0 ≠ 0 := by
    intro h0; rw [h0] at hTr; simp at hTr
  have hM : n.int ≠ 0 := by
    rw [hMeq]; exact Int.mul_ne_zero hm0 (Int.pow_ne_zero (by decide))
  obtain ⟨t, hc, hfit⟩ := fit_eq n hM m0 z hMeq hz
  have ht1 : 1 ≤ t := by
    refine Nat.pos_of_ne_zero fun ht => ?_
    subst ht
    have := hc.1
    simp only [Nat.add_zero, Nat.pow_zero, Nat.div_one] at this
    omega
  obtain ⟨J, hJ, hmin, hcs⟩ := core_eq_short m0 (n.scale.val - z) t hc ht1
  refine ⟨n.scale.val - z - J, Int.tdiv m0 (10 ^ J), finest_of n m0 z hm0 hMeq J hJ hmin, ?_⟩
  rintro ⟨nn, hn1, hn2, hnI⟩
  have hu0 : Int.tdiv m0 (10 ^ J) ≠ 0 := by
    intro h0
    have := min112_pos hmin hJ
    rw [← natAbs_tdiv_pow, h0] at this
    simp at this
  obtain ⟨u0, z2, hz2, hu2, hs2⟩ := stripZeros_spec (Int.tdiv m0 (10 ^ J))
    (-(n.scale.val - z - J))
  have hu00 : u0 ≠ 0 := by
    intro h0
    refine hu0 ?_
    rw [hu2, h0]
    simp
  have hnz : stripZeros nn.int (-nn.scale.val) = (u0, -nn.scale.val + z2) := by
    rw [hn1, hn2]; exact hz2
  have hI := (intact_iff nn u0 z2 (by rw [hn1]; exact hu2) (by rw [hn1]; exact hs2) hnz).mp hnI
  rw [hn2] at hI
  obtain ⟨hin, hmag⟩ := hI
  have hrange : -6143 ≤ (digitCount n.int : Int) - 1 - n.scale.val ∧
      (digitCount n.int : Int) - 1 - n.scale.val ≤ 6144 + mantissaDigits := by
    obtain ⟨q, hq, hl, _⟩ := digitCount_spec u0 hu00
    have hq34 : q < 34 := by
      refine Nat.lt_of_not_ge fun h => ?_
      have := Nat.pow_le_pow_right (show 0 < 10 by decide) h
      have h2 : 2 ^ 112 ≤ 10 ^ 34 := by decide
      omega
    have d1 : digitCount n.int = digitCount m0 + z := by
      rw [hMeq]; exact digitCount_mul_pow m0 z hm0
    have d2 := digitCount_cut m0 J hm0 hu0
    have d3 : digitCount (Int.tdiv m0 (10 ^ J)) = digitCount u0 + z2 := by
      rw [hu2]; exact digitCount_mul_pow u0 z2 hu00
    unfold InWireExponent at hin
    unfold mantissaDigits
    rw [hq] at d3
    omega
  refine ⟨renderSci u0 (-(-(-(n.scale.val - z - J) + z2))), ?_⟩
  rw [hfit]
  simp only [hrange, and_self, ite_true]
  rw [hcs]
  refine shortenedFit_of _ _ _ u0 (-(-(n.scale.val - z - J) + z2)) ?_ ?_
  · rw [withScale_down m0 (n.scale.val - z) _ J rfl]
    unfold normalizeDec
    simp only [hu0, ite_false, hz2]
  · simpa using hin

end Hdb.Proofs.FitFloating
