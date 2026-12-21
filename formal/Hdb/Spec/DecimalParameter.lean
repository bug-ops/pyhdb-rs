import Hdb.Model.DecimalParameter
import Hdb.Spec.Decimal

/-!
# DECIMAL parameter statements (FR-009-005 to FR-009-007)

Statements over `Hdb.Model.DecimalParameter`, the model of `kernels/decimal_parameter.rs`. The
references are independent of the model's algorithm: `SameNumber` and `TruncatesTo` describe
values, `Intact` and `DriverTruncates` describe what the driver of hdbconnect 0.33.0 does with a
number (`driverEncode`, the wire format with its 112 intact bits), and none of them uses
`fitFloating`, `fitFixed` or `shortened`.

- FR-009-005 (D5): shortening long text never changes a decision.
- FR-009-006 (D6): a floating `DECIMAL` is bound as the driver sends it, or shortened, or refused.
- FR-009-007 (D7): a fixed `DECIMAL` is bound if its units fit the width.

Assumptions A6 (`parseDec?` is `BigDecimal::from_str`) and A7 (only 112 mantissa bits arrive) are
in spec 009 section 7; both are backed by differential tests, not by proofs. Proofs live in
`Hdb.Proofs`; this file is hashed and approved, proofs are not.
-/

namespace Hdb.Spec
open Hdb.Model

/-- `m1 * 10^(-s1)` and `m2 * 10^(-s2)` are the same number. -/
def SameNumber (m1 s1 m2 s2 : Int) : Prop :=
  if s1 ≤ s2 then m1 * 10 ^ (s2 - s1).toNat = m2 else m2 * 10 ^ (s1 - s2).toNat = m1

/-- `u` is the number `m * 10^(-s)` cut toward zero at the scale `k`, counted in units of `10^(-k)`:
exact when `k` is not finer than needed, else the integer part of the quotient with the sign of
`m`. -/
def TruncatesTo (m s k u : Int) : Prop :=
  if s ≤ k then u = m * 10 ^ (k - s).toNat
  else u.natAbs * 10 ^ (s - k).toNat ≤ m.natAbs ∧ m.natAbs < (u.natAbs + 1) * 10 ^ (s - k).toNat ∧
    (u = 0 ∨ (0 < u ↔ 0 < m))

/-- The unit count `u` fits a fixed width: it is neither below `-max - 1` nor above `max`. -/
def FixedFits (width : FixedWidth) (u : Int) : Prop := -width.max - 1 ≤ u ∧ u ≤ width.max

instance (width : FixedWidth) (u : Int) : Decidable (FixedFits width u) := by
  unfold FixedFits; infer_instance

/-- The driver sends the number `n` itself: it encodes it, and the number that arrives equals `n`. -/
def Intact (n : Dec) : Prop :=
  ∃ w : Wire, driverEncode n = .ok w ∧ SameNumber w.arrives.1 (-w.arrives.2) n.int n.scale.val

/-- The number `m * 10^(-s)` is sent intact; false when `s` is no `i64`. -/
def IntactPair (m s : Int) : Prop := ∃ n : Dec, n.int = m ∧ n.scale.val = s ∧ Intact n

/-- The driver would truncate `n`: after its trailing zeros are removed the mantissa has more than
113 bits. -/
def DriverTruncates (n : Dec) : Prop := 2 ^ 113 ≤ (stripZeros n.int (-n.scale.val)).1.natAbs

/-- `u` at scale `k` is the finest cut of `n` whose mantissa has at most 112 bits, the bits that
arrive: no finer cut has so few. -/
def FinestIntactCut (n : Dec) (k u : Int) : Prop :=
  TruncatesTo n.int n.scale.val k u ∧ bitLen u ≤ 112 ∧
    ∀ k' u' : Int, k < k' → TruncatesTo n.int n.scale.val k' u' → 112 < bitLen u'

/-! ## FR-009-005 (D5): shortening -/

/-- FR-009-005: a text of at most 64 bytes is handed on unchanged. -/
def shortenedPlain : Prop :=
  ∀ t : List Char, byteLen t ≤ plainLength → shortened t = some t

/-- FR-009-005: a longer text is refused by `shortened` exactly when `BigDecimal::from_str` refuses
it, so no text is lost or made up by the first pass. -/
def shortenedIffParses : Prop :=
  ∀ t : List Char, plainLength < byteLen t → (shortened t = none ↔ parseDec? t = none)

/-- FR-009-005: the short text of a long one is a number that every layout treats like the long
one: both parse, `fit_floating` and `fit_fixed` give the same result for every layout, a floating
number bound as it is has the same value, and for a fixed layout bound as it is the units cut at the
parameter scale are the same. -/
def shortenedPreservesFit : Prop :=
  ∀ t s : List Char, plainLength < byteLen t → shortened t = some s →
    ∃ a b : Dec, parseDec? t = some a ∧ parseDec? s = some b ∧
      (∀ layout : Layout, fitOf layout b = fitOf layout a) ∧
      (fitFloating a = .ok .asIs → SameNumber b.int b.scale.val a.int a.scale.val) ∧
      (∀ (width : FixedWidth) (k : Bounded 16) (u : Int), fitFixed a width k = .ok .asIs →
        (TruncatesTo a.int a.scale.val k.val u ↔ TruncatesTo b.int b.scale.val k.val u))

/-- FR-009-005: the result of `shortened` is a short text, at most 64 bytes, whatever the input. The
bound holds because the output exponent is capped at `i64::MAX`: 41 kept digits, a sign, `e` and a
signed exponent of at most 20 characters make 63 bytes. -/
def shortenedIsShort : Prop :=
  ∀ t s : List Char, shortened t = some s → byteLen s ≤ plainLength

/-- FR-009-005: the text `renderSci m e` parses to the number `m * 10^e`, when the scale `-e` is an
`i64`; so the text a `Shortened` result carries means the number it was built from. -/
def renderSciParses : Prop :=
  ∀ (m : Int) (scale : I64), parseDec? (renderSci m (-scale.val)) = some ⟨m, scale⟩

/-! ## FR-009-006 (D6): floating DECIMAL -/

/-- FR-009-006: the number is bound as it is exactly when the driver sends it intact. -/
def fitFloatingAsIs : Prop :=
  ∀ n : Dec, fitFloating n = .ok .asIs ↔ Intact n

/-- FR-009-006: the number is refused as corrupted exactly when the driver would not truncate it,
sends it, and sends another number. -/
def fitFloatingCorrupted : Prop :=
  ∀ n : Dec, fitFloating n = .error .corrupted ↔
    (¬ DriverTruncates n ∧ (∃ w : Wire, driverEncode n = .ok w) ∧ ¬ Intact n)

/-- FR-009-006: zero is replaced by `0` exactly when it is zero and the driver cannot encode its
exponent. -/
def fitFloatingZero : Prop :=
  ∀ n : Dec, fitFloating n = .ok .zero ↔ (n.int = 0 ∧ driverEncode n = .error .exponentOutOfRange)

/-- FR-009-006: a shortened text means the finest cut of the number that arrives intact, and the
driver would have truncated the number anyway. -/
def fitFloatingShortenedSound : Prop :=
  ∀ (n : Dec) (s : List Char), fitFloating n = .ok (.shortened s) →
    DriverTruncates n ∧
    ∃ (b : Dec) (k u : Int), FinestIntactCut n k u ∧ parseDec? s = some b ∧
      SameNumber b.int b.scale.val u k ∧ Intact b

/-- FR-009-006: if the driver truncates the number, a finest intact cut exists, and if that cut is
sent intact, the result is a shortened text. -/
def fitFloatingShortenedComplete : Prop :=
  ∀ n : Dec, DriverTruncates n →
    ∃ k u : Int, FinestIntactCut n k u ∧ (IntactPair u k → ∃ s, fitFloating n = .ok (.shortened s))

/-- FR-009-006: a floating number is never refused as not a number: that is decided by the parse. -/
def fitFloatingNeverNotANumber : Prop :=
  ∀ n : Dec, fitFloating n ≠ .error .notANumber

/-! ## FR-009-007 (D7): fixed DECIMAL -/

/-- FR-009-007: for every width and parameter scale the cut units exist, and the result is: a zero
is bound as it is; a number that cuts to zero is replaced by `0`; a number whose units fit the
width is bound as it is; any other number is out of range. -/
def fitFixedRange : Prop :=
  ∀ (n : Dec) (width : FixedWidth) (scale : Bounded 16),
    (∃ u : Int, TruncatesTo n.int n.scale.val scale.val u) ∧
    ∀ u : Int, TruncatesTo n.int n.scale.val scale.val u →
      fitFixed n width scale =
        if n.int = 0 then .ok .asIs
        else if u = 0 then .ok .zero
        else if FixedFits width u then .ok .asIs
        else .error .outOfRange

/-! ## Witnesses -/

/-- A parameter scale of 2. -/
def scaleTwo : Bounded 16 := ⟨2, by decide, by decide⟩

/-- A parameter scale of 0. -/
def scaleZero : Bounded 16 := ⟨0, by decide, by decide⟩

/-- A text of `n` zeros. -/
def zeroText (n : Nat) : List Char := List.replicate n '0'

/-- FR-009-005 is not vacuous: short text is kept, long text with leading zeros is shortened, and
long text that is no number is refused by `shortened` and by the parse. -/
theorem shortenedPlain_witness :
    shortened "12.50".toList = some "12.50".toList ∧
    shortened (zeroText 100 ++ "12.5".toList) = some "125e-1".toList :=
  by decide +kernel

/-- FR-009-005 is not vacuous: a long text that is no number is `none` for both. -/
theorem shortenedIffParses_witness :
    shortened (zeroText 100 ++ "x".toList) = none ∧ parseDec? (zeroText 100 ++ "x".toList) = none ∧
    (shortened (zeroText 100 ++ "12.5".toList)).isSome ∧
    (parseDec? (zeroText 100 ++ "12.5".toList)).isSome :=
  by decide +kernel

/-- FR-009-005 is not vacuous: a long text with 41 significant digits and an exponent that would
overflow an `i64` scale is shortened to a text that still parses, and both are out of range. -/
theorem shortenedPreservesFit_witness :
    let t := ('1' :: List.replicate 80 '3') ++ "e9223372036854775807".toList
    (shortened t).isSome ∧ ((shortened t).bind parseDec?).isSome ∧ (parseDec? t).isSome ∧
    ((shortened t).bind parseDec?).map (fitOf .floating) = (parseDec? t).map (fitOf .floating) ∧
    ((shortened t).bind parseDec?).map (fitOf (.fixed .fixed16 scaleZero)) =
      (parseDec? t).map (fitOf (.fixed .fixed16 scaleZero)) ∧
    ((shortened t).bind parseDec?).map (fitOf (.fixed .fixed8 scaleTwo)) =
      (parseDec? t).map (fitOf (.fixed .fixed8 scaleTwo)) :=
  by decide +kernel

/-- FR-009-005 is not vacuous: the shortened text of a long text has at most 64 bytes. -/
theorem shortenedIsShort_witness :
    byteLen ((shortened (zeroText 100 ++ "12.5".toList)).getD []) = 6 :=
  by decide +kernel

/-- FR-009-005 is not vacuous: `125e-1` parses to 12.5. -/
theorem renderSciParses_witness :
    (parseDec? (renderSci 125 (-1))).map (fun n => (n.int, n.scale.val)) = some (125, 1) :=
  by decide +kernel

/-- The text `"2^112 - 1"` of the largest mantissa that arrives intact. -/
def largestIntact : List Char := (toString (2 ^ 112 - 1 : Nat)).toList

/-- FR-009-006 is not vacuous: 2^112 - 1 is bound as it is and 2^112 is corrupted. -/
theorem fitFloatingAsIs_witness :
    check .floating largestIntact = .ok .asIs ∧
    check .floating (toString (2 ^ 112 : Nat)).toList = .error .corrupted :=
  by decide +kernel

/-- FR-009-006 is not vacuous: 34 sevens and a 35-digit number within 113 bits are corrupted, the
driver does not truncate them. -/
theorem fitFloatingCorrupted_witness :
    check .floating (List.replicate 34 '7') = .error .corrupted ∧
    check .floating ('1' :: List.replicate 33 '0' ++ ['1']) = .error .corrupted :=
  by decide +kernel

/-- FR-009-006 is not vacuous: a zero whose exponent the driver cannot encode is replaced by `0`,
and one it can encode is bound as it is. -/
theorem fitFloatingZero_witness :
    check .floating "0e7000".toList = .ok .zero ∧ check .floating "0e6144".toList = .ok .asIs :=
  by decide +kernel

/-- FR-009-006 is not vacuous: Python's `Decimal(0.3)` is cut to 34 digits, as the driver would
cut it anyway, and a number whose cut leaves the wire exponent range is out of range. -/
theorem fitFloatingShortenedSound_witness :
    check .floating "0.299999999999999988897769753748434595763683319091796875".toList =
      .ok (.shortened "2999999999999999888977697537484345e-34".toList) ∧
    check .floating ((List.replicate 60 '7') ++ "e6120".toList) = .error .outOfRange :=
  by decide +kernel

/-- FR-009-006 is not vacuous: the finest cut of 60 sevens that arrives intact has 34 digits. -/
theorem fitFloatingShortenedComplete_witness :
    check .floating (List.replicate 60 '7') = .ok (.shortened (renderSci (digitsValue (List.replicate 33 '7')) 27)) ∧
    2 ^ 113 ≤ (stripZeros (digitsValue (List.replicate 60 '7')) 0).1.natAbs :=
  by decide +kernel

/-- FR-009-006 is not vacuous: the exponent limits of the wire format are inclusive. -/
theorem fitFloatingNeverNotANumber_witness :
    check .floating "1e6144".toList = .ok .asIs ∧ check .floating "1e6145".toList = .error .outOfRange ∧
    check .floating "1e-6143".toList = .ok .asIs ∧ check .floating "1e-6144".toList = .error .outOfRange :=
  by decide +kernel

/-- FR-009-007 is not vacuous: the limits of `FIXED8` with scale 2 are inclusive, the next unit is
out of range, and a number below one unit is replaced by `0`. -/
theorem fitFixedRange_witness :
    check (.fixed .fixed8 scaleTwo) "92233720368547758.07".toList = .ok .asIs ∧
    check (.fixed .fixed8 scaleTwo) "-92233720368547758.08".toList = .ok .asIs ∧
    check (.fixed .fixed8 scaleTwo) "92233720368547758.08".toList = .error .outOfRange ∧
    check (.fixed .fixed8 scaleTwo) "0.001".toList = .ok .zero ∧
    check (.fixed .fixed16 scaleZero) "0".toList = .ok .asIs ∧
    check (.fixed .fixed12 scaleZero) "39614081257132168796771975167".toList = .ok .asIs ∧
    check (.fixed .fixed12 scaleZero) "39614081257132168796771975168".toList = .error .outOfRange :=
  by decide +kernel

end Hdb.Spec
