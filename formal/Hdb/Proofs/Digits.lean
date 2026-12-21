import Hdb.Spec.Temporal

/-!
# Proofs: Fixed-width digit lists

`takeDigits` reads a zero-padded decimal and `padDigits` writes one. The two lemmas that matter
are `takeDigits_pad` (reading what was written gives the value) and `takeDigits_inv` (anything
the reader accepts is the written form of its value). Both go by induction on the width, using
the leading-digit form `padDigits_succ_cons` of the writer.
-/

namespace Hdb.Proofs
open Hdb.Model Hdb.Spec

/-- `digitChar` only looks at the last decimal digit. -/
theorem digitChar_mod (n : Nat) : digitChar (n % 10) = digitChar n := by
  unfold digitChar
  rw [Nat.mod_mod]

/-- The reader recovers the value of a written digit. -/
theorem digitVal_digitChar (n : Nat) : digitVal? (digitChar n) = some (n % 10) := by
  have h : n % 10 < 10 := Nat.mod_lt _ (by decide)
  unfold digitChar
  have all : ∀ k, k < 10 → digitVal? (Char.ofNat (48 + k)) = some k := by decide
  exact all _ h

/-- A character the reader accepts is the written form of its value. -/
theorem digitChar_of_digitVal (c : Char) (k : Nat) (h : digitVal? c = some k) :
    c = digitChar k ∧ k < 10 := by
  unfold digitVal? at h
  split at h
  · rename_i hc
    cases h
    obtain ⟨h1, h2⟩ := hc
    have a1 : 48 ≤ c.toNat := h1
    have a2 : c.toNat ≤ 57 := h2
    have h0 : '0'.toNat = 48 := rfl
    rw [h0]
    refine ⟨?_, by omega⟩
    have : (c.toNat - 48) % 10 = c.toNat - 48 := Nat.mod_eq_of_lt (by omega)
    unfold digitChar
    rw [this, show 48 + (c.toNat - 48) = c.toNat by omega]
    exact (Char.ofNat_toNat c).symm
  · cases h

/-- The writer with the leading digit first. -/
theorem padDigits_succ_cons (w n : Nat) :
    padDigits (w + 1) n = digitChar (n / 10 ^ w) :: padDigits w n := by
  induction w generalizing n with
  | zero => simp [padDigits]
  | succ w ih =>
    rw [padDigits, ih (n / 10), padDigits]
    have : n / 10 / 10 ^ w = n / 10 ^ (w + 1) := by
      rw [Nat.div_div_eq_div_mul, Nat.mul_comm, ← Nat.pow_succ]
    rw [this]
    rfl

/-- The writer only depends on the value modulo `10^w`. -/
theorem padDigits_mod (w n : Nat) : padDigits w n = padDigits w (n % 10 ^ w) := by
  induction w generalizing n with
  | zero => rfl
  | succ w ih =>
    rw [padDigits, padDigits, ih (n / 10)]
    have h1 : n % 10 ^ (w + 1) / 10 = n / 10 % 10 ^ w := by
      rw [Nat.pow_succ, Nat.mul_comm, Nat.mod_mul_right_div_self]
    have h2 : digitChar (n % 10 ^ (w + 1)) = digitChar n := by
      rw [← digitChar_mod (n % 10 ^ (w + 1)), ← digitChar_mod n]
      congr 1
      exact Nat.mod_mod_of_dvd n ⟨10 ^ w, by rw [Nat.pow_succ, Nat.mul_comm]⟩
    rw [h1, h2]

/-- Reading what the writer wrote gives its value and leaves the rest. -/
theorem takeDigits_pad (w acc n : Nat) (rest : List Char) :
    takeDigits w acc (padDigits w n ++ rest) = some (acc * 10 ^ w + n % 10 ^ w, rest) := by
  induction w generalizing acc with
  | zero => simp [takeDigits, padDigits, Nat.mod_one]
  | succ w ih =>
    rw [padDigits_succ_cons, List.cons_append, takeDigits, digitVal_digitChar]
    simp only [Option.bind_some]
    rw [ih]
    have h := Nat.mod_mul (x := n) (a := 10 ^ w) (b := 10)
    rw [Nat.pow_succ, h]
    congr 2
    rw [Nat.add_mul]
    ac_rfl

/-- Whatever the reader accepts is the written form of the value it read. -/
theorem takeDigits_inv (w acc : Nat) (cs : List Char) (v : Nat) (rest : List Char)
    (h : takeDigits w acc cs = some (v, rest)) :
    ∃ n, n < 10 ^ w ∧ v = acc * 10 ^ w + n ∧ cs = padDigits w n ++ rest := by
  induction w generalizing acc cs with
  | zero =>
    simp only [takeDigits, Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    exact ⟨0, by decide, by simp, by simp [padDigits]⟩
  | succ w ih =>
    cases cs with
    | nil => simp [takeDigits] at h
    | cons c cs' =>
      simp only [takeDigits] at h
      cases hv : digitVal? c with
      | none => simp [hv] at h
      | some k =>
        simp only [hv, Option.bind_some] at h
        obtain ⟨hc, hk⟩ := digitChar_of_digitVal c k hv
        obtain ⟨n', hn', hv', hcs⟩ := ih _ _ h
        have hA : 0 < 10 ^ w := Nat.pow_pos (by decide)
        have hkA : k * 10 ^ w ≤ 9 * 10 ^ w := Nat.mul_le_mul_right _ (by omega)
        have hpow : 10 ^ (w + 1) = 10 ^ w * 10 := Nat.pow_succ _ _
        refine ⟨k * 10 ^ w + n', by omega, ?_, ?_⟩
        · rw [hv', hpow, Nat.add_mul]
          ac_rfl
        · have hdiv : (k * 10 ^ w + n') / 10 ^ w = k := by
            rw [Nat.mul_comm, Nat.mul_add_div hA, Nat.div_eq_of_lt hn', Nat.add_zero]
          have hmod : (k * 10 ^ w + n') % 10 ^ w = n' := by
            rw [Nat.add_comm, Nat.add_mul_mod_self_right, Nat.mod_eq_of_lt hn']
          rw [padDigits_succ_cons, hdiv, padDigits_mod w (k * 10 ^ w + n'), hmod, hc, hcs]
          rfl

end Hdb.Proofs
