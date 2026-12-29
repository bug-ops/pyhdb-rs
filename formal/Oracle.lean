import Lean.Data.Json
import Hdb.Model.Decimal
import Hdb.Model.Temporal
import Hdb.Model.DecimalParameter

/-!
# Differential-testing oracle

JSON Lines server over `Hdb.Model`. A request is `{"op": ..., "input": ...}`; the answer is
`{"ok": ...}` or `{"error": ...}` (a protocol or precondition failure, which fails the test).
Integers cross the wire as JSON strings `-?[0-9]+` because `i128` and big mantissas exceed JSON
numbers; precisions and scales are JSON numbers. Ops: `rescale`, `round_half_even`, `convert`,
`parse_temporal`, `parse_decimal`, `shortened`, `fit_floating`, `fit_fixed`, `driver_encode`, `timestamp_micros`.
-/

open Lean Hdb.Model

/-- Reads the field `key` of `obj` as an integer written as a decimal string `-?[0-9]+`. -/
def intField (obj : Json) (key : String) : Except String Int := do
  let s ← obj.getObjValAs? String key
  let digits := if s.startsWith "-" then s.drop 1 else s
  if digits.isEmpty || !digits.all Char.isDigit then throw s!"{key}: not an integer string: {s}"
  match s.toInt? with
  | some n => pure n
  | none => throw s!"{key}: not an integer string: {s}"

/-- Reads the field `key` as a signed `bits`-bit integer. -/
def boundedField (bits : Nat) (obj : Json) (key : String) : Except String (Bounded bits) := do
  match Bounded.ofInt? bits (← intField obj key) with
  | some b => pure b
  | none => throw s!"{key}: does not fit {bits} bits"

/-- Reads the field `key` as an unsigned 64-bit integer. -/
def u64Field (obj : Json) (key : String) : Except String U64 := do
  let n ← intField obj key
  if h : 0 ≤ n ∧ n < 2 ^ 64 then pure ⟨n.toNat, by omega⟩ else throw s!"{key}: not a u64"

/-- The wire form of a decimal outcome. -/
def outcomeJson : Except Inexact Int → Json
  | .ok v => Json.mkObj [("value", Json.str (toString v))]
  | .error .scaleLoss => Json.mkObj [("inexact", Json.str "scale_loss")]
  | .error .overflow => Json.mkObj [("inexact", Json.str "overflow")]

/-- The wire form of a temporal outcome. -/
def temporalJson : Except TemporalError Int → Json
  | .ok v => Json.mkObj [("value", Json.str (toString v))]
  | .error .malformed => Json.mkObj [("invalid", Json.str "malformed")]
  | .error .invalidDate => Json.mkObj [("invalid", Json.str "date")]
  | .error .invalidTime => Json.mkObj [("invalid", Json.str "time")]
  | .error .outOfRange => Json.mkObj [("invalid", Json.str "range")]

/-- `rescale`: one of the three rescale kernels on a mantissa and an `i64` exponent. -/
def rescaleOp (input : Json) : Except String Json := do
  let kernel ← input.getObjValAs? String "kernel"
  let d ← boundedField 64 input "d"
  match kernel with
  | "i128" => pure (outcomeJson (rescaleI128 (← boundedField 128 input "m") d))
  | "to_i128" => pure (outcomeJson (rescaleToI128 (← intField input "m") d))
  | "to_i256" => pure (outcomeJson (rescaleToI256 (← intField input "m") d))
  | other => throw s!"unknown rescale kernel: {other}"

/-- `round_half_even`: `m / 10^k` rounded half to even. -/
def roundOp (input : Json) : Except String Json := do
  let result := roundHalfEven (← intField input "m") (← u64Field input "k")
  pure (Json.mkObj [("value", Json.str (toString result))])

/-- Reads a validated column configuration `{"precision": p, "scale": s}`. -/
def configOf (obj : Json) : Except String DecimalConfig := do
  let p ← obj.getObjValAs? Nat "precision"
  let s ← obj.getObjValAs? Nat "scale"
  if h : 1 ≤ p ∧ p ≤ 38 ∧ s ≤ p then pure ⟨p, s, h.1, h.2.1, h.2.2⟩
  else throw s!"invalid decimal configuration: precision {p}, scale {s}"

/-- `convert`: a HANA decimal `m * 10^-e` converted for a `Decimal128` or `Decimal256` column. -/
def convertOp (input : Json) : Except String Json := do
  let rounding ← match ← input.getObjValAs? String "rounding" with
    | "exact" => pure Rounding.exact
    | "half_even" => pure Rounding.halfEven
    | other => throw s!"unknown rounding: {other}"
  let m ← intField input "m"
  let e ← boundedField 64 input "e"
  match ← input.getObjVal? "column" with
  | .str "decimal256" => pure (outcomeJson (convert256 rounding m e))
  | .str other => throw s!"unknown column: {other}"
  | .obj _ =>
    let config ← configOf (← (← input.getObjVal? "column").getObjVal? "decimal128")
    pure (outcomeJson (convert128 config rounding m e))
  | _ => throw "column: expected \"decimal256\" or {\"decimal128\": ...}"

/-- `parse_temporal`: the strict parser of `kind` on `text`, which may be any string. -/
def temporalOp (input : Json) : Except String Json := do
  let text := (← input.getObjValAs? String "text").toList
  match ← input.getObjValAs? String "kind" with
  | "date" => pure (temporalJson (parseDate text))
  | "time" => pure (temporalJson (parseTime text))
  | "datetime" => pure (temporalJson (parseDatetime text))
  | other => throw s!"unknown temporal kind: {other}"

/-- `timestamp_micros`: the microsecond timestamp of a datetime label, which may be any string. -/
def timestampMicrosOp (input : Json) : Except String Json := do
  let text := (← input.getObjValAs? String "text").toList
  pure (temporalJson (parseTimestampMicros text))

/-- Reads the field `key` of `obj` as a number that fits `bits` signed bits. -/
def smallField (bits : Nat) (obj : Json) (key : String) : Except String (Bounded bits) := do
  let n ← obj.getObjValAs? Int key
  match Bounded.ofInt? bits n with
  | some b => pure b
  | none => throw s!"{key}: does not fit {bits} bits"

/-- Reads a decimal number `{"int": "<integer>", "scale": "<i64>"}` from `obj`. -/
def decField (obj : Json) : Except String Dec := do
  pure ⟨← intField obj "int", ← boundedField 64 obj "scale"⟩

/-- The wire form of a bind error. -/
def bindErrorJson : BindError → Json
  | .notANumber => Json.mkObj [("bind_error", Json.str "not_a_number")]
  | .outOfRange => Json.mkObj [("bind_error", Json.str "out_of_range")]
  | .corrupted => Json.mkObj [("bind_error", Json.str "corrupted")]

/-- The wire form of the fit of a number to a parameter. -/
def fitJson : Except BindError Fit → Json
  | .ok .asIs => Json.mkObj [("fit", Json.str "as_is")]
  | .ok .zero => Json.mkObj [("fit", Json.str "zero")]
  | .ok (.shortened text) => Json.mkObj [("shortened", Json.str (String.ofList text))]
  | .error e => bindErrorJson e

/-- `parse_decimal`: `BigDecimal::from_str` on any text. -/
def parseDecimalOp (input : Json) : Except String Json := do
  let text := (← input.getObjValAs? String "text").toList
  match parseDec? text with
  | some n =>
    pure (Json.mkObj [("value", Json.mkObj [("int", Json.str (toString n.int)),
      ("scale", Json.str (toString n.scale.val))])])
  | none => pure (bindErrorJson .notANumber)

/-- `shortened`: the short text of a decimal text, which may be any string. -/
def shortenedOp (input : Json) : Except String Json := do
  let text := (← input.getObjValAs? String "text").toList
  match shortened text with
  | some short => pure (Json.mkObj [("text", Json.str (String.ofList short))])
  | none => pure (bindErrorJson .notANumber)

/-- `fit_floating`: the fit of a number to a floating `DECIMAL`. -/
def fitFloatingOp (input : Json) : Except String Json := do
  pure (fitJson (fitFloating (← decField input)))

/-- `fit_fixed`: the fit of a number to a `FIXED8`, `FIXED12` or `FIXED16` parameter. -/
def fitFixedOp (input : Json) : Except String Json := do
  let width ← match ← input.getObjValAs? String "width" with
    | "fixed8" => pure FixedWidth.fixed8
    | "fixed12" => pure FixedWidth.fixed12
    | "fixed16" => pure FixedWidth.fixed16
    | other => throw s!"unknown fixed width: {other}"
  pure (fitJson (fitFixed (← decField input) width (← smallField 16 input "param_scale")))

/-- `driver_encode`: the 16 bytes the driver writes for a number, or why it refuses. -/
def driverEncodeOp (input : Json) : Except String Json := do
  match driverEncode (← decField input) with
  | .ok w => pure (Json.mkObj [("wire", Json.arr (w.bytes.map fun (b : Nat) => (Json.num (b : JsonNumber))).toArray)])
  | .error .exponentOutOfRange => pure (Json.mkObj [("invalid", Json.str "exponent_range")])

/-- Runs one model operation on its JSON input. Every op the trace lists is a case here. -/
def handle : String → Json → Except String Json
  | "rescale", input => rescaleOp input
  | "round_half_even", input => roundOp input
  | "convert", input => convertOp input
  | "parse_temporal", input => temporalOp input
  | "parse_decimal", input => parseDecimalOp input
  | "shortened", input => shortenedOp input
  | "fit_floating", input => fitFloatingOp input
  | "fit_fixed", input => fitFixedOp input
  | "driver_encode", input => driverEncodeOp input
  | "timestamp_micros", input => timestampMicrosOp input
  | op, _ => throw s!"unknown op: {op}"

/-- Answers one request line `{"op": ..., "input": ...}` with `{"ok": ...}` or `{"error": ...}`. -/
def respond (line : String) : Json :=
  let result : Except String Json := do
    let req ← Json.parse line
    let op ← req.getObjValAs? String "op"
    handle op ((req.getObjVal? "input").toOption.getD Json.null)
  match result with
  | .ok out => Json.mkObj [("ok", out)]
  | .error err => Json.mkObj [("error", Json.str err)]

-- the outermost IO loop: it ends at EOF and is the only `partial` definition
/-- Reads JSON Lines from stdin until EOF and writes one reply line per request. -/
partial def serve (stdin stdout : IO.FS.Stream) : IO Unit := do
  let line ← stdin.getLine
  if line.isEmpty then return
  stdout.putStrLn (respond line).compress
  stdout.flush
  serve stdin stdout

/-- Entry point of the oracle executable. -/
def main : IO Unit := do
  serve (← IO.getStdin) (← IO.getStdout)
