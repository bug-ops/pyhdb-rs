import Hdb.Model.Rounding

/-!
# DECIMAL parameter checks

Mirror of `hdbconnect-arrow/src/kernels/decimal_parameter.rs`: `shortened`, `fit_floating`,
`fit_fixed` and `check`, over the number type `Dec` that stands for `bigdecimal::BigDecimal`
(`int_val`, `scale`), plus the grammar `BigDecimal::from_str` accepts (`parseDec`, assumption A6)
and the encoding of `hdbconnect_impl::big_decimal_to_wire_decimal` (`driverEncode`, assumption A7
for the one server behaviour that cannot be checked offline).

Rust integer types are `Int` here except where a range is the point: the scale of a `Dec` is an
`i64` (`I64`), and a parameter scale an `i16`. Rust `/` truncates, so it is `Int.tdiv`.
`digitCount` and `stripZeros` are structural on a fuel that is never exhausted for the value they
are called with, so the kernel reduces them.
-/

namespace Hdb.Model

/-- Exponents of the wire format of a floating `DECIMAL`, as `EXPONENTS` in Rust. -/
def InWireExponent (e : Int) : Prop := -6143 ≤ e ∧ e ≤ 6144

instance (e : Int) : Decidable (InWireExponent e) := by unfold InWireExponent; infer_instance

/-- A number `int * 10^(-scale)`, as `BigDecimal`: the integer is unbounded, the scale an `i64`. -/
structure Dec where
  /-- The unscaled integer. -/
  int : Int
  /-- The number of fractional digits; negative for a power of ten above one. -/
  scale : I64

/-- Number of decimal digits of the magnitude, `1` for zero (`BigDecimal::digits`). -/
def digitCountAux : Nat → Nat → Nat
  | 0, _ => 1
  | fuel + 1, n => if n < 10 then 1 else digitCountAux fuel (n / 10) + 1

/-- Number of decimal digits of `m`; the fuel `m.natAbs` exceeds the digit count. -/
def digitCount (m : Int) : Nat := digitCountAux m.natAbs m.natAbs

/-- `(m, e)` without trailing zeros of the integer, each one moved into the exponent. Zero is
left alone (`BigDecimal::normalized` returns the zero of scale 0, applied by `normalize`). -/
def stripAux : Nat → Int → Int → Int × Int
  | 0, m, e => (m, e)
  | fuel + 1, m, e => if m ≠ 0 ∧ Int.tmod m 10 = 0 then stripAux fuel (Int.tdiv m 10) (e + 1) else (m, e)

/-- `(m, e)` with every trailing zero of a non-zero `m` moved into `e`. -/
def stripZeros (m e : Int) : Int × Int := stripAux m.natAbs m e

/-- `BigDecimal::normalized` on `(int, scale)`: trailing zeros removed, zero becomes scale 0. -/
def normalizeDec (m s : Int) : Int × Int :=
  if m = 0 then (0, 0) else
  match stripZeros m (-s) with
  | (m', e') => (m', -e')

/-- The integer of `BigDecimal::with_scale(scale)` of `(m, s)`: digits are dropped toward zero when
the scale shrinks. -/
def withScale (m s scale : Int) : Int :=
  if m = 0 then 0
  else if s < scale then m * 10 ^ (scale - s).toNat
  else Int.tdiv m (10 ^ (s - scale).toNat)

/-! ## Parsing -/

/-- An ASCII decimal digit. -/
def isDigitChar (c : Char) : Bool := '0' ≤ c && c ≤ '9'

/-- The value of a list of ASCII digits. -/
def digitsValue (cs : List Char) : Nat := cs.foldl (fun acc c => acc * 10 + (c.toNat - 48)) 0

/-- `i128::from_str`: an optional sign and at least one ASCII digit, within the `i128` range. -/
def parseI128? (cs : List Char) : Option Int :=
  let (negative, ds) := match cs with
    | '-' :: rest => (true, rest)
    | '+' :: rest => (false, rest)
    | _ => (false, cs)
  if ds ≠ [] ∧ ds.all isDigitChar then
    let v : Int := digitsValue ds
    let v := if negative then -v else v
    if Bounded.lo 128 ≤ v ∧ v ≤ Bounded.hi 128 then some v else none
  else none

/-- `BigUint::from_str_radix(s, 10)`: one optional `+` (not doubled), then at least one character,
not an underscore first, digits and underscores only. -/
def parseBigUint? (cs : List Char) : Option Nat :=
  let cs := match cs with
    | '+' :: '+' :: _ => cs
    | '+' :: rest => rest
    | _ => cs
  match cs with
  | [] => none
  | '_' :: _ => none
  | _ => if cs.all (fun c => isDigitChar c || c = '_') then some (digitsValue (cs.filter isDigitChar))
         else none

/-- `BigInt::from_str_radix(s, 10)`: an optional `-` (not followed by `+`) before `BigUint`'s
grammar. -/
def parseBigInt? (cs : List Char) : Option Int :=
  match cs with
  | '-' :: '+' :: _ => none
  | '-' :: rest => (parseBigUint? rest).map fun v => -(v : Int)
  | _ => (parseBigUint? cs).map fun v => (v : Int)

/-- Splits at the first `e` or `E`: the base and, when there is one, the text after it. -/
def splitExponent : List Char → List Char × Option (List Char)
  | [] => ([], none)
  | c :: cs =>
    if c = 'e' ∨ c = 'E' then ([], some cs)
    else match splitExponent cs with
      | (base, expo) => (c :: base, expo)

/-- Splits at the first `.`: the text before and after it. -/
def splitPoint : List Char → Option (List Char × List Char)
  | [] => none
  | c :: cs =>
    if c = '.' then some ([], cs)
    else (splitPoint cs).map fun (lead, trail) => (c :: lead, trail)

/-- `BigDecimal::from_str`: the base before the first `e` or `E` (digits, one point, underscores,
a sign), the `i128` exponent after it; the scale is the digits after the point minus the exponent
and must fit `i64`. -/
def parseDec? (cs : List Char) : Option Dec :=
  match splitExponent cs with
  | (base, expo) =>
    match (match expo with | none => some 0 | some e => parseI128? e) with
    | none => none
    | some exponent =>
      if base = [] then none else
      let (digits, offset) : List Char × Nat := match splitPoint base with
        | none => (base, 0)
        | some (lead, trail) =>
          if trail = [] then (lead, 0)
          else (lead ++ trail, (trail.filter (· ≠ '_')).length)
      match Bounded.ofInt? 64 ((offset : Int) - exponent), parseBigInt? digits with
      | some scale, some int => some ⟨int, scale⟩
      | _, _ => none

/-! ## Shortening of long text -/

/-- Longest text handed on as it is, in bytes. -/
def plainLength : Nat := 64

/-- Significant digits kept of longer text. -/
def keptDigits : Nat := 40

/-- Length of the UTF-8 encoding of `cs`, as `str::len`. -/
def byteLen (cs : List Char) : Nat := cs.foldl (fun acc c => acc + c.utf8Size) 0

/-- The state of the digit scan of `shortened`. -/
structure Scan where
  /-- The first significant digits, at most `keptDigits`. -/
  kept : List Char := []
  /-- A point was seen. -/
  point : Bool := false
  /-- A digit was seen. -/
  digits : Bool := false
  /-- Digits after the point. -/
  fraction : Nat := 0
  /-- Digits from the first non-zero one on. -/
  significant : Nat := 0
  /-- Digits up to the last non-zero one, counted from the first non-zero one. -/
  used : Nat := 0

/-- One character of the scan; `none` for a character the grammar does not allow. -/
def scanStep (st : Scan) (c : Char) : Option Scan :=
  if isDigitChar c then
    let fraction := st.fraction + (if st.point then 1 else 0)
    if st.significant = 0 ∧ c = '0' then some { st with digits := true, fraction := fraction }
    else
      let significant := st.significant + 1
      some { st with
        digits := true, fraction := fraction, significant := significant,
        used := if c ≠ '0' then significant else st.used,
        kept := if st.kept.length < keptDigits then st.kept ++ [c] else st.kept }
  else if c = '_' ∧ st.digits then some st
  else if c = '.' ∧ ¬ st.point then some { st with point := true }
  else none

/-- The scan of every character of `cs`. -/
def scanAll (st : Scan) : List Char → Option Scan
  | [] => some st
  | c :: cs => (scanStep st c).bind fun st' => scanAll st' cs

/-- The text `"{mantissa}e{exponent}"`. -/
def renderSci (mantissa exponent : Int) : List Char :=
  (toString mantissa).toList ++ 'e' :: (toString exponent).toList

/-- A short number that every layout treats like the long text (`shortened` for text longer than
`plainLength`); `none` for text that is no number. The output exponent is capped at `i64::MAX`:
without the cap the scale of the short number would leave the `i64` range for a huge exponent, and
`BigDecimal::from_str` would refuse a text the long form parses (statement D5). A sign right after
a leading point (`.-5`, `.+5`) is accepted by `BigDecimal::from_str` and counts one fractional position. -/
def shortenedLong (text : List Char) : Option (List Char) :=
  match splitExponent text with
  | (base, expo) =>
    match (match expo with | none => some 0 | some e => parseI128? e) with
    | none => none
    | some exponent =>
      let (sign, start, digits) : List Char × Scan × List Char := match base with
        | '.' :: '-' :: rest => (['-'], { point := true, fraction := 1 }, rest)
        | '.' :: '+' :: rest => ([], { point := true, fraction := 1 }, rest)
        | '-' :: rest => (['-'], {}, rest)
        | '+' :: rest => ([], {}, rest)
        | _ => ([], {}, base)
      match scanAll start digits with
      | none => none
      | some st =>
        match Bounded.ofInt? 64 ((st.fraction : Int) - exponent) with
        | none => none
        | some scale =>
          if ¬ st.digits then none
          else if st.used = 0 then some ('0' :: 'e' :: (toString (-scale.val)).toList)
          else
            let kept := st.kept.take st.used
            let cut := st.significant - kept.length
            let (kept, cut) := if st.used > keptDigits then (kept ++ ['1'], cut - 1) else (kept, cut)
            some (sign ++ kept ++ 'e' :: (toString (min ((cut : Int) - scale.val) (Bounded.hi 64))).toList)

/-- `text` if it is short, else a short number that every layout treats the same. -/
def shortened (text : List Char) : Option (List Char) :=
  if byteLen text ≤ plainLength then some text else shortenedLong text

/-! ## Fit of a number to a parameter -/

/-- Why a value must not be bound to a `DECIMAL` parameter. -/
inductive BindError where
  /-- The text is not a finite number. -/
  | notANumber
  /-- The number does not fit the wire format of the parameter. -/
  | outOfRange
  /-- The driver would not truncate the number, yet send another one. -/
  | corrupted
  deriving DecidableEq, Repr

/-- What to bind for an accepted value. -/
inductive Fit where
  /-- The text itself. -/
  | asIs
  /-- The text `0`. -/
  | zero
  /-- This shorter text. -/
  | shortened (text : List Char)
  deriving DecidableEq, Repr

/-- The width of a fixed `DECIMAL` parameter. -/
inductive FixedWidth where
  /-- `FIXED8`, an `i64`. -/
  | fixed8
  /-- `FIXED12`, a 96-bit integer. -/
  | fixed12
  /-- `FIXED16`, an `i128`. -/
  | fixed16
  deriving DecidableEq, Repr

/-- The largest unit count a fixed width holds; the smallest is `-max - 1`. -/
def FixedWidth.max : FixedWidth → Int
  | .fixed8 => 2 ^ 63 - 1
  | .fixed12 => 2 ^ 95 - 1
  | .fixed16 => 2 ^ 127 - 1

/-- How the driver encodes a number for a parameter. -/
inductive Layout where
  /-- A floating `DECIMAL`. -/
  | floating
  /-- A fixed `DECIMAL` of the given width and scale (an `i16`). -/
  | fixed (width : FixedWidth) (scale : Bounded 16)

/-- Bits of the mantissa of a floating `DECIMAL`; the driver drops the digits that do not fit. -/
def mantissaBits : Nat := 113

/-- Bits that arrive: the driver writes the exponent over the highest one (#390). -/
def intactBits : Nat := 112

/-- Most digits a mantissa of `mantissaBits` has. -/
def mantissaDigits : Nat := 35

/-- Digits of `i128::MAX`. -/
def fixedDigits : Int := 39

/-- The integer after dropping digits until it has at most `mantissaBits` bits, as the loop of
`fit_floating`: one more digit per step, so the fuel `bitLen` is never exhausted. -/
def shrinkScale (m s : Int) : Nat → Int → Int
  | 0, scale => scale
  | fuel + 1, scale => if bitLen (withScale m s scale) > mantissaBits then shrinkScale m s fuel (scale - 1) else scale

/-- The `Fit` of the shorter number `(m, s)` at `scale`, or `outOfRange` when its stripped exponent
leaves the wire range. -/
def shortenedFit (m s scale : Int) : Except BindError Fit :=
  match normalizeDec (withScale m s scale) scale with
  | (m', s') => if InWireExponent (-s') then .ok (.shortened (renderSci m' (-s'))) else .error .outOfRange

/-- `fit_floating`: the number as the driver sends it, a shorter one that arrives intact, or why
not. -/
def fitFloating (n : Dec) : Except BindError Fit :=
  let scale := n.scale.val
  if n.int = 0 then .ok (if InWireExponent (-scale) then .asIs else .zero)
  else
    let leading : Int := (digitCount n.int : Int) - 1 - scale
    if ¬ (-6143 ≤ leading ∧ leading ≤ 6144 + mantissaDigits) then .error .outOfRange
    else
      match normalizeDec n.int scale with
      | (m, s) =>
        let excess := digitCount m - mantissaDigits
        let scale1 := shrinkScale m s (bitLen (withScale m s (s - excess))) (s - excess)
        let mantissa := withScale m s scale1
        let cut := scale1 < s
        if bitLen mantissa > intactBits then
          if ¬ cut then .error (if InWireExponent (-scale1) then .corrupted else .outOfRange)
          else shortenedFit m s (scale1 - 1)
        else if ¬ cut then (if InWireExponent (-scale1) then .ok .asIs else .error .outOfRange)
        else shortenedFit m s scale1

/-- `fit_fixed`: the number of units of `10^-scale` must fit the width. -/
def fitFixed (n : Dec) (width : FixedWidth) (scale : Bounded 16) : Except BindError Fit :=
  if n.int = 0 then .ok .asIs
  else
    let digits : Int := (digitCount n.int : Int) + scale.val - n.scale.val
    if digits > fixedDigits then .error .outOfRange
    else if digits ≤ 0 then .ok .zero
    else
      let units := withScale n.int n.scale.val scale.val
      if -width.max - 1 ≤ units ∧ units ≤ width.max then .ok .asIs else .error .outOfRange

/-- The fit of a parsed number to a layout (`fit_floating` or `fit_fixed`). -/
def fitOf (layout : Layout) (n : Dec) : Except BindError Fit :=
  match layout with
  | .floating => fitFloating n
  | .fixed width scale => fitFixed n width scale

/-- `DecimalParameter::check`: shorten, parse, fit; an accepted number whose text was shortened is
bound as the shorter text. -/
def check (layout : Layout) (text : List Char) : Except BindError Fit :=
  match shortened text with
  | none => .error .notANumber
  | some short =>
    match parseDec? short with
    | none => .error .notANumber
    | some n =>
      match fitOf layout n with
      | .error e => .error e
      | .ok .asIs => .ok (if byteLen text ≤ plainLength then .asIs else .shortened short)
      | .ok fit => .ok fit

/-! ## The driver -/

/-- The driver refuses a number whose exponent is out of range. -/
inductive DriverError where
  /-- The exponent after stripping and truncation is outside the wire range. -/
  | exponentOutOfRange
  deriving DecidableEq, Repr

/-- The wire form of a floating `DECIMAL`: sign, a mantissa of at most 113 bits, an exponent. -/
structure Wire where
  /-- The sign bit. -/
  negative : Bool
  /-- The magnitude of the mantissa. -/
  mantissa : Nat
  /-- The mantissa is below `2^113`. -/
  lt : mantissa < 2 ^ 113
  /-- The power of ten. -/
  exponent : Int

/-- The driver truncation loop: divide by ten, one digit per step, while the mantissa has more than
`mantissaBits` bits. The fuel is the bit length, which every step reduces. -/
def truncateAux : Nat → Int → Int → Int × Int
  | 0, m, e => (m, e)
  | fuel + 1, m, e => if bitLen m > mantissaBits then truncateAux fuel (Int.tdiv m 10) (e + 1) else (m, e)

/-- `big_decimal_to_wire_decimal`: strip trailing zeros, truncate to 113 bits, check the exponent. -/
def driverEncode (n : Dec) : Except DriverError Wire :=
  match stripZeros n.int (-n.scale.val) with
  | (m, e) =>
    match truncateAux (bitLen m) m e with
    | (m', e') =>
      if h : InWireExponent e' ∧ m'.natAbs < 2 ^ 113 then
        .ok ⟨decide (m' < 0), m'.natAbs, h.2, e'⟩
      else .error .exponentOutOfRange

/-- The number that arrives: the mantissa without its highest bit, the driver having written the
exponent over it (#390), as a signed integer and an exponent. -/
def Wire.arrives (w : Wire) : Int × Int :=
  let magnitude : Int := (w.mantissa % 2 ^ 112 : Nat)
  (if w.negative then -magnitude else magnitude, w.exponent)

/-- The 16 bytes the driver writes: mantissa bytes 0 to 13 little-endian, then the biased exponent
doubled over bytes 14 and 15, which overwrites mantissa bit 112, then the sign in the top bit. -/
def Wire.bytes (w : Wire) : List Nat :=
  let low := (List.range 14).map fun i => (w.mantissa / 256 ^ i) % 256
  let word := ((w.exponent + 6176).toNat * 2) % 65536
  low ++ [word % 256, word / 256 + (if w.negative then 128 else 0)]

end Hdb.Model
