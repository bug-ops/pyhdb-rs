import Hdb.Model.Bounded

/-!
# Half-even rounding model

Mirror of `round_half_even`, `divide_half_even` and `decimal_parts` in
`hdbconnect-arrow/src/kernels/decimal.rs`. Rust `/` and `%` truncate, so they are
`Int.tdiv` and `Int.tmod` here.
-/

namespace Hdb.Model

/-- What happens to digits finer than the column's scale. -/
inductive Rounding where
  /-- Fail when digits would be dropped. -/
  | exact
  /-- Round half to even. -/
  | halfEven
  deriving DecidableEq, Repr

/-- Bit length of the magnitude, as `BigInt::bits`: `0` for zero. -/
def bitLen (m : Int) : Nat := if m = 0 then 0 else m.natAbs.log2 + 1

/-- `m / 10^k` rounded half to even, for an `i128` mantissa and `k <= 38` (`divide_half_even`). -/
def divideHalfEven (m : I128) (k : U64) (_hk : k.val ≤ 38) : Int :=
  let power : Int := 10 ^ k.val
  let quotient := Int.tdiv m.val power
  let twice := (Int.tmod m.val power).natAbs * 2
  let half := power.natAbs
  if twice > half ∨ (twice = half ∧ Int.tmod quotient 2 ≠ 0) then quotient + Int.sign m.val
  else quotient

/-- Big-integer branch of `round_half_even`; past the bit length the result is zero. -/
def roundHalfEvenBig (m : Int) (k : U64) : Int :=
  -- ASSUMPTION (A5): Rust's `u32::try_from` filter on the exponent only matters for mantissas of at
  -- least 2^32 bits; the model is the exact function and the statements assume `SmallMantissa`.
  if k.val ≤ bitLen m then
    let divisor : Int := 10 ^ k.val
    let quotient := Int.tdiv m divisor
    let twice := (Int.tmod m divisor).natAbs * 2
    let away :=
      if twice > divisor.natAbs then true
      else if twice = divisor.natAbs then Int.tmod quotient 2 ≠ 0
      else false
    if away then (if m < 0 then quotient - 1 else quotient + 1) else quotient
  else 0

/-- `m / 10^k` rounded half to even for any mantissa (`round_half_even`). -/
def roundHalfEven (m : Int) (k : U64) : Int :=
  match Bounded.ofInt? 128 m with
  | some small => if hk : k.val ≤ 38 then divideHalfEven small k hk else roundHalfEvenBig m k
  | none => roundHalfEvenBig m k

/-- The magnitude of an `i64`, which always fits `u64` (`unsigned_abs`). -/
def U64.ofAbs (d : I64) : U64 :=
  ⟨d.val.natAbs, by
    have lo := d.lo_le
    have hi := d.le_hi
    simp only [Bounded.lo, Bounded.hi] at lo hi
    have h63 : (2 : Int) ^ (64 - 1) = 9223372036854775808 := by decide
    have h64 : (2 : Nat) ^ 64 = 18446744073709551616 := by decide
    omega⟩

/-- Mantissa and power-of-ten exponent that bring a value of exponent `e` to scale `s`
(`decimal_parts`): under `halfEven` the exponent is never negative, the excess digits are rounded
off the mantissa. The subtraction saturates like `i64::saturating_sub`. -/
def scaleParts (m : Int) (s : Int) (e : I64) (r : Rounding) : Int × I64 :=
  let diff := Bounded.clamp 64 (s - e.val)
  match r with
  | .halfEven => if diff.val < 0 then (roundHalfEven m (U64.ofAbs diff), Bounded.clamp 64 0) else (m, diff)
  | .exact => (m, diff)

end Hdb.Model
