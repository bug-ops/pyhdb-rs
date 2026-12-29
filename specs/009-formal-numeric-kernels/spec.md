---
aliases:
  - Formal Numeric Kernels
tags:
  - sdd
  - spec
  - formal
  - arrow
created: 2026-12-21
status: permanent
related:
  - "[[constitution]]"
  - "[[004-arrow-conversion/spec|004 Arrow conversion]]"
  - "[[009-formal-numeric-kernels/plan|plan]]"
  - "[[009-formal-numeric-kernels/tasks|tasks]]"
---

# Feature: Formal verification of numeric and temporal kernels (#411, #417, #419)

> [!info] Metadata
> **Issues**: #411 (phase 1: D1-D4, T1-T3), #417 (phase 2: D5-D7, the DECIMAL parameter checks), #419 (the hybrid calendar of HANA date labels); L3 for `days_from_civil`, `divide_half_even` and `rescale_i128` (#418)
> **Extends**: [[004-arrow-conversion/spec|004]], [[005-python-dbapi/spec|005]]
> **Baseline**: version 0.6.0, `hdbconnect_impl` 0.33.0, `bigdecimal` 0.4.11
> **Evidence**: no live SAP HANA was available. Display formats (A1), the calendar (A2) and the server side of the wire format (A7) are established by reading and by offline ports of the upstream code; they are not observed on a server.

## 1. Overview

### Problem Statement

The decimal rescale and rounding kernels and the temporal parsers of `hdbconnect-arrow` decide whether a HANA value is stored, rounded, rejected or silently altered. Past defects in exactly this code (#299, #317, #319, #347) shipped silent corruption or panics even though the code had unit and property tests. Tests sample inputs; the kernels have total input/output relations that can be stated and proved.

Reading the temporal parsers for this work found three defects, now settled by a stricter grammar (section 6): a day-0 / `u32` wrap in the civil-day computation, silent normalization of out-of-range fields (`24:00:00`, impossible dates), and a fraction that is not digits being read as zero (`unwrap_or(0)`) plus a char-boundary panic on multibyte fractions.

### Goal

The decimal and temporal kernels have machine-checked specifications (Lean 4, level L2: statements and proofs), an executable Lean model that the Rust kernels are differentially tested against, and a CI gate that rejects a change that breaks either.

### Out of Scope

> [!warning] Deferred
> - **L3** beyond `days_from_civil`, `divide_half_even` and `rescale_i128` (see section 3): panic-freedom of the other Rust kernels is evidenced by types and differential tests only.
> - Float text overflow (`float_text_overflows`, the range check of `REAL` and `DOUBLE` text): not modelled; #417 asks for the `DECIMAL` checks only.
> - The removal of the 112-bit workaround once the driver encodes 113 bits (#394): the model states the present behaviour (A7); the constants `mantissaBits` and `intactBits` change with it.

Also out of this spec: the Arrow type mapping. The Python and Arrow binding layers that use the date kernel are specified by deltas to [[004-arrow-conversion/spec|004]] and [[005-python-dbapi/spec|005]]; this spec holds the kernels and their proofs.

## 2. User Stories

### US-001: Trusted conversion

AS A data engineer reading DECIMAL and date/time columns
I WANT the conversion kernels to be proved correct against an independent specification
SO THAT a value is never silently altered, wrapped or mis-rounded

```
GIVEN a change to a kernel or to the model/spec
WHEN CI runs
THEN a failed proof, a statement not approved, or a Rust/model divergence on any generated input fails the build
```

### US-002: Loud rejection

AS A maintainer
I WANT temporal text that is not a valid ISO value to be an error
SO THAT no invalid Time64 or shifted date reaches Arrow

```
GIVEN a temporal value whose text is not a valid ISO date, time or timestamp
WHEN it is converted
THEN a typed conversion error is returned and nothing is normalized or defaulted
```

## 3. Functional Requirements

Each requirement below is tagged `Formal` (kind `algorithm`), target L2. The default limit is 3 formal requirements per feature; this feature has 10 (7 from #411, 3 from #417) and justifies each (user-requested in #411 and #417, plus the defect history they cite: #299, #317, #319, #347, #379, #387, #390, #391). Common basis: every statement is a crisp total input/output relation on a pure function, already isolated in `kernels/`, and the failure mode it guards (silent corruption, a panic, a broken connection) is expensive.

> [!note] Why FR-009-006 goes over the limit once more
> D6 formalizes behaviour that is not ours: the encoder of the driver. That is justified because the encoder is pinned (`hdbconnect_impl` 0.33.0), vendored as a port in the `hdbconnect-formal-tests` crate and compared with the Lean `driverEncode` on the same generators (`driver_encode` oracle op), so only the server-side truncation to 112 bits (A7) remains an assumption.

### Decimal kernels

### FR-009-001

WHEN a decimal mantissa and exponent are rescaled to a target scale by `rescale_i128`, `rescale_to_i128` or `rescale_to_i256` THE SYSTEM SHALL return the exact rescaled value if it is an integer that fits the target width, `scale_loss` if the exact value is not an integer, and `overflow` if it is an integer that does not fit; it SHALL NOT wrap, truncate or panic for any `i64` exponent, including `i64::MIN` and `i64::MAX`. The statements cover big-integer mantissas of at most 2^32-1 bits (A5).

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (D1): user-requested in #411; defects #319, #347.
**Property**: for every mantissa (`i128` for the `i128` kernel, any integer with `bitLen m.natAbs <= 4294967295` for the others, see A5) and every `i64` exponent, the outcome equals `specRescale`, defined from the exact rational value; `overflow` implies a non-zero mantissa and an exponent that cannot fit. The big-integer statements (`rescaleToI128Exact`, `rescaleToI256Exact`, `rescaleBigSound`) carry the mantissa-size hypothesis; the `i128`-typed statement does not.

### FR-009-002

WHEN the same mantissa and exponent are rescaled through the `i128` path and through the big-integer path THE SYSTEM SHALL return the same outcome after narrowing to the target width.

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (D2): user-requested in #411; #319 (the two paths were covered only by a property test).
**Property**: for every `i128` mantissa and `i64` exponent, `rescaleI128 m d` equals `rescaleBig m d` narrowed to `i128`, and likewise for `i256`.

### FR-009-003

WHEN a value is rounded by `round_half_even` or `divide_half_even` by `10^k` THE SYSTEM SHALL return the integer nearest to the exact quotient, choosing the even integer on a tie. The statements cover big-integer mantissas of at most 2^32-1 bits (A5).

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (D3): user-requested in #411; #319 (the rounding path was added after the first fix).
**Property**: for every integer mantissa with `bitLen m.natAbs <= 4294967295` (A5) the result satisfies `RoundsHalfEven` (nearest, tie to even); that relation has at most one solution; the floor-based reference `rhe`, which FR-009-004 builds `halfEvenAt` on, is itself a nearest-with-ties-to-even quotient (`rheRoundsHalfEven`: `RoundsHalfEven m p (rhe m p)` for every `p > 0`, no size hypothesis); and the `i128` divider agrees with the big-integer one and fits `i128` for `k <= 38` (an `i128`-typed statement, no size hypothesis).

### FR-009-004

WHEN a DECIMAL value is converted for a `Decimal128(p, s)` or `Decimal256(76, 38)` column THE SYSTEM SHALL, under `DecimalRounding::Exact`, return the value only if it is exactly representable and fits precision `p`, reporting `scale_loss` or `overflow` otherwise; and under `DecimalRounding::HalfEven`, never report `scale_loss`, and return the half-even rounding of the value at scale `s` if its magnitude is below `10^p`, else `overflow`. The statements cover big-integer mantissas of at most 2^32-1 bits (A5).

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (D4): user-requested in #411; #299, #319, #347.
**Property**: `convert128Exact`/`convert256Exact` are a trichotomy over `SameValue`; `convert128HalfEven`/`convert256HalfEven` are equations against `halfEvenAt`, a reference built on the floor-based `rhe` and defined independently of the model; the theorem `rheRoundsHalfEven` ties `rhe` to `RoundsHalfEven`, and a reviewer reads the `rhe` definition directly. All four carry the hypothesis `bitLen m.natAbs <= 4294967295` on the mantissa (A5).

### DECIMAL parameter checks

> [!info] Names
> `shortened`, `fit_floating`, `fit_fixed` and `check` are the functions of `kernels/decimal_parameter.rs`, the pure core of `DecimalParameter` (`types/decimal_parameter.rs` keeps the public type, the `TypeId` mapping and the re-exported `DecimalFit` and `DecimalBindError`). "The driver" is `hdbconnect_impl` 0.33.0.

### FR-009-005

WHEN the text of a number is checked for a `DECIMAL` parameter THE SYSTEM SHALL hand text of at most 64 bytes on unchanged, and SHALL shorten longer text in one pass to a number of at most 64 bytes that every parameter layout treats exactly like the long text, refusing it as not a number exactly when `BigDecimal::from_str` would.

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (D5): user-requested in #417; the driver parses a number in time quadratic in its length, and #379, #387, #390 and #391 escaped property tests.
**Property**:
- `shortenedPlain`: a text of at most 64 bytes (`str::len`, not characters) is returned as it is.
- `shortenedIffParses`: for a longer text, `shortened` refuses it exactly when `parseDec?` (the grammar of `BigDecimal::from_str`, A6) refuses it.
- `shortenedPreservesFit`: for a longer text `t` with short text `s`, both parse, `fit_floating` and `fit_fixed` agree on them for every layout, a floating number bound as it is has the same value in both, and for a fixed layout bound as it is the units cut at the parameter scale are the same; 40 significant digits and a sticky digit are enough for every decision. `Cow::Owned` always replaces a longer text, so an accepted number is bound as the short text.
- `shortenedIsShort`: the result of `shortened` is at most 64 bytes, which keeps the driver's parse linear.
- `renderSciParses`: the text `"{mantissa}e{exponent}"` that `Shortened` carries parses back to that number whenever its scale is an `i64`.

> [!info] Status
> FR-009-005..007 are proved at L2: statements approved, every proof checked by the gate, no `sorry`.

> [!info] Sign after a leading point
> `BigDecimal::from_str` accepts a sign right after a leading point (`.-5`, `.+5`) and counts it as one fractional position. `shortened` takes that sign and scans the rest with the point already seen and one fractional position, so a long text of that form is shortened to a number with the same sign and scale. The statements of this requirement are unchanged; the model `shortenedLong` and the Rust `shortened` carry the rule.

> [!warning] Exponent cap
> The output exponent of `shortened` is capped at `i64::MAX`. Without the cap, a long text with more than 41 significant digits and an exponent near `i64::MAX` is shortened to a text whose scale leaves the `i64` range: `BigDecimal::from_str` refuses it, `check` answers `NotANumber`, and the long text itself, which parses, is `OutOfRange`. The cap changes no result except that one error kind and is required by `shortenedPreservesFit`.

### FR-009-006

WHEN a number is checked for a floating `DECIMAL` parameter THE SYSTEM SHALL bind it as it is exactly when the driver sends it intact (after its trailing zeros are removed the mantissa has at most 112 bits and the exponent lies in -6143..=6144); SHALL bind `0` for a zero whose exponent the driver cannot encode; SHALL refuse it as `Corrupted` when the driver would not truncate it, yet send another number; SHALL bind the finest cut that arrives intact when the driver would truncate it anyway; and SHALL refuse it as `OutOfRange` otherwise. It SHALL NOT refuse a number as not a number: that is decided by the parse.

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (D6): user-requested in #417; the driver finds a number it cannot encode only while it writes the request, which breaks the connection (#390). Related: #394 (D6 is the specification for removing the 112-bit workaround).
**Property**: the statements are about the driver model `driverEncode` of `hdbconnect_impl::big_decimal_to_wire_decimal` (113-bit mantissa, trailing zeros stripped, truncation by one digit while above 113 bits, exponent check) and about what arrives (the mantissa without its highest bit, A7), never about `fit_floating` itself:
- `fitFloatingAsIs`: `AsIs` iff the driver encodes the number and the number that arrives equals it.
- `fitFloatingCorrupted`: `Corrupted` iff the driver would not truncate the number, encodes it, and the number that arrives differs.
- `fitFloatingZero`: `Zero` iff the number is zero and the driver refuses its exponent.
- `fitFloatingShortenedSound`: `Shortened s` implies the driver would truncate the number, and `s` is the finest cut of the number whose mantissa has at most 112 bits, which arrives intact.
- `fitFloatingShortenedComplete`: if the driver truncates the number, a finest cut with at most 112 bits exists, and if that cut is sent intact, the result is a `Shortened` text.
- `fitFloatingNeverNotANumber`.
- Together with the first four, `OutOfRange` is exactly the remaining case.

### FR-009-007

WHEN a number is checked for a `FIXED8`, `FIXED12` or `FIXED16` parameter of scale `s` THE SYSTEM SHALL cut it toward zero at `s` digits after the point and bind it as it is if it is zero or the units fit the width (`-max - 1..=max`), bind `0` if a non-zero number cuts to zero, and refuse it as `OutOfRange` otherwise.

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (D7): user-requested in #417; #387 (the range checks of fixed decimals).
**Property**: `fitFixedRange`: for every number, width and `i16` scale the cut exists, and the result is `AsIs` for zero, `Zero` for a non-zero number whose cut `u` is `0`, `AsIs` if `u` fits the width, `OutOfRange` otherwise; `TruncatesTo` is stated on integer quotients, not through `with_scale`.

> [!note] Truncation, not rounding
> `BigDecimal::with_scale` drops digits toward zero. The text of #417 says the value "rounds to 0"; FR-009-007 states the truncation the code applies.

### Temporal kernels

### FR-009-008

WHEN a civil date is converted to a day count THE SYSTEM SHALL return the number of days since 1970-01-01 without wrapping for any representable date (year 1..=9999, valid Gregorian month and day), and SHALL make a day of 0, a month above 12, or an impossible date unrepresentable as input; and WHEN a date label of HANA is converted THE SYSTEM SHALL read it on HANA's hybrid calendar (A2) as the proleptic Gregorian day of the labelled day, so that the label HANA shows for any day from 0001-01-01 to 9999-12-31 converts back to that day.

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (T1, #419): user-requested in #411 and #419; the day-0 / `u32` wrap finding; the pre-1582 labels that the first version rejected or shifted.
**Property**:
- `daysFromCivilCorrect`: for every `CivilDate`, `daysFromCivil d = some (refDays d)`, where `refDays` is a naive year-by-year sum independent of the Hinnant formula used by Rust. The datetime path keeps this proleptic Gregorian function unchanged.
- `civilFromDaysInverse`: for every day `n` from 0001-01-01 to 9999-12-31, `parseDate (renderHybrid n) = ok n`, where `renderHybrid` writes the label HANA shows for `n` (Gregorian from 1582-10-15, Julian before) and is a spec-side function found by walking the years and months one at a time (`labelOfDay`); it has no Rust counterpart and no oracle op. This states the pre-1582 days against the model `parseDate` itself, which mirrors Rust, and not only against a Lean-only inverse.

### FR-009-009

WHEN date, time, `SECONDDATE` or `LONGDATE` text is parsed THE SYSTEM SHALL accept exactly the renderings of valid values (`YYYY-MM-DD`, `HH:MM:SS`, `YYYY-MM-DDTHH:MM:SS`, `YYYY-MM-DDTHH:MM:SS.fffffff` with exactly seven ASCII fraction digits, no sign, no whitespace) and return their exact value; and SHALL reject every other string, including `24:00:00`, impossible dates, and a fraction that is not seven digits, with a typed error and without normalizing, defaulting or panicking. A date label is valid on HANA's hybrid calendar: Julian up to 1582-10-04, Gregorian from 1582-10-15; the labels 1582-10-05 to 1582-10-14 denote no day and are `invalidDate`, and so are a year 0 and a Julian date that does not exist (`1501-02-29`). A label that denotes a day before the proleptic Gregorian 0001-01-01 (`0001-01-01` and `0001-01-02`) reads as 0001-01-01.

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (T2, #419): user-requested in #411 and #419; the normalization findings (silent `24:00:00`, impossible dates, `unwrap_or(0)`).
**Property**:
- Round trip: `parseRenderIsoDate` (every valid date from 1582-10-15, where the hybrid label is the ISO text), `parseRenderIsoTime/SecondDate/LongDate` quantify over valid `CivilDate`/`TimeOfDay` values (and `f < 10^7`).
- Acceptance direction: `parseDateOnlyRendered` (a date text is accepted only if it is the text of a valid hybrid label, with that label's proleptic Gregorian day, raised to the first day), `parseTimeOnlyRendered` and `parseDatetimeOnlyRendered` state that `ok` implies the input is a rendering of a valid value, so a non-digit fraction mapped to 0, a 6- or 8-digit fraction, or a sign or space anywhere violates an approved statement.
- Error branch: `parseDateInvalid` (a well-shaped label that denotes no day, that is the gap 1582-10-05..14, year 0, a month or day out of range or a non-existent Julian date, is `invalidDate`, neither accepted nor `malformed`).
- Range: `parseDateRange` (an accepted date lies in 0001-01-01..=9999-12-31) and `parseDateSaturates` (a label before the first day reads as it, and only `0001-01-01` and `0001-01-02` are such labels).
- Witnesses pin the approved behaviour in the model, checked by `decide +kernel`: `julianLeapAccepted_witness` (`1500-02-29` is day -171596, `1501-02-29` is `invalidDate`, `1582-10-04` and `1582-10-15` are consecutive), `gapRejected_witness`, `saturationWitness` (and `0001-01-03`, the same day, and `0000-01-01`), `parseDateSaturates_witness`, `parseDateInvalid_witness`, `parseDateRange_witness`, `hour24Rejected_witness` (`24:00:00` is `invalidTime`), `fractionNonDigitRejected_witness` and `fractionSixDigitsRejected_witness` (both `malformed`).

> [!warning] Narrowed domain
> T2 quantifies over valid values of the grammar, not over every string hdbconnect's `Display` can render. Display equals the ISO render for every timestamp and time except `SECONDTIME` raw 86401 (A1, A3), which is rejected and pinned by the witness above and by Rust regression tests. Dates are labels of the hybrid calendar (A2), so a statement about dates is about labels, not about ISO text. Timestamps (`SECONDDATE`, `LONGDATE`) stay proleptic Gregorian: every pre-1582 timestamp is out of `i64` nanoseconds anyway (before 1677-09-21), so no value accepted in nanoseconds depends on the calendar. Microsecond timestamps read the label on the hybrid calendar ([[011-arrow-timestamp-unit/spec|011]] FR-003).

### FR-009-010

WHEN a `SECONDDATE` or `LONGDATE` is converted to nanoseconds THE SYSTEM SHALL return the exact nanosecond count if it fits `i64`, and an out-of-range error otherwise.

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (T3): user-requested in #411; #317.
**Property**: `parseDatetimeRange` states that `ok n` implies `n` fits `i64`, and that `outOfRange` holds exactly when the text is an ISO render whose exact nanosecond count does not fit `i64`. That an accepted text is a render with `n` its exact count is stated by `parseDatetimeOnlyRendered` (also traced by FR-009-009), not by `parseDatetimeRange`; together they characterize the parser.

### FR-009-011

WHEN CI runs on a change that touches the formal package, the kernels, the model or the gate configuration THE SYSTEM SHALL build the Lean package with warnings as errors, run the two-half gate (build then verify in a fresh job), run the differential tests of the Rust kernels against the Lean oracle, and fail on a divergence, a failing proof, or a statement whose approval is missing or voided.

**Priority**: must

L3 is judged nightly (`.github/workflows/formal.yml`), not on pull requests: it downloads Aeneas and Mathlib.

> [!note]
> FR-009-011 is infrastructure and carries no `Formal` tag.

### L3: extracted kernels

The package `formal/Extracted/` proves that the Aeneas translation of three kernels returns, without panic or overflow, the result of the L2 model: `daysFromCivilRefines`, `divideHalfEvenRefines` (powers `10^0` to `10^38`) and `rescaleI128Refines` (`Spec/Kernels.lean`). The result holds relative to the Charon and Aeneas translation and to seven trusted models of standard-library functions (`External/FunsExternal.lean`). Statements, trusted models and witnesses need an approval record bound to their digest and to the L2 digest. The Aeneas release and the Rust nightly are pinned by URL and SHA-256 in `formal/Extracted/tools.toml`, not in the mise config. Lean is held at the version that the Aeneas release requires.

## 4. Non-Functional Requirements

### NFR-MNT-009-001

The kernels move to a private `kernels` module of `hdbconnect-arrow` with no behaviour change except FR-009-009 and the exponent cap of FR-009-005, and no public API growth without the `test-utils` feature, except the type `HanaDate` (a public day count that is the only crossing between HANA's hybrid labels and proleptic days; approved within #419). Model files mirror kernel files one to one: `Model/DecimalParameter.lean` mirrors `kernels/decimal_parameter.rs`.

### NFR-REL-009-001

Rust and model use the same check order for temporal input: whole shape (`malformed`), then date (`invalidDate`, which includes the gap 1582-10-05..14 and a Julian date that does not exist), then time (`invalidTime`), then range (`outOfRange`; a date label never reaches it, every accepted one fits `i32`). Non-ASCII input is `malformed` on both sides.

### NFR-SEC-009-001

The gate is fetched from a pinned commit of the upstream repository, verified to be an ancestor of its `main`; the verify job restores no cache and downloads artifacts only under the runner temp directory. Gate and workflow edits inside a pull request are protected by review only; the gate cannot protect itself from the change it judges. A local checker (`mise run lint:formal-isolation`, run by the `lint-workflows` job; #420) fails when a verify job restores a cache, downloads artifacts outside the runner temp directory, builds or runs `lake`, `cargo` or `formal:*` tasks, reads secrets, or runs the gate without `verify`; it follows the composite actions and the mise tasks (TOML and file tasks) the job runs, and checks itself against a list of forbidden steps.

## 5. Data Model

| Entity | Description | Key attributes |
|--------|-------------|----------------|
| `CivilDate` | Valid proleptic-Gregorian date | year 1..=9999, month, day; invalid values unrepresentable |
| `HanaDate` | Day count that a HANA date can denote (public, `types/hana_date.rs`) | days since 1970-01-01, `-719_162..=2_932_896`; `FromStr` reads a hybrid label, saturating |
| `Dec` (model of `BigDecimal`) | Number `int * 10^-scale` | unbounded `int`, `i64` scale |
| `Layout`, `DecimalFit`, `DecimalBindError` | How the driver encodes a parameter; what to bind; why not | floating or fixed (width, `i16` scale); `AsIs`, `Zero`, `Shortened`; `NotANumber`, `OutOfRange`, `Corrupted` |
| `TimeOfDay` | Valid time of day | hour <= 23, minute <= 59, second <= 59 |
| `TemporalError` | Closed set of parser failures | `Malformed`, `InvalidDate`, `InvalidTime`, `OutOfRange` |
| `Inexact` | Closed set of rescale failures | `ScaleLoss`, `Overflow` |
| Oracle protocol | JSON-lines requests (`rescale`, `round_half_even`, `convert`, `parse_temporal`, `parse_decimal`, `shortened`, `fit_floating`, `fit_fixed`, `driver_encode`) answered by the Lean executable | integers as JSON strings |

## 6. Edge Cases and Error Handling

| Scenario | Expected behavior |
|----------|-------------------|
| `i64::MIN`, `i64::MAX`, `+-38`, `+-39`, `+-76`, `+-77` exponents; mantissa at `2^k +- 1` and `10^k +- 1` boundaries | Exact outcome per FR-009-001..004; never a wrap or panic |
| Value not an integer at the target scale, `Exact` | `scale_loss` |
| Same value, `HalfEven`, magnitude below `10^p` after rounding | Rounded value, ties to even |
| Rounded or exact value of magnitude `>= 10^p` | `overflow` |
| `24:00:00` (SECONDTIME raw 86401) | Error (`invalidTime`); previously an invalid Time64 |
| Julian leap day `YYYY-02-29` before 1582 for a year divisible by 4, including the centurial years 100..1500 | Converted to its day (`1500-02-29` is day -171596); `1501-02-29` is `invalidDate` |
| Labels `1582-10-05` to `1582-10-14` | Error (`invalidDate`): no day carries them; `1582-10-04` and `1582-10-15` are consecutive days |
| Labels `0001-01-01` and `0001-01-02` (DAYDATE raw 0 the empty date, 1 and 2) | Read as `0001-01-01`, day -719162 (the value Arrow `Date32` already holds); `0001-01-03` is the same day |
| `date(1, 1, 1)` written to HANA | Bound as raw 3, which HANA shows as `0001-01-03`; a query `WHERE d = '0001-01-01'` no longer matches it, and a read cannot tell it from the empty date (A2, A4) |
| `date(1500, 3, 1)` written to HANA | Keeps its day: HANA shows the Julian label `1500-02-20`, and reading that label returns `date(1500, 3, 1)` |
| `2026-02-30`, `0000-01-01`, day `00`, month `13` | Error (`invalidDate`) |
| Minute or second `60`, hour `25` | Error (`invalidTime`) |
| Fraction not 7 ASCII digits (`abcdefg`, 6 or 8 digits, multibyte), leading `+`, whitespace, non-ASCII | Error (`malformed`); no panic |
| `9999-12-31`, `0001-01-01` as DAYDATE | Converted (fits `i32`); the accepted range is `-719162..=2932896` |
| Timestamp beyond i64 nanoseconds (before 1677-09-21T00:12:43.1452242, the lowest accepted label, or after 2262-04-11T23:47:16.8547758, the highest; `...1452241` and `...8547759` are out of range) | Error (`outOfRange`) |
| Empty values: DAYDATE raw 0, SECONDTIME raw 0 and 1, LONGDATE/SECONDDATE raw 0 | Convert like the first valid value (see A4); no `day = 0` reaches the parser; a SECONDDATE or LONGDATE date part before the first day saturates the same way and keeps its time |
| Text of a number longer than 64 bytes | Shortened in one pass to at most 64 bytes (FR-009-005); linear in its length; text that is no number is `NotANumber` |
| Long text with more than 41 significant digits and an exponent near `i64::MAX` | The output exponent is capped at `i64::MAX`; the result is `OutOfRange`, as for the long text, never `NotANumber` |
| Floating `DECIMAL` `2^112 - 1` and `2^112` | `AsIs`; `Corrupted` (113 bits, the driver would not truncate it, yet 112 bits arrive) |
| 34 sevens, or `1` + 33 zeros + `1` | `Corrupted` |
| Python `Decimal(0.3)`, `Decimal(0.1)` as floating `DECIMAL` | `Shortened` to 34 digits (the driver truncates them anyway, one digit more) |
| Floating `DECIMAL` `1e6144`, `1e-6143`; `1e6145`, `1e-6144` | `AsIs`; `OutOfRange` |
| Zero with an exponent the driver cannot encode (`0e7000`) | `Zero` (bind `0`); `0e6144` is `AsIs` |
| `FIXED8` of scale 2: `92233720368547758.07`, `-92233720368547758.08`, `92233720368547758.08` | `AsIs`, `AsIs`, `OutOfRange` |
| A non-zero number that cuts to zero at the scale (`0.001` at scale 2, `1e-1000000000000`) | `Zero` (bind `0`): the cut truncates toward zero |
| Text that is no number (`NaN`, `Infinity`, empty, `_1`, `1.2.3`, `-+1`) | `NotANumber` |
| One rejected temporal value in a batch | The whole `rows_to_record_batch` / batch-processor call fails, not just the row (`conversion/batch.rs:50`, `process_row(row)?`); accepted by the user |

> [!danger] Blast radius
> Strict parsing is a breaking behaviour change recorded in the CHANGELOG (Breaking Changes, `hdbconnect-arrow` and `pyhdb-rs`): an error replaces a silently normalized value. Because one error aborts the batch, a single unrepresentable value in a result set fails the whole fetch. The user accepted this.
>
> The hybrid calendar (#419) is a second breaking change: a DAYDATE before 1582-10-15 keeps its HANA day and so differs by up to 10 days from the proleptic reading of 0.6.0, and the labels `0001-01-01` and `0001-01-02` read as `0001-01-01`. Dates bound from Python before 1582 are written as the same day, which HANA shows with a Julian label ([[005-python-dbapi/spec|005]]).

## 7. Assumptions

> [!warning] Assumptions
> Not testable offline; recorded here because `formal/trace.yaml` has no assumption key. `trace.yaml` carries a comment pointing to this section.

| ID | Assumption | Evidence and consequence |
|----|------------|--------------------------|
| A1 | hdbconnect 0.33 `Display` of DAYDATE, SECONDTIME, SECONDDATE and LONGDATE is `YYYY-MM-DD`, `HH:MM:SS`, `YYYY-MM-DDTHH:MM:SS`, `YYYY-MM-DDTHH:MM:SS.fffffff` (7 digits) | Source: `hdbconnect_impl` 0.33.0 `daydate.rs:43-75`, `secondtime.rs:46-55`, `seconddate.rs:52-90`, `longdate.rs:50-90`. An exhaustive offline port of `as_ymd` over raw 1..=3 652 061 gives labels that are injective and monotone, Julian before 1582-10-15 and Gregorian from. The port is a test-only copy with the upstream notice (`upstream_render.rs`) that backs the differential strategies; the same rendering code is in `seconddate.rs`/`longdate.rs`. Not observed on a server |
| A2 | HANA counts the days of DAYDATE, SECONDDATE and LONGDATE as a continuous number from `0001-01-01` of the Julian calendar (DAYDATE raw 1), and shows them as a hybrid label: Julian up to 1582-10-04, Gregorian from 1582-10-15 | The read path decodes this way in hdbconnect (`hdbconnect_impl` 0.33.0 `daydate.rs:32-33,43-75`, `seconddate.rs:52-64`, `longdate.rs:50-62`; the driver's own writer, `serde_db_impl/ser.rs:88,114-115`, takes the same integers); the write path of this project binds the raw integers (DAYDATE `days + 719_165`, SECONDDATE `(days + 719_164) * 86_400 + seconds + 1`, LONGDATE the same with ticks of 100 ns), so it rests on A2 alone and writes the integers the read path decodes. Every post-1582 date and the fixture of the e2e stand-in agree; the pre-1582 semantics are unverified against a live HANA (#354). This closes the question of section 10 |
| A3 | HANA never stores `SECONDTIME` raw 86401 (`24:00:00`) | Cannot be checked without a live HANA. If it does, the value is rejected (accepted by the user) |
| A4 | Empty values convert like the first valid value | DAYDATE raw 0 and 1 render `0001-01-01` and raw 2 renders `0001-01-02`, which read as `0001-01-01` (saturation, FR-009-009); SECONDTIME raw 0 and 1 render `00:00:00`; LONGDATE/SECONDDATE raw 0 render `0001-01-01T00:00:00[.0000000]` and read with the same saturated date part. No `day = 0` reaches the parser, and no year 0 or day below -719162 exists on any path. A date written as `date(1, 1, 1)` is raw 3 and reads back as itself |
| A5 | HANA DECIMAL mantissas are at most 113 bits | The Rust big-integer kernels filter exponents with `u32::try_from`, so their results differ from the exact ones only for mantissas of at least 2^32 bits (about 512 MiB), which HANA cannot produce. The Formal statements over a big-integer mantissa (`rescaleToI128Exact`, `rescaleToI256Exact`, `rescaleBigSound`, `roundHalfEvenNearest`, the four `convert*` statements) therefore carry the hypothesis `bitLen m.natAbs <= 4294967295`; values beyond it are outside every statement. No code fix and no follow-up; the hypothesis is approved with the statements digest |
| A6 | `BigDecimal` of `bigdecimal` 0.4.11 parses, counts digits, normalizes and truncates as `parseDec?`, `digitCount`, `normalizeDec` and `withScale` of the model: the grammar of `from_str` (an optional sign, digits with `_` after the first, one point, an `i128` exponent, an `i64` scale), `with_scale` dropping digits toward zero | The `parse_decimal` oracle op compares the model with `BigDecimal::from_str` on generated and adversarial text; `fit_floating` and `fit_fixed` ops compare the rest. The proofs cover the model, so a difference in the library would be found only by those tests |
| A7 | Of the 113 mantissa bits the driver sends, only 112 arrive: it writes the exponent over the highest (#390) | The encoder (`big_decimal_to_wire_decimal`, `hdbconnect_impl` 0.33.0 `wire_decimal.rs:20-110`) is vendored as a port and compared with the model `driverEncode` (`driver_encode` op); only the server-side loss of the 113th bit cannot be checked offline. #394 removes the workaround once the driver is fixed |

## 8. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Formal requirements with statements approved and proved at L2 (gate result) | 10 of 10 |
| SC-002 | Rust kernel vs Lean oracle divergences over the differential suite (5000 cases per property in CI, 20000 nightly) | 0 |
| SC-003 | `lake build --wfail` warnings; `sorry`; axioms beyond the core set | 0 |
| SC-004 | Panics of the kernels on inputs in their domain. Proved at L3: `days_from_civil` on every valid date with a year of 1 to 9999; `divide_half_even` on every `i128` mantissa with a divisor `10^k`, `k` from 0 to 38 (no other divisor is covered, and a zero divisor panics); `rescale_i128` on every `i128` mantissa and `i64` scale difference. Every other kernel: differential and offline tests only | 0 |

## 9. Agent Boundaries

### Always
- Run `mise run formal` before proposing a kernel, model or spec change
- Keep Rust kernels and model files one-to-one; update both in the same change
- Record a divergence as a regression entry plus an event, never by editing the generator

### Ask First
- Editing a statement a human approved (the edit voids the approval)
- Raising `maxRecDepth` or `maxHeartbeats`, or adding an axiom
- Bumping the pinned gate revision

### Never
- `sorry`, `native_decide`, `partial` in Model functions, or weakening a statement to make a proof pass
- Recording an approval
- Widening the strict temporal grammar without a spec change

## 10. Open Questions

None. The day count of HANA before 1582-10-15 (formerly asked here, tracked in #419) is decided by assumption A2, which only a live HANA can confirm (#354).

## 11. See Also

- [[009-formal-numeric-kernels/plan|plan]]
- [[009-formal-numeric-kernels/tasks|tasks]]
- [[004-arrow-conversion/spec|004 Arrow conversion]]
- [[MOC-specs]]
