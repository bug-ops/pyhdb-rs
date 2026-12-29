import Generated.Funs
import Hdb.Model.Calendar
import Hdb.Model.Decimal
import Hdb.Model.Rounding

/-!
# Refinement statements of the extracted kernels

Each statement says that a function Aeneas extracted from `hdbconnect-arrow/src/kernels/`
returns, without panic or overflow, the result of the model in `formal/Hdb/Model/`. They hold
relative to the Charon and Aeneas translation and to the trusted models in `External/`.
-/

open Aeneas Aeneas.Std Result
open hdbconnect_arrow

namespace Hdb.Extracted

/-- The extracted date has the fields of the model date. -/
def absDate (d : kernels.temporal.CivilDate) (m : Hdb.Model.CivilDate) : Prop :=
  d.year.val = m.year ∧ d.month.val = m.month ∧ d.day.val = m.day

/-- The extracted error names the model error. -/
def absErr : kernels.decimal.Inexact → Hdb.Model.Inexact
  | .ScaleLoss => .scaleLoss
  | .Overflow => .overflow

/-- `days_from_civil` returns the model's day number for every valid date. -/
def daysFromCivilRefines : Prop :=
  ∀ (d : kernels.temporal.CivilDate) (m : Hdb.Model.CivilDate), absDate d m →
    kernels.temporal.days_from_civil d ⦃ r => Hdb.Model.daysFromCivil m = some r.val ⦄

/-- `divide_half_even` returns the model's quotient for every `i128` mantissa and every power of
ten up to `10^38`. -/
def divideHalfEvenRefines : Prop :=
  ∀ (a p : Std.I128) (m : Hdb.Model.I128) (k : Hdb.Model.U64) (hk : k.val ≤ 38),
    a.val = m.val → p.val = 10 ^ k.val →
    kernels.decimal.divide_half_even a p ⦃ r => r.val = Hdb.Model.divideHalfEven m k hk ⦄

/-- `rescale_i128` returns the model's value or error for every mantissa and scale difference. -/
def rescaleI128Refines : Prop :=
  ∀ (a : Std.I128) (d : Std.I64) (m : Hdb.Model.I128) (e : Hdb.Model.I64),
    a.val = m.val → d.val = e.val →
    kernels.decimal.rescale_i128 a d ⦃ r => match r with
      | .Ok x => Hdb.Model.rescaleI128 m e = .ok x.val
      | .Err err => Hdb.Model.rescaleI128 m e = .error (absErr err) ⦄

end Hdb.Extracted
