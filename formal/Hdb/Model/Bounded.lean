/-!
# Machine-integer ranges

Signed two's-complement ranges used by the model: the oracle checks the range of every
input once, so model functions take these types and never re-check.
-/

namespace Hdb.Model

/-- Smallest value of a signed two's-complement integer of `bits` bits. -/
def Bounded.lo (bits : Nat) : Int := -(2 ^ (bits - 1) : Int)

/-- Largest value of a signed two's-complement integer of `bits` bits. -/
def Bounded.hi (bits : Nat) : Int := 2 ^ (bits - 1) - 1

/-- A signed integer that fits in `bits` bits. -/
structure Bounded (bits : Nat) where
  /-- The mathematical value. -/
  val : Int
  /-- The value is not below the minimum. -/
  lo_le : Bounded.lo bits ≤ val
  /-- The value is not above the maximum. -/
  le_hi : val ≤ Bounded.hi bits

/-- Signed 64-bit integer (`i64`). -/
abbrev I64 := Bounded 64

/-- Signed 128-bit integer (`i128`). -/
abbrev I128 := Bounded 128

/-- Unsigned 64-bit integer (`u64`). -/
structure U64 where
  /-- The mathematical value. -/
  val : Nat
  /-- The value is below `2^64`. -/
  lt : val < 2 ^ 64

/-- A signed range is never empty, which makes clamping total. -/
theorem Bounded.lo_le_hi (bits : Nat) : Bounded.lo bits ≤ Bounded.hi bits := by
  have h : (0 : Int) < 2 ^ (bits - 1) := Int.pow_pos (by decide)
  unfold Bounded.lo Bounded.hi
  omega

/-- The value of `x` as a `bits`-bit integer, or `none` when it does not fit. -/
def Bounded.ofInt? (bits : Nat) (x : Int) : Option (Bounded bits) :=
  if h : Bounded.lo bits ≤ x ∧ x ≤ Bounded.hi bits then some ⟨x, h.1, h.2⟩ else none

/-- Saturating conversion: the nearest `bits`-bit integer to `x`. -/
def Bounded.clamp (bits : Nat) (x : Int) : Bounded bits :=
  if h : x < Bounded.lo bits then ⟨Bounded.lo bits, Int.le_refl _, Bounded.lo_le_hi bits⟩
  else if h' : Bounded.hi bits < x then ⟨Bounded.hi bits, Bounded.lo_le_hi bits, Int.le_refl _⟩
  else ⟨x, by omega, by omega⟩

/-- Decides whether `x` fits `bits` signed bits. -/
def fitsBits (bits : Nat) (x : Int) : Bool :=
  decide (Bounded.lo bits ≤ x ∧ x ≤ Bounded.hi bits)

end Hdb.Model
