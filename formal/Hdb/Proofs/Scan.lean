import Hdb.Proofs.Digits

/-!
# Proofs: Scanners against the ISO writers

`scanDate`, `scanTime` and `scanFraction` read exactly the text the ISO writers produce:
`*_pad` lemmas read written text, `*_inv` lemmas show that anything the scanner accepts is such
text.
-/

namespace Hdb.Proofs
open Hdb.Model Hdb.Spec

/-- Consuming the expected character. -/
theorem expectChar_self (ch : Char) (cs : List Char) : expectChar ch (ch :: cs) = some cs := by
  simp [expectChar]

/-- A consumed character was the head. -/
theorem expectChar_inv {ch : Char} {cs r : List Char} (h : expectChar ch cs = some r) :
    cs = ch :: r := by
  cases cs with
  | nil => simp [expectChar] at h
  | cons c cs =>
    simp only [expectChar] at h
    split at h
    · rename_i hc; cases h; rw [hc]
    · cases h

/-- Reading a written date. -/
theorem scanDate_pad (y m d : Nat) (rest : List Char) (hy : y < 10 ^ 4) (hm : m < 10 ^ 2)
    (hd : d < 10 ^ 2) :
    scanDate (padDigits 4 y ++ '-' :: (padDigits 2 m ++ '-' :: (padDigits 2 d ++ rest))) =
      some ((y, m, d), rest) := by
  unfold scanDate
  simp only [takeDigits_pad, Option.bind_some, expectChar_self, Nat.zero_mul, Nat.zero_add,
    Nat.mod_eq_of_lt hy, Nat.mod_eq_of_lt hm, Nat.mod_eq_of_lt hd]

/-- Reading a written time. -/
theorem scanTime_pad (h m s : Nat) (rest : List Char) (hh : h < 10 ^ 2) (hm : m < 10 ^ 2)
    (hs : s < 10 ^ 2) :
    scanTime (padDigits 2 h ++ ':' :: (padDigits 2 m ++ ':' :: (padDigits 2 s ++ rest))) =
      some ((h, m, s), rest) := by
  unfold scanTime
  simp only [takeDigits_pad, Option.bind_some, expectChar_self, Nat.zero_mul, Nat.zero_add,
    Nat.mod_eq_of_lt hh, Nat.mod_eq_of_lt hm, Nat.mod_eq_of_lt hs]

/-- A scanned date is the written form of its fields. -/
theorem scanDate_inv {cs : List Char} {y m d : Nat} {rest : List Char}
    (h : scanDate cs = some ((y, m, d), rest)) :
    y < 10 ^ 4 ∧ m < 10 ^ 2 ∧ d < 10 ^ 2 ∧
      cs = padDigits 4 y ++ '-' :: (padDigits 2 m ++ '-' :: (padDigits 2 d ++ rest)) := by
  unfold scanDate at h
  obtain ⟨⟨y1, c1⟩, h1, h⟩ := Option.bind_eq_some_iff.1 h
  obtain ⟨c2, h2, h⟩ := Option.bind_eq_some_iff.1 h
  obtain ⟨⟨m1, c3⟩, h3, h⟩ := Option.bind_eq_some_iff.1 h
  obtain ⟨c4, h4, h⟩ := Option.bind_eq_some_iff.1 h
  obtain ⟨⟨d1, c5⟩, h5, h⟩ := Option.bind_eq_some_iff.1 h
  simp only [Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨⟨rfl, rfl, rfl⟩, rfl⟩ := h
  obtain ⟨ny, hny, hy, hc1⟩ := takeDigits_inv _ _ _ _ _ h1
  obtain ⟨nm, hnm, hm, hc3⟩ := takeDigits_inv _ _ _ _ _ h3
  obtain ⟨nd, hnd, hd, hc5⟩ := takeDigits_inv _ _ _ _ _ h5
  simp only [Nat.zero_mul, Nat.zero_add] at hy hm hd
  subst hy hm hd
  refine ⟨hny, hnm, hnd, ?_⟩
  rw [hc1, expectChar_inv h2, hc3, expectChar_inv h4, hc5]

/-- A scanned time is the written form of its fields. -/
theorem scanTime_inv {cs : List Char} {h m s : Nat} {rest : List Char}
    (hs : scanTime cs = some ((h, m, s), rest)) :
    h < 10 ^ 2 ∧ m < 10 ^ 2 ∧ s < 10 ^ 2 ∧
      cs = padDigits 2 h ++ ':' :: (padDigits 2 m ++ ':' :: (padDigits 2 s ++ rest)) := by
  unfold scanTime at hs
  obtain ⟨⟨y1, c1⟩, h1, hs⟩ := Option.bind_eq_some_iff.1 hs
  obtain ⟨c2, h2, hs⟩ := Option.bind_eq_some_iff.1 hs
  obtain ⟨⟨m1, c3⟩, h3, hs⟩ := Option.bind_eq_some_iff.1 hs
  obtain ⟨c4, h4, hs⟩ := Option.bind_eq_some_iff.1 hs
  obtain ⟨⟨d1, c5⟩, h5, hs⟩ := Option.bind_eq_some_iff.1 hs
  simp only [Option.some.injEq, Prod.mk.injEq] at hs
  obtain ⟨⟨rfl, rfl, rfl⟩, rfl⟩ := hs
  obtain ⟨ny, hny, hy, hc1⟩ := takeDigits_inv _ _ _ _ _ h1
  obtain ⟨nm, hnm, hm, hc3⟩ := takeDigits_inv _ _ _ _ _ h3
  obtain ⟨nd, hnd, hd, hc5⟩ := takeDigits_inv _ _ _ _ _ h5
  simp only [Nat.zero_mul, Nat.zero_add] at hy hm hd
  subst hy hm hd
  refine ⟨hny, hnm, hnd, ?_⟩
  rw [hc1, expectChar_inv h2, hc3, expectChar_inv h4, hc5]

/-- The text of an optional seven-digit fraction. -/
def fractionText : Option Nat → List Char
  | none => []
  | some f => '.' :: padDigits 7 f

/-- Reading a written fraction. -/
theorem scanFraction_pad (f : Option Nat) (hf : ∀ x, f = some x → x < 10 ^ 7) :
    scanFraction (fractionText f) = some f := by
  cases f with
  | none => rfl
  | some x =>
    have hx := hf x rfl
    have := takeDigits_pad 7 0 x []
    simp only [fractionText, scanFraction]
    rw [List.append_nil] at this
    rw [this]
    simp [Nat.mod_eq_of_lt hx]

/-- A scanned fraction is the written form of its value. -/
theorem scanFraction_inv {cs : List Char} {f : Option Nat} (h : scanFraction cs = some f) :
    (∀ x, f = some x → x < 10 ^ 7) ∧ cs = fractionText f := by
  cases cs with
  | nil =>
    simp only [scanFraction, Option.some.injEq] at h
    subst h
    exact ⟨by simp, rfl⟩
  | cons c cs =>
    by_cases hc : c = '.'
    · subst hc
      simp only [scanFraction] at h
      obtain ⟨⟨v, rest⟩, h1, h2⟩ := Option.bind_eq_some_iff.1 h
      by_cases hr : rest = []
      · simp only [hr, ↓reduceIte, Option.some.injEq] at h2
        subst h2 hr
        obtain ⟨n, hn, hv, hcs⟩ := takeDigits_inv _ _ _ _ _ h1
        simp only [Nat.zero_mul, Nat.zero_add] at hv
        subst hv
        refine ⟨fun x hx => Option.some.inj hx ▸ hn, ?_⟩
        simp only [fractionText, hcs, List.append_nil]
      · simp [hr] at h2
    · have : scanFraction (c :: cs) = none := by
        rw [scanFraction.eq_3 _ (by simp) (fun cs' hh => hc (List.cons.inj hh).1)]
      rw [this] at h
      cases h

end Hdb.Proofs
