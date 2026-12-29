import Spec.Kernels

/-! # `rescale_i128` refines its model -/

open Aeneas Aeneas.Std Result
open hdbconnect_arrow

namespace Hdb.Extracted

/-- The extracted table holds the powers of ten in order. -/
private theorem table_values :
    kernels.decimal.POWERS_OF_10_I128.val.map (·.val) = (List.range 39).map (fun n => (10 : Int) ^ n) := by
  simp [kernels.decimal.POWERS_OF_10_I128]
  decide

private theorem table_length : kernels.decimal.POWERS_OF_10_I128.val.length = 39 := by
  have := congrArg List.length table_values
  simp only [List.length_map, List.length_range] at this
  exact this

private theorem i128_range :
    Hdb.Model.Bounded.lo 128 = I128.min ∧ Hdb.Model.Bounded.hi 128 = I128.max := by
  simp [Hdb.Model.Bounded.lo, Hdb.Model.Bounded.hi, I128.min, I128.max, I128.numBits]

/-- The lookup of a power of ten, as the extracted code chains it, is a lookup in the table. -/
private theorem power_eq {α : Type} (u : Std.U64) (rest : Option Std.I128 → Result α) :
    (do
      let r ← Usize.Insts.CoreConvertTryFromU64TryFromIntError.try_from u
      let o ← core.result.Result.ok r
      let power ← core.option.Option.and_then
        kernels.decimal.rescale_i128.closure.Insts.CoreOpsFunctionFnOnceTupleUsizeOptionI128 o ()
      rest power) = rest kernels.decimal.POWERS_OF_10_I128.val[u.val]? := by
  unfold Usize.Insts.CoreConvertTryFromU64TryFromIntError.try_from
  unfold UScalar.tryMkOpt
  split
  · rename_i h
    split at h
    · cases h
      simp [core.result.Result.ok, core.option.Option.and_then, core.option.OptionShared0T.copied,
        kernels.decimal.rescale_i128.closure.Insts.CoreOpsFunctionFnOnceTupleUsizeOptionI128.call_once,
        core.slice.Slice.get, Array.to_slice, lift]
    · cases h
  · rename_i h
    split at h
    · cases h
    · rename_i bounds
      have big : kernels.decimal.POWERS_OF_10_I128.val.length ≤ u.val := by
        rw [table_length]
        simp [UScalar.check_bounds] at bounds
        rcases System.Platform.numBits_eq with p | p <;> simp [p] at bounds <;> omega
      simp [core.result.Result.ok, core.option.Option.and_then, List.getElem?_eq_none big]

/-- `rescale_i128` returns the model's value or error, without panic or overflow. -/
theorem rescaleI128_refines : rescaleI128Refines := by
  intro a d m e ha hd
  unfold kernels.decimal.rescale_i128 Hdb.Model.rescaleI128
  rw [← ha, ← hd]
  by_cases zero : a = 0#i128
  · subst zero
    simp
  have zero' : a.val ≠ 0 := by
    intro h; apply zero; scalar_tac
  simp only [zero, zero', ite_false, core.num.I64.unsigned_abs, bind_ok, power_eq,
    U64.ofNatCore_val_eq]
  have len := table_length
  by_cases small : d.val.natAbs ≤ 38
  · have inside : d.val.natAbs < kernels.decimal.POWERS_OF_10_I128.val.length := by omega
    obtain ⟨q, hq, value⟩ : ∃ q, kernels.decimal.POWERS_OF_10_I128.val[d.val.natAbs]? = some q ∧
        q.val = 10 ^ d.val.natAbs := by
      refine ⟨_, List.getElem?_eq_getElem inside, ?_⟩
      have := congrArg (·[d.val.natAbs]?) table_values
      simpa [inside, show d.val.natAbs < 39 by omega] using this
    have positive : 0 < q.val := by rw [value]; positivity
    rw [hq]
    by_cases up : 0 ≤ d.val
    · have up' : d ≥ 0#i64 := by scalar_tac
      simp only [up, up', small, ite_true, core.option.Option.and_then,
        kernels.decimal.rescale_i128.closure_1.Insts.CoreOpsFunctionFnOnceTupleI128OptionI128.call_once,
        bind_ok, ← value]
      have mul := I128.checked_mul_bv_spec a q
      unfold I128.checked_mul
      cases product : core.num.checked_mul_IScalar a q with
      | none =>
        rw [product] at mul
        have : Hdb.Model.fitsBits 128 (a.val * q.val) = false := by
          simp only [Hdb.Model.fitsBits, i128_range, decide_eq_false_iff_not]
          exact mul
        simp [core.option.Option.ok_or, Hdb.Model.narrowBits, this, absErr]
      | some z =>
        rw [product] at mul
        obtain ⟨low, high, result, -⟩ := mul
        have : Hdb.Model.fitsBits 128 (a.val * q.val) = true := by
          simp only [Hdb.Model.fitsBits, i128_range, decide_eq_true_eq]
          exact ⟨low, high⟩
        simp [core.option.Option.ok_or, Hdb.Model.narrowBits, this, result]
    · have up' : ¬ d ≥ 0#i64 := by scalar_tac
      simp only [up, up', small, ite_true, ite_false, ← value]
      step as ⟨r, hr⟩
      by_cases exact : a.val.tmod q.val = 0
      · have : r = 0#i128 := by scalar_tac
        simp only [this, exact, ite_true]
        step as ⟨x, hx⟩
        simp [hx]
      · have : r ≠ 0#i128 := by
          intro h; apply exact; rw [← hr, h]; rfl
        simp [this, exact, absErr]
  · have outside : kernels.decimal.POWERS_OF_10_I128.val.length ≤ d.val.natAbs := by omega
    rw [List.getElem?_eq_none outside]
    by_cases up : 0 ≤ d.val
    · have up' : d ≥ 0#i64 := by scalar_tac
      simp [up, up', small, core.option.Option.and_then, core.option.Option.ok_or, absErr]
    · have up' : ¬ d ≥ 0#i64 := by scalar_tac
      simp [up, up', small, absErr]

end Hdb.Extracted
