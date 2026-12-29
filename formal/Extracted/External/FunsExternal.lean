module
public import Aeneas
public import Generated.Types

/-!
# TRUSTED models of standard-library functions

Aeneas extracts the kernels but not these seven functions of the Rust standard library that they
call. Each definition below is written by hand and assumed to behave as the Rust function does:
no proof checks that. They are part of the approved L3 statements.
-/

@[expose] public section
open Aeneas Aeneas.Std Result ControlFlow Error
open hdbconnect_arrow

@[rust_fun "core::convert::num::ptr_try_from_impls::{core::convert::TryFrom<usize, u64, core::num::error::TryFromIntError>}::try_from"]
def Usize.Insts.CoreConvertTryFromU64TryFromIntError.try_from (x : Std.U64) :
    Result (core.result.Result Std.Usize core.num.error.TryFromIntError) :=
  match UScalar.tryMkOpt .Usize x.val with
  | some y => Aeneas.Std.Result.ok (.Ok y)
  | none => Aeneas.Std.Result.ok (.Err ())

@[rust_fun "core::num::{i64}::unsigned_abs"]
def core.num.I64.unsigned_abs (x : Std.I64) : Result Std.U64 :=
  ok (Std.U64.ofNatCore x.val.natAbs (by have := x.hBounds; simp at this ⊢; omega))

@[rust_fun "core::num::{i128}::unsigned_abs"]
def core.num.I128.unsigned_abs (x : Std.I128) : Result Std.U128 :=
  ok (Std.U128.ofNatCore x.val.natAbs (by have := x.hBounds; simp at this ⊢; omega))

@[rust_fun "core::num::{i128}::signum"]
def core.num.I128.signum (x : Std.I128) : Result Std.I128 :=
  ok (if x.val > 0 then 1#i128 else if x.val = 0 then 0#i128 else (-1)#i128)

@[rust_fun "core::option::{core::option::Option<@T>}::and_then"]
def core.option.Option.and_then {T U F : Type _}
    (inst : core.ops.function.FnOnce F T (Option U)) : Option T → F → Result (Option U)
  | none, _ => ok none
  | some x, f => inst.call_once f x

@[rust_fun "core::option::{core::option::Option<&'0 @T>}::copied"]
def core.option.OptionShared0T.copied {T : Type _} (_ : core.marker.Copy T) (o : Option T) :
    Result (Option T) := ok o

@[rust_fun "core::result::{core::result::Result<@T, @E>}::ok"]
def core.result.Result.ok {T E : Type _} : core.result.Result T E → Result (Option T)
  | .Ok x => Aeneas.Std.Result.ok (some x)
  | .Err _ => Aeneas.Std.Result.ok none
