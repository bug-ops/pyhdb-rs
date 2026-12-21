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

# Feature: Formal verification of numeric and temporal kernels (#411, phase 1)

> [!info] Metadata
> **Issue**: #411 (phase 1 of 2; D5-D7 and L3 are deferred)
> **Extends**: [[004-arrow-conversion/spec|004]]
> **Baseline**: version 0.6.0, `hdbconnect_impl` 0.33.0
> **Evidence**: no live SAP HANA was available. Display formats (A1) are established by reading and by an offline exhaustive port of the upstream code; they are not observed on a server.

## 1. Overview

### Problem Statement

The decimal rescale and rounding kernels and the temporal parsers of `hdbconnect-arrow` decide whether a HANA value is stored, rounded, rejected or silently altered. Past defects in exactly this code (#299, #317, #319, #347) shipped silent corruption or panics even though the code had unit and property tests. Tests sample inputs; the kernels have total input/output relations that can be stated and proved.

Reading the temporal parsers for this work found three defects, now settled by a stricter grammar (section 6): a day-0 / `u32` wrap in the civil-day computation, silent normalization of out-of-range fields (`24:00:00`, impossible dates), and a fraction that is not digits being read as zero (`unwrap_or(0)`) plus a char-boundary panic on multibyte fractions.

### Goal

The decimal and temporal kernels have machine-checked specifications (Lean 4, level L2: statements and proofs), an executable Lean model that the Rust kernels are differentially tested against, and a CI gate that rejects a change that breaks either.

### Out of Scope (phase 1)

> [!warning] Deferred
> - **FR-009-005..007 (D5-D7)**: the parameter binding checks (`DecimalParameter`, `DecimalFit`, float text overflow) and their wire-format shortening. Ids are reserved; tracked in #417.
> - **L3** (#418): extraction of `kernels/*.rs` to Lean (Aeneas) to prove Rust panic-freedom. Until then panic-freedom of the Rust kernels is evidenced by types and differential tests only.
> - Pre-1582 calendar semantics (day-preserving conversion of DAYDATE, #419); see A2.

Also out: any change to Arrow type mapping, public API, Python or MCP layers.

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

Each requirement below is tagged `Formal` (kind `algorithm`), target L2. The default limit is 3 formal requirements per feature; this feature has 7 in phase 1 and justifies each (user-requested in #411, plus the defect history it cites). Common basis: every statement is a crisp total input/output relation on a pure function, and the failure mode it guards (silent corruption, panic) is expensive.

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

### FR-009-005 .. FR-009-007

> [!warning] Reserved, deferred (not in phase 1)
> D5-D7: binding range checks and wire shortening (`DecimalParameter`, `DecimalFit`, floating/fixed fit). These ids are reserved so that they do not renumber; they carry no `Formal` tag until #417 schedules them. Nothing in phase 1 implements or proves them.

### Temporal kernels

### FR-009-008

WHEN a civil date (year 1..=9999, valid Gregorian month and day) is converted to a day count THE SYSTEM SHALL return the number of days since 1970-01-01 without wrapping for any representable date, and SHALL make a day of 0, a month above 12, or an impossible date unrepresentable as input.

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (T1): user-requested in #411; the day-0 / `u32` wrap finding.
**Property**: for every `CivilDate`, `daysFromCivil d = some (refDays d)`, where `refDays` is a naive year-by-year sum independent of the Hinnant formula used by Rust.

### FR-009-009

WHEN date, time, `SECONDDATE` or `LONGDATE` text is parsed THE SYSTEM SHALL accept exactly the ISO renderings of valid values (`YYYY-MM-DD`, `HH:MM:SS`, `YYYY-MM-DDTHH:MM:SS`, `YYYY-MM-DDTHH:MM:SS.fffffff` with exactly seven ASCII fraction digits, no sign, no whitespace) and return their exact value; and SHALL reject every other string, including `24:00:00`, impossible dates, and a fraction that is not seven digits, with a typed error and without normalizing, defaulting or panicking.

**Priority**: must
**Formal**: algorithm
**Formal target**: L2
**Justification** (T2): user-requested in #411; the normalization findings (silent `24:00:00`, impossible dates, `unwrap_or(0)`).
**Property**:
- Round trip: `parseRenderIsoDate/Time/SecondDate/LongDate` quantify over valid `CivilDate`/`TimeOfDay` values (and `f < 10^7`).
- Acceptance direction: `parseDateOnlyRendered`, `parseTimeOnlyRendered` and `parseDatetimeOnlyRendered` state that `ok` implies the input is an ISO render of a valid value, so a non-digit fraction mapped to 0, a 6- or 8-digit fraction, or a sign or space anywhere violates an approved statement.
- Witnesses pin the approved rejections in the model, checked by `decide +kernel`: `julianLeapRejected_witness` (`1500-02-29` is `invalidDate`), `hour24Rejected_witness` (`24:00:00` is `invalidTime`), `fractionNonDigitRejected_witness` and `fractionSixDigitsRejected_witness` (both `malformed`).

> [!warning] Narrowed domain
> T2 quantifies over valid ISO values, not over every string hdbconnect's `Display` can render. Display equals the ISO render for every raw value except the 12 Julian-only labels and `SECONDTIME` raw 86401 (A1, A2, A3), which are rejected and pinned by the witnesses above and by Rust regression tests. Each T2/T3 statement states this in its doc comment.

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

> [!note]
> FR-009-011 is infrastructure and carries no `Formal` tag. The id lies after the reserved block so that FR-009-005..007 stay stable.

## 4. Non-Functional Requirements

### NFR-MNT-009-001

The kernels move to a private `kernels` module of `hdbconnect-arrow` with no behaviour change except FR-009-009, and no public API growth without the `test-utils` feature. Model files mirror kernel files one to one.

### NFR-REL-009-001

Rust and model use the same check order for temporal input: whole shape (`malformed`), then date (`invalidDate`), then time (`invalidTime`), then range (`outOfRange`). Non-ASCII input is `malformed` on both sides.

### NFR-SEC-009-001

The gate is fetched from a pinned commit of the upstream repository, verified to be an ancestor of its `main`; the verify job restores no cache and downloads artifacts only under the runner temp directory. Gate and workflow edits inside a pull request are protected by review only; the gate cannot protect itself from the change it judges.

## 5. Data Model

| Entity | Description | Key attributes |
|--------|-------------|----------------|
| `CivilDate` | Valid proleptic-Gregorian date | year 1..=9999, month, day; invalid values unrepresentable |
| `TimeOfDay` | Valid time of day | hour <= 23, minute <= 59, second <= 59 |
| `TemporalError` | Closed set of parser failures | `Malformed`, `InvalidDate`, `InvalidTime`, `OutOfRange` |
| `Inexact` | Closed set of rescale failures | `ScaleLoss`, `Overflow` |
| Oracle protocol | JSON-lines requests (`rescale`, `round_half_even`, `convert`, `parse_temporal`) answered by the Lean executable | integers as JSON strings |

## 6. Edge Cases and Error Handling

| Scenario | Expected behavior |
|----------|-------------------|
| `i64::MIN`, `i64::MAX`, `+-38`, `+-39`, `+-76`, `+-77` exponents; mantissa at `2^k +- 1` and `10^k +- 1` boundaries | Exact outcome per FR-009-001..004; never a wrap or panic |
| Value not an integer at the target scale, `Exact` | `scale_loss` |
| Same value, `HalfEven`, magnitude below `10^p` after rounding | Rounded value, ties to even |
| Rounded or exact value of magnitude `>= 10^p` | `overflow` |
| `24:00:00` (SECONDTIME raw 86401) | Error (`invalidTime`); previously an invalid Time64 |
| Pre-1582 `YYYY-02-29` for centurial years 100..1500 (12 labels Julian-only) | Error (`invalidDate`); previously shifted to 1 March |
| `2026-02-30`, `0000-01-01`, day `00`, month `13` | Error (`invalidDate`) |
| Minute or second `60`, hour `25` | Error (`invalidTime`) |
| Fraction not 7 ASCII digits (`abcdefg`, 6 or 8 digits, multibyte), leading `+`, whitespace, non-ASCII | Error (`malformed`); no panic |
| `9999-12-31`, `0001-01-01` as DAYDATE | Converted (fits `i32`) |
| Timestamp beyond i64 nanoseconds (before 1677-09-21T00:12:43.1452242, the lowest accepted label, or after 2262-04-11T23:47:16.8547758, the highest; `...1452241` and `...8547759` are out of range) | Error (`outOfRange`) |
| Empty values: DAYDATE raw 0, SECONDTIME raw 0 and 1, LONGDATE/SECONDDATE raw 0 | Convert like the first valid value (see A4); no `day = 0` reaches the parser |
| One rejected temporal value in a batch | The whole `rows_to_record_batch` / batch-processor call fails, not just the row (`conversion/batch.rs:50`, `process_row(row)?`); accepted by the user |

> [!danger] Blast radius
> Strict parsing is a breaking behaviour change recorded in the CHANGELOG (Breaking Changes, `hdbconnect-arrow` and `pyhdb-rs`): an error replaces a silently normalized value. Because one error aborts the batch, a single unrepresentable value in a result set fails the whole fetch. The user accepted this.

## 7. Assumptions

> [!warning] Assumptions
> Not testable offline; recorded here because `formal/trace.yaml` has no assumption key. `trace.yaml` carries a comment pointing to this section.

| ID | Assumption | Evidence and consequence |
|----|------------|--------------------------|
| A1 | hdbconnect 0.33 `Display` of DAYDATE, SECONDTIME, SECONDDATE and LONGDATE is `YYYY-MM-DD`, `HH:MM:SS`, `YYYY-MM-DDTHH:MM:SS`, `YYYY-MM-DDTHH:MM:SS.fffffff` (7 digits) | Source: `hdbconnect_impl` 0.33.0 `daydate.rs:43-75`, `secondtime.rs:46-55`, `seconddate.rs:52-90`, `longdate.rs:50-90`. An exhaustive offline port of `as_ymd` over raw 1..=3 652 061 shows every label is Gregorian-valid except the 12 `YYYY-02-29` for centurial years 100..1500; labels are injective and monotone. The port is not committed as such (a test-only port with the upstream notice backs the differential strategies). The same rendering code is in `seconddate.rs`/`longdate.rs`; timestamps before 1677 are outside i64 ns anyway |
| A2 | Pre-1582 labels are read as proleptic Gregorian | hdbconnect renders the Julian calendar before 1582-10-15; the conversion keeps the label, not the day number. The 12 Julian-only Feb 29 are rejected (accepted by the user). Day-preserving semantics are a follow-up |
| A3 | HANA never stores `SECONDTIME` raw 86401 (`24:00:00`) | Cannot be checked without a live HANA. If it does, the value is rejected (accepted by the user) |
| A4 | Empty values convert like the first valid value | DAYDATE raw 0 renders `0001-01-01` (same as raw 1); SECONDTIME raw 0 and 1 render `00:00:00`; LONGDATE/SECONDDATE raw 0 render `0001-01-01T00:00:00[.0000000]`. This answers the empty-date question: no `day = 0` reaches the parser |
| A5 | HANA DECIMAL mantissas are at most 113 bits | The Rust big-integer kernels filter exponents with `u32::try_from`, so their results differ from the exact ones only for mantissas of at least 2^32 bits (about 512 MiB), which HANA cannot produce. The Formal statements over a big-integer mantissa (`rescaleToI128Exact`, `rescaleToI256Exact`, `rescaleBigSound`, `roundHalfEvenNearest`, the four `convert*` statements) therefore carry the hypothesis `bitLen m.natAbs <= 4294967295`; values beyond it are outside every statement. No code fix and no follow-up; the hypothesis is approved with the statements digest |

## 8. Success Criteria

| ID | Metric | Target |
|----|--------|--------|
| SC-001 | Formal requirements with statements approved and proved at L2 (gate result) | 7 of 7 |
| SC-002 | Rust kernel vs Lean oracle divergences over the differential suite (5000 cases per property in CI, 20000 nightly) | 0 |
| SC-003 | `lake build --wfail` warnings; `sorry`; axioms beyond the core set | 0 |
| SC-004 | Panics of the kernels on any input of the argument types (differential and offline tests; proof is L3, deferred) | 0 |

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

- [NEEDS CLARIFICATION: does HANA count DAYDATE days on the hybrid (Julian before 1582-10-15) calendar? Decides day-preserving conversion before 1582. Needs a live HANA; tracked in #419.]

## 11. See Also

- [[009-formal-numeric-kernels/plan|plan]]
- [[009-formal-numeric-kernels/tasks|tasks]]
- [[004-arrow-conversion/spec|004 Arrow conversion]]
- [[MOC-specs]]
