import Spec.Kernels

/-! # `days_from_civil` refines its model -/

open Aeneas Aeneas.Std Result
open hdbconnect_arrow

namespace Hdb.Extracted

private theorem tdiv_cases (x k : Int) (_hk : 0 < k) :
    x.tdiv k = if 0 ≤ x then x / k else -((-x) / k) := by
  split
  · rename_i h
    exact Int.tdiv_eq_ediv_of_nonneg h
  · rename_i h
    rw [← Int.tdiv_eq_ediv_of_nonneg (by omega : 0 ≤ -x), Int.neg_tdiv, Int.neg_neg]

/-- Rewrites the truncating divisions of the Rust code into the divisions `omega` decides. -/
local macro "norm" : tactic =>
  `(tactic| simp only [tdiv_cases _ 4 (by decide), tdiv_cases _ 5 (by decide),
    tdiv_cases _ 100 (by decide), tdiv_cases _ 400 (by decide)] at *)

set_option maxHeartbeats 8000000 in
-- one `omega` call per overflow obligation, over the whole chain of divisions
/-- `days_from_civil` returns the model's day number for every valid date. -/
theorem daysFromCivil_refines : daysFromCivilRefines := by
  intro d m ⟨hy, hm, hd⟩
  have h1 := m.year_pos
  have h2 := m.year_le
  have h3 := m.month_pos
  have h4 := m.month_le
  have h5 := m.day_pos
  have h6 : m.day ≤ 31 := by
    have := m.day_le
    unfold Hdb.Model.monthLen at this
    split at this <;> (try split at this) <;> omega
  unfold kernels.temporal.days_from_civil
  by_cases hc : d.month.val ≤ 2
  · have c1 : d.month ≤ 2#i32 := by scalar_tac
    have c2 : ¬ d.month > 2#i32 := by scalar_tac
    have c3 : m.month ≤ 2 := by omega
    have c4 : ¬ m.month > 2 := by omega
    simp only [c1, c2, ite_true, ite_false]
    step*
    all_goals norm
    all_goals first
      | scalar_tac
      | (unfold Hdb.Model.daysFromCivil
         simp only [c3, c4, ite_true, ite_false]
         rw [ite_eq_left (by omega)]
         congr 1
         omega)
  · have c1 : ¬ d.month ≤ 2#i32 := by scalar_tac
    have c2 : d.month > 2#i32 := by scalar_tac
    have c3 : ¬ m.month ≤ 2 := by omega
    have c4 : m.month > 2 := by omega
    simp only [c1, c2, ite_true, ite_false, bind_ok]
    step*
    all_goals norm
    all_goals first
      | scalar_tac
      | (unfold Hdb.Model.daysFromCivil
         simp only [c3, c4, ite_true, ite_false]
         rw [ite_eq_left (by omega)]
         congr 1
         omega)

end Hdb.Extracted
