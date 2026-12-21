import Hdb.Model.Rounding

/-!
# Decimal rescale and conversion model

Mirror of `rescale_i128`, `rescale_bigint`, `rescale_to_i128`, `rescale_to_i256` and the
`convert_decimal` methods of the Decimal128/Decimal256 builders in
`hdbconnect-arrow/src/kernels/decimal.rs`. Every result is `Except Inexact Int` with the
unscaled integer value.
-/

namespace Hdb.Model

/-- Why a value has no exact representation in the target column. -/
inductive Inexact where
  /-- Nonzero digits would be dropped. -/
  | scaleLoss
  /-- The result does not fit the target width. -/
  | overflow
  deriving DecidableEq, Repr

/-- Narrows `r` to `bits` signed bits, reporting `overflow` when it does not fit. -/
def narrowBits (bits : Nat) (r : Int) : Except Inexact Int :=
  if fitsBits bits r then .ok r else .error .overflow

/-- Exact `m * 10^d` in `i128` arithmetic (`rescale_i128`). -/
def rescaleI128 (m : I128) (d : I64) : Except Inexact Int :=
  if m.val = 0 then .ok 0
  else if 0 ≤ d.val then
    if d.val.natAbs ≤ 38 then narrowBits 128 (m.val * 10 ^ d.val.natAbs) else .error .overflow
  else if d.val.natAbs ≤ 38 then
    let power : Int := 10 ^ d.val.natAbs
    if Int.tmod m.val power = 0 then .ok (Int.tdiv m.val power) else .error .scaleLoss
  else .error .scaleLoss

/-- Exact `m * 10^d` for mantissas of any size (`rescale_bigint`). -/
def rescaleBig (m : Int) (d : I64) : Except Inexact Int :=
  -- ASSUMPTION (A5): Rust's `u32::try_from` filter on the exponent only matters for mantissas of at
  -- least 2^32 bits; the model is the exact function and the statements assume `SmallMantissa`.
  if m = 0 then .ok 0
  else if 0 ≤ d.val then
    if d.val.natAbs ≤ 76 then .ok (m * 10 ^ d.val.natAbs) else .error .overflow
  else if d.val.natAbs ≤ bitLen m then
    let divisor : Int := 10 ^ d.val.natAbs
    if Int.tmod m divisor = 0 then .ok (Int.tdiv m divisor) else .error .scaleLoss
  else .error .scaleLoss

/-- Rescale into `i128`, taking the `i128` path when the mantissa fits (`rescale_to_i128`). -/
def rescaleToI128 (m : Int) (d : I64) : Except Inexact Int :=
  match Bounded.ofInt? 128 m with
  | some small => rescaleI128 small d
  | none => (rescaleBig m d).bind (narrowBits 128)

/-- Rescale into `i256` (`rescale_to_i256`). -/
def rescaleToI256 (m : Int) (d : I64) : Except Inexact Int :=
  match Bounded.ofInt? 128 m with
  | some small =>
    if small.val = 0 then .ok 0
    else if 0 ≤ d.val then
      if d.val.natAbs ≤ 76 then narrowBits 256 (small.val * 10 ^ d.val.natAbs) else .error .overflow
    else rescaleI128 small d
  | none => (rescaleBig m d).bind (narrowBits 256)

/-- A validated `Decimal128(precision, scale)` column configuration (`DecimalConfig`). -/
structure DecimalConfig where
  /-- Number of significant digits. -/
  precision : Nat
  /-- Number of fractional digits. -/
  scale : Nat
  /-- HANA precision starts at 1. -/
  prec_pos : 1 ≤ precision
  /-- HANA precision is at most 38. -/
  prec_le : precision ≤ 38
  /-- The scale does not exceed the precision. -/
  scale_le : scale ≤ precision

/-- Converts `m * 10^-e` for a `Decimal128` column (`Decimal128BuilderWrapper::convert_decimal`). -/
def convert128 (c : DecimalConfig) (r : Rounding) (m : Int) (e : I64) : Except Inexact Int :=
  let parts := scaleParts m c.scale e r
  (rescaleToI128 parts.1 parts.2).bind fun v =>
    if v.natAbs < 10 ^ c.precision then .ok v else .error .overflow

/-- Converts `m * 10^-e` for the `Decimal256(76, 38)` column of floating decimals. -/
def convert256 (r : Rounding) (m : Int) (e : I64) : Except Inexact Int :=
  let parts := scaleParts m 38 e r
  (rescaleToI256 parts.1 parts.2).bind fun v =>
    if v.natAbs < 10 ^ 76 then .ok v else .error .overflow

end Hdb.Model
