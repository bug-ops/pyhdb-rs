import Hdb.Model.Decimal

/-!
# Decimal kernel statements (FR-009-001 to FR-009-004)

One `Prop` per requirement clause over `Hdb.Model`, plus a witness for each. The reference
definitions here (`exactRescale`, `Fits`, `RoundsHalfEven`, `rhe`, `SameValue`, `halfEvenAt`) are
independent of the model: they describe the mathematical value, not the algorithm.
Proofs live in `Hdb.Proofs`; this file is hashed and approved, proofs are not.
-/

namespace Hdb.Spec
open Hdb.Model

-- Equality of `Except` results is decidable, so concrete witnesses are checked by `decide`.
deriving instance DecidableEq for Except

/-- A mantissa of at most `u32::MAX` bits (assumption A5). The Rust kernels refuse exponents above
`u32::MAX` outright, which is only observable for mantissas of at least 2^32 bits (512 MiB, far
beyond the 113 bits HANA sends); the model is the exact function, so statements over big
mantissas assume this bound. -/
def SmallMantissa (m : Int) : Prop := bitLen m ≤ 4294967295

/-- A5 is not vacuous: HANA-sized and much larger mantissas satisfy it. -/
theorem smallMantissa_witness : SmallMantissa (2 ^ 113) ∧ SmallMantissa (-(10 ^ 76)) := by
  unfold SmallMantissa bitLen
  decide +kernel

/-- `x` fits a signed integer of `bits` bits. -/
def Fits (bits : Nat) (x : Int) : Prop := -(2 ^ (bits - 1) : Int) ≤ x ∧ x < 2 ^ (bits - 1)

instance (bits : Nat) (x : Int) : Decidable (Fits bits x) := by unfold Fits; infer_instance

/-- Narrows `r` to `bits` signed bits, `overflow` when it does not fit. -/
def narrowTo (bits : Nat) (r : Int) : Except Inexact Int :=
  if Fits bits r then .ok r else .error .overflow

/-- The exact value `m * 10^d` when it is an integer, `none` when digits would be lost. -/
def exactRescale (m d : Int) : Option Int :=
  if 0 ≤ d then some (m * 10 ^ d.toNat)
  else if (10 : Int) ^ (-d).toNat ∣ m then some (m / 10 ^ (-d).toNat)
  else none

/-- The outcome of rescaling `m` by `10^d` into a `bits`-bit integer: the exact value if it is an
integer that fits, `scaleLoss` if it is not an integer, `overflow` if it does not fit. -/
def specRescale (bits : Nat) (m d : Int) : Except Inexact Int :=
  match exactRescale m d with
  | none => .error .scaleLoss
  | some r => narrowTo bits r

/-- FR-009-001: rescaling by `rescale_i128` returns the exact rescaled value if it is an integer
that fits `i128`, `scale_loss` if it is not an integer, and `overflow` if it does not fit; for
every `i64` exponent, including `i64::MIN` and `i64::MAX`. -/
def rescaleI128Exact : Prop :=
  ∀ (m : I128) (d : I64), rescaleI128 m d = specRescale 128 m.val d.val

/-- FR-009-001: the same for `rescale_to_i128`, for a mantissa of at most `u32::MAX` bits (`SmallMantissa`, A5). -/
def rescaleToI128Exact : Prop :=
  ∀ (m : Int) (d : I64), SmallMantissa m → rescaleToI128 m d = specRescale 128 m d.val

/-- FR-009-001: the same for `rescale_to_i256`, for a mantissa of at most `u32::MAX` bits (`SmallMantissa`, A5). -/
def rescaleToI256Exact : Prop :=
  ∀ (m : Int) (d : I64), SmallMantissa m → rescaleToI256 m d = specRescale 256 m d.val

/-- FR-009-001: the big-integer path is sound without a target width: `ok` is the exact value,
`scale_loss` holds exactly when the value is not an integer, and `overflow` implies a nonzero
mantissa and an exponent above 76, which no target holds. -/
def rescaleBigSound : Prop :=
  ∀ (m : Int) (d : I64), SmallMantissa m →
    (∀ r, rescaleBig m d = .ok r → exactRescale m d.val = some r) ∧
    (rescaleBig m d = .error .scaleLoss ↔ exactRescale m d.val = none) ∧
    (rescaleBig m d = .error .overflow → m ≠ 0 ∧ 76 < d.val)

/-- FR-009-002: for every `i128` mantissa and `i64` exponent the `i128` path equals the
big-integer path narrowed to `i128`, and the `i256` kernel equals it narrowed to `i256`. -/
def pathsAgree : Prop :=
  ∀ (m : I128) (d : I64),
    rescaleI128 m d = (rescaleBig m.val d).bind (narrowTo 128) ∧
    rescaleToI256 m.val d = (rescaleBig m.val d).bind (narrowTo 256)

/-- `q` is a nearest integer to `m / p`, with ties to the even one: the distance of `m` to `q * p`
is at most half of `p`, and exactly half only when `q` is even. -/
def RoundsHalfEven (m p q : Int) : Prop :=
  2 * ((m - q * p).natAbs : Int) ≤ p ∧ (2 * ((m - q * p).natAbs : Int) = p → q % 2 = 0)

/-- FR-009-003: `round_half_even` returns the integer nearest to the exact quotient `m / 10^k`,
the even one on a tie, for every `u64` count of dropped digits. -/
def roundHalfEvenNearest : Prop :=
  ∀ (m : Int) (k : U64), SmallMantissa m → RoundsHalfEven m (10 ^ k.val) (roundHalfEven m k)

/-- FR-009-003: nearest-with-ties-to-even has at most one solution, so the property above defines
the result. -/
def roundsHalfEvenUnique : Prop :=
  ∀ m p q q' : Int, 0 < p → RoundsHalfEven m p q → RoundsHalfEven m p q' → q = q'

/-- FR-009-003: the `i128` divider agrees with the big-integer one and fits `i128` for
`k <= 38`. -/
def divideHalfEvenAgrees : Prop :=
  ∀ (m : I128) (k : U64) (hk : k.val ≤ 38),
    divideHalfEven m k hk = roundHalfEven m.val k ∧ Fits 128 (divideHalfEven m k hk)

/-- `v * 10^-s` and `m * 10^-e` are the same number, with all exponents natural. -/
def SameValue (v s m e : Int) : Prop := v * 10 ^ (e - s).toNat = m * 10 ^ (s - e).toNat

/-- Reference rounding of `m / p` half to even for `p > 0`, built on floor division: it rounds
the remainder to the nearer side and takes the even quotient on a tie. This is the floor-based
reference definition a reviewer reads directly; its tie to `RoundsHalfEven` follows only through
the D3 and D4 proofs. -/
def rhe (m p : Int) : Int :=
  if 2 * (m % p) < p then m / p
  else if p < 2 * (m % p) then m / p + 1
  else if (m / p) % 2 = 0 then m / p
  else m / p + 1

/-- FR-009-003: the floor-based reference `rhe` is a nearest-with-ties-to-even quotient, so the
reference `halfEvenAt` used by FR-009-004 is the same rounding as `RoundsHalfEven`. -/
def rheRoundsHalfEven : Prop :=
  ∀ m p : Int, 0 < p → RoundsHalfEven m p (rhe m p)

/-- The value `m * 10^-e` rounded half to even to scale `s`: exact when `s >= e`, else rounded at
`10^(e - s)`. -/
def halfEvenAt (m e s : Int) : Int :=
  if e ≤ s then m * 10 ^ (s - e).toNat else rhe m (10 ^ (e - s).toNat)

/-- FR-009-004: converting for `Decimal128(p, s)` under `Exact` returns a value only if it is
exactly representable and below `10^p`; `scale_loss` only when no exact value exists; `overflow`
only when an exact value exists that reaches `10^p`. -/
def convert128Exact : Prop :=
  ∀ (c : DecimalConfig) (m : Int) (e : I64), SmallMantissa m →
    (∀ v, convert128 c .exact m e = .ok v → v.natAbs < 10 ^ c.precision ∧ SameValue v c.scale m e.val) ∧
    (convert128 c .exact m e = .error .scaleLoss → ¬ ∃ v, SameValue v c.scale m e.val) ∧
    (convert128 c .exact m e = .error .overflow →
      ∃ v, SameValue v c.scale m e.val ∧ 10 ^ c.precision ≤ v.natAbs)

/-- FR-009-004: the same for the `Decimal256(76, 38)` column of floating decimals. -/
def convert256Exact : Prop :=
  ∀ (m : Int) (e : I64), SmallMantissa m →
    (∀ v, convert256 .exact m e = .ok v → v.natAbs < 10 ^ 76 ∧ SameValue v 38 m e.val) ∧
    (convert256 .exact m e = .error .scaleLoss → ¬ ∃ v, SameValue v 38 m e.val) ∧
    (convert256 .exact m e = .error .overflow → ∃ v, SameValue v 38 m e.val ∧ 10 ^ 76 ≤ v.natAbs)

/-- FR-009-004: under `HalfEven` a `Decimal128(p, s)` conversion never reports `scale_loss` and
returns the half-even rounding of the value at scale `s` if its magnitude is below `10^p`,
else `overflow`. -/
def convert128HalfEven : Prop :=
  ∀ (c : DecimalConfig) (m : Int) (e : I64), SmallMantissa m →
    convert128 c .halfEven m e =
      (if (halfEvenAt m e.val c.scale).natAbs < 10 ^ c.precision then .ok (halfEvenAt m e.val c.scale)
       else .error .overflow)

/-- FR-009-004: the same for the `Decimal256(76, 38)` column. -/
def convert256HalfEven : Prop :=
  ∀ (m : Int) (e : I64), SmallMantissa m →
    convert256 .halfEven m e =
      (if (halfEvenAt m e.val 38).natAbs < 10 ^ 76 then .ok (halfEvenAt m e.val 38)
       else .error .overflow)

/-- A `Decimal128(5, 2)` configuration used by the witnesses. -/
def witnessConfig : DecimalConfig := ⟨5, 2, by decide, by decide, by decide⟩

/-- FR-009-001 is not vacuous: an exact scale-up, a scale loss, an `i128` overflow, and the
big-integer paths all occur. -/
theorem rescaleI128Exact_witness :
    rescaleI128 (Bounded.clamp 128 12) (Bounded.clamp 64 1) = .ok 120 ∧
    rescaleI128 (Bounded.clamp 128 15) (Bounded.clamp 64 (-1)) = .error .scaleLoss ∧
    rescaleI128 (Bounded.clamp 128 (2 ^ 100)) (Bounded.clamp 64 30) = .error .overflow ∧
    rescaleToI128 (10 ^ 50) (Bounded.clamp 64 (-20)) = .ok (10 ^ 30) ∧
    rescaleToI256 (10 ^ 50) (Bounded.clamp 64 (-20)) = .ok (10 ^ 30) ∧
    rescaleToI256 (2 ^ 100) (Bounded.clamp 64 20) = .ok (2 ^ 100 * 10 ^ 20) :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

/-- FR-009-001: the big-integer path has all three outcomes. -/
theorem rescaleBigSound_witness :
    rescaleBig (10 ^ 50) (Bounded.clamp 64 (-20)) = .ok (10 ^ 30) ∧
    rescaleBig (10 ^ 50 + 1) (Bounded.clamp 64 (-20)) = .error .scaleLoss ∧
    rescaleBig (10 ^ 50) (Bounded.clamp 64 77) = .error .overflow :=
  ⟨rfl, rfl, rfl⟩

/-- FR-009-002 is not vacuous: the two paths agree on a concrete input. -/
theorem pathsAgree_witness :
    rescaleI128 (Bounded.clamp 128 12) (Bounded.clamp 64 1)
      = (rescaleBig 12 (Bounded.clamp 64 1)).bind (narrowTo 128) :=
  rfl

/-- FR-009-003 is not vacuous: ties go to the even integer on both the `i128` and the
big-integer path, for both signs. -/
theorem roundHalfEvenNearest_witness :
    roundHalfEven 25 ⟨1, by decide⟩ = 2 ∧ roundHalfEven 35 ⟨1, by decide⟩ = 4 ∧
    roundHalfEven (-25) ⟨1, by decide⟩ = -2 ∧ roundHalfEven (-35) ⟨1, by decide⟩ = -4 ∧
    roundHalfEven (15 * 10 ^ 45) ⟨46, by decide⟩ = 2 ∧
    roundHalfEven (-15 * 10 ^ 45) ⟨46, by decide⟩ = -2 ∧
    roundHalfEven 7 ⟨100, by decide⟩ = 0 :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

/-- FR-009-003: the relation holds for a tie and has an even solution there. -/
theorem roundsHalfEvenUnique_witness : RoundsHalfEven 25 10 2 ∧ ¬ RoundsHalfEven 25 10 3 := by
  unfold RoundsHalfEven
  decide

/-- FR-009-003: the reference rounds a tie to the even neighbour and agrees with `RoundsHalfEven`. -/
theorem rheRoundsHalfEven_witness :
    RoundsHalfEven 25 10 (rhe 25 10) ∧ RoundsHalfEven 35 10 (rhe 35 10) ∧
    RoundsHalfEven (-25) 10 (rhe (-25) 10) ∧ rhe 25 10 = 2 ∧ rhe (-25) 10 = -2 := by
  unfold RoundsHalfEven rhe
  decide

/-- FR-009-003: the `i128` divider is exercised at the edges of its range. -/
theorem divideHalfEvenAgrees_witness :
    divideHalfEven (Bounded.clamp 128 25) ⟨1, by decide⟩ (by decide) = 2 ∧
    divideHalfEven (Bounded.clamp 128 (-25)) ⟨1, by decide⟩ (by decide) = -2 ∧
    divideHalfEven (Bounded.clamp 128 (2 ^ 127 - 1)) ⟨38, by decide⟩ (by decide) = 2 :=
  ⟨rfl, rfl, rfl⟩

/-- FR-009-004 is not vacuous: every outcome of `convert128` and `convert256` occurs. -/
theorem convert128Exact_witness :
    convert128 witnessConfig .exact 12345 (Bounded.clamp 64 2) = .ok 12345 ∧
    convert128 witnessConfig .exact 12345 (Bounded.clamp 64 3) = .error .scaleLoss ∧
    convert128 witnessConfig .exact 1000000 (Bounded.clamp 64 2) = .error .overflow ∧
    convert256 .exact 5 (Bounded.clamp 64 0) = .ok (5 * 10 ^ 38) ∧
    convert256 .exact 5 (Bounded.clamp 64 39) = .error .scaleLoss ∧
    convert256 .exact 5 (Bounded.clamp 64 (-39)) = .error .overflow :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

/-- FR-009-004: the 256-bit exact conversion has an `ok` and a `scale_loss` instance. -/
theorem convert256Exact_witness :
    convert256 .exact 5 (Bounded.clamp 64 0) = .ok (5 * 10 ^ 38) ∧
    convert256 .exact 5 (Bounded.clamp 64 39) = .error .scaleLoss :=
  ⟨rfl, rfl⟩

/-- FR-009-004: half-even rounding ties go to the even value, never report `scale_loss`, and
overflow past `10^p`. -/
theorem convert128HalfEven_witness :
    convert128 witnessConfig .halfEven 12345 (Bounded.clamp 64 3) = .ok 1234 ∧
    convert128 witnessConfig .halfEven 12355 (Bounded.clamp 64 3) = .ok 1236 ∧
    convert128 witnessConfig .halfEven 12345 (Bounded.clamp 64 (-3)) = .error .overflow ∧
    halfEvenAt 12345 3 2 = 1234 :=
  ⟨rfl, rfl, rfl, rfl⟩

/-- FR-009-004: the 256-bit half-even conversion on a tie and at the saturated exponent. -/
theorem convert256HalfEven_witness :
    convert256 .halfEven 5 (Bounded.clamp 64 39) = .ok 0 ∧
    convert256 .halfEven 5 (Bounded.clamp 64 (2 ^ 63 - 1)) = .ok 0 :=
  ⟨rfl, rfl⟩

end Hdb.Spec
