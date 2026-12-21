import Hdb.Spec.DecimalParameter

/-!
# Proofs: shortening of long DECIMAL text (FR-009-005, D5)

Proofs of `shortenedPlain`, `shortenedIffParses`, `shortenedPreservesFit`, `shortenedIsShort` and
`renderSciParses` over the model of `kernels/decimal_parameter.rs`.

The long number `a` and the short number `b` are related by `Rel`: equal (zero), the same number
with trailing zeros moved into the exponent, both out of range, or `a` cut to 40 digits and a
sticky digit. `rel_fit` shows that `Rel` carries every fit statement of `shortenedPreservesFit`.
-/

namespace Hdb.Proofs.Shortened
open Hdb.Model Hdb.Spec

/-! ## Digit lists -/

/-- `digitsValue` is the fold from zero. -/
theorem digitsValue_eq (cs : List Char) :
    digitsValue cs = cs.foldl (fun acc c => acc * 10 + (c.toNat - 48)) 0 := rfl

/-- The fold of `digitsValue` from an arbitrary start. -/
theorem foldl_digit (cs : List Char) (a : Nat) :
    cs.foldl (fun acc c => acc * 10 + (c.toNat - 48)) a = a * 10 ^ cs.length + digitsValue cs := by
  induction cs generalizing a with
  | nil => simp [digitsValue_eq]
  | cons c cs ih =>
    simp only [List.foldl_cons, List.length_cons]
    rw [ih]
    have h2 : digitsValue (c :: cs) = (c.toNat - 48) * 10 ^ cs.length + digitsValue cs := by
      rw [digitsValue_eq]
      simp only [List.foldl_cons]
      rw [ih]
      simp
    rw [h2, Nat.pow_succ]
    grind

/-- A digit list read in two parts. -/
theorem digitsValue_append (xs ys : List Char) :
    digitsValue (xs ++ ys) = digitsValue xs * 10 ^ ys.length + digitsValue ys := by
  rw [digitsValue_eq, List.foldl_append, foldl_digit]
  rfl

/-- The value of a digit followed by more digits. -/
theorem digitsValue_cons (c : Char) (cs : List Char) :
    digitsValue (c :: cs) = (c.toNat - 48) * 10 ^ cs.length + digitsValue cs := by
  have := digitsValue_append [c] cs
  simpa [digitsValue_eq] using this

/-- A digit character is below 10 after the offset. -/
theorem digit_lt {c : Char} (h : isDigitChar c = true) : c.toNat - 48 < 10 := by
  simp only [isDigitChar, Bool.and_eq_true, decide_eq_true_eq] at h
  have h1 : (48 : Nat) ≤ c.toNat := h.1
  have h2 : c.toNat ≤ 57 := h.2
  omega

/-- A list of `n` digits is below `10^n`. -/
theorem digitsValue_lt (xs : List Char) (h : ∀ c ∈ xs, isDigitChar c = true) :
    digitsValue xs < 10 ^ xs.length := by
  induction xs with
  | nil => simp [digitsValue]
  | cons c cs ih =>
    rw [digitsValue_cons, List.length_cons, Nat.pow_succ]
    have h1 := digit_lt (h c (by simp))
    have h2 := ih (fun x hx => h x (by simp [hx]))
    have h3 : (c.toNat - 48) * 10 ^ cs.length ≤ 9 * 10 ^ cs.length :=
      Nat.mul_le_mul_right _ (by omega)
    generalize 10 ^ cs.length = P at *
    grind

/-- Zeros read as zero. -/
theorem digitsValue_zeros (xs : List Char) (h : ∀ c ∈ xs, c = '0') : digitsValue xs = 0 := by
  induction xs with
  | nil => rfl
  | cons c cs ih =>
    rw [digitsValue_cons, ih (fun x hx => h x (by simp [hx])), h c (by simp)]
    simp

/-- A leading nonzero digit gives at least `10^(n-1)`. -/
theorem pow_le_digitsValue (c : Char) (cs : List Char) (hc : isDigitChar c = true) (h0 : c ≠ '0') :
    10 ^ cs.length ≤ digitsValue (c :: cs) := by
  rw [digitsValue_cons]
  have : 1 ≤ c.toNat - 48 := by
    simp only [isDigitChar, Bool.and_eq_true, decide_eq_true_eq] at hc
    have h1 : (48 : Nat) ≤ c.toNat := hc.1
    have : c.toNat ≠ 48 := fun h => h0 (Char.toNat_inj.1 h)
    omega
  have := Nat.mul_le_mul_right (10 ^ cs.length) this
  omega

/-! ## Written numbers -/

/-- A digit of the core library is a digit of the parser. -/
theorem isDigitChar_of_isDigit {c : Char} (h : c.isDigit = true) : isDigitChar c = true := by
  simp only [Char.isDigit, Bool.and_eq_true, decide_eq_true_eq] at h
  simp only [isDigitChar, Bool.and_eq_true, decide_eq_true_eq]
  exact ⟨h.1, h.2⟩

/-- Every character of the decimal digits of a number is a digit. -/
theorem toDigits_digits (n : Nat) : ∀ c ∈ Nat.toDigits 10 n, isDigitChar c = true :=
  fun _ hc => isDigitChar_of_isDigit (Nat.isDigit_of_mem_toDigits (by omega) (by omega) hc)

/-- The decimal digits of a number read back to the number. -/
theorem digitsValue_toDigits (n : Nat) : digitsValue (Nat.toDigits 10 n) = n := by
  have one : ∀ k < 10, digitsValue [k.digitChar] = k := by decide
  induction n using Nat.strongRecOn with
  | _ n ih =>
    rw [Nat.toDigits_eq_ite (by omega)]
    split
    · rename_i h
      exact one n h
    · rename_i h
      rw [digitsValue_append, ih (n / 10) (by omega), List.length_singleton,
        one _ (Nat.mod_lt _ (by omega))]
      omega

/-- The decimal digits of a number start with a digit. -/
theorem toDigits_cons (n : Nat) :
    ∃ c cs, Nat.toDigits 10 n = c :: cs ∧ isDigitChar c = true := by
  have h := toDigits_digits n
  cases hd : Nat.toDigits 10 n with
  | nil => exact absurd hd Nat.toDigits_ne_nil
  | cons c cs => exact ⟨c, cs, rfl, h c (by simp [hd])⟩

/-- The text of an integer: an optional minus sign and the digits of its magnitude. -/
theorem toString_int (z : Int) :
    (toString z).toList = (if z < 0 then ['-'] else []) ++ Nat.toDigits 10 z.natAbs := by
  cases z with
  | ofNat n => simp [toString, Int.repr]
  | negSucc n => simp [toString, Int.repr]

/-- The text of an integer below `10^19` in magnitude has at most 20 characters. -/
theorem toString_int_length (z : Int) (h : z.natAbs < 10 ^ 19) : (toString z).toList.length ≤ 20 := by
  rw [toString_int]
  have := (Nat.length_toDigits_le_iff (b := 10) (n := z.natAbs) (by omega) (by omega : 0 < 19)).2 h
  split <;> simp <;> omega

/-- A digit is none of the characters the grammar treats specially. -/
theorem isDigitChar_ne {c : Char} (h : isDigitChar c = true) :
    c ≠ '+' ∧ c ≠ '-' ∧ c ≠ '_' ∧ c ≠ '.' ∧ c ≠ 'e' ∧ c ≠ 'E' := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩ <;> rintro rfl <;> revert h <;> decide

/-- The sign of a written number: `-1` for a minus sign, else `1`. -/
def sgnOf (sg : List Char) : Int := if sg = ['-'] then -1 else 1

/-- `BigInt::from_str_radix` on an optional sign and digits with underscores. -/
theorem parseBigInt?_signed (sg : List Char) (c : Char) (cs : List Char)
    (hsg : sg = [] ∨ sg = ['-'] ∨ sg = ['+']) (hc : isDigitChar c = true)
    (h : ∀ x ∈ c :: cs, isDigitChar x = true ∨ x = '_') :
    parseBigInt? (sg ++ c :: cs) =
      some (sgnOf sg * (digitsValue ((c :: cs).filter isDigitChar) : Int)) := by
  obtain ⟨h1, h2, h3, -⟩ := isDigitChar_ne hc
  have hall : (c :: cs).all (fun x => isDigitChar x || x = '_') = true := by
    simp only [List.all_eq_true, Bool.or_eq_true, decide_eq_true_eq]
    exact h
  have core : parseBigUint? (c :: cs) = some (digitsValue ((c :: cs).filter isDigitChar)) := by
    simp [parseBigUint?, h1, h3, hall]
  rcases hsg with rfl | rfl | rfl
  · simp [parseBigInt?, h2, core, sgnOf]
  · simp [parseBigInt?, h1, core, sgnOf]
  · simp [parseBigInt?, h1, sgnOf, parseBigUint?, h3, hall]

/-- The text before the first `e` and the text after it. -/
theorem splitExponent_append (xs ys : List Char) (h : ∀ c ∈ xs, c ≠ 'e' ∧ c ≠ 'E') :
    splitExponent (xs ++ 'e' :: ys) = (xs, some ys) := by
  induction xs with
  | nil => simp [splitExponent]
  | cons c cs ih =>
    have hc := h c (by simp)
    have := ih (fun x hx => h x (by simp [hx]))
    simp [splitExponent, hc.1, hc.2, this]

/-- Text without a point has no split at a point. -/
theorem splitPoint_none (xs : List Char) (h : '.' ∉ xs) : splitPoint xs = none := by
  induction xs with
  | nil => rfl
  | cons c cs ih =>
    have hc : c ≠ '.' := fun e => h (by simp [e])
    simp [splitPoint, hc, ih (fun e => h (by simp [e]))]

/-- `i128::from_str` reads the text of an `i128`. -/
theorem parseI128?_toString (z : Int) (hz : Bounded.lo 128 ≤ z ∧ z ≤ Bounded.hi 128) :
    parseI128? (toString z).toList = some z := by
  rw [toString_int]
  obtain ⟨c, cs, hcs, hc⟩ := toDigits_cons z.natAbs
  have hall : ∀ x ∈ c :: cs, isDigitChar x = true := hcs ▸ toDigits_digits z.natAbs
  have hv : digitsValue (c :: cs) = z.natAbs := hcs ▸ digitsValue_toDigits z.natAbs
  obtain ⟨h1, h2, -⟩ := isDigitChar_ne hc
  have hall' : (c :: cs).all isDigitChar = true := by simpa using hall
  rw [hcs]
  by_cases hneg : z < 0
  · have e : -(z.natAbs : Int) = z := by omega
    have hcs' : ∀ x ∈ cs, isDigitChar x = true := fun x hx => hall x (by simp [hx])
    simp only [hneg, ↓reduceIte, List.singleton_append]
    simp [parseI128?, hv, e, hz, hc]
    exact hcs'
  · have e : (z.natAbs : Int) = z := by omega
    simp only [hneg, ↓reduceIte, List.nil_append]
    simp [parseI128?, h1, h2, hv, e, hz, hall']

/-- `BigDecimal::from_str` on a sign, digits, `e` and the text of an exponent. -/
theorem parseDec_sci (sg : List Char) (c : Char) (cs : List Char) (e : Int)
    (hsg : sg = [] ∨ sg = ['-'] ∨ sg = ['+']) (hc : isDigitChar c = true)
    (hall : ∀ x ∈ c :: cs, isDigitChar x = true) (he : Bounded.lo 128 ≤ e ∧ e ≤ Bounded.hi 128) :
    parseDec? (sg ++ c :: cs ++ 'e' :: (toString e).toList) =
      (Bounded.ofInt? 64 (-e)).map
        fun scale => ⟨sgnOf sg * (digitsValue (c :: cs) : Int), scale⟩ := by
  have hne : ∀ x ∈ sg ++ c :: cs, x ≠ 'e' ∧ x ≠ 'E' := by
    intro x hx
    simp only [List.mem_append] at hx
    rcases hx with hx | hx
    · rcases hsg with rfl | rfl | rfl <;> simp_all
    · exact ⟨(isDigitChar_ne (hall x hx)).2.2.2.2.1, (isDigitChar_ne (hall x hx)).2.2.2.2.2⟩
  have hdot : '.' ∉ sg ++ c :: cs := by
    intro hx
    simp only [List.mem_append] at hx
    rcases hx with hx | hx
    · rcases hsg with rfl | rfl | rfl <;> simp_all
    · exact (isDigitChar_ne (hall _ hx)).2.2.2.1 rfl
  have hfilter : (c :: cs).filter isDigitChar = c :: cs := List.filter_eq_self.2 (by simpa using hall)
  have hbig := parseBigInt?_signed sg c cs hsg hc (fun x hx => Or.inl (hall x hx))
  rw [hfilter] at hbig
  unfold parseDec?
  rw [splitExponent_append _ _ hne]
  simp only [parseI128?_toString e he, splitPoint_none _ hdot, hbig]
  have hn : sg ++ c :: cs ≠ [] := by simp
  simp [hn]
  cases hs : Bounded.ofInt? 64 (-e) <;> simp

/-- A 64-bit integer, negated, is a 128-bit integer. -/
theorem neg_i64_in_i128 (x : I64) : Bounded.lo 128 ≤ -x.val ∧ -x.val ≤ Bounded.hi 128 := by
  have h1 := x.lo_le
  have h2 := x.le_hi
  unfold Bounded.lo Bounded.hi at *
  omega

/-- `Bounded.ofInt?` keeps a bounded value. -/
theorem ofInt?_val {bits : Nat} (b : Bounded bits) : Bounded.ofInt? bits b.val = some b := by
  unfold Bounded.ofInt?
  simp [b.lo_le, b.le_hi]

/-- FR-009-005: the text `renderSci m e` parses to the number `m * 10^e`, when the scale `-e` is an
`i64`. -/
theorem renderSciParses : Hdb.Spec.renderSciParses := by
  intro m scale
  unfold renderSci
  rw [toString_int m]
  obtain ⟨c, cs, hcs, hc⟩ := toDigits_cons m.natAbs
  rw [hcs]
  have hall : ∀ x ∈ c :: cs, isDigitChar x = true := hcs ▸ toDigits_digits _
  have hv : digitsValue (c :: cs) = m.natAbs := hcs ▸ digitsValue_toDigits _
  have key := parseDec_sci (if m < 0 then ['-'] else []) c cs (-scale.val)
    (by split <;> simp) hc hall (neg_i64_in_i128 scale)
  rw [key, Int.neg_neg, ofInt?_val]
  simp only [Option.map_some, hv]
  congr
  by_cases hm : m < 0
  · simp [hm, sgnOf]
    omega
  · simp [hm, sgnOf]
    omega

/-! ## The two readers of a text -/

/-- The exponent of a split text: absent means zero, else `i128::from_str` of the text. -/
def exponentOf (expo : Option (List Char)) : Option Int :=
  match expo with
  | none => some 0
  | some e => parseI128? e

/-- `BigDecimal::from_str` after the split at the exponent: the base and its exponent. -/
def parseBase (base : List Char) (exponent : Int) : Option Dec :=
  if base = [] then none else
  let (digits, offset) : List Char × Nat := match splitPoint base with
    | none => (base, 0)
    | some (lead, trail) =>
      if trail = [] then (lead, 0)
      else (lead ++ trail, (trail.filter (· ≠ '_')).length)
  match Bounded.ofInt? 64 ((offset : Int) - exponent), parseBigInt? digits with
  | some scale, some int => some ⟨int, scale⟩
  | _, _ => none

/-- `parseDec?` as the split, the exponent and `parseBase`. -/
theorem parseDec_eq (cs : List Char) :
    parseDec? cs = (exponentOf (splitExponent cs).2).bind (parseBase (splitExponent cs).1) := by
  unfold parseDec?
  rcases splitExponent cs with ⟨base, expo⟩
  cases expo with
  | none => rfl
  | some v => simp only [exponentOf]; cases parseI128? v <;> rfl

/-- The scan state after a leading point and a sign (`.-5`, `.+5`). -/
def pointStart : Scan := { point := true, fraction := 1 }

/-- The sign, the scan start and the digits of a base. -/
def shortMatch (base : List Char) : List Char × Scan × List Char :=
  match base with
  | '.' :: '-' :: rest => (['-'], { point := true, fraction := 1 }, rest)
  | '.' :: '+' :: rest => ([], { point := true, fraction := 1 }, rest)
  | '-' :: rest => (['-'], {}, rest)
  | '+' :: rest => ([], {}, rest)
  | _ => ([], {}, base)

/-- `shortenedLong` after the split at the exponent: the base and its exponent. -/
def shortBase (base : List Char) (exponent : Int) : Option (List Char) :=
  let (sign, start, digits) : List Char × Scan × List Char := shortMatch base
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

/-- `shortenedLong` as the split, the exponent and `shortBase`. -/
theorem shortenedLong_eq (t : List Char) :
    shortenedLong t =
      (exponentOf (splitExponent t).2).bind (shortBase (splitExponent t).1) := by
  unfold shortenedLong
  rcases splitExponent t with ⟨base, expo⟩
  cases expo with
  | none => rfl
  | some v => simp only [exponentOf]; cases parseI128? v <;> rfl

/-! ## The scan of the digits -/

/-- The digit characters of a text, in order. -/
def digitsOf (ds : List Char) : List Char := ds.filter isDigitChar

/-- Length of a digit list without its trailing zeros. -/
def usedOf (L : List Char) : Nat := (L.reverse.dropWhile (· == '0')).length

/-- The scan state `st` describes the significant digit list `L`. -/
def ScanInv (L : List Char) (st : Scan) : Prop :=
  st.significant = L.length ∧ st.kept = L.take keptDigits ∧ st.used = usedOf L

/-- Appending one digit to a list changes the used length. -/
theorem usedOf_snoc (L : List Char) (c : Char) :
    usedOf (L ++ [c]) = if c = '0' then usedOf L else L.length + 1 := by
  unfold usedOf
  rw [List.reverse_append, List.reverse_singleton, List.singleton_append, List.dropWhile_cons]
  by_cases h : c = '0' <;> simp [h]

/-- Taking a prefix of a list with one more element. -/
theorem take_snoc (L : List Char) (c : Char) (n : Nat) :
    (L ++ [c]).take n = if L.length < n then L ++ [c] else L.take n := by
  rw [List.take_append]
  by_cases h : L.length < n
  · simp only [h, ↓reduceIte]
    rw [List.take_of_length_le (by omega), List.take_of_length_le (by simp; omega)]
  · simp only [h, ↓reduceIte]
    have : n - L.length = 0 := by omega
    simp [this]

/-- A digit step of the scan. -/
theorem scanStep_digit {st st' : Scan} {c : Char} {L : List Char} (h : scanStep st c = some st')
    (hc : isDigitChar c = true) (hL : ScanInv L st) :
    st'.point = st.point ∧ st'.digits = true ∧ st'.fraction = st.fraction + (if st.point then 1 else 0) ∧
      ScanInv (if L = [] ∧ c = '0' then L else L ++ [c]) st' := by
  unfold scanStep at h
  simp only [hc, ↓reduceIte] at h
  obtain ⟨hsig, hkept, hused⟩ := hL
  by_cases h0 : st.significant = 0 ∧ c = '0'
  · simp only [h0, and_self, ↓reduceIte, Option.some.injEq] at h
    subst h
    have hL0 : L = [] := List.eq_nil_of_length_eq_zero (by omega)
    simp [hL0, h0.2, ScanInv, hkept, hused]
  · simp only [h0, ↓reduceIte, Option.some.injEq] at h
    subst h
    have hne : ¬ (L = [] ∧ c = '0') := by
      rintro ⟨rfl, hc0⟩
      exact h0 ⟨by simpa using hsig, hc0⟩
    refine ⟨rfl, rfl, rfl, ?_⟩
    simp only [hne, ↓reduceIte, ScanInv]
    refine ⟨by simp [hsig], ?_, ?_⟩
    · rw [take_snoc, hkept]
      by_cases hl : L.length < keptDigits
      · have h1 : min keptDigits L.length < keptDigits := by omega
        simp [hl, List.take_of_length_le (Nat.le_of_lt hl)]
      · have h1 : ¬ (min keptDigits L.length < keptDigits) := by omega
        simp [hl, h1]
    · rw [usedOf_snoc]
      by_cases h1 : c = '0'
      · simp [h1, hused]
      · simp [h1, hsig]

/-- A step on a character that is no digit. -/
theorem scanStep_nondigit {st st' : Scan} {c : Char} (h : scanStep st c = some st')
    (hc : isDigitChar c = false) :
    (c = '_' ∧ st.digits = true ∧ st' = st) ∨
      (c = '.' ∧ st.point = false ∧ st' = { st with point := true }) := by
  unfold scanStep at h
  simp only [hc, Bool.false_eq_true, ↓reduceIte] at h
  split at h
  · rename_i h1
    cases h
    exact Or.inl ⟨h1.1, h1.2, rfl⟩
  · split at h
    · rename_i h2
      cases h
      exact Or.inr ⟨h2.1, by simpa using h2.2, rfl⟩
    · cases h

/-- The scan of a character followed by more characters. -/
theorem scanAll_cons {st0 st : Scan} {c : Char} {cs : List Char}
    (h : scanAll st0 (c :: cs) = some st) :
    ∃ st1, scanStep st0 c = some st1 ∧ scanAll st1 cs = some st := by
  simpa [scanAll, Option.bind_eq_some_iff] using h

/-- Every character the scan accepts is a digit, an underscore or a point. -/
theorem scanAll_chars (ds : List Char) : ∀ (st0 st : Scan), scanAll st0 ds = some st →
    ∀ c ∈ ds, isDigitChar c = true ∨ c = '_' ∨ c = '.' := by
  induction ds with
  | nil => intro _ _ _ c hc; simp at hc
  | cons d ds ih =>
    intro st0 st h c hc
    obtain ⟨st1, h1, h2⟩ := scanAll_cons h
    rcases List.mem_cons.1 hc with rfl | hc
    · cases hd : isDigitChar c
      · rcases scanStep_nondigit h1 hd with ⟨e, -⟩ | ⟨e, -⟩
        · exact Or.inr (Or.inl e)
        · exact Or.inr (Or.inr e)
      · exact Or.inl rfl
    · exact ih st1 st h2 c hc

/-- The scan keeps the significant digits: from the first nonzero digit on. -/
theorem scanAll_inv (ds : List Char) : ∀ (L : List Char) (st0 st : Scan), ScanInv L st0 →
    scanAll st0 ds = some st →
    ScanInv (if L = [] then (digitsOf ds).dropWhile (· == '0') else L ++ digitsOf ds) st := by
  induction ds with
  | nil =>
    intro L st0 st hL h
    simp only [scanAll, Option.some.injEq] at h
    subst h
    by_cases h0 : L = []
    · subst h0
      simpa [digitsOf] using hL
    · simp [digitsOf, h0, hL]
  | cons c ds ih =>
    intro L st0 st hL h
    obtain ⟨st1, h1, h2⟩ := scanAll_cons h
    cases hd : isDigitChar c
    · have hdf : digitsOf (c :: ds) = digitsOf ds := by simp [digitsOf, hd]
      rw [hdf]
      rcases scanStep_nondigit h1 hd with ⟨-, -, rfl⟩ | ⟨-, -, rfl⟩
      · exact ih L _ st hL h2
      · exact ih L _ st (by exact hL) h2
    · have hdf : digitsOf (c :: ds) = c :: digitsOf ds := by simp [digitsOf, hd]
      rw [hdf]
      obtain ⟨-, -, -, hL1⟩ := scanStep_digit h1 hd hL
      have := ih _ st1 st hL1 h2
      by_cases hL0 : L = []
      · by_cases hc0 : c = '0'
        · simpa [hL0, hc0] using this
        · simpa [hL0, hc0] using this
      · simpa [hL0] using this

/-- What a digit step does to the point, the digit flag and the fraction count. -/
theorem scanStep_digit_basic {st st' : Scan} {c : Char} (h : scanStep st c = some st')
    (hc : isDigitChar c = true) :
    st'.point = st.point ∧ st'.digits = true ∧
      st'.fraction = st.fraction + (if st.point then 1 else 0) := by
  unfold scanStep at h
  simp only [hc, ↓reduceIte] at h
  split at h <;> cases h <;> exact ⟨rfl, rfl, rfl⟩

/-- The first character of the text without points is a digit, and a digit flag means a digit. -/
theorem scanAll_first (ds : List Char) : ∀ (st0 st : Scan), scanAll st0 ds = some st →
    st0.digits = false →
    ((ds.filter (· != '.')) = [] ∨
      ∃ c cs, ds.filter (· != '.') = c :: cs ∧ isDigitChar c = true) ∧
    (st.digits = true → digitsOf ds ≠ []) := by
  induction ds with
  | nil =>
    intro st0 st h h0
    simp only [scanAll, Option.some.injEq] at h
    subst h
    simp [h0]
  | cons c ds ih =>
    intro st0 st h h0
    obtain ⟨st1, h1, h2⟩ := scanAll_cons h
    cases hd : isDigitChar c
    · rcases scanStep_nondigit h1 hd with ⟨-, h3, -⟩ | ⟨e, -, rfl⟩
      · rw [h0] at h3; cases h3
      · subst e
        have := ih _ st (by exact h2) (by exact h0)
        simpa [digitsOf, hd] using this
    · obtain ⟨-, -, -⟩ := scanStep_digit_basic h1 hd
      have hne := isDigitChar_ne hd
      refine ⟨Or.inr ⟨c, ds.filter (· != '.'), ?_, hd⟩, fun _ => ?_⟩
      · simp [hne.2.2.2.1]
      · simp [digitsOf, hd]

/-- After a point, no second point is accepted and every digit counts toward the fraction. -/
theorem scanAll_point (ds : List Char) : ∀ (st0 st : Scan), scanAll st0 ds = some st →
    st0.point = true → '.' ∉ ds ∧ st.fraction = st0.fraction + (digitsOf ds).length := by
  induction ds with
  | nil =>
    intro st0 st h _
    simp only [scanAll, Option.some.injEq] at h
    subst h
    simp [digitsOf]
  | cons c ds ih =>
    intro st0 st h hp
    obtain ⟨st1, h1, h2⟩ := scanAll_cons h
    cases hd : isDigitChar c
    · rcases scanStep_nondigit h1 hd with ⟨e, -, rfl⟩ | ⟨-, h3, -⟩
      · obtain ⟨ih1, ih2⟩ := ih _ st h2 hp
        refine ⟨?_, by simpa [digitsOf, hd] using ih2⟩
        simp only [List.mem_cons, not_or]
        exact ⟨by simp [e], ih1⟩
      · rw [hp] at h3; cases h3
    · obtain ⟨h3, -, h5⟩ := scanStep_digit_basic h1 hd
      obtain ⟨ih1, ih2⟩ := ih st1 st h2 (by rw [h3]; exact hp)
      refine ⟨?_, ?_⟩
      · simp only [List.mem_cons, not_or]
        exact ⟨fun e => (isDigitChar_ne hd).2.2.2.1 e.symm, ih1⟩
      · rw [ih2, h5, hp]
        simp [digitsOf, hd]
        omega

/-- Before a point: either no point comes, or the text splits at the first point and the digits
after it make the fraction. -/
theorem scanAll_nopoint (ds : List Char) : ∀ (st0 st : Scan), scanAll st0 ds = some st →
    st0.point = false →
    ('.' ∉ ds ∧ st.fraction = st0.fraction) ∨
      ∃ lead trail, ds = lead ++ '.' :: trail ∧ '.' ∉ lead ∧ '.' ∉ trail ∧
        st.fraction = st0.fraction + (digitsOf trail).length := by
  induction ds with
  | nil =>
    intro st0 st h _
    simp only [scanAll, Option.some.injEq] at h
    subst h
    simp
  | cons c ds ih =>
    intro st0 st h hp
    obtain ⟨st1, h1, h2⟩ := scanAll_cons h
    cases hd : isDigitChar c
    · rcases scanStep_nondigit h1 hd with ⟨e, -, rfl⟩ | ⟨e, -, rfl⟩
      · rcases ih _ st h2 hp with ⟨a, b⟩ | ⟨lead, trail, e1, e2, e3, e4⟩
        · exact Or.inl ⟨by simp [e, a], b⟩
        · exact Or.inr ⟨c :: lead, trail, by simp [e1], by simp [e, e2], e3, e4⟩
      · obtain ⟨a, b⟩ := scanAll_point ds _ st h2 rfl
        exact Or.inr ⟨[], ds, by simp [e], by simp, a, by simpa using b⟩
    · obtain ⟨h3, -, h5⟩ := scanStep_digit_basic h1 hd
      rcases ih st1 st h2 (by rw [h3]; exact hp) with ⟨a, b⟩ | ⟨lead, trail, e1, e2, e3, e4⟩
      · refine Or.inl ⟨?_, by rw [b, h5, hp]; simp⟩
        simp only [List.mem_cons, not_or]
        exact ⟨fun e => (isDigitChar_ne hd).2.2.2.1 e.symm, a⟩
      · refine Or.inr ⟨c :: lead, trail, by simp [e1], ?_, e3, by rw [e4, h5, hp]; simp⟩
        simp only [List.mem_cons, not_or]
        exact ⟨fun e => (isDigitChar_ne hd).2.2.2.1 e.symm, e2⟩

/-- Cutting at the first point of text that has one. -/
theorem splitPoint_append (xs ys : List Char) (h : '.' ∉ xs) :
    splitPoint (xs ++ '.' :: ys) = some (xs, ys) := by
  induction xs with
  | nil => simp [splitPoint]
  | cons c cs ih =>
    have hc : c ≠ '.' := fun e => h (by simp [e])
    simp [splitPoint, hc, ih (fun e => h (by simp [e]))]

/-- The digits do not depend on the points. -/
theorem digitsOf_filter (ds : List Char) : digitsOf (ds.filter (· != '.')) = digitsOf ds := by
  induction ds with
  | nil => rfl
  | cons c ds ih =>
    by_cases hc : c = '.'
    · subst hc
      have hdot : isDigitChar '.' = false := by decide
      simpa [digitsOf, List.filter_cons, hdot] using ih
    · cases hd : isDigitChar c <;> simp [digitsOf, hc, hd] at ih ⊢ <;> exact ih

/-- Underscores and digits: the filter by the text of the fraction counts the digits. -/
theorem filter_ne_underscore (trail : List Char) (h : ∀ x ∈ trail, isDigitChar x = true ∨ x = '_') :
    trail.filter (· ≠ '_') = trail.filter isDigitChar := by
  apply List.filter_congr
  intro x hx
  rcases h x hx with hd | rfl
  · simp [hd, (isDigitChar_ne hd).2.2.1]
  · simp [isDigitChar]

/-- `sg` has no point. -/
theorem sg_no_point {sg : List Char} (hsg : sg = [] ∨ sg = ['-'] ∨ sg = ['+']) : '.' ∉ sg := by
  rcases hsg with rfl | rfl | rfl <;> simp

/-- A base the scan accepts is read by `BigDecimal::from_str` as its digits with the scale of the
scan. -/
theorem parseBase_scan (sg ds : List Char) (st : Scan) (e : Int) (scale : I64)
    (hsg : sg = [] ∨ sg = ['-'] ∨ sg = ['+']) (hscan : scanAll {} ds = some st)
    (hd : st.digits = true) (hscale : Bounded.ofInt? 64 ((st.fraction : Int) - e) = some scale) :
    parseBase (sg ++ ds) e = some ⟨sgnOf sg * (digitsValue (digitsOf ds) : Int), scale⟩ := by
  have hchars := scanAll_chars ds {} st hscan
  obtain ⟨hfirst, hdig⟩ := scanAll_first ds {} st hscan rfl
  have hne := hdig hd
  obtain ⟨c, cs, hds', hc⟩ : ∃ c cs, ds.filter (· != '.') = c :: cs ∧ isDigitChar c = true := by
    rcases hfirst with h | h
    · exfalso
      apply hne
      have : ∀ x ∈ ds, x = '.' := by
        intro x hx
        have := List.filter_eq_nil_iff.1 h x hx
        simpa using this
      apply List.filter_eq_nil_iff.2
      intro x hx
      rw [this x hx]
      decide
    · exact h
  have hch : ∀ x ∈ c :: cs, isDigitChar x = true ∨ x = '_' := by
    intro x hx
    rw [← hds'] at hx
    obtain ⟨hx1, hx2⟩ := List.mem_filter.1 hx
    have : x ≠ '.' := by simpa using hx2
    rcases hchars x hx1 with h | h | h
    · exact Or.inl h
    · exact Or.inr h
    · exact absurd h this
  have hbig := parseBigInt?_signed sg c cs hsg hc hch
  have hval : digitsOf (c :: cs) = digitsOf ds := hds' ▸ digitsOf_filter ds
  have hval' : (c :: cs).filter isDigitChar = digitsOf ds := hval
  rw [hval'] at hbig
  rcases scanAll_nopoint ds {} st hscan rfl with ⟨hnp, hf⟩ | ⟨lead, trail, e1, e2, e3, e4⟩
  · have hds : ds = c :: cs := by
      rw [← hds']
      exact (List.filter_eq_self.2 (by intro x hx; simp; rintro rfl; exact hnp hx)).symm
    rw [hds] at hbig ⊢
    have hsp : splitPoint (sg ++ c :: cs) = none := by
      apply splitPoint_none
      simp only [List.mem_append, not_or]
      exact ⟨sg_no_point hsg, hds ▸ hnp⟩
    have hf0 : st.fraction = 0 := hf
    rw [hf0] at hscale
    have hscale0 : Bounded.ofInt? 64 (-e) = some scale := by simpa using hscale
    simp [parseBase, hsp, hscale0, hbig]
  · have hsp : splitPoint (sg ++ ds) = some (sg ++ lead, trail) := by
      rw [e1, ← List.append_assoc]
      apply splitPoint_append
      simp only [List.mem_append, not_or]
      exact ⟨sg_no_point hsg, e2⟩
    have hfil : ds.filter (· != '.') = lead ++ trail := by
      rw [e1, List.filter_append, List.filter_cons]
      have h1 : lead.filter (· != '.') = lead := List.filter_eq_self.2 (by
        intro x hx; simp; rintro rfl; exact e2 hx)
      have h2 : trail.filter (· != '.') = trail := List.filter_eq_self.2 (by
        intro x hx; simp; rintro rfl; exact e3 hx)
      simp [h1, h2]
    rw [hfil] at hds'
    have htr : ∀ x ∈ trail, isDigitChar x = true ∨ x = '_' := by
      intro x hx
      exact hch x (by rw [← hds']; simp [hx])
    have hoff : (trail.filter (· ≠ '_')).length = st.fraction := by
      rw [filter_ne_underscore trail htr, e4]
      simp [digitsOf]
    have hnil : sg ++ ds ≠ [] := by simp [e1]
    by_cases ht : trail = []
    · subst ht
      have hf0 : st.fraction = 0 := by simpa using hoff.symm
      have hl : lead = c :: cs := by simpa using hds'
      rw [hf0] at hscale
      have hscale0 : Bounded.ofInt? 64 (-e) = some scale := by simpa using hscale
      rw [hl] at hsp
      simp [parseBase, hnil, hsp, hscale0, hbig]
    · rw [← hoff] at hscale
      have hl : sg ++ lead ++ trail = sg ++ c :: cs := by rw [List.append_assoc, hds']
      have hscale' : Bounded.ofInt? 64
          (↑(List.filter (fun x => !decide (x = '_')) trail).length - e) = some scale := by
        simpa using hscale
      simp [parseBase, hnil, hsp, ht, hl, hscale', hbig]

/-- A base that is a point, a sign and digits the scan accepts from `pointStart` is read by
`BigDecimal::from_str` as its digits with the scale of the scan. -/
theorem parseBase_scan_point (sg ds : List Char) (st : Scan) (e : Int) (scale : I64)
    (hsg : sg = ['-'] ∨ sg = ['+']) (hscan : scanAll pointStart ds = some st)
    (hd : st.digits = true) (hscale : Bounded.ofInt? 64 ((st.fraction : Int) - e) = some scale) :
    parseBase ('.' :: (sg ++ ds)) e = some ⟨sgnOf sg * (digitsValue (digitsOf ds) : Int), scale⟩ := by
  have hchars := scanAll_chars ds pointStart st hscan
  obtain ⟨hnodot, hfrac⟩ := scanAll_point ds pointStart st hscan rfl
  obtain ⟨hfirst, hdig⟩ := scanAll_first ds pointStart st hscan rfl
  have hne := hdig hd
  have hfil : ds.filter (· != '.') = ds :=
    List.filter_eq_self.2 (by intro x hx; simp; rintro rfl; exact hnodot hx)
  rw [hfil] at hfirst
  obtain ⟨c, cs, hds, hc⟩ : ∃ c cs, ds = c :: cs ∧ isDigitChar c = true := by
    rcases hfirst with h | h
    · exfalso; apply hne; rw [h]; rfl
    · exact h
  subst hds
  have hch : ∀ x ∈ c :: cs, isDigitChar x = true ∨ x = '_' := by
    intro x hx
    rcases hchars x hx with h | h | h
    · exact Or.inl h
    · exact Or.inr h
    · exact absurd (h ▸ hx) hnodot
  have hsg' : sg = [] ∨ sg = ['-'] ∨ sg = ['+'] := by
    rcases hsg with h | h <;> simp [h]
  have hbig := parseBigInt?_signed sg c cs hsg' hc hch
  have hval : (c :: cs).filter isDigitChar = digitsOf (c :: cs) := rfl
  rw [hval] at hbig
  have hfrac' : st.fraction = 1 + (digitsOf (c :: cs)).length := hfrac
  have hoff : ((sg ++ c :: cs).filter (· ≠ '_')).length = st.fraction := by
    rw [List.filter_append, filter_ne_underscore _ hch, hval, hfrac', List.length_append]
    rcases hsg with rfl | rfl <;> simp
  have hnil : sg ++ c :: cs ≠ [] := by simp
  have hsp : splitPoint ('.' :: (sg ++ c :: cs)) = some ([], sg ++ c :: cs) := by
    simp [splitPoint]
  rw [← hoff] at hscale
  simp [-List.filter_append] at hscale
  simp [parseBase, hsp, hscale, hbig, -List.filter_append]

/-- Induction on a list from its end. -/
theorem list_snoc_induction {P : List Char → Prop} (nil : P [])
    (snoc : ∀ L c, P L → P (L ++ [c])) : ∀ L, P L := by
  intro L
  induction h : L.length generalizing L with
  | zero => rw [List.length_eq_zero_iff.1 h]; exact nil
  | succ n ih =>
    rcases List.eq_nil_or_concat L with rfl | ⟨L', b, rfl⟩
    · simp at h
    · simp only [List.concat_eq_append, List.length_append, List.length_singleton] at h ⊢
      exact snoc L' b (ih L' (by omega))

/-- The used length of a digit list: the zeros after it are exactly the trailing zeros. -/
theorem usedOf_spec (L : List Char) :
    usedOf L ≤ L.length ∧ (∀ c ∈ L.drop (usedOf L), c = '0') ∧
      ∀ n, (∀ c ∈ L.drop n, c = '0') → usedOf L ≤ n := by
  induction L using list_snoc_induction with
  | nil => simp [usedOf]
  | snoc L c ih =>
    obtain ⟨h1, h2, h3⟩ := ih
    rw [usedOf_snoc]
    by_cases hc : c = '0'
    · subst hc
      simp only [↓reduceIte, List.length_append, List.length_singleton]
      refine ⟨by omega, ?_, ?_⟩
      · rw [List.drop_append_of_le_length h1]
        intro x hx
        rcases List.mem_append.1 hx with hx | hx
        · exact h2 x hx
        · simpa using hx
      · intro n hn
        by_cases hnl : n ≤ L.length
        · apply h3
          intro x hx
          apply hn
          rw [List.drop_append_of_le_length hnl]
          simp [hx]
        · omega
    · simp only [hc, ↓reduceIte, List.length_append, List.length_singleton]
      refine ⟨Nat.le_refl _, by simp, ?_⟩
      intro n hn
      by_cases hnl : n ≤ L.length
      · exfalso
        apply hc
        apply hn
        rw [List.drop_append_of_le_length hnl]
        simp
      · omega

/-! ## Digit counts -/

/-- The number of decimal digits of a natural number, `1` for zero. -/
def numDigits (n : Nat) : Nat := if n < 10 then 1 else numDigits (n / 10) + 1
termination_by n
decreasing_by omega

/-- The fuel of `digitCountAux` is never exhausted for a value the fuel exceeds. -/
theorem digitCountAux_eq (f n : Nat) (h : n ≤ f) : digitCountAux f n = numDigits n := by
  induction f generalizing n with
  | zero =>
    have : n = 0 := by omega
    subst this
    simp [digitCountAux, numDigits]
  | succ f ih =>
    rw [digitCountAux, numDigits]
    by_cases hn : n < 10
    · simp [hn]
    · simp only [hn, ↓reduceIte]
      rw [ih (n / 10) (by omega)]

/-- `digitCount` counts the digits of the magnitude. -/
theorem digitCount_eq (m : Int) : digitCount m = numDigits m.natAbs :=
  digitCountAux_eq _ _ (Nat.le_refl _)

/-- A number of `d + 1` digits lies in `[10^d, 10^(d+1))`. -/
theorem numDigits_of_bounds (d : Nat) : ∀ n, 10 ^ d ≤ n → n < 10 ^ (d + 1) → numDigits n = d + 1 := by
  induction d with
  | zero =>
    intro n h1 h2
    rw [numDigits]
    simp at h1 h2
    simp [h2]
  | succ d ih =>
    intro n h1 h2
    rw [numDigits]
    have : ¬ n < 10 := by
      have : 10 ≤ 10 ^ (d + 1) := by
        calc 10 = 10 ^ 1 := rfl
          _ ≤ 10 ^ (d + 1) := Nat.pow_le_pow_right (by omega) (by omega)
      omega
    simp only [this, ↓reduceIte]
    have e1 : 10 ^ d ≤ n / 10 := by
      rw [Nat.le_div_iff_mul_le (by omega)]
      rw [Nat.pow_succ] at h1
      omega
    have e2 : n / 10 < 10 ^ (d + 1) := by
      rw [Nat.div_lt_iff_lt_mul (by omega)]
      rw [Nat.pow_succ] at h2
      omega
    rw [ih _ e1 e2]

/-- Multiplying by ten adds one digit. -/
theorem numDigits_mul_ten (n : Nat) (h : 0 < n) : numDigits (n * 10) = numDigits n + 1 := by
  rw [numDigits]
  have : ¬ n * 10 < 10 := by omega
  simp only [this, ↓reduceIte]
  rw [Nat.mul_div_cancel _ (by omega)]

/-- Multiplying by a power of ten adds its exponent to the digits. -/
theorem numDigits_mul_pow (n : Nat) (h : 0 < n) (c : Nat) :
    numDigits (n * 10 ^ c) = numDigits n + c := by
  induction c with
  | zero => simp
  | succ c ih =>
    rw [Nat.pow_succ, ← Nat.mul_assoc, numDigits_mul_ten _ (Nat.mul_pos h (Nat.pow_pos (by omega : 0 < 10)))]
    omega

/-- Removing leading zeros keeps the value. -/
theorem digitsValue_dropWhile (l : List Char) :
    digitsValue (l.dropWhile (· == '0')) = digitsValue l := by
  induction l with
  | nil => rfl
  | cons c cs ih =>
    by_cases hc : c = '0'
    · subst hc
      rw [digitsValue_cons]
      simp only [List.dropWhile_cons, beq_self_eq_true, ↓reduceIte, ih]
      simp
    · simp [hc]

/-- A character of the list after the leading zeros was in the list. -/
theorem mem_dropWhile {l : List Char} {x : Char} (h : x ∈ l.dropWhile (· == '0')) : x ∈ l := by
  induction l with
  | nil => simp at h
  | cons c cs ih =>
    by_cases hc : c = '0'
    · subst hc
      simp only [List.dropWhile_cons, beq_self_eq_true, ↓reduceIte] at h
      exact List.mem_cons_of_mem _ (ih h)
    · simpa [hc] using h

/-! ## Trailing zeros -/

/-- What `stripAux` returns: the integer with trailing zeros moved to the exponent. -/
theorem stripAux_spec (f : Nat) : ∀ (m e : Int), m.natAbs ≤ f → m ≠ 0 →
    ∃ z : Nat, m = (stripAux f m e).1 * 10 ^ z ∧ (stripAux f m e).2 = e + z ∧
      Int.tmod (stripAux f m e).1 10 ≠ 0 := by
  induction f with
  | zero => intro m e h hm; omega
  | succ f ih =>
    intro m e h hm
    by_cases hc : m ≠ 0 ∧ Int.tmod m 10 = 0
    · have step : stripAux (f + 1) m e = stripAux f (Int.tdiv m 10) (e + 1) := by
        rw [stripAux]
        simp [hc.1, hc.2]
      rw [step]
      have hd := Int.mul_tdiv_add_tmod m 10
      rw [hc.2] at hd
      have hm' : Int.tdiv m 10 ≠ 0 := by intro h0; rw [h0] at hd; omega
      have habs : (Int.tdiv m 10).natAbs ≤ f := by
        have e1 := Int.natAbs_tdiv m 10
        have e2 : (10 : Int).natAbs = 10 := rfl
        rw [e2] at e1
        change _ = m.natAbs / 10 at e1
        omega
      obtain ⟨z, h1, h2, h3⟩ := ih (Int.tdiv m 10) (e + 1) habs hm'
      refine ⟨z + 1, ?_, by omega, h3⟩
      rw [Int.pow_succ, ← Int.mul_assoc, ← h1]
      omega
    · have step : stripAux (f + 1) m e = (m, e) := by
        rw [stripAux]
        simp [hc]
      rw [step]
      refine ⟨0, by simp, by simp, ?_⟩
      intro h0
      exact hc ⟨hm, h0⟩

/-- Stripping the trailing zeros of a nonzero integer. -/
theorem normalizeDec_spec (m s : Int) (hm : m ≠ 0) :
    ∃ z : Nat, m = (normalizeDec m s).1 * 10 ^ z ∧ (normalizeDec m s).2 = s - z ∧
      Int.tmod (normalizeDec m s).1 10 ≠ 0 := by
  unfold normalizeDec stripZeros
  simp only [hm, ↓reduceIte]
  obtain ⟨z, h1, h2, h3⟩ := stripAux_spec m.natAbs m (-s) (Nat.le_refl _) hm
  exact ⟨z, h1, by omega, h3⟩

/-- A power of ten is positive. -/
theorem pow_ten_pos (z : Nat) : (0 : Int) < 10 ^ z := Int.pow_pos (by omega)

/-- A power of ten is nonzero. -/
theorem pow_ten_ne (z : Nat) : (10 : Int) ^ z ≠ 0 := Int.ne_of_gt (pow_ten_pos z)

/-- The factorisation into an integer not divisible by ten and a power of ten is unique. -/
theorem factor_unique {m1 m2 : Int} {z1 z2 : Nat} (h : m1 * 10 ^ z1 = m2 * 10 ^ z2)
    (h1 : Int.tmod m1 10 ≠ 0) (h2 : Int.tmod m2 10 ≠ 0) : z1 = z2 ∧ m1 = m2 := by
  have key : ∀ {a b : Int} {x y : Nat}, a * 10 ^ x = b * 10 ^ y → Int.tmod a 10 ≠ 0 → x < y → False := by
    intro a b x y hab ha hxy
    have hy : (10 : Int) ^ y = 10 ^ x * 10 ^ (y - x) := by
      rw [← Int.pow_add]; congr 1; omega
    have : a = b * 10 ^ (y - x) := by
      apply Int.eq_of_mul_eq_mul_right (pow_ten_ne x)
      rw [hab, hy]
      grind
    apply ha
    apply Int.tmod_eq_zero_of_dvd
    rw [this]
    have : (10 : Int) ∣ 10 ^ (y - x) := by
      have : y - x = (y - x - 1) + 1 := by omega
      rw [this, Int.pow_succ]
      exact Int.dvd_mul_left _ _
    exact Int.dvd_trans this (Int.dvd_mul_left _ _)
  rcases Nat.lt_trichotomy z1 z2 with hlt | heq | hgt
  · exact (key h h1 hlt).elim
  · subst heq
    exact ⟨rfl, Int.eq_of_mul_eq_mul_right (pow_ten_ne _) h⟩
  · exact (key h.symm h2 hgt).elim

/-- Scaling by a power of ten and the exponent together do not change the normal form. -/
theorem normalizeDec_mul_pow (m s : Int) (hm : m ≠ 0) (c : Nat) :
    normalizeDec (m * 10 ^ c) s = normalizeDec m (s - c) := by
  have hmc : m * 10 ^ c ≠ 0 := Int.mul_ne_zero hm (pow_ten_ne c)
  obtain ⟨z1, h1, h2, h3⟩ := normalizeDec_spec (m * 10 ^ c) s hmc
  obtain ⟨z2, h4, h5, h6⟩ := normalizeDec_spec m (s - c) hm
  have : (normalizeDec (m * 10 ^ c) s).1 * 10 ^ z1 = (normalizeDec m (s - c)).1 * 10 ^ (z2 + c) := by
    rw [← h1, Int.pow_add, ← Int.mul_assoc, ← h4]
  obtain ⟨hz, hm'⟩ := factor_unique this h3 h6
  exact Prod.ext hm' (by omega)

/-- An integer not divisible by ten is its own normal form. -/
theorem normalizeDec_of_tmod (m s : Int) (hm : m ≠ 0) (h : Int.tmod m 10 ≠ 0) :
    normalizeDec m s = (m, s) := by
  obtain ⟨z, h1, h2, h3⟩ := normalizeDec_spec m s hm
  have : (normalizeDec m s).1 * 10 ^ z = m * 10 ^ 0 := by rw [← h1]; simp
  obtain ⟨hz, hm'⟩ := factor_unique this h3 h
  exact Prod.ext hm' (by omega)

/-! ## Cutting a number at a scale -/

/-- Cutting commutes with the sign. -/
theorem withScale_neg (m s x : Int) : withScale (-m) s x = -withScale m s x := by
  unfold withScale
  by_cases hm : m = 0
  · simp [hm]
  · have : -m ≠ 0 := by omega
    simp only [hm, this, ↓reduceIte, Int.neg_tdiv, Int.neg_mul]
    split <;> simp

/-- Moving a power of ten between the integer and the scale does not change the cut. -/
theorem withScale_mul_pow (m s x : Int) (c : Nat) :
    withScale (m * 10 ^ c) s x = withScale m (s - c) x := by
  unfold withScale
  by_cases hm : m = 0
  · simp [hm]
  have hmc : m * 10 ^ c ≠ 0 := Int.mul_ne_zero hm (pow_ten_ne c)
  simp only [hm, hmc, ↓reduceIte]
  by_cases h1 : s < x
  · have h2 : s - c < x := by omega
    simp only [h1, h2, ↓reduceIte]
    have : (x - (s - c)).toNat = (x - s).toNat + c := by omega
    rw [this, Int.pow_add]
    grind
  · by_cases h2 : s - c < x
    · simp only [h1, h2, ↓reduceIte]
      have e1 : (s - x).toNat + (x - (s - c)).toNat = c := by omega
      have e2 : m * 10 ^ c = (m * 10 ^ (x - (s - c)).toNat) * 10 ^ (s - x).toNat := by
        rw [Int.mul_assoc, ← Int.pow_add, Nat.add_comm, e1]
      rw [e2, Int.mul_tdiv_cancel _ (pow_ten_ne _)]
    · simp only [h1, h2, ↓reduceIte]
      have e1 : (s - x).toNat = c + (s - c - x).toNat := by omega
      rw [e1, Int.pow_add]
      rw [Int.mul_comm m]
      exact Int.mul_tdiv_mul_of_pos _ _ (pow_ten_pos c)

/-- A natural number with a sign. -/
def sgnInt (neg : Bool) (N : Nat) : Int := if neg then -(N : Int) else (N : Int)

/-- Cutting a natural number at a coarser scale divides it by a power of ten. -/
theorem withScale_nat (N : Nat) (hN : 0 < N) (s x : Int) (hx : x < s) :
    withScale (N : Int) s x = ((N / 10 ^ (s - x).toNat : Nat) : Int) := by
  unfold withScale
  have : (N : Int) ≠ 0 := by omega
  have h : ¬ s < x := by omega
  simp only [this, h, ↓reduceIte]
  rw [Int.natCast_tdiv_eq_ediv]
  push_cast
  rfl

/-- Two numbers that agree up to a digit-and-a-sticky-tail agree after a cut that drops it. The
first is `P * 10^r + T` with `0 < T < 10^r` (units of `10^(-sa)`), the second `10 * P + 1` (units
of `10^(-sb)`), the same number up to the tail: `sa = sb + (r - 1)`. -/
theorem withScale_sticky (neg : Bool) (P T r : Nat) (hP : 0 < P) (hT : T < 10 ^ r) (hr : 1 ≤ r)
    (sa sb x : Int) (hs : sa = sb + (r - 1)) (hx : x < sb) :
    withScale (sgnInt neg (P * 10 ^ r + T)) sa x = withScale (sgnInt neg (10 * P + 1)) sb x := by
  have key : withScale ((P * 10 ^ r + T : Nat) : Int) sa x
      = withScale ((10 * P + 1 : Nat) : Int) sb x := by
    have h1 : 0 < P * 10 ^ r + T := Nat.add_pos_left (Nat.mul_pos hP (Nat.pow_pos (by omega))) _
    rw [withScale_nat _ h1 sa x (by omega), withScale_nat _ (by omega) sb x hx]
    congr 1
    have e1 : (sa - x).toNat = (sb - x - 1).toNat + r := by omega
    have e2 : (sb - x).toNat = (sb - x - 1).toNat + 1 := by omega
    rw [e1, e2]
    generalize (sb - x - 1).toNat = q
    have d1 : (P * 10 ^ r + T) / 10 ^ r = P := by
      apply Nat.div_eq_of_lt_le
      · omega
      · rw [Nat.add_mul]; omega
    have d2 : (10 * P + 1) / 10 = P := by omega
    rw [Nat.pow_add, Nat.mul_comm (10 ^ q) (10 ^ r), ← Nat.div_div_eq_div_mul, d1,
      Nat.pow_add, Nat.mul_comm (10 ^ q) 10, ← Nat.div_div_eq_div_mul, d2]
  cases neg
  · simpa [sgnInt] using key
  · simp only [sgnInt, ↓reduceIte]
    rw [withScale_neg, withScale_neg, key]

/-- The magnitude of the truncating quotient. -/
theorem natAbs_tdiv_pow (m : Int) (e : Nat) : (m.tdiv (10 ^ e)).natAbs = m.natAbs / 10 ^ e := by
  rw [Int.natAbs_tdiv]
  have : ((10 : Int) ^ e).natAbs = 10 ^ e := by simp [Int.natAbs_pow]
  rw [this]
  rfl

/-- The truncating quotient by a positive divisor keeps the sign of the dividend. -/
theorem tdiv_sign (m D : Int) (hD : 0 < D) :
    (0 ≤ m → 0 ≤ m.tdiv D) ∧ (m ≤ 0 → m.tdiv D ≤ 0) := by
  refine ⟨fun h => Int.tdiv_nonneg h (by omega), fun h => ?_⟩
  have := Int.tdiv_nonneg (a := -m) (b := D) (by omega) (by omega)
  rw [Int.neg_tdiv] at this
  omega

/-- `TruncatesTo` is the cut `withScale`: the reference and the model agree on the unit count. -/
theorem truncatesTo_iff (m s k u : Int) : TruncatesTo m s k u ↔ u = withScale m s k := by
  unfold TruncatesTo withScale
  by_cases hm : m = 0
  · subst hm
    by_cases hsk : s ≤ k
    · simp [hsk]
    · have hD : 0 < (10 : Int) ^ (s - k).toNat := pow_ten_pos _
      simp only [hsk, ↓reduceIte, Int.natAbs_zero]
      constructor
      · rintro ⟨h1, -, -⟩
        have : u.natAbs * 10 ^ (s - k).toNat ≤ 0 := h1
        have : u.natAbs = 0 := by
          rcases Nat.eq_zero_or_pos u.natAbs with h | h
          · exact h
          · have := Nat.mul_pos h (Nat.pow_pos (by omega : 0 < 10) (n := (s - k).toNat))
            omega
        omega
      · rintro rfl
        refine ⟨by simp, ?_, Or.inl rfl⟩
        simp
        exact Nat.pow_pos (by omega)
  · by_cases hsk : s ≤ k
    · by_cases hs : s < k
      · simp [hsk, hs, hm]
      · have : s = k := by omega
        subst this
        simp [hm]
    · have hs : ¬ s < k := by omega
      simp only [hsk, hs, hm, ↓reduceIte]
      generalize hDn : (s - k).toNat = e
      have hD : 0 < (10 : Int) ^ e := pow_ten_pos e
      have hDn' : 0 < 10 ^ e := Nat.pow_pos (by omega)
      have hq := natAbs_tdiv_pow m e
      obtain ⟨hp, hn⟩ := tdiv_sign m ((10 : Int) ^ e) hD
      have hlow : (m.tdiv (10 ^ e)).natAbs * 10 ^ e ≤ m.natAbs := by
        rw [hq]; exact Nat.div_mul_le_self _ _
      have hhigh : m.natAbs < ((m.tdiv (10 ^ e)).natAbs + 1) * 10 ^ e := by
        rw [hq, Nat.add_mul, Nat.one_mul]
        have := Nat.div_add_mod' m.natAbs (10 ^ e)
        have := Nat.mod_lt m.natAbs hDn'
        omega
      constructor
      · rintro ⟨h1, h2, h3⟩
        have habs : u.natAbs = m.natAbs / 10 ^ e := (Nat.div_eq_of_lt_le h1 h2).symm
        rw [← hq] at habs
        rcases h3 with h | h
        · omega
        · by_cases hm0 : 0 < m
          · have := hp (by omega)
            omega
          · have := hn (by omega)
            omega
      · intro h
        subst h
        refine ⟨hlow, hhigh, ?_⟩
        by_cases hm0 : 0 < m
        · have := hp (by omega)
          omega
        · have := hn (by omega)
          omega

/-! ## What the fit reads of a number -/

/-- A number so far from zero that every layout refuses it: the digit position `digits - scale`
is above every width of the wire formats. -/
def Far (n : Dec) : Prop := n.int ≠ 0 ∧ 32807 < (digitCount n.int : Int) - n.scale.val

/-- A far number is out of range for a floating `DECIMAL`. -/
theorem fitFloating_far {n : Dec} (h : Far n) : fitFloating n = .error .outOfRange := by
  obtain ⟨h1, h2⟩ := h
  unfold fitFloating
  simp only [h1, ↓reduceIte]
  have : ¬ (-6143 ≤ (digitCount n.int : Int) - 1 - n.scale.val ∧
      (digitCount n.int : Int) - 1 - n.scale.val ≤ 6144 + (mantissaDigits : Int)) := by
    unfold mantissaDigits
    omega
  simp [this]

/-- A far number is out of range for every fixed `DECIMAL`. -/
theorem fitFixed_far {n : Dec} (h : Far n) (width : FixedWidth) (k : Bounded 16) :
    fitFixed n width k = .error .outOfRange := by
  obtain ⟨h1, h2⟩ := h
  have hk := k.lo_le
  unfold Bounded.lo at hk
  unfold fitFixed fixedDigits
  simp only [h1, ↓reduceIte]
  have : (digitCount n.int : Int) + k.val - n.scale.val > 39 := by omega
  simp [this]

/-- A fixed fit that binds a nonzero number as it is saw 1 to 39 units digits. -/
theorem fitFixed_asIs {n : Dec} {width : FixedWidth} {k : Bounded 16} (h0 : n.int ≠ 0)
    (h : fitFixed n width k = .ok .asIs) :
    0 < (digitCount n.int : Int) + k.val - n.scale.val ∧
      (digitCount n.int : Int) + k.val - n.scale.val ≤ 39 := by
  unfold fitFixed fixedDigits at h
  simp only [h0, ↓reduceIte] at h
  split at h
  · cases h
  · split at h
    · cases h
    · omega

/-- `fit_floating` reads a nonzero number only through its leading digit position and its normal
form. -/
theorem fitFloating_congr {a b : Dec} (ha : a.int ≠ 0) (hb : b.int ≠ 0)
    (hlead : (digitCount a.int : Int) - 1 - a.scale.val = (digitCount b.int : Int) - 1 - b.scale.val)
    (hnorm : normalizeDec a.int a.scale.val = normalizeDec b.int b.scale.val) :
    fitFloating a = fitFloating b := by
  unfold fitFloating
  simp only [ha, hb, ↓reduceIte, hlead, hnorm]

/-- `fit_fixed` reads a nonzero number through its digit count, its scale and the cut units. -/
theorem fitFixed_congr {a b : Dec} (ha : a.int ≠ 0) (hb : b.int ≠ 0)
    (hdig : (digitCount a.int : Int) - a.scale.val = (digitCount b.int : Int) - b.scale.val)
    (width : FixedWidth) (k : Bounded 16)
    (hunits : (0 < (digitCount a.int : Int) + k.val - a.scale.val ∧
        (digitCount a.int : Int) + k.val - a.scale.val ≤ 39) →
      withScale a.int a.scale.val k.val = withScale b.int b.scale.val k.val) :
    fitFixed a width k = fitFixed b width k := by
  have hd : (digitCount a.int : Int) + k.val - a.scale.val = (digitCount b.int : Int) + k.val - b.scale.val := by
    omega
  unfold fitFixed
  simp only [ha, hb, ↓reduceIte, hd]
  by_cases h1 : (digitCount b.int : Int) + k.val - b.scale.val > fixedDigits
  · simp [h1]
  · by_cases h2 : (digitCount b.int : Int) + k.val - b.scale.val ≤ 0
    · simp [h1, h2]
    · have := hunits (by unfold fixedDigits at h1; omega)
      simp only [h1, h2, ↓reduceIte, this]

/-- The digit count of a scaled integer. -/
theorem digitCount_mul_pow (m : Int) (hm : m ≠ 0) (c : Nat) :
    digitCount (m * 10 ^ c) = digitCount m + c := by
  rw [digitCount_eq, digitCount_eq, Int.natAbs_mul, Int.natAbs_pow]
  have : (10 : Int).natAbs = 10 := rfl
  rw [this]
  exact numDigits_mul_pow _ (by omega) c

/-- A number and the same number with its trailing zeros moved into the exponent are fit alike
by a floating layout. -/
theorem fitFloating_scaled {a b : Dec} (m : Int) (c : Nat) (hm : m ≠ 0) (ha : a.int = m * 10 ^ c)
    (hb : b.int = m) (hs : b.scale.val = a.scale.val - c) : fitFloating a = fitFloating b := by
  have hmc : m * 10 ^ c ≠ 0 := Int.mul_ne_zero hm (pow_ten_ne c)
  apply fitFloating_congr (by rw [ha]; exact hmc) (by rw [hb]; exact hm)
  · rw [ha, hb, digitCount_mul_pow m hm c, hs]
    push_cast
    omega
  · rw [ha, hb, hs, normalizeDec_mul_pow m _ hm c]

/-- The same for a fixed layout. -/
theorem fitFixed_scaled {a b : Dec} (m : Int) (c : Nat) (hm : m ≠ 0) (ha : a.int = m * 10 ^ c)
    (hb : b.int = m) (hs : b.scale.val = a.scale.val - c) (width : FixedWidth) (k : Bounded 16) :
    fitFixed a width k = fitFixed b width k := by
  have hmc : m * 10 ^ c ≠ 0 := Int.mul_ne_zero hm (pow_ten_ne c)
  apply fitFixed_congr (by rw [ha]; exact hmc) (by rw [hb]; exact hm)
  · rw [ha, hb, digitCount_mul_pow m hm c, hs]
    push_cast
    omega
  · intro _
    rw [ha, hb, hs, withScale_mul_pow]

/-! ## The floating fit of a long number -/

/-- The body of `fit_floating` after the number is normalised: `(m, s)` is the normal form. -/
def floatCore (m s : Int) : Except BindError Fit :=
  let excess := digitCount m - mantissaDigits
  let scale1 := shrinkScale m s (bitLen (withScale m s (s - excess))) (s - excess)
  let mantissa := withScale m s scale1
  let cut := scale1 < s
  if bitLen mantissa > intactBits then
    if ¬ cut then .error (if InWireExponent (-scale1) then .corrupted else .outOfRange)
    else shortenedFit m s (scale1 - 1)
  else if ¬ cut then (if InWireExponent (-scale1) then .ok .asIs else .error .outOfRange)
  else shortenedFit m s scale1

/-- `fitFloating` of a nonzero number is the range check and `floatCore` of its normal form. -/
theorem fitFloating_eq (n : Dec) (hn : n.int ≠ 0) :
    fitFloating n =
      if ¬ (-6143 ≤ (digitCount n.int : Int) - 1 - n.scale.val ∧
          (digitCount n.int : Int) - 1 - n.scale.val ≤ 6144 + (mantissaDigits : Int))
      then .error .outOfRange
      else floatCore (normalizeDec n.int n.scale.val).1 (normalizeDec n.int n.scale.val).2 := by
  unfold fitFloating floatCore
  simp only [hn, ↓reduceIte]

/-- The loop of the driver truncation only goes down. -/
theorem shrinkScale_le (m s : Int) (f : Nat) : ∀ x, shrinkScale m s f x ≤ x := by
  induction f with
  | zero => intro x; exact Int.le_refl _
  | succ f ih =>
    intro x
    unfold shrinkScale
    split
    · have := ih (x - 1)
      omega
    · exact Int.le_refl _

/-- The loop reads the number only through cuts at scales not above its start. -/
theorem shrinkScale_congr {m1 s1 m2 s2 : Int} {S0 : Int}
    (hw : ∀ x, x ≤ S0 → withScale m1 s1 x = withScale m2 s2 x) (f : Nat) :
    ∀ x, x ≤ S0 → shrinkScale m1 s1 f x = shrinkScale m2 s2 f x := by
  induction f with
  | zero => intro x _; rfl
  | succ f ih =>
    intro x hx
    unfold shrinkScale
    rw [hw x hx]
    split
    · exact ih (x - 1) (by omega)
    · rfl

/-- A shortened fit reads the number only through one cut. -/
theorem shortenedFit_congr {m1 s1 m2 s2 x : Int}
    (hw : withScale m1 s1 x = withScale m2 s2 x) : shortenedFit m1 s1 x = shortenedFit m2 s2 x := by
  unfold shortenedFit
  rw [hw]

/-- A shortened fit is never `asIs`. -/
theorem shortenedFit_ne_asIs (m s x : Int) : shortenedFit m s x ≠ .ok .asIs := by
  unfold shortenedFit
  rcases normalizeDec (withScale m s x) x with ⟨m', s'⟩
  simp only
  split <;> simp

/-- Numbers with more than 35 digits are always cut: never `asIs`. -/
theorem floatCore_ne_asIs (m s : Int) (h : mantissaDigits < digitCount m) :
    floatCore m s ≠ .ok .asIs := by
  have hle := shrinkScale_le m s (bitLen (withScale m s (s - ↑(digitCount m - mantissaDigits))))
    (s - ↑(digitCount m - mantissaDigits))
  unfold floatCore
  simp only
  generalize shrinkScale m s _ _ = x at hle ⊢
  have hcut : x < s := by omega
  simp only [hcut, not_true_eq_false, ↓reduceIte]
  split
  · exact shortenedFit_ne_asIs _ _ _
  · exact shortenedFit_ne_asIs _ _ _

/-- Two normal forms with the same leading position, both above 35 digits, that cut alike at every
scale up to the first cut, are fit alike. -/
theorem floatCore_congr {m1 s1 m2 s2 : Int}
    (hd : (digitCount m1 : Int) - s1 = (digitCount m2 : Int) - s2)
    (h1 : mantissaDigits < digitCount m1) (h2 : mantissaDigits < digitCount m2)
    (hw : ∀ x, x ≤ s1 - ↑(digitCount m1 - mantissaDigits) → withScale m1 s1 x = withScale m2 s2 x) :
    floatCore m1 s1 = floatCore m2 s2 := by
  have hS : s1 - ↑(digitCount m1 - mantissaDigits) = s2 - ↑(digitCount m2 - mantissaDigits) := by
    omega
  have hws : withScale m1 s1 (s1 - ↑(digitCount m1 - mantissaDigits)) =
      withScale m2 s2 (s2 - ↑(digitCount m2 - mantissaDigits)) := by
    rw [← hS]; exact hw _ (Int.le_refl _)
  have hshr : shrinkScale m1 s1 (bitLen (withScale m1 s1 (s1 - ↑(digitCount m1 - mantissaDigits))))
        (s1 - ↑(digitCount m1 - mantissaDigits)) =
      shrinkScale m2 s2 (bitLen (withScale m2 s2 (s2 - ↑(digitCount m2 - mantissaDigits))))
        (s2 - ↑(digitCount m2 - mantissaDigits)) := by
    rw [← hws, ← hS]
    exact shrinkScale_congr hw _ _ (Int.le_refl _)
  have hle := shrinkScale_le m1 s1 (bitLen (withScale m1 s1 (s1 - ↑(digitCount m1 - mantissaDigits))))
    (s1 - ↑(digitCount m1 - mantissaDigits))
  unfold floatCore
  simp only
  rw [← hshr]
  generalize hx : shrinkScale m1 s1 _ _ = x at hle ⊢
  have hcut1 : x < s1 := by omega
  have hcut2 : x < s2 := by omega
  have hwx : ∀ y, y ≤ x → withScale m1 s1 y = withScale m2 s2 y := fun y hy => hw y (by omega)
  simp only [hcut1, hcut2, not_true_eq_false, ↓reduceIte, hwx x (Int.le_refl _)]
  rw [shortenedFit_congr (hwx x (Int.le_refl _)), shortenedFit_congr (hwx (x - 1) (by omega))]

/-! ## A long number against its short form -/

/-- `b` is the short form of `a` when `a` has more than 40 significant digits: the first 40
digits and a sticky digit `1` for the rest. The scales differ by the digits dropped. -/
def Sticky (a b : Dec) : Prop :=
  ∃ (neg : Bool) (P T r : Nat), 10 ^ 39 ≤ P ∧ P < 10 ^ 40 ∧ 0 < T ∧ T < 10 ^ r ∧ 1 ≤ r ∧
    a.int = sgnInt neg (P * 10 ^ r + T) ∧ b.int = sgnInt neg (10 * P + 1) ∧
    a.scale.val = b.scale.val + (r - 1)

/-- The magnitude of a signed natural number. -/
theorem natAbs_sgnInt (neg : Bool) (N : Nat) : (sgnInt neg N).natAbs = N := by
  cases neg <;> simp [sgnInt]

/-- A signed positive number is nonzero. -/
theorem sgnInt_ne_zero (neg : Bool) {N : Nat} (h : 0 < N) : sgnInt neg N ≠ 0 := by
  cases neg <;> simp [sgnInt] <;> omega

/-- The digits of the two forms. -/
theorem sticky_digits {a b : Dec} (h : Sticky a b) :
    ∃ r : Nat, 1 ≤ r ∧ digitCount a.int = 40 + r ∧ digitCount b.int = 41 ∧
      a.scale.val = b.scale.val + (r - 1) ∧ a.int ≠ 0 ∧ b.int ≠ 0 := by
  obtain ⟨neg, P, T, r, hP1, hP2, hT0, hT, hr, ha, hb, hs⟩ := h
  have hpow : 0 < 10 ^ r := Nat.pow_pos (by omega)
  have hA : 10 ^ (39 + r) ≤ P * 10 ^ r + T := by
    rw [Nat.pow_add]
    have := Nat.mul_le_mul_right (10 ^ r) hP1
    omega
  have hA' : P * 10 ^ r + T < 10 ^ (39 + r + 1) := by
    have e : 10 ^ (39 + r + 1) = 10 ^ 40 * 10 ^ r := by
      rw [← Nat.pow_add]; congr 1; omega
    rw [e]
    have := Nat.mul_le_mul_right (10 ^ r) (Nat.succ_le_of_lt hP2)
    rw [Nat.succ_mul] at this
    omega
  refine ⟨r, hr, ?_, ?_, hs, ?_, ?_⟩
  · rw [digitCount_eq, ha, natAbs_sgnInt, numDigits_of_bounds (39 + r) _ hA hA']
    omega
  · rw [digitCount_eq, hb, natAbs_sgnInt]
    have := numDigits_of_bounds 40 (10 * P + 1) (by omega) (by omega)
    omega
  · rw [ha]; exact sgnInt_ne_zero neg (by omega)
  · rw [hb]; exact sgnInt_ne_zero neg (by omega)

/-- The cuts of a long number and of its short form agree at every scale that drops the sticky
digit. -/
theorem sticky_withScale {a b : Dec} (h : Sticky a b) (x : Int) (hx : x < b.scale.val) :
    withScale a.int a.scale.val x = withScale b.int b.scale.val x := by
  obtain ⟨neg, P, T, r, hP1, hP2, hT0, hT, hr, ha, hb, hs⟩ := h
  rw [ha, hb]
  exact withScale_sticky neg P T r (by omega) hT hr _ _ x (by omega) hx

/-- A long number and its short form are fit alike by a fixed layout. -/
theorem fitFixed_sticky {a b : Dec} (h : Sticky a b) (width : FixedWidth) (k : Bounded 16) :
    fitFixed a width k = fitFixed b width k := by
  obtain ⟨r, hr, hda, hdb, hs, ha, hb⟩ := sticky_digits h
  apply fitFixed_congr ha hb (by rw [hda, hdb]; push_cast; omega)
  intro hk
  apply sticky_withScale h
  rw [hda] at hk
  push_cast at hk
  omega

/-- A number cut only to a fixed width reads the same units from a long number and its short form. -/
theorem truncatesTo_sticky {a b : Dec} (h : Sticky a b) {width : FixedWidth} {k : Bounded 16}
    (hfit : fitFixed a width k = .ok .asIs) (u : Int) :
    TruncatesTo a.int a.scale.val k.val u ↔ TruncatesTo b.int b.scale.val k.val u := by
  obtain ⟨r, hr, hda, hdb, hs, ha, hb⟩ := sticky_digits h
  obtain ⟨h1, h2⟩ := fitFixed_asIs ha hfit
  rw [hda] at h1 h2
  push_cast at h1 h2
  rw [truncatesTo_iff, truncatesTo_iff, sticky_withScale h k.val (by omega)]

/-- The short form of a long number has no trailing zero to strip. -/
theorem sticky_normalize_b {a b : Dec} (h : Sticky a b) :
    normalizeDec b.int b.scale.val = (b.int, b.scale.val) := by
  obtain ⟨r, -, -, -, -, -, hb⟩ := sticky_digits h
  obtain ⟨neg, P, T, r', -, -, -, -, -, -, hb', -⟩ := h
  apply normalizeDec_of_tmod _ _ hb
  intro h0
  have hd := Int.dvd_of_tmod_eq_zero h0
  rw [hb'] at hd
  cases neg <;> simp only [sgnInt, ↓reduceIte, Bool.false_eq_true] at hd <;> omega

/-- A long number is not divisible by `10^r` when its low `r` digits are a nonzero tail. -/
theorem sticky_not_dvd (neg : Bool) (P T r : Nat) (hT0 : 0 < T) (hT : T < 10 ^ r) (m : Int)
    (h : sgnInt neg (P * 10 ^ r + T) = m * 10 ^ r) : False := by
  have hdvd : ((10 : Int) ^ r) ∣ (T : Int) := by
    cases neg
    · simp only [sgnInt, Bool.false_eq_true, ↓reduceIte] at h
      exact ⟨m - P, by push_cast at h; grind⟩
    · simp only [sgnInt, ↓reduceIte] at h
      exact ⟨-m - P, by push_cast at h; grind⟩
  have := Int.le_of_dvd (by omega) hdvd
  have h2 : ((10 : Int) ^ r) = ((10 ^ r : Nat) : Int) := by push_cast; rfl
  omega

/-- A long number and its short form are fit alike by a floating layout, and the long number is
never bound as it is. -/
theorem fitFloating_sticky {a b : Dec} (h : Sticky a b) :
    fitFloating a = fitFloating b ∧ fitFloating a ≠ .ok .asIs := by
  obtain ⟨r, hr, hda, hdb, hs, ha, hb⟩ := sticky_digits h
  have hnb := sticky_normalize_b h
  obtain ⟨neg, P, T, r', hP1, hP2, hT0, hT, hr', ha', hb', hs'⟩ := h
  have hrr : r' = r := by omega
  subst hrr
  obtain ⟨z, hz1, hz2, hz3⟩ := normalizeDec_spec a.int a.scale.val ha
  have hfa := fitFloating_eq a ha
  have hfb := fitFloating_eq b hb
  rw [hnb] at hfb
  generalize hna : normalizeDec a.int a.scale.val = na at hz1 hz2 hz3 hfa
  have hna0 : na.1 ≠ 0 := by
    intro h0
    rw [h0] at hz1
    simp at hz1
    exact ha hz1
  have hzr : z + 1 ≤ r' := by
    by_cases hcon : z + 1 ≤ r'
    · exact hcon
    · exfalso
      exact sticky_not_dvd neg P T r' hT0 hT (na.1 * 10 ^ (z - r')) (by
        rw [← ha', hz1, Int.mul_assoc, ← Int.pow_add, show z - r' + r' = z by omega])
  have hdna : digitCount a.int = digitCount na.1 + z := by
    rw [hz1]
    exact digitCount_mul_pow na.1 hna0 z
  have hmd : mantissaDigits < digitCount na.1 := by
    unfold mantissaDigits
    omega
  have hcore : floatCore na.1 na.2 = floatCore b.int b.scale.val := by
    apply floatCore_congr
    · rw [hdb, hz2]; omega
    · exact hmd
    · rw [hdb]; unfold mantissaDigits; omega
    · intro x hx
      have hx' : x < b.scale.val := by
        rw [hdb] at *
        unfold mantissaDigits at hx
        omega
      have e1 : withScale na.1 na.2 x = withScale a.int a.scale.val x := by
        rw [hz2]
        conv => rhs; rw [hz1]
        rw [withScale_mul_pow]
      rw [e1]
      exact sticky_withScale ⟨neg, P, T, r', hP1, hP2, hT0, hT, hr', ha', hb', hs'⟩ x hx'
  have hlead : (digitCount a.int : Int) - 1 - a.scale.val = (digitCount b.int : Int) - 1 - b.scale.val := by
    rw [hda, hdb]; omega
  refine ⟨?_, ?_⟩
  · rw [hfa, hfb, hcore, hlead]
  · rw [hfa]
    split
    · simp
    · exact floatCore_ne_asIs _ _ hmd

/-! ## From the scan to the two numbers -/

/-- The sign `shortened` writes: a minus sign is kept, a plus sign is dropped. -/
def signOut (sg : List Char) : List Char := if sg = ['-'] then ['-'] else []

/-- The digits `shortened` writes before the `e`. -/
def keptOut (st : Scan) : List Char :=
  if st.used > keptDigits then st.kept.take st.used ++ ['1'] else st.kept.take st.used

/-- The number of digits `shortened` drops. -/
def cutOut (st : Scan) : Nat :=
  if st.used > keptDigits then st.significant - (st.kept.take st.used).length - 1
  else st.significant - (st.kept.take st.used).length

/-- A base that starts with a sign: the sign is read and the rest is scanned from the start. -/
theorem shortMatch_sign {s : Char} (hs : s = '-' ∨ s = '+') (rest : List Char) :
    shortMatch (s :: rest) = (signOut [s], {}, rest) := by
  rcases hs with rfl | rfl <;> rfl

/-- A base that starts with a point and a sign: the scan starts after the point. -/
theorem shortMatch_dot_sign {s : Char} (hs : s = '-' ∨ s = '+') (rest : List Char) :
    shortMatch ('.' :: s :: rest) = (signOut [s], pointStart, rest) := by
  rcases hs with rfl | rfl <;> rfl

/-- A base that starts with any other character is scanned as it is. -/
theorem shortMatch_other (base : List Char) (h1 : ∀ rest, base ≠ '-' :: rest)
    (h2 : ∀ rest, base ≠ '+' :: rest) (h3 : ∀ rest, base ≠ '.' :: '-' :: rest)
    (h4 : ∀ rest, base ≠ '.' :: '+' :: rest) : shortMatch base = ([], {}, base) := by
  unfold shortMatch
  split
  · exact absurd rfl (h3 _)
  · exact absurd rfl (h4 _)
  · exact absurd rfl (h1 _)
  · exact absurd rfl (h2 _)
  · rfl

/-- A base is a sign and the rest, with the scan state the rest starts from. -/
theorem base_split (base : List Char) :
    ∃ sg ds st0, (sg = [] ∨ sg = ['-'] ∨ sg = ['+']) ∧
      ((st0 = {} ∧ base = sg ++ ds) ∨ (st0 = pointStart ∧ sg ≠ [] ∧ base = '.' :: (sg ++ ds))) ∧
      shortMatch base = (signOut sg, st0, ds) := by
  by_cases h3 : ∃ rest, base = '.' :: '-' :: rest
  · obtain ⟨rest, rfl⟩ := h3
    exact ⟨['-'], rest, pointStart, Or.inr (Or.inl rfl), Or.inr ⟨rfl, by simp, rfl⟩, rfl⟩
  by_cases h4 : ∃ rest, base = '.' :: '+' :: rest
  · obtain ⟨rest, rfl⟩ := h4
    exact ⟨['+'], rest, pointStart, Or.inr (Or.inr rfl), Or.inr ⟨rfl, by simp, rfl⟩, rfl⟩
  by_cases h1 : ∃ rest, base = '-' :: rest
  · obtain ⟨rest, rfl⟩ := h1
    exact ⟨['-'], rest, {}, Or.inr (Or.inl rfl), Or.inl ⟨rfl, rfl⟩, rfl⟩
  by_cases h2 : ∃ rest, base = '+' :: rest
  · obtain ⟨rest, rfl⟩ := h2
    exact ⟨['+'], rest, {}, Or.inr (Or.inr rfl), Or.inl ⟨rfl, rfl⟩, rfl⟩
  refine ⟨[], base, {}, Or.inl rfl, Or.inl ⟨rfl, rfl⟩, ?_⟩
  exact shortMatch_other base (fun r h => h1 ⟨r, h⟩) (fun r h => h2 ⟨r, h⟩)
    (fun r h => h3 ⟨r, h⟩) (fun r h => h4 ⟨r, h⟩)

/-- What a successful `shortBase` says. -/
theorem shortBase_some {base : List Char} {e : Int} {s : List Char}
    (h : shortBase base e = some s) :
    ∃ (sg ds : List Char) (st0 st : Scan) (scale : I64), (sg = [] ∨ sg = ['-'] ∨ sg = ['+']) ∧
      ((st0 = {} ∧ base = sg ++ ds) ∨ (st0 = pointStart ∧ sg ≠ [] ∧ base = '.' :: (sg ++ ds))) ∧
      scanAll st0 ds = some st ∧
      Bounded.ofInt? 64 ((st.fraction : Int) - e) = some scale ∧ st.digits = true ∧
      ((st.used = 0 ∧ s = '0' :: 'e' :: (toString (-scale.val)).toList) ∨
        (st.used ≠ 0 ∧ s = signOut sg ++ keptOut st ++
          'e' :: (toString (min ((cutOut st : Int) - scale.val) (Bounded.hi 64))).toList)) := by
  obtain ⟨sg, ds, st0, hsg, hshape, hm⟩ := base_split base
  unfold shortBase at h
  rw [hm] at h
  simp only at h
  cases hscan : scanAll st0 ds with
  | none => simp [hscan] at h
  | some st =>
    simp only [hscan] at h
    cases hsc : Bounded.ofInt? 64 ((st.fraction : Int) - e) with
    | none => simp [hsc] at h
    | some scale =>
      simp only [hsc] at h
      by_cases hd : st.digits = true
      · simp only [hd, ↓reduceIte, not_true_eq_false] at h
        by_cases hu : st.used = 0
        · simp only [hu, ↓reduceIte, Option.some.injEq] at h
          exact ⟨sg, ds, st0, st, scale, hsg, hshape, hscan, hsc, hd, Or.inl ⟨hu, h.symm⟩⟩
        · simp only [hu, ↓reduceIte, Option.some.injEq] at h
          refine ⟨sg, ds, st0, st, scale, hsg, hshape, hscan, hsc, hd, Or.inr ⟨hu, ?_⟩⟩
          rw [← h]
          unfold keptOut cutOut
          by_cases hk : st.used > keptDigits <;> simp [hk]
      · simp [hd] at h

/-! ## The significant digits -/

/-- A nonzero digit has a positive value. -/
theorem digit_pos {c : Char} (hc : isDigitChar c = true) (h0 : c ≠ '0') : 1 ≤ c.toNat - 48 := by
  simp only [isDigitChar, Bool.and_eq_true, decide_eq_true_eq] at hc
  have h1 : (48 : Nat) ≤ c.toNat := hc.1
  have : c.toNat ≠ 48 := fun h => h0 (Char.toNat_inj.1 h)
  omega

/-- A digit list with a nonzero digit has a positive value. -/
theorem digitsValue_pos (L : List Char) (hL : ∀ c ∈ L, isDigitChar c = true)
    (h : ∃ c ∈ L, c ≠ '0') : 0 < digitsValue L := by
  induction L with
  | nil => obtain ⟨c, hc, -⟩ := h; simp at hc
  | cons c cs ih =>
    rw [digitsValue_cons]
    by_cases hc : c = '0'
    · subst hc
      have : ∃ x ∈ cs, x ≠ '0' := by
        obtain ⟨x, hx, hx0⟩ := h
        rcases List.mem_cons.1 hx with rfl | hx
        · exact absurd rfl hx0
        · exact ⟨x, hx, hx0⟩
      have := ih (fun x hx => hL x (by simp [hx])) this
      omega
    · have := digit_pos (hL c (by simp)) hc
      have h2 : 0 < 10 ^ cs.length := Nat.pow_pos (by omega)
      have := Nat.mul_pos (by omega : 0 < c.toNat - 48) h2
      omega

/-- The digit count of a digit list with a nonzero leading digit is its length. -/
theorem numDigits_digitsValue (c : Char) (rest : List Char) (hall : ∀ x ∈ c :: rest, isDigitChar x = true)
    (h0 : c ≠ '0') : numDigits (digitsValue (c :: rest)) = rest.length + 1 :=
  numDigits_of_bounds rest.length _ (pow_le_digitsValue c rest (hall c (by simp)) h0)
    (by simpa using digitsValue_lt (c :: rest) hall)

/-- The magnitude of a signed natural number written as a product. -/
theorem natAbs_sgnOf_mul (sg : List Char) (V : Nat) : (sgnOf sg * (V : Int)).natAbs = V := by
  unfold sgnOf
  split <;> simp

/-! ## The relation of a long number to its short form -/

/-- `b` is `a` with its trailing zeros moved into the exponent. -/
def Scaled (a b : Dec) : Prop :=
  ∃ (m : Int) (c : Nat), m ≠ 0 ∧ a.int = m * 10 ^ c ∧ b.int = m ∧ b.scale.val = a.scale.val - c

/-- How `shortened` may change a number: not at all (zero), by moving trailing zeros into the
exponent, by dropping digits that sit far beyond every range, or by cutting to 40 digits and a
sticky digit. -/
def Rel (a b : Dec) : Prop := a = b ∨ Scaled a b ∨ (Far a ∧ Far b) ∨ Sticky a b

/-- A relation that keeps every decision of the fit. -/
theorem rel_fit {a b : Dec} (h : Rel a b) :
    (∀ layout : Layout, fitOf layout b = fitOf layout a) ∧
      (fitFloating a = .ok .asIs → SameNumber b.int b.scale.val a.int a.scale.val) ∧
      (∀ (width : FixedWidth) (k : Bounded 16) (u : Int), fitFixed a width k = .ok .asIs →
        (TruncatesTo a.int a.scale.val k.val u ↔ TruncatesTo b.int b.scale.val k.val u)) := by
  rcases h with rfl | ⟨m, c, hm, ha, hb, hs⟩ | ⟨hfa, hfb⟩ | hst
  · refine ⟨fun _ => rfl, fun _ => ?_, fun _ _ _ _ => Iff.rfl⟩
    simp [SameNumber]
  · refine ⟨?_, fun _ => ?_, ?_⟩
    · intro layout
      cases layout with
      | floating => exact (fitFloating_scaled m c hm ha hb hs).symm
      | fixed width k => exact (fitFixed_scaled m c hm ha hb hs width k).symm
    · unfold SameNumber
      have : b.scale.val ≤ a.scale.val := by omega
      simp only [this, ↓reduceIte, hb, ha]
      congr 2
      omega
    · intro width k u _
      rw [truncatesTo_iff, truncatesTo_iff, ha, withScale_mul_pow, hb, hs]
  · refine ⟨?_, fun h => ?_, fun width k u h => ?_⟩
    · intro layout
      cases layout with
      | floating => simp only [fitOf]; rw [fitFloating_far hfa, fitFloating_far hfb]
      | fixed width k => simp only [fitOf]; rw [fitFixed_far hfa, fitFixed_far hfb]
    · rw [fitFloating_far hfa] at h; cases h
    · rw [fitFixed_far hfa] at h; cases h
  · obtain ⟨h1, h2⟩ := fitFloating_sticky hst
    refine ⟨?_, fun h => absurd h h2, fun width k u h => truncatesTo_sticky hst h u⟩
    intro layout
    cases layout with
    | floating => exact h1.symm
    | fixed width k => exact (fitFixed_sticky hst width k).symm

/-- The digit count of a signed digit list with a nonzero leading digit. -/
theorem digitCount_sgn (sg : List Char) (c : Char) (rest : List Char)
    (hall : ∀ x ∈ c :: rest, isDigitChar x = true) (h0 : c ≠ '0') :
    digitCount (sgnOf sg * (digitsValue (c :: rest) : Int)) = rest.length + 1 := by
  rw [digitCount_eq, natAbs_sgnOf_mul, numDigits_digitsValue c rest hall h0]

/-- A signed positive value is nonzero. -/
theorem sgn_mul_ne_zero (sg : List Char) {V : Nat} (h : 0 < V) : sgnOf sg * (V : Int) ≠ 0 := by
  unfold sgnOf
  split <;> simp <;> omega

/-- A digit list: its value is the head part times a power of ten plus the tail. -/
theorem digitsValue_take_drop (D : List Char) (n : Nat) :
    digitsValue D = digitsValue (D.take n) * 10 ^ (D.drop n).length + digitsValue (D.drop n) := by
  conv => lhs; rw [← List.take_append_drop n D]
  exact digitsValue_append _ _

/-- The digits of a prefix are digits. -/
theorem digits_take {D : List Char} (hD : ∀ x ∈ D, isDigitChar x = true) (n : Nat) :
    ∀ x ∈ D.take n, isDigitChar x = true := fun x hx => hD x (List.mem_of_mem_take hx)

/-- The digits of a suffix are digits. -/
theorem digits_drop {D : List Char} (hD : ∀ x ∈ D, isDigitChar x = true) (n : Nat) :
    ∀ x ∈ D.drop n, isDigitChar x = true := fun x hx => hD x (List.mem_of_mem_drop hx)

/-- A number cut to its used digits is the same number with the trailing zeros moved to the
exponent, or far out of range. -/
theorem rel_short (sg : List Char) (c0 : Char) (rest : List Char)
    (hD : ∀ x ∈ c0 :: rest, isDigitChar x = true) (hc0 : c0 ≠ '0') (u : Nat)
    (hu : u = usedOf (c0 :: rest)) (hu0 : 0 < u) (cut : Nat) (hcut : cut = (c0 :: rest).length - u)
    (scale scaleB : I64) (hsb : scaleB.val = -(min ((cut : Int) - scale.val) (Bounded.hi 64))) :
    Rel ⟨sgnOf sg * (digitsValue (c0 :: rest) : Int), scale⟩
      ⟨sgnOf sg * (digitsValue ((c0 :: rest).take u) : Int), scaleB⟩ := by
  obtain ⟨hu1, hu2, -⟩ := usedOf_spec (c0 :: rest)
  rw [← hu] at hu1 hu2
  have hzeros : digitsValue ((c0 :: rest).drop u) = 0 := digitsValue_zeros _ hu2
  have hdv := digitsValue_take_drop (c0 :: rest) u
  rw [hzeros, Nat.add_zero, List.length_drop] at hdv
  obtain ⟨n, rfl⟩ : ∃ n, u = n + 1 := ⟨u - 1, by omega⟩
  have hv : (c0 :: rest).take (n + 1) = c0 :: rest.take n := rfl
  rw [hv] at hdv ⊢
  have hlenn : n ≤ rest.length := by simp at hu1; omega
  have hallT : ∀ x ∈ c0 :: rest.take n, isDigitChar x = true := hv ▸ digits_take hD (n + 1)
  have hpos : 0 < digitsValue (c0 :: rest.take n) := digitsValue_pos _ hallT ⟨c0, by simp, hc0⟩
  have hlenT : (rest.take n).length = n := by simp; omega
  have hhi : (32807 : Int) < Bounded.hi 64 := by unfold Bounded.hi; omega
  by_cases hcl : (cut : Int) - scale.val ≤ Bounded.hi 64
  · right; left
    have hmin : min ((cut : Int) - scale.val) (Bounded.hi 64) = (cut : Int) - scale.val := by omega
    rw [hmin] at hsb
    refine ⟨sgnOf sg * (digitsValue (c0 :: rest.take n) : Int), cut, sgn_mul_ne_zero sg hpos, ?_, rfl, ?_⟩
    · rw [hdv, hcut]
      push_cast
      grind
    · simp only
      omega
  · right; right; left
    have hmin : min ((cut : Int) - scale.val) (Bounded.hi 64) = Bounded.hi 64 := by omega
    rw [hmin] at hsb
    have hposD : 0 < digitsValue (c0 :: rest) := digitsValue_pos _ hD ⟨c0, by simp, hc0⟩
    refine ⟨⟨sgn_mul_ne_zero sg hposD, ?_⟩, ⟨sgn_mul_ne_zero sg hpos, ?_⟩⟩
    · simp only
      rw [digitCount_sgn sg c0 rest hD hc0]
      simp only [List.length_cons] at hcut
      omega
    · simp only
      rw [digitCount_sgn sg c0 (rest.take n) hallT hc0, hsb, hlenT]
      omega

/-- The sign of a written number times a natural number is that number with a sign. -/
theorem sgnOf_mul_eq (sg : List Char) (N : Nat) :
    sgnOf sg * (N : Int) = sgnInt (decide (sg = ['-'])) N := by
  unfold sgnOf sgnInt
  by_cases h : sg = ['-'] <;> simp [h]

/-- A number cut to 40 digits and a sticky digit is a short form of the number, or far out of
range. -/
theorem rel_long (sg : List Char) (c0 : Char) (rest : List Char)
    (hD : ∀ x ∈ c0 :: rest, isDigitChar x = true) (hc0 : c0 ≠ '0')
    (hu : 40 < usedOf (c0 :: rest)) (cut : Nat) (hcut : cut = (c0 :: rest).length - 40 - 1)
    (scale scaleB : I64) (hsb : scaleB.val = -(min ((cut : Int) - scale.val) (Bounded.hi 64))) :
    Rel ⟨sgnOf sg * (digitsValue (c0 :: rest) : Int), scale⟩
      ⟨sgnOf sg * (digitsValue ((c0 :: rest).take 40 ++ ['1']) : Int), scaleB⟩ := by
  obtain ⟨hu1, -, hu3⟩ := usedOf_spec (c0 :: rest)
  have hlen : 40 < (c0 :: rest).length := by omega
  simp only [List.length_cons] at hlen hcut
  have hT : ∃ x ∈ (c0 :: rest).drop 40, x ≠ '0' := by
    by_cases h : ∃ x ∈ (c0 :: rest).drop 40, x ≠ '0'
    · exact h
    · exfalso
      have := hu3 40 (fun x hx => by
        by_cases hx0 : x = '0'
        · exact hx0
        · exact absurd ⟨x, hx, hx0⟩ h)
      omega
  have hTpos : 0 < digitsValue ((c0 :: rest).drop 40) :=
    digitsValue_pos _ (digits_drop hD 40) hT
  have hTlt := digitsValue_lt _ (digits_drop hD 40)
  have hrlen : ((c0 :: rest).drop 40).length = rest.length + 1 - 40 := by simp
  have htake : (c0 :: rest).take 40 = c0 :: rest.take 39 := rfl
  have htl : (rest.take 39).length = 39 := by simp; omega
  have hallT : ∀ x ∈ c0 :: rest.take 39, isDigitChar x = true := htake ▸ digits_take hD 40
  have hP1 := pow_le_digitsValue c0 (rest.take 39) (hD c0 (by simp)) hc0
  have hP2 := digitsValue_lt _ hallT
  rw [htl] at hP1
  simp only [List.length_cons, htl] at hP2
  have hdv := digitsValue_take_drop (c0 :: rest) 40
  have hb : digitsValue ((c0 :: rest).take 40 ++ ['1']) = digitsValue ((c0 :: rest).take 40) * 10 + 1 := by
    rw [digitsValue_append]
    simp [digitsValue_eq]
  have hhi : (32807 : Int) < Bounded.hi 64 := by unfold Bounded.hi; omega
  by_cases hcl : (cut : Int) - scale.val ≤ Bounded.hi 64
  · right; right; right
    have hmin : min ((cut : Int) - scale.val) (Bounded.hi 64) = (cut : Int) - scale.val := by omega
    rw [hmin] at hsb
    refine ⟨decide (sg = ['-']), digitsValue ((c0 :: rest).take 40), digitsValue ((c0 :: rest).drop 40),
      rest.length + 1 - 40, hP1, hP2, hTpos, ?_, by omega, ?_, ?_, ?_⟩
    · rw [← hrlen]; exact hTlt
    · simp only
      rw [← sgnOf_mul_eq]
      congr 2
      rw [hdv, hrlen]
    · simp only
      rw [← sgnOf_mul_eq, hb]
      push_cast
      rw [Int.mul_comm (digitsValue _ : Int) 10]
    · simp only
      omega
  · right; right; left
    have hmin : min ((cut : Int) - scale.val) (Bounded.hi 64) = Bounded.hi 64 := by omega
    rw [hmin] at hsb
    have hposD : 0 < digitsValue (c0 :: rest) := digitsValue_pos _ hD ⟨c0, by simp, hc0⟩
    have hb' : (c0 :: rest).take 40 ++ ['1'] = c0 :: (rest.take 39 ++ ['1']) := rfl
    have hallB : ∀ x ∈ c0 :: (rest.take 39 ++ ['1']), isDigitChar x = true := by
      intro x hx
      simp only [List.mem_cons, List.mem_append, List.not_mem_nil, or_false] at hx
      rcases hx with rfl | hx | rfl
      · exact hD x (by simp)
      · exact hD x (List.mem_cons_of_mem _ (List.mem_of_mem_take hx))
      · decide
    have hposB : 0 < digitsValue (c0 :: (rest.take 39 ++ ['1'])) :=
      digitsValue_pos _ hallB ⟨c0, by simp, hc0⟩
    refine ⟨⟨sgn_mul_ne_zero sg hposD, ?_⟩, ⟨?_, ?_⟩⟩
    · simp only
      rw [digitCount_sgn sg c0 rest hD hc0]
      omega
    · show sgnOf sg * (digitsValue ((c0 :: rest).take 40 ++ ['1']) : Int) ≠ 0
      rw [hb']
      exact sgn_mul_ne_zero sg hposB
    · simp only
      rw [hb', digitCount_sgn sg c0 _ hallB hc0, hsb]
      simp [htl]
      omega

/-- The sign `shortened` writes is read back as the sign of the number. -/
theorem sgnOf_signOut (sg : List Char) : sgnOf (signOut sg) = sgnOf sg := by
  unfold signOut sgnOf
  by_cases h : sg = ['-'] <;> simp [h]

/-- The sign `shortened` writes is empty or a minus. -/
theorem signOut_cases (sg : List Char) : signOut sg = [] ∨ signOut sg = ['-'] ∨ signOut sg = ['+'] := by
  unfold signOut
  by_cases h : sg = ['-'] <;> simp [h]

/-- The text `shortened` writes parses to its digits at the scale of its exponent. -/
theorem parse_sci_out (sg K : List Char) (c : Char) (cs : List Char) (hK : K = c :: cs)
    (hall : ∀ x ∈ K, isDigitChar x = true) (ez : Int)
    (hez : -(Bounded.hi 64) ≤ ez ∧ ez ≤ Bounded.hi 64) (scaleB : I64) (hsb : scaleB.val = -ez) :
    parseDec? (signOut sg ++ K ++ 'e' :: (toString ez).toList) =
      some ⟨sgnOf sg * (digitsValue K : Int), scaleB⟩ := by
  subst hK
  have he : Bounded.lo 128 ≤ ez ∧ ez ≤ Bounded.hi 128 := by
    unfold Bounded.lo Bounded.hi at *
    omega
  rw [parseDec_sci (signOut sg) c cs ez (signOut_cases sg) (hall c (by simp)) hall he]
  have : Bounded.ofInt? 64 (-ez) = some scaleB := by
    rw [← hsb]; exact ofInt?_val scaleB
  rw [this, sgnOf_signOut]
  rfl

/-- The used digits of the scan when they fit the kept digits. -/
theorem keptOut_short {st : Scan} {D : List Char} (hsig : st.significant = D.length)
    (hkept : st.kept = D.take keptDigits) {u : Nat} (hused : st.used = u) (hle : u ≤ keptDigits)
    (hu : u ≤ D.length) : keptOut st = D.take u ∧ cutOut st = D.length - u := by
  unfold keptOut cutOut
  have hn : ¬ u > keptDigits := by omega
  simp only [hn, ↓reduceIte, hkept, hused, hsig, List.take_take, List.length_take]
  refine ⟨by rw [Nat.min_eq_left hle], ?_⟩
  rw [Nat.min_eq_left hle]
  omega

/-- The used digits of the scan when they exceed the kept digits: 40 digits and a sticky one. -/
theorem keptOut_long {st : Scan} {D : List Char} (hsig : st.significant = D.length)
    (hkept : st.kept = D.take keptDigits) {u : Nat} (hused : st.used = u) (hgt : keptDigits < u)
    (hu : u ≤ D.length) :
    keptOut st = D.take keptDigits ++ ['1'] ∧ cutOut st = D.length - keptDigits - 1 := by
  unfold keptOut cutOut
  have hn : u > keptDigits := by omega
  simp only [hn, ↓reduceIte, hkept, hused, hsig, List.take_take, List.length_take]
  have : min u keptDigits = keptDigits := Nat.min_eq_right (by omega)
  rw [this]
  refine ⟨rfl, ?_⟩
  have : min (min u keptDigits) D.length = keptDigits := by rw [this]; exact Nat.min_eq_left (by omega)
  omega

/-- Both start states of the scan describe no significant digit yet. -/
theorem start_inv {st0 : Scan} (h : (st0 = {} ∨ st0 = pointStart)) : ScanInv [] st0 := by
  rcases h with rfl | rfl <;> exact ⟨rfl, rfl, rfl⟩

/-- A base the scan accepts, with either start, is read by `BigDecimal::from_str` as its digits with
the scale of the scan. -/
theorem parseBase_shape {base sg ds : List Char} {st0 st : Scan} {e : Int} {scale : I64}
    (hsg : sg = [] ∨ sg = ['-'] ∨ sg = ['+'])
    (hshape : (st0 = {} ∧ base = sg ++ ds) ∨ (st0 = pointStart ∧ sg ≠ [] ∧ base = '.' :: (sg ++ ds)))
    (hscan : scanAll st0 ds = some st) (hd : st.digits = true)
    (hscale : Bounded.ofInt? 64 ((st.fraction : Int) - e) = some scale) :
    parseBase base e = some ⟨sgnOf sg * (digitsValue (digitsOf ds) : Int), scale⟩ := by
  rcases hshape with ⟨rfl, rfl⟩ | ⟨rfl, hne, rfl⟩
  · exact parseBase_scan sg ds st e scale hsg hscan hd hscale
  · exact parseBase_scan_point sg ds st e scale (by rcases hsg with h | h | h <;> simp_all) hscan hd hscale

/-- What a successful scan says about the significant digits of the text. -/
theorem scan_summary {ds : List Char} {st0 st : Scan} (h0 : ScanInv [] st0)
    (hscan : scanAll st0 ds = some st) :
    ∃ D : List Char, ScanInv D st ∧ (∀ x ∈ D, isDigitChar x = true) ∧
      digitsValue (digitsOf ds) = digitsValue D ∧
      (D = [] ∨ ∃ c rest, D = c :: rest ∧ c ≠ '0') := by
  have hinv := scanAll_inv ds [] st0 st h0 hscan
  simp only [↓reduceIte] at hinv
  refine ⟨(digitsOf ds).dropWhile (· == '0'), hinv, ?_, (digitsValue_dropWhile _).symm, ?_⟩
  · exact fun x hx => (List.mem_filter.1 (mem_dropWhile hx)).2
  · have := List.head?_dropWhile_not (· == '0') (digitsOf ds)
    cases hD : (digitsOf ds).dropWhile (· == '0') with
    | nil => exact Or.inl rfl
    | cons c rest =>
      rw [hD] at this
      exact Or.inr ⟨c, rest, rfl, by simpa using this⟩

/-- The exponent `shortened` writes is in range, and the scale it stands for is an `i64`. -/
theorem exponent_range (cut : Nat) (scale : I64) :
    -(Bounded.hi 64) ≤ min ((cut : Int) - scale.val) (Bounded.hi 64) ∧
      min ((cut : Int) - scale.val) (Bounded.hi 64) ≤ Bounded.hi 64 := by
  have := scale.le_hi
  unfold Bounded.hi at *
  omega

/-- The scale of the short number: the negated exponent, which fits an `i64`. -/
def shortScale (cut : Nat) (scale : I64) : I64 :=
  ⟨-(min ((cut : Int) - scale.val) (Bounded.hi 64)),
    by have := exponent_range cut scale; unfold Bounded.lo; unfold Bounded.hi at *; omega,
    by have := exponent_range cut scale; unfold Bounded.hi at *; omega⟩

/-- A successful `shortBase` gives two numbers related by `Rel`: the long one the base parses to
and the short one the text parses to. -/
theorem short_core {base : List Char} {e : Int} {s : List Char} (h : shortBase base e = some s) :
    ∃ a b, parseBase base e = some a ∧ parseDec? s = some b ∧ Rel a b := by
  obtain ⟨sg, ds, st0, st, scale, hsg, hbase, hscan, hsc, hd, hcase⟩ := shortBase_some h
  have hpa := parseBase_shape hsg hbase hscan hd hsc
  obtain ⟨D, ⟨hsig, hkept, hused⟩, hDdig, hdv, hhead⟩ :=
    scan_summary (start_inv (by rcases hbase with ⟨h, -⟩ | ⟨h, -⟩ <;> simp [h])) hscan
  rw [hpa]
  obtain ⟨hu1, hu2, -⟩ := usedOf_spec D
  rcases hcase with ⟨hu0, hs⟩ | ⟨hu0, hs⟩
  · have hz : ∀ x ∈ D, x = '0' := by
      have := hu2
      rw [← hused, hu0] at this
      simpa using this
    have hDz : digitsValue D = 0 := digitsValue_zeros D hz
    have key := parseDec_sci [] '0' [] (-scale.val) (Or.inl rfl) (by decide) (by simp [isDigitChar])
      (neg_i64_in_i128 scale)
    rw [Int.neg_neg, ofInt?_val] at key
    refine ⟨⟨sgnOf sg * (digitsValue (digitsOf ds) : Int), scale⟩,
      ⟨sgnOf [] * (digitsValue ['0'] : Int), scale⟩, rfl, ?_, Or.inl ?_⟩
    · rw [hs]; exact key
    · have : digitsValue ['0'] = 0 := by decide
      simp [hdv, hDz, this]
  · obtain ⟨c0, rest, hD, hc0⟩ : ∃ c rest, D = c :: rest ∧ c ≠ '0' := by
      rcases hhead with h0 | h0
      · exfalso
        subst h0
        apply hu0
        rw [hused]
        rfl
      · exact h0
    subst hD
    rw [hdv]
    have hu : st.used = usedOf (c0 :: rest) := hused
    have hu0' : 0 < st.used := Nat.pos_of_ne_zero hu0
    rw [hs]
    by_cases hle : st.used ≤ keptDigits
    · obtain ⟨hK, hcut⟩ := keptOut_short hsig hkept rfl hle (by rw [hu]; exact hu1)
      obtain ⟨n, hn⟩ : ∃ n, st.used = n + 1 := ⟨st.used - 1, by omega⟩
      have hTake : (c0 :: rest).take st.used = c0 :: rest.take n := by rw [hn]; rfl
      rw [hK, hTake]
      refine ⟨⟨sgnOf sg * (digitsValue (c0 :: rest) : Int), scale⟩,
        ⟨sgnOf sg * (digitsValue (c0 :: rest.take n) : Int), shortScale (cutOut st) scale⟩, rfl, ?_, ?_⟩
      · exact parse_sci_out sg _ c0 (rest.take n) rfl (hTake ▸ digits_take hDdig _) _
          (exponent_range _ scale) _ rfl
      · have := rel_short sg c0 rest hDdig hc0 st.used hu hu0' (cutOut st) hcut scale
          (shortScale (cutOut st) scale) rfl
        rw [hTake] at this
        exact this
    · have hgt : keptDigits < st.used := by omega
      obtain ⟨hK, hcut⟩ := keptOut_long hsig hkept rfl hgt (by rw [hu]; exact hu1)
      have hk40 : keptDigits = 40 := rfl
      rw [hk40] at hK hcut hgt
      have hTake : (c0 :: rest).take 40 ++ ['1'] = c0 :: (rest.take 39 ++ ['1']) := rfl
      have hallK : ∀ x ∈ c0 :: (rest.take 39 ++ ['1']), isDigitChar x = true := by
        intro x hx
        simp only [List.mem_cons, List.mem_append, List.not_mem_nil, or_false] at hx
        rcases hx with rfl | hx | rfl
        · exact hDdig x (by simp)
        · exact hDdig x (List.mem_cons_of_mem _ (List.mem_of_mem_take hx))
        · decide
      rw [hK, hTake]
      refine ⟨⟨sgnOf sg * (digitsValue (c0 :: rest) : Int), scale⟩,
        ⟨sgnOf sg * (digitsValue (c0 :: (rest.take 39 ++ ['1'])) : Int), shortScale (cutOut st) scale⟩,
        rfl, ?_, ?_⟩
      · exact parse_sci_out sg _ c0 (rest.take 39 ++ ['1']) rfl hallK _
          (exponent_range _ scale) _ rfl
      · have := rel_long sg c0 rest hDdig hc0 (by rw [← hu]; exact hgt) (cutOut st) hcut scale
          (shortScale (cutOut st) scale) rfl
        rw [hTake] at this
        exact this

/-! ## Length of the short text -/

/-- The fold of `byteLen` from an arbitrary start. -/
theorem byteLen_foldl (cs : List Char) (a : Nat) :
    cs.foldl (fun acc c => acc + c.utf8Size) a = a + byteLen cs := by
  induction cs generalizing a with
  | nil => simp [byteLen]
  | cons c cs ih =>
    unfold byteLen at *
    simp only [List.foldl_cons, Nat.zero_add]
    rw [ih, ih c.utf8Size]
    omega

/-- An ASCII character is one byte. -/
theorem utf8Size_ascii {c : Char} (h : c.toNat < 128) : c.utf8Size = 1 := by
  have h2 : c.val ≤ 127 := by
    rw [UInt32.le_iff_toNat_le]
    have : c.val.toNat = c.toNat := rfl
    simp only [this]
    exact Nat.le_of_lt_succ h
  simp [Char.utf8Size, h2]

/-- ASCII text has as many bytes as characters. -/
theorem byteLen_ascii (cs : List Char) (h : ∀ c ∈ cs, c.toNat < 128) : byteLen cs = cs.length := by
  induction cs with
  | nil => rfl
  | cons c cs ih =>
    have := byteLen_foldl cs c.utf8Size
    have e : byteLen (c :: cs) = c.utf8Size + byteLen cs := by
      unfold byteLen at *
      simp only [List.foldl_cons, Nat.zero_add]
      exact this
    rw [e, utf8Size_ascii (h c (by simp)), ih (fun x hx => h x (by simp [hx]))]
    simp
    omega

/-- A digit is ASCII. -/
theorem ascii_digit {c : Char} (h : isDigitChar c = true) : c.toNat < 128 := by
  have := digit_lt h
  simp only [isDigitChar, Bool.and_eq_true, decide_eq_true_eq] at h
  have h2 : c.toNat ≤ 57 := h.2
  omega

/-- The text of an integer is ASCII. -/
theorem ascii_toString (z : Int) : ∀ c ∈ (toString z).toList, c.toNat < 128 := by
  intro c hc
  rw [toString_int] at hc
  rcases List.mem_append.1 hc with hc | hc
  · split at hc
    · simp only [List.mem_singleton] at hc
      subst hc
      decide
    · simp at hc
  · exact ascii_digit (toDigits_digits _ c hc)

/-- The magnitude of the exponent text of a bounded scale is below `10^19`. -/
theorem natAbs_lt_pow19 {z : Int} (h : -(Bounded.hi 64) - 1 ≤ z ∧ z ≤ Bounded.hi 64 + 1) :
    z.natAbs < 10 ^ 19 := by
  unfold Bounded.hi at h
  omega

/-- FR-009-005: the result of `shortened` is a short text, at most 64 bytes, whatever the input. -/
theorem shortenedIsShort : Hdb.Spec.shortenedIsShort := by
  intro t s hs
  unfold shortened at hs
  by_cases hb : byteLen t ≤ plainLength
  · simp only [hb, ↓reduceIte, Option.some.injEq] at hs
    subst hs
    exact hb
  · simp only [hb, ↓reduceIte] at hs
    rw [shortenedLong_eq] at hs
    obtain ⟨ex, -, hex⟩ := Option.bind_eq_some_iff.1 hs
    obtain ⟨sg, ds, st0, st, scale, hsg, hbase, hscan, -, -, hcase⟩ := shortBase_some hex
    obtain ⟨D, ⟨hsig, hkept, hused⟩, hDdig, -, -⟩ :=
      scan_summary (start_inv (by rcases hbase with ⟨h, -⟩ | ⟨h, -⟩ <;> simp [h])) hscan
    have hkd : ∀ x ∈ st.kept, isDigitChar x = true := fun x hx => by
      rw [hkept] at hx
      exact hDdig x (List.mem_of_mem_take hx)
    have hkl : st.kept.length ≤ keptDigits := by
      rw [hkept]; exact List.length_take_le _ _
    rcases hcase with ⟨-, rfl⟩ | ⟨-, rfl⟩
    · have hz : (toString (-scale.val)).toList.length ≤ 20 := by
        apply toString_int_length
        have := scale.lo_le
        have := scale.le_hi
        unfold Bounded.lo Bounded.hi at *
        omega
      rw [byteLen_ascii]
      · simp only [List.length_cons]
        unfold plainLength
        omega
      · intro c hc
        simp only [List.mem_cons] at hc
        rcases hc with rfl | rfl | hc
        · decide
        · decide
        · exact ascii_toString _ c hc
    · obtain ⟨hr1, hr2⟩ := exponent_range (cutOut st) scale
      have hz : (toString (min ((cutOut st : Int) - scale.val) (Bounded.hi 64))).toList.length ≤ 20 := by
        apply toString_int_length
        apply natAbs_lt_pow19
        constructor <;> omega
      have hk : (keptOut st).length ≤ 41 := by
        unfold keptOut
        split
        · simp only [List.length_append, List.length_take, List.length_singleton]
          unfold keptDigits at hkl
          omega
        · simp only [List.length_take]
          unfold keptDigits at hkl
          omega
      have hsl : (signOut sg).length ≤ 1 := by
        unfold signOut; split <;> simp
      rw [byteLen_ascii]
      · simp only [List.length_append, List.length_cons]
        unfold plainLength
        omega
      · intro c hc
        simp only [List.mem_append, List.mem_cons] at hc
        rcases hc with (hc | hc) | rfl | hc
        · unfold signOut at hc
          split at hc
          · simp only [List.mem_singleton] at hc; subst hc; decide
          · simp at hc
        · unfold keptOut at hc
          split at hc
          · rcases List.mem_append.1 hc with hc | hc
            · exact ascii_digit (hkd c (List.mem_of_mem_take hc))
            · simp only [List.mem_singleton] at hc; subst hc; decide
          · exact ascii_digit (hkd c (List.mem_of_mem_take hc))
        · decide
        · exact ascii_toString _ c hc

/-- FR-009-005: a text of at most 64 bytes is handed on unchanged. -/
theorem shortenedPlain : Hdb.Spec.shortenedPlain := by
  intro t ht
  unfold shortened
  simp [ht]

/-- FR-009-005: the short text of a long one is a number every layout treats like the long one. -/
theorem shortenedPreservesFit : Hdb.Spec.shortenedPreservesFit := by
  intro t s hlong hs
  unfold shortened at hs
  have hn : ¬ byteLen t ≤ plainLength := by omega
  simp only [hn, ↓reduceIte] at hs
  rw [shortenedLong_eq] at hs
  obtain ⟨ex, hex, hsb⟩ := Option.bind_eq_some_iff.1 hs
  obtain ⟨a, b, ha, hb, hrel⟩ := short_core hsb
  exact ⟨a, b, by rw [parseDec_eq, hex]; exact ha, hb, rel_fit hrel⟩

/-! ## A number the parse accepts is accepted by the scan -/

/-- The scan of two texts in a row. -/
theorem scanAll_append (st0 : Scan) (xs ys : List Char) :
    scanAll st0 (xs ++ ys) = (scanAll st0 xs).bind fun s => scanAll s ys := by
  induction xs generalizing st0 with
  | nil => simp [scanAll]
  | cons c cs ih =>
    simp only [List.cons_append, scanAll]
    cases scanStep st0 c with
    | none => rfl
    | some s => simp [ih]

/-- Digits and underscores are accepted by the scan when a digit starts them or has been seen. -/
theorem scan_run (R : List Char) (hR : ∀ x ∈ R, isDigitChar x = true ∨ x = '_') :
    ∀ st0 : Scan, (R = [] ∨ st0.digits = true ∨ ∃ c cs, R = c :: cs ∧ isDigitChar c = true) →
    ∃ st, scanAll st0 R = some st ∧ st.point = st0.point ∧
      st.fraction = st0.fraction + (if st0.point then (digitsOf R).length else 0) ∧
      (st.digits = true ↔ st0.digits = true ∨ R ≠ []) := by
  induction R with
  | nil => intro st0 _; exact ⟨st0, rfl, rfl, by simp [digitsOf], by simp⟩
  | cons c cs ih =>
    intro st0 hfirst
    have hc := hR c (by simp)
    have hcs : ∀ x ∈ cs, isDigitChar x = true ∨ x = '_' := fun x hx => hR x (by simp [hx])
    rcases hc with hc | hc
    · obtain ⟨st1, h1⟩ : ∃ st1, scanStep st0 c = some st1 := by
        unfold scanStep
        simp only [hc, ↓reduceIte]
        split <;> exact ⟨_, rfl⟩
      obtain ⟨hp, hd, hf⟩ := scanStep_digit_basic h1 hc
      obtain ⟨st, h2, p2, f2, d2⟩ := ih hcs st1 (Or.inr (Or.inl hd))
      refine ⟨st, by simp [scanAll, h1, h2], by rw [p2, hp], ?_, ?_⟩
      · rw [f2, hf, hp]
        have hd' : digitsOf (c :: cs) = c :: digitsOf cs := by simp [digitsOf, hc]
        rw [hd']
        by_cases hp0 : st0.point = true <;> simp [hp0] <;> omega
      · simp [d2, hd]
    · have hdig : st0.digits = true := by
        rcases hfirst with h | h | ⟨c', cs', h, hc'⟩
        · simp at h
        · exact h
        · cases h
          subst hc
          exact absurd hc' (by decide)
      subst hc
      have h1 : scanStep st0 '_' = some st0 := by
        unfold scanStep
        simp [hdig, isDigitChar]
      obtain ⟨st, h2, p2, f2, d2⟩ := ih hcs st0 (Or.inr (Or.inl hdig))
      refine ⟨st, by simp [scanAll, h1, h2], p2, ?_, ?_⟩
      · rw [f2]
        have : digitsOf ('_' :: cs) = digitsOf cs := by simp [digitsOf, isDigitChar]
        rw [this]
      · simp [d2, hdig]

/-- The text of a `BigUint` that does not start with a plus is digits and underscores. -/
theorem biguint_core {cs : List Char} {v : Nat} (hn : ∀ r, cs ≠ '+' :: r)
    (h : parseBigUint? cs = some v) :
    ∃ c cs', cs = c :: cs' ∧ isDigitChar c = true ∧ ∀ x ∈ c :: cs', isDigitChar x = true ∨ x = '_' := by
  rcases cs with _ | ⟨c, cs'⟩
  · simp [parseBigUint?] at h
  · have hc : c ≠ '+' := fun e => hn cs' (by rw [e])
    by_cases hu : c = '_'
    · subst hu; simp [parseBigUint?] at h
    · have hall : ((c :: cs').all fun x => isDigitChar x || x = '_') = true := by
        by_cases hb : ((c :: cs').all fun x => isDigitChar x || x = '_') = true
        · exact hb
        · exfalso; simp [parseBigUint?, hc, hu, hb] at h
      have hall' : ∀ x ∈ c :: cs', isDigitChar x = true ∨ x = '_' := by simpa using hall
      refine ⟨c, cs', rfl, ?_, hall'⟩
      rcases hall' c (by simp) with h1 | h1
      · exact h1
      · exact absurd h1 hu

/-- The text of a `BigUint` is a digit followed by digits and underscores, after an optional plus. -/
theorem biguint_shape {D : List Char} {v : Nat} (h : parseBigUint? D = some v) :
    ∃ sg c cs, (sg = [] ∨ sg = ['+']) ∧ D = sg ++ c :: cs ∧ isDigitChar c = true ∧
      ∀ x ∈ c :: cs, isDigitChar x = true ∨ x = '_' := by
  rcases D with _ | ⟨a, D'⟩
  · simp [parseBigUint?] at h
  · by_cases ha : a = '+'
    · subst ha
      rcases D' with _ | ⟨b, D''⟩
      · simp [parseBigUint?] at h
      · by_cases hb : b = '+'
        · subst hb
          have hp : isDigitChar '+' = false := by decide
          simp [parseBigUint?, hp] at h
        · have hstrip : parseBigUint? ('+' :: b :: D'') = parseBigUint? (b :: D'') := by
            simp [parseBigUint?, hb]
          rw [hstrip] at h
          obtain ⟨c, cs', hcs, hc, hall⟩ := biguint_core (fun r e => hb (List.cons.inj e).1) h
          exact ⟨['+'], c, cs', Or.inr rfl, by simp [hcs], hc, hall⟩
    · obtain ⟨c, cs', hcs, hc, hall⟩ := biguint_core (fun r e => ha (List.cons.inj e).1) h
      exact ⟨[], c, cs', Or.inl rfl, by simpa using hcs, hc, hall⟩

/-- The text of a `BigInt` is an optional sign, a digit, then digits and underscores. -/
theorem bigint_shape {D : List Char} {v : Int} (h : parseBigInt? D = some v) :
    ∃ sg c cs, (sg = [] ∨ sg = ['-'] ∨ sg = ['+']) ∧ D = sg ++ c :: cs ∧ isDigitChar c = true ∧
      ∀ x ∈ c :: cs, isDigitChar x = true ∨ x = '_' := by
  by_cases hm : ∃ r, D = '-' :: r
  · obtain ⟨r, rfl⟩ := hm
    have hplus : ∀ r', r ≠ '+' :: r' := by
      rintro r' rfl
      simp [parseBigInt?] at h
    have h' : (parseBigUint? r).map (fun v => -(v : Int)) = some v := by
      rcases r with _ | ⟨a, r'⟩
      · simpa [parseBigInt?] using h
      · have ha : a ≠ '+' := fun e => hplus r' (by rw [e])
        simpa [parseBigInt?, ha] using h
    obtain ⟨u, hu⟩ : ∃ u, parseBigUint? r = some u := by
      cases hp : parseBigUint? r with
      | none => rw [hp] at h'; simp at h'
      | some u => exact ⟨u, rfl⟩
    obtain ⟨sg, c, cs, hsg, hr, hc, hall⟩ := biguint_shape hu
    rcases hsg with rfl | rfl
    · exact ⟨['-'], c, cs, Or.inr (Or.inl rfl), by simp [hr], hc, hall⟩
    · exact absurd (by simpa using hr) (hplus (c :: cs))
  · have hn : ∀ r, D ≠ '-' :: r := fun r e => hm ⟨r, e⟩
    have h' : (parseBigUint? D).map (fun v => (v : Int)) = some v := by
      rcases D with _ | ⟨a, D'⟩
      · simpa [parseBigInt?] using h
      · have ha : a ≠ '-' := fun e => hn D' (by rw [e])
        simpa [parseBigInt?, ha] using h
    obtain ⟨u, hu⟩ : ∃ u, parseBigUint? D = some u := by
      cases hp : parseBigUint? D with
      | none => rw [hp] at h'; simp at h'
      | some u => exact ⟨u, rfl⟩
    obtain ⟨sg, c, cs, hsg, hr, hc, hall⟩ := biguint_shape hu
    rcases hsg with rfl | rfl
    · exact ⟨[], c, cs, Or.inl rfl, hr, hc, hall⟩
    · exact ⟨['+'], c, cs, Or.inr (Or.inr rfl), hr, hc, hall⟩

/-- Cutting at the first point of text that has one gives the text again. -/
theorem splitPoint_some {b lead trail : List Char} (h : splitPoint b = some (lead, trail)) :
    b = lead ++ '.' :: trail ∧ '.' ∉ lead := by
  induction b generalizing lead trail with
  | nil => simp [splitPoint] at h
  | cons c cs ih =>
    unfold splitPoint at h
    by_cases hc : c = '.'
    · simp only [hc, ↓reduceIte, Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨rfl, rfl⟩ := h
      simp [hc]
    · simp only [hc, ↓reduceIte, Option.map_eq_some_iff] at h
      obtain ⟨⟨l', t'⟩, h1, h2⟩ := h
      obtain ⟨e1, e2⟩ := ih h1
      simp only [Prod.mk.injEq] at h2
      obtain ⟨rfl, rfl⟩ := h2
      refine ⟨by simp [e1], ?_⟩
      intro hmem
      rcases List.mem_cons.1 hmem with h | h
      · exact hc h.symm
      · exact e2 h

/-- What a successful `parseBase` says: the digits it reads and the count of digits after the point. -/
theorem parseBase_unpack {base : List Char} {e : Int} {a : Dec} (h : parseBase base e = some a) :
    ∃ (D : List Char) (off : Nat) (v : Int) (scale : I64),
      ((splitPoint base = none ∧ D = base ∧ off = 0) ∨
        ∃ lead trail, splitPoint base = some (lead, trail) ∧ D = lead ++ trail ∧
          off = (trail.filter (· ≠ '_')).length) ∧
      parseBigInt? D = some v ∧ Bounded.ofInt? 64 ((off : Int) - e) = some scale := by
  unfold parseBase at h
  by_cases hb : base = []
  · simp [hb] at h
  · simp only [hb, ↓reduceIte] at h
    cases hsp : splitPoint base with
    | none =>
      simp only [hsp] at h
      split at h
      · rename_i scale v hs hv
        exact ⟨base, 0, v, scale, Or.inl ⟨rfl, rfl, rfl⟩, hv, hs⟩
      · cases h
    | some lt =>
      obtain ⟨lead, trail⟩ := lt
      simp only [hsp] at h
      by_cases ht : trail = []
      · subst ht
        simp only [↓reduceIte] at h
        split at h
        · rename_i scale v hs hv
          exact ⟨lead, 0, v, scale, Or.inr ⟨lead, [], rfl, by simp, by simp⟩, hv, hs⟩
        · cases h
      · simp only [ht, ↓reduceIte] at h
        split at h
        · rename_i scale v hs hv
          exact ⟨lead ++ trail, _, v, scale, Or.inr ⟨lead, trail, rfl, rfl, rfl⟩, hv, hs⟩
        · cases h

/-- A successful scan of a base gives a short text. -/
theorem shortBase_of_scan {base ds : List Char} {sign : List Char} {st0 st : Scan} {e : Int}
    {scale : I64} (hm : shortMatch base = (sign, st0, ds)) (hscan : scanAll st0 ds = some st)
    (hsc : Bounded.ofInt? 64 ((st.fraction : Int) - e) = some scale) (hd : st.digits = true) :
    ∃ s, shortBase base e = some s := by
  unfold shortBase
  rw [hm]
  simp only [hscan, hsc, hd, ↓reduceIte, not_true_eq_false]
  by_cases hu : st.used = 0 <;> simp [hu]

/-- The text from a point on: digits, then the point, then digits, is accepted from the start. -/
theorem scan_with_point (R1 R2 : List Char) (h1 : ∀ x ∈ R1, isDigitChar x = true ∨ x = '_')
    (h2 : ∀ x ∈ R2, isDigitChar x = true ∨ x = '_')
    (hs1 : R1 = [] ∨ ∃ c cs, R1 = c :: cs ∧ isDigitChar c = true)
    (hs2 : R1 ≠ [] ∨ ∃ c cs, R2 = c :: cs ∧ isDigitChar c = true) :
    ∃ st, scanAll {} (R1 ++ '.' :: R2) = some st ∧ st.fraction = (digitsOf R2).length ∧
      st.digits = true := by
  obtain ⟨st1, e1, p1, f1, d1⟩ := scan_run R1 h1 {} (by
    rcases hs1 with h | h
    · exact Or.inl h
    · exact Or.inr (Or.inr h))
  have hstep : scanStep st1 '.' = some { st1 with point := true } := by
    unfold scanStep
    simp [isDigitChar, p1]
  have hd2 : R2 = [] ∨ ({ st1 with point := true } : Scan).digits = true ∨
      ∃ c cs, R2 = c :: cs ∧ isDigitChar c = true := by
    rcases hs2 with h | h
    · exact Or.inr (Or.inl (by simp only; exact d1.2 (Or.inr h)))
    · exact Or.inr (Or.inr h)
  obtain ⟨st, e2, p2, f2, d2⟩ := scan_run R2 h2 { st1 with point := true } hd2
  refine ⟨st, ?_, ?_, ?_⟩
  · rw [scanAll_append]
    simp [e1, scanAll, hstep, e2]
  · rw [f2]
    simp [f1]
  · rw [d2]
    rcases hs2 with h | ⟨c, cs, h, -⟩
    · exact Or.inl (d1.2 (Or.inr h))
    · exact Or.inr (by simp [h])

/-- A base that starts with a digit is scanned as it is. -/
theorem shortMatch_digit {c : Char} (hc : isDigitChar c = true) (rest : List Char) :
    shortMatch (c :: rest) = ([], {}, c :: rest) := by
  obtain ⟨h1, h2, -, h4, -⟩ := isDigitChar_ne hc
  exact shortMatch_other _ (fun r e => h2 (List.cons.inj e).1) (fun r e => h1 (List.cons.inj e).1)
    (fun r e => h4 (List.cons.inj e).1) (fun r e => h4 (List.cons.inj e).1)

/-- A base that starts with a point and a digit is scanned as it is. -/
theorem shortMatch_dot_digit {d : Char} (hd : isDigitChar d = true) (rest : List Char) :
    shortMatch ('.' :: d :: rest) = ([], {}, '.' :: d :: rest) := by
  obtain ⟨h1, h2, -⟩ := isDigitChar_ne hd
  exact shortMatch_other _ (by simp) (by simp)
    (fun r e => h2 (List.cons.inj (List.cons.inj e).2).1) (fun r e => h1 (List.cons.inj (List.cons.inj e).2).1)

/-- The two parts of a text that starts with a digit: the first starts with a digit or is empty, and
one of the two is not empty at its start. -/
theorem split_conds {R1 R2 : List Char} {c : Char} {cs : List Char} (h : R1 ++ R2 = c :: cs)
    (hc : isDigitChar c = true) :
    (R1 = [] ∨ ∃ c' cs', R1 = c' :: cs' ∧ isDigitChar c' = true) ∧
      (R1 ≠ [] ∨ ∃ c' cs', R2 = c' :: cs' ∧ isDigitChar c' = true) := by
  rcases R1 with _ | ⟨a, R1'⟩
  · simp only [List.nil_append] at h
    subst h
    exact ⟨Or.inl rfl, Or.inr ⟨c, cs, rfl, hc⟩⟩
  · obtain ⟨rfl, -⟩ := List.cons.inj h
    exact ⟨Or.inr ⟨a, R1', rfl, hc⟩, Or.inl (by simp)⟩

/-- The characters of the parts of a text are the characters of the text. -/
theorem mem_of_append {R1 R2 L : List Char} (h : R1 ++ R2 = L) :
    (∀ x ∈ R1, x ∈ L) ∧ ∀ x ∈ R2, x ∈ L := by
  subst h
  exact ⟨fun x hx => List.mem_append_left _ hx, fun x hx => List.mem_append_right _ hx⟩

/-- A base `BigDecimal::from_str` reads is accepted by the scan, so `shortBase` gives a text. -/
theorem shortBase_total {base : List Char} {e : Int} {a : Dec} (h : parseBase base e = some a) :
    ∃ s, shortBase base e = some s := by
  obtain ⟨D, off, v, scale, hsplit, hbig, hsc⟩ := parseBase_unpack h
  obtain ⟨sg, c, cs, hsg, hD, hc, hall⟩ := bigint_shape hbig
  have hnodot : ∀ x ∈ sg ++ c :: cs, x ≠ '.' := by
    intro x hx
    rcases List.mem_append.1 hx with hx | hx
    · rcases hsg with rfl | rfl | rfl <;> simp at hx <;> subst hx <;> decide
    · rcases hall x hx with h | rfl
      · exact (isDigitChar_ne h).2.2.2.1
      · decide
  have hcs : ∀ x ∈ cs, isDigitChar x = true ∨ x = '_' := fun x hx => hall x (by simp [hx])
  have hdc : (c :: cs).filter (· ≠ '_') = digitsOf (c :: cs) := filter_ne_underscore _ hall
  obtain rfl | ⟨s, hs, rfl⟩ : sg = [] ∨ ∃ s, (s = '-' ∨ s = '+') ∧ sg = [s] := by
    rcases hsg with h | h | h
    · exact Or.inl h
    · exact Or.inr ⟨'-', Or.inl rfl, h⟩
    · exact Or.inr ⟨'+', Or.inr rfl, h⟩
  · -- no sign
    rcases hsplit with ⟨hsp, hDb, hoff⟩ | ⟨lead, trail, hsp, hDlt, hoff⟩
    · have hb : base = c :: cs := by rw [← hDb, hD]; rfl
      subst hb
      obtain ⟨st, e1, p1, f1, d1⟩ := scan_run (c :: cs) hall {} (Or.inr (Or.inr ⟨c, cs, rfl, hc⟩))
      have hfr : st.fraction = off := by rw [f1, hoff]; simp
      exact shortBase_of_scan (shortMatch_digit hc cs) e1 (by rw [hfr]; exact hsc)
        (d1.2 (Or.inr (by simp)))
    · obtain ⟨hbase, -⟩ := splitPoint_some hsp
      have hLT : lead ++ trail = c :: cs := by rw [← hDlt, hD]; rfl
      obtain ⟨hm1, hm2⟩ := mem_of_append hLT
      obtain ⟨hs1, hs2⟩ := split_conds hLT hc
      have h1 : ∀ x ∈ lead, isDigitChar x = true ∨ x = '_' := fun x hx => hall x (hm1 x hx)
      have h2 : ∀ x ∈ trail, isDigitChar x = true ∨ x = '_' := fun x hx => hall x (hm2 x hx)
      obtain ⟨st, e1, f1, d1⟩ := scan_with_point lead trail h1 h2 hs1 hs2
      have hfr : st.fraction = off := by rw [f1, hoff, filter_ne_underscore trail h2]; rfl
      have hsc' : Bounded.ofInt? 64 ((st.fraction : Int) - e) = some scale := by rw [hfr]; exact hsc
      rcases hs1 with hnil | ⟨c', cs', hl, hc'⟩
      · subst hnil
        have htr : trail = c :: cs := by simpa using hLT
        subst htr
        simp only [List.nil_append] at hbase
        subst hbase
        exact shortBase_of_scan (shortMatch_dot_digit hc cs) e1 hsc' d1
      · subst hl
        subst hbase
        exact shortBase_of_scan (shortMatch_digit hc' (cs' ++ '.' :: trail)) e1 hsc' d1
  · -- a sign
    have hsig : s ≠ '_' := by rcases hs with rfl | rfl <;> decide
    rcases hsplit with ⟨hsp, hDb, hoff⟩ | ⟨lead, trail, hsp, hDlt, hoff⟩
    · have hb : base = s :: c :: cs := by rw [← hDb, hD]; rfl
      subst hb
      obtain ⟨st, e1, p1, f1, d1⟩ := scan_run (c :: cs) hall {} (Or.inr (Or.inr ⟨c, cs, rfl, hc⟩))
      have hfr : st.fraction = off := by rw [f1, hoff]; simp
      exact shortBase_of_scan (shortMatch_sign hs (c :: cs)) e1 (by rw [hfr]; exact hsc)
        (d1.2 (Or.inr (by simp)))
    · obtain ⟨hbase, -⟩ := splitPoint_some hsp
      have hLT : lead ++ trail = s :: c :: cs := by rw [← hDlt, hD]; rfl
      rcases lead with _ | ⟨l0, lead'⟩
      · have htr : trail = s :: c :: cs := by simpa using hLT
        subst htr
        simp only [List.nil_append] at hbase
        subst hbase
        obtain ⟨st, e1, p1, f1, d1⟩ := scan_run (c :: cs) hall pointStart
          (Or.inr (Or.inr ⟨c, cs, rfl, hc⟩))
        have hfr : st.fraction = off := by
          have hf : (s :: c :: cs).filter (· ≠ '_') = s :: (c :: cs).filter (· ≠ '_') := by
            simp [List.filter_cons, hsig]
          rw [f1, hoff, hf, hdc]
          simp [pointStart, Nat.add_comm]
        exact shortBase_of_scan (shortMatch_dot_sign hs (c :: cs)) e1 (by rw [hfr]; exact hsc)
          (d1.2 (Or.inr (by simp)))
      · obtain ⟨hl0, hrest⟩ := List.cons.inj hLT
        rw [hl0] at hbase
        obtain ⟨hm1, hm2⟩ := mem_of_append hrest
        obtain ⟨hs1, hs2⟩ := split_conds hrest hc
        have h1 : ∀ x ∈ lead', isDigitChar x = true ∨ x = '_' := fun x hx => hall x (hm1 x hx)
        have h2 : ∀ x ∈ trail, isDigitChar x = true ∨ x = '_' := fun x hx => hall x (hm2 x hx)
        obtain ⟨st, e1, f1, d1⟩ := scan_with_point lead' trail h1 h2 hs1 hs2
        have hfr : st.fraction = off := by rw [f1, hoff, filter_ne_underscore trail h2]; rfl
        have hsc' : Bounded.ofInt? 64 ((st.fraction : Int) - e) = some scale := by
          rw [hfr]; exact hsc
        subst hbase
        exact shortBase_of_scan (shortMatch_sign hs (lead' ++ '.' :: trail)) e1 hsc' d1

/-- FR-009-005: a longer text is refused by `shortened` exactly when `BigDecimal::from_str` refuses
it. -/
theorem shortenedIffParses : Hdb.Spec.shortenedIffParses := by
  intro t hlong
  have hn : ¬ byteLen t ≤ plainLength := by omega
  have hs : shortened t = shortenedLong t := by unfold shortened; simp [hn]
  rw [hs, shortenedLong_eq, parseDec_eq]
  cases hex : exponentOf (splitExponent t).2 with
  | none => simp
  | some e =>
    simp only [Option.bind_some]
    constructor
    · intro h
      cases hp : parseBase (splitExponent t).1 e with
      | none => rfl
      | some a =>
        obtain ⟨s, hs'⟩ := shortBase_total hp
        rw [hs'] at h
        cases h
    · intro h
      cases hq : shortBase (splitExponent t).1 e with
      | none => rfl
      | some s =>
        obtain ⟨a, b, ha, -⟩ := short_core hq
        rw [ha] at h
        cases h

end Hdb.Proofs.Shortened
