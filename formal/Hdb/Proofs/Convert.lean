import Hdb.Proofs.Rescale
import Hdb.Proofs.Rounding

/-!
# Proofs: Column conversion (D4)

The conversion is the rescale kernel composed with the precision check. Two facts connect it to
the specification: the exponent saturation of `scaleParts` does not change the outcome for a
mantissa below `2^32` bits (`specRescale_clamp`), and the half-even branch rounds to the unique
nearest quotient (`roundHalfEven_ofAbs_clamp`). The remaining step is the case analysis on the
sign of `s - e`.
-/

namespace Hdb.Proofs
open Hdb.Model Hdb.Spec

/-- Saturating an exponent to `i64` either keeps it or pins it to a bound beyond which it lies. -/
theorem clamp64_cases (x : Int) :
    ((Bounded.clamp 64 x).val = x ∧ -9223372036854775808 ≤ x ∧ x ≤ 9223372036854775807) ∨
    (x < -9223372036854775808 ∧ (Bounded.clamp 64 x).val = -9223372036854775808) ∨
    (9223372036854775807 < x ∧ (Bounded.clamp 64 x).val = 9223372036854775807) := by
  have hl : Bounded.lo 64 = -9223372036854775808 := by decide
  have hh : Bounded.hi 64 = 9223372036854775807 := by decide
  unfold Bounded.clamp
  split
  · right; left; exact ⟨by omega, rfl⟩
  · split
    · right; right; exact ⟨by omega, rfl⟩
    · left; refine ⟨rfl, ?_, ?_⟩ <;> omega

/-- A mantissa of at most `u32::MAX` bits is shorter than any saturated exponent. -/
theorem bitLen_lt_of_small (m : Int) (hm : SmallMantissa m) (a : Nat) (ha : 9223372036854775807 < a) :
    bitLen m < a := by
  unfold SmallMantissa at hm
  omega

/-- Saturating the exponent to `i64` does not change the outcome of an exact rescale. -/
theorem specRescale_clamp (w : Nat) (hw : w ≤ 256) (m : Int) (hm : SmallMantissa m) (x : Int) :
    specRescale w m (Bounded.clamp 64 x).val = specRescale w m x := by
  by_cases hz : m = 0
  · subst hz
    simp [specRescale, exactRescale_zero]
  rcases clamp64_cases x with ⟨h1, _⟩ | ⟨h1, h2⟩ | ⟨h1, h2⟩
  · rw [h1]
  · rw [h2]
    have hn : ∀ y : Int, y < 0 → specRescale w m y = .error .scaleLoss → True := fun _ _ _ => trivial
    have hnd : ∀ y : Int, y ≤ -9223372036854775808 → specRescale w m y = .error .scaleLoss := by
      intro y hy
      unfold specRescale exactRescale
      have hn : ¬ 0 ≤ y := by omega
      have := not_dvd_of_bitLen m (-y).toNat hz (bitLen_lt_of_small m hm _ (by omega))
      simp [hn, this]
    rw [hnd _ (by omega), hnd _ (by omega)]
  · rw [h2]
    have hov : ∀ y : Int, 9223372036854775807 ≤ y → specRescale w m y = .error .overflow := by
      intro y hy
      unfold specRescale exactRescale
      have hy0 : 0 ≤ y := by omega
      have := not_fits_big w hw m y.toNat hz (by omega)
      simp [hy0, narrowTo, this]
    rw [hov _ (by omega), hov _ (by omega)]

/-- `exactRescale` finds exactly the values the same-value relation allows. -/
theorem exactRescale_iff_sameValue (m s e v : Int) : exactRescale m (s - e) = some v ↔ SameValue v s m e := by
  unfold exactRescale SameValue
  by_cases h : 0 ≤ s - e
  · have h1 : (e - s).toNat = 0 := by omega
    have h' : e ≤ s := by omega
    simp [h', h1]
    constructor <;> intro hv <;> omega
  · have h1 : (s - e).toNat = 0 := by omega
    have h2 : (-(s - e)).toNat = (e - s).toNat := by omega
    simp only [h, ↓reduceIte, h1, h2]
    by_cases hd : (10 : Int) ^ (e - s).toNat ∣ m
    · simp only [hd, ↓reduceIte, Option.some.injEq, Int.pow_zero, Int.mul_one]
      constructor
      · intro hv
        rw [← hv]
        exact Int.ediv_mul_cancel hd
      · intro hv
        rw [← hv]
        exact Int.mul_ediv_cancel _ (Int.ne_of_gt (Int.pow_pos (by decide : (0 : Int) < 10)))
    · simp only [hd, ↓reduceIte, Int.pow_zero, Int.mul_one]
      constructor
      · intro h; cases h
      · intro hv
        exact absurd ⟨v, hv.symm.trans (Int.mul_comm _ _)⟩ hd

/-- The model's rounding of a positive dropped-digit count is the reference rounding. -/
theorem roundHalfEven_ofAbs_clamp (m : Int) (hm : SmallMantissa m) (x : Int) (hx : x < 0) :
    roundHalfEven m (U64.ofAbs (Bounded.clamp 64 x)) = rhe m (10 ^ (-x).toNat) := by
  have hrhe := rheRoundsHalfEven m (10 ^ (-x).toNat) (Int.pow_pos (by decide))
  have hmod := roundHalfEven_rounds m (U64.ofAbs (Bounded.clamp 64 x))
  rcases clamp64_cases x with ⟨h1, _⟩ | ⟨h1, h2⟩ | ⟨h1, _⟩
  · have hk : (U64.ofAbs (Bounded.clamp 64 x)).val = (-x).toNat := by
      unfold U64.ofAbs
      simp only
      omega
    rw [hk] at hmod
    exact roundsHalfEvenUnique m _ _ _ (Int.pow_pos (by decide)) hmod hrhe
  · have hk : (U64.ofAbs (Bounded.clamp 64 x)).val = 9223372036854775808 := by
      unfold U64.ofAbs
      simp only
      omega
    rw [hk] at hmod
    have z1 := rounds_zero_of_bitLen m 9223372036854775808 (bitLen_lt_of_small m hm _ (by omega))
    have z2 := rounds_zero_of_bitLen m (-x).toNat (bitLen_lt_of_small m hm _ (by omega))
    rw [roundsHalfEvenUnique m _ _ 0 (Int.pow_pos (by decide)) hmod z1,
      roundsHalfEvenUnique m _ _ 0 (Int.pow_pos (by decide)) hrhe z2]
  · omega

/-- The precision check of a column conversion. -/
def checkP (p : Nat) (v : Int) : Except Inexact Int :=
  if v.natAbs < 10 ^ p then .ok v else .error .overflow

/-- Below `10^p`, which fits the width, a value fits. -/
theorem fits_of_lt (w p : Nat) (hp : (10 : Int) ^ p ≤ 2 ^ (w - 1)) (v : Int)
    (h : v.natAbs < 10 ^ p) : Fits w v := by
  have h3 : ((10 : Int) ^ p) = ((10 ^ p : Nat) : Int) := by push_cast; rfl
  unfold Fits
  omega

/-- Narrowing before the precision check changes nothing: the check is stricter. -/
theorem narrow_check (w p : Nat) (hp : (10 : Int) ^ p ≤ 2 ^ (w - 1)) (v : Int) :
    (narrowTo w v).bind (checkP p) = checkP p v := by
  unfold narrowTo
  by_cases hf : Fits w v
  · simp [hf, Except.bind]
  · have : ¬ v.natAbs < 10 ^ p := fun h => hf (fits_of_lt w p hp v h)
    simp [hf, checkP, this, Except.bind]

/-- A column conversion outcome under `Exact`: the exact rescale at scale `s - e` then the check. -/
theorem exact_general (w : Nat) (hw : w ≤ 256) (p : Nat) (resc : Int → I64 → Except Inexact Int)
    (hres : ∀ m d, resc m d = specRescale w m d.val) (s : Int) (m : Int) (e : I64)
    (hm : SmallMantissa m) :
    (resc (scaleParts m s e .exact).1 (scaleParts m s e .exact).2).bind (checkP p) =
      (specRescale w m (s - e.val)).bind (checkP p) := by
  unfold scaleParts
  simp only
  rw [hres, specRescale_clamp w hw m hm]

/-- A column conversion outcome under `HalfEven`: the reference rounding then the check. -/
theorem halfEven_general (w : Nat) (hw : w ≤ 256) (p : Nat) (hp : (10 : Int) ^ p ≤ 2 ^ (w - 1))
    (resc : Int → I64 → Except Inexact Int) (hres : ∀ m d, resc m d = specRescale w m d.val)
    (s : Int) (m : Int) (e : I64) (hm : SmallMantissa m) :
    (resc (scaleParts m s e .halfEven).1 (scaleParts m s e .halfEven).2).bind (checkP p) =
      checkP p (halfEvenAt m e.val s) := by
  unfold scaleParts
  simp only
  have hc := clamp64_cases (s - e.val)
  by_cases hneg : s - e.val < 0
  · have hd : (Bounded.clamp 64 (s - e.val)).val < 0 := by omega
    simp only [hd, ↓reduceIte]
    rw [hres, roundHalfEven_ofAbs_clamp m hm _ hneg]
    have hz : (Bounded.clamp 64 0).val = 0 := by decide
    have he : ¬ e.val ≤ s := by omega
    have hn : (-(s - e.val)).toNat = (e.val - s).toNat := by omega
    unfold specRescale exactRescale halfEvenAt
    rw [hz]
    simp only [he, hn, ↓reduceIte, Int.le_refl, Int.toNat_zero, Int.pow_zero, Int.mul_one]
    exact narrow_check w p hp _
  · have hd : ¬ (Bounded.clamp 64 (s - e.val)).val < 0 := by omega
    simp only [hd, ↓reduceIte]
    rw [hres, specRescale_clamp w hw m hm]
    have he : e.val ≤ s := by omega
    have h0 : 0 ≤ s - e.val := by omega
    unfold specRescale exactRescale halfEvenAt
    simp only [he, h0, ↓reduceIte]
    exact narrow_check w p hp _

/-- The three outcomes of an exact conversion, in terms of the same-value relation. -/
theorem exact_trichotomy (w p : Nat) (hp : (10 : Int) ^ p ≤ 2 ^ (w - 1)) (s e m : Int) :
    (∀ v, (specRescale w m (s - e)).bind (checkP p) = .ok v →
      v.natAbs < 10 ^ p ∧ SameValue v s m e) ∧
    ((specRescale w m (s - e)).bind (checkP p) = .error .scaleLoss → ¬ ∃ v, SameValue v s m e) ∧
    ((specRescale w m (s - e)).bind (checkP p) = .error .overflow →
      ∃ v, SameValue v s m e ∧ 10 ^ p ≤ v.natAbs) := by
  cases hx : exactRescale m (s - e) with
  | none =>
    have hn : ¬ ∃ v, SameValue v s m e := fun ⟨v, hv⟩ => by
      have := (exactRescale_iff_sameValue m s e v).2 hv
      rw [hx] at this
      cases this
    simp [specRescale, hx, Except.bind, hn]
  | some r =>
    have hs := (exactRescale_iff_sameValue m s e r).1 hx
    have hb : (specRescale w m (s - e)).bind (checkP p) = checkP p r := by
      unfold specRescale
      rw [hx]
      exact narrow_check w p hp r
    rw [hb]
    unfold checkP
    refine ⟨?_, ?_, ?_⟩
    · intro v h
      split at h
      · cases h; exact ⟨by assumption, hs⟩
      · cases h
    · intro h
      split at h <;> cases h
    · intro h
      split at h
      · cases h
      · rename_i hc
        exact ⟨r, hs, Nat.le_of_not_lt hc⟩

/-- Both column widths keep `10^p` inside the range. -/
theorem pow_le_128 (p : Nat) (hp : p ≤ 38) : (10 : Int) ^ p ≤ 2 ^ (128 - 1) := by
  have h1 : (10 : Int) ^ p ≤ 10 ^ 38 := int_pow_mono 10 (by decide) hp
  have h2 : (10 : Int) ^ 38 ≤ 2 ^ (128 - 1) := by decide
  omega

/-- FR-009-004: `Decimal128` conversion under `Exact`. -/
theorem convert128Exact : Hdb.Spec.convert128Exact := by
  intro c m e hm
  have h := exact_general 128 (by decide) c.precision rescaleToI128 rescaleToI128_eq c.scale m e hm
  have hconv : convert128 c .exact m e =
      (specRescale 128 m (↑c.scale - e.val)).bind (checkP c.precision) := h
  rw [hconv]
  exact exact_trichotomy 128 c.precision (pow_le_128 _ c.prec_le) _ _ _

/-- FR-009-004: `Decimal256` conversion under `Exact`. -/
theorem convert256Exact : Hdb.Spec.convert256Exact := by
  intro m e hm
  have h := exact_general 256 (by decide) 76 rescaleToI256 rescaleToI256_eq 38 m e hm
  have hconv : convert256 .exact m e = (specRescale 256 m (38 - e.val)).bind (checkP 76) := h
  rw [hconv]
  exact exact_trichotomy 256 76 (by decide) _ _ _

/-- FR-009-004: `Decimal128` conversion under `HalfEven`. -/
theorem convert128HalfEven : Hdb.Spec.convert128HalfEven := by
  intro c m e hm
  exact halfEven_general 128 (by decide) c.precision (pow_le_128 _ c.prec_le) rescaleToI128
    rescaleToI128_eq c.scale m e hm

/-- FR-009-004: `Decimal256` conversion under `HalfEven`. -/
theorem convert256HalfEven : Hdb.Spec.convert256HalfEven := by
  intro m e hm
  exact halfEven_general 256 (by decide) 76 (by decide) rescaleToI256 rescaleToI256_eq 38 m e hm

end Hdb.Proofs
