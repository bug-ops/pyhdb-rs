import Spec.Kernels

/-!
# Witnesses of the refinement statements

The premises of each statement can hold, the model reaches every kind of result, and the
extracted code, run on concrete arguments, returns what the Rust kernel returns. The last part
exercises the trusted models of `External/`, which nothing else checks.
-/

open Aeneas Aeneas.Std Result
open hdbconnect_arrow

namespace Hdb.Extracted

private def quarter : Hdb.Model.I128 := ⟨25, by decide, by decide⟩
private def large : Hdb.Model.I128 := ⟨10 ^ 38, by decide, by decide⟩
private def diff (x : Int)
    (h : Hdb.Model.Bounded.lo 64 ≤ x ∧ x ≤ Hdb.Model.Bounded.hi 64) : Hdb.Model.I64 :=
  ⟨x, h.1, h.2⟩

/-- The premise of `daysFromCivilRefines` can hold. -/
theorem date_premise_witness :
    ∃ (d : kernels.temporal.CivilDate) (m : Hdb.Model.CivilDate), absDate d m :=
  ⟨⟨2024#i32, 2#i32, 29#i32⟩,
    ⟨2024, 2, 29, by decide, by decide, by decide, by decide, by decide, by decide⟩,
    rfl, rfl, rfl⟩

/-- The premises of `divideHalfEvenRefines` can hold. -/
theorem halfEven_premise_witness :
    ∃ (a p : Std.I128) (m : Hdb.Model.I128) (k : Hdb.Model.U64),
      k.val ≤ 38 ∧ a.val = m.val ∧ p.val = 10 ^ k.val :=
  ⟨25#i128, 10#i128, quarter, ⟨1, by decide⟩, by decide, rfl, rfl⟩

/-- The model of `rescale_i128` returns a value. -/
theorem rescale_ok_witness :
    Hdb.Model.rescaleI128 quarter (diff 1 (by decide)) = .ok 250 := by decide +kernel

/-- The model of `rescale_i128` returns `scaleLoss`. -/
theorem rescale_scaleLoss_witness :
    Hdb.Model.rescaleI128 quarter (diff (-1) (by decide)) = .error .scaleLoss := by decide +kernel

/-- The model of `rescale_i128` returns `overflow`. -/
theorem rescale_overflow_witness :
    Hdb.Model.rescaleI128 large (diff 1 (by decide)) = .error .overflow := by decide +kernel

/-- The extracted `days_from_civil` counts the day before the epoch as -1. -/
theorem code_days_witness :
    kernels.temporal.days_from_civil ⟨1969#i32, 12#i32, 31#i32⟩ ⦃ r => r.val = -1 ⦄ := by
  unfold kernels.temporal.days_from_civil
  simp
  step*
  all_goals simp_all
  all_goals scalar_tac

/-- The extracted `divide_half_even` rounds the negative tie -3.5 to the even -4. -/
theorem code_halfEven_witness :
    kernels.decimal.divide_half_even (-35)#i128 10#i128 ⦃ r => r.val = -4 ⦄ := by
  unfold kernels.decimal.divide_half_even core.num.I128.unsigned_abs core.num.I128.signum
  step* <;> simp_all
  scalar_tac

local macro "run_rescale" : tactic => `(tactic|
  (unfold kernels.decimal.rescale_i128
   rcases System.Platform.numBits_eq with h | h <;>
   simp [h, core.num.I64.unsigned_abs, Usize.Insts.CoreConvertTryFromU64TryFromIntError.try_from,
     core.result.Result.ok, core.option.Option.and_then, core.option.Option.ok_or,
     kernels.decimal.rescale_i128.closure.Insts.CoreOpsFunctionFnOnceTupleUsizeOptionI128.call_once,
     kernels.decimal.rescale_i128.closure_1.Insts.CoreOpsFunctionFnOnceTupleI128OptionI128.call_once,
     kernels.decimal.POWERS_OF_10_I128, core.option.OptionShared0T.copied, UScalar.tryMkOpt,
     UScalar.check_bounds, core.slice.Slice.get, Array.to_slice, lift] <;>
   step* <;> simp_all <;> scalar_tac))

/-- The extracted `rescale_i128` divides exactly. -/
theorem code_rescale_ok_witness :
    kernels.decimal.rescale_i128 (-350)#i128 (-1)#i64 ⦃ r => r = .Ok (-35)#i128 ⦄ := by
  run_rescale

/-- The extracted `rescale_i128` refuses to drop a nonzero digit. -/
theorem code_rescale_scaleLoss_witness :
    kernels.decimal.rescale_i128 (-35)#i128 (-1)#i64 ⦃ r => r = .Err .ScaleLoss ⦄ := by
  run_rescale

/-- The extracted `rescale_i128` reports a power of ten beyond its table as overflow. -/
theorem code_rescale_overflow_witness :
    kernels.decimal.rescale_i128 1#i128 39#i64 ⦃ r => r = .Err .Overflow ⦄ := by
  run_rescale

end Hdb.Extracted
