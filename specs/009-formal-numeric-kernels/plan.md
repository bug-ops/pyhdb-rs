---
aliases:
  - Formal Numeric Kernels Plan
tags:
  - sdd
  - plan
  - formal
created: 2026-12-21
status: permanent
related:
  - "[[009-formal-numeric-kernels/spec|spec]]"
  - "[[004-arrow-conversion/plan|004 plan]]"
---

# Technical Plan: Formal numeric kernels (#411 phase 1; #417 and #419 phase 2)

## 1. Approach

Pure core, formal shell. The arithmetic and parsing kernels move out of `builders::{decimal,temporal}` into a private `crate::kernels` module; builders keep `HdbValue` matching, error mapping and Arrow appends. A Lean 4 package `formal/` (core only, no Mathlib) holds an executable Model mirroring the kernels, an independent Spec with theorem statements, and Proofs. A JSON-lines oracle built from the Model is used by a new test crate for differential testing. CI reuses the two-half gate (build, then verify in a fresh job) from the upstream `bug-ops/pjs` repository at a pinned commit.

```mermaid
graph TD
    K[kernels/decimal.rs, temporal.rs] --> B[builders]
    K -->|test-utils re-export| T[hdbconnect-formal-tests]
    M[formal Model] --> O[oracle executable]
    O -->|JSON lines| T
    M --> S[Spec statements]
    S --> P[Proofs]
    S --> G[gate: build + verify]
    P --> G
```

### Key Design Decisions

| Decision | Choice | Rationale | Alternatives |
|----------|--------|-----------|--------------|
| Kernel exposure | Private module, `pub` items, `#[doc(hidden)] pub mod formal` under `test-utils` | No mirror types, no public API growth | Public kernels (API commitment) |
| Temporal grammar | Exactly hdbconnect's ISO Display language, strict | Removes silent normalization and the `unwrap_or(0)` and the multibyte panic | Lenient parse (keeps defects) |
| Typed input | `CivilDate`, `TimeOfDay` with checked constructors | Day 0 and month 13 unrepresentable for `days_from_civil` | Raw `u32`/`i32` |
| Model strings | `List Char`, non-ASCII is `malformed` on both sides | No `String` lemmas; bytes vs chars cannot diverge | `String` model |
| Witnesses | `decide +kernel` (kernel-checked, no extra axiom), never `native_decide`; a derived `DecidableEq` for `Except` lives in a Spec file; Model parsers structurally recursive | Lean core has no `DecidableEq` for `Except`; the kernel reduces structural recursion | `rfl` (fails on deep recursion), well-founded recursion |
| D4 HalfEven | Equation against `halfEvenAt` defined via `RoundsHalfEven` | A characterization, not a copy of the model | Compare with model |
| Gate source | Pinned pjs commit, ancestor of its `main`, fetched by task | One place for the SHA; rejects fork-network commits | Vendor scripts (drift) |
| Delivery | Single PR, commits in fixed order: Rust behaviour, Lean L0/L1 + oracle, mise/CI, L2 proofs | Reviewable size is smaller than the line count (proofs need no line review) | Stacked PRs (cut at commit boundaries if review stalls) |

## 2. Project Structure

```
crates/hdbconnect-arrow/src/
├── kernels/{mod,decimal,temporal}.rs   new: moved arithmetic, strict parsers
├── formal.rs                           new: test-utils re-export
├── builders/{decimal,temporal}.rs      shell only
crates/hdbconnect-formal-tests/         new, publish = false, license.workspace = true
├── src/{wire,strategy,upstream_render}.rs
└── tests/oracle_diff.rs                #[ignore] oracle tests + REGRESSIONS
formal/                                 Lean package `hdb`
├── lakefile.toml, lean-toolchain, lake-manifest.json, gate-requirements.txt
├── Hdb/Model/{Bounded,Decimal,Rounding,Calendar,Temporal}.lean
├── Hdb/Spec/{Decimal,Temporal}.lean
├── Hdb/Proofs/{Rescale,Rounding,Convert,Calendar,Temporal}.lean
├── Oracle.lean, trace.yaml, events/
.github/formal-paths.txt, workflows/{ci,formal}.yml
.config/mise/config.toml                lean 4.36.0, formal:* tasks
```

Layout slots for the deferred work: D5-D7 add `Model/{Wire,Fit}.lean`, `Spec/Binding.lean`, `Proofs/Binding.lean`; L3 is `formal/Extracted/`, a separate Lake package (`Generated/`, `External/`, `Spec/`, `Proofs/`, `scripts/`, `tools.toml`), with the tasks `formal:extract` and `formal:verify` and the `formal-extract*` jobs of `formal.yml`.

## 3. Data Model

Rust: `Inexact {ScaleLoss, Overflow}`, `CivilDate`, `TimeOfDay`, `TemporalError {Malformed, InvalidDate, InvalidTime, OutOfRange}`. Lean: `Bounded bits` (`I64`, `I128`), `U64`, `DecimalConfig` (1 <= p <= 38, s <= p, with proofs), `Rounding {exact, halfEven}`, `RescaleKernel`, `Column`. See the spec data model.

## 4. Contracts

All kernel functions are total over their argument types. Postconditions hold on every input, equal to the Model; none panics; no undefined behaviour (`unsafe_code = "deny"`).

| Function | Preconditions | Postconditions | Undefined behaviour |
|----------|---------------|----------------|---------------------|
| `rescale_i128(i128, i64)` | none | `specRescale .i128`; `scale_loss` iff not an integer; `overflow` iff integer not fitting | none |
| `rescale_to_i128/i256(&BigInt, i64)` | none | as above for `i128`/`i256` | none |
| `round_half_even(&BigInt, u64)` | none | `RoundsHalfEven m (10^k) result` | none |
| `divide_half_even` (i128, k <= 38) | k <= 38 | equals `round_half_even`, fits `i128` | none |
| `scale_parts(m, e, s, rounding)` | none | FR-009-004 | none |
| `days_from_civil(CivilDate) -> i32` | valid `CivilDate` by type | `refDays d` | none |
| `parse_date(&str) -> Result<i32, _>` | none | ok implies the text of a valid hybrid-calendar label (Julian up to 1582-10-04, Gregorian from 1582-10-15), the result is its proleptic Gregorian day raised to `MIN_DATE_DAYS` (-719 162), so it lies in `-719162..=2932896`; the gap 1582-10-05..14, year 0 and a non-existent Julian date are `InvalidDate`; else the first failing check in the NFR-REL order | none |
| `parse_time/parse_datetime(&str) -> Result<i64, _>` | none | ok implies ISO render of a valid value with exact ns fitting `i64` | none |

| `shortened(&str) -> Option<Cow<str>>` | none | text of at most 64 bytes unchanged; longer text: `None` iff `BigDecimal::from_str` refuses it, else a text of at most 64 bytes with the same fit for every layout; output exponent capped at `i64::MAX` | none |
| `fit_floating(&BigDecimal)` | none | FR-009-006: `AsIs` iff the driver sends it intact, `Zero`, `Corrupted`, `Shortened`, `OutOfRange`; never `NotANumber` | none |
| `fit_fixed(&BigDecimal, max, scale)` | none | FR-009-007 | none |
| `check(layout, &str)` | none | `shortened`, then `BigDecimal::from_str`, then the fit; `AsIs` becomes `Shortened` for longer text | none |

Oracle (JSON lines; `{"op","input"}` answered by `{"ok": out}` or `{"error": msg}`; `error` is a protocol failure and fails the test). Integers are JSON strings (a `Dec` is `{"int", "scale"}`, scale an `i64`); precision and scales of a column or parameter are numbers. Ops: `rescale` (kernel, `m`, `d`), `round_half_even` (`m`, `k`), `convert` (column, rounding, `m`, `e`), `parse_temporal` (kind, text), `parse_decimal` (text; `BigDecimal::from_str`), `shortened` (text), `fit_floating` (`int`, `scale`), `fit_fixed` (`int`, `scale`, `width` of `fixed8`, `fixed12`, `fixed16`, `param_scale`), `driver_encode` (`int`, `scale`; the 16 bytes of the vendored driver encoder or `exponent_range`). A bind error is answered as `{"bind_error": ...}`, not `error`. Preconditions on op inputs are checked once by the oracle (ranges), never re-checked in the Model.

Statements are Spec props with a theorem of the same name in Proofs; witnesses are `<name>_witness`. Traceability: `formal/trace.yaml` ids equal the spec ids; `parseDatetimeOnlyRendered` is traced by both FR-009-009 and FR-009-010.

## 5. Testing Strategy

- Differential: edge-biased proptest strategies (decimal mantissas at `2^k +- 1`, `10^k +- 1`; exponents at the HANA range, `+-38/39/76/77`, `i64` extremes; temporal renders of raw values through a test-only port of hdbconnect's `as_ymd`/`as_hms`, single-byte mutations, the 12 Julian labels, `24:00:00`, i64 ns limits +-1). Offline tests assert each edge set is reachable. `PROPTEST_CASES` 5000 in CI, 20000 nightly.
- Regression unit tests in `kernels`: `2026-02-30`, `1500-02-29`, `0000-01-01`, day `00`, `24:00:00`, `25:00:00`, minute `60`, fraction `abcdefg`, 6/8-digit fraction, multibyte fraction, leading `+`, `9999-12-31`, `0001-01-01`, i64 ns limits +-1.
- The existing in-crate proptest `proptest_i128_and_bigint_paths_agree` moves with the kernels.
- `upstream_render.rs` carries the upstream copyright line, `MIT OR Apache-2.0` as upstream, the source lines and a "Modified:" note; `#[expect]` lists only the lints that fire per function.

## 6. Security and Performance

No cryptography is touched. Gate and Lean toolchain downloads go through the host's mise and git. The verify job restores no cache. Kernels keep their complexity; the moved code is not on a new path.

## 7. Constitution Check

Compatible with [[constitution]]: no `#[allow]`, typed newtypes for illegal states, no public API growth. Breaking behaviour is documented in the CHANGELOG.

## 8. Rollout

Single PR; Rust behaviour change first. Statements go to the user for approval after the L1 gate (`--allow-unapproved --level L1`) and a critic `spec_strength` pass; proofs follow approval. Lean proof effort that is statement-independent (D1, T1 lemmas) may start earlier. CI formal jobs are added to `ci-gate.needs`; the nightly workflow covers drift outside the path filter.

## 9. Risks and Mitigations

| ID | Risk | Mitigation |
|----|------|------------|
| R1 | Approval latency; proofs redone after a statement edit | Start proofs after `statements_approved` |
| R2 | The gate is an unpublished interface; PR edits of gate or tasks are reviewed only by humans | Pin by SHA and ancestry check; path filter always runs formal jobs on such diffs |
| R3 | `omega` or heartbeat blow-ups | Int formulation, explicit case splits; no raise without a reason comment; never raise `maxRecDepth`; route concrete facts through closed-form lemmas |
| R4 | Behaviour change: `24:00:00` and 12 Julian labels error and abort the batch | Accepted by the user; CHANGELOG Breaking Changes |
| R5 | A3 cannot be verified offline | Explicit assumption; rejection is loud, not silent |

## 10. Follow-ups (not in this change)

- The upstream isolation check of the verify job is not parameterized for a consumer repository; fix upstream: tech-debt, P3.
- L3 for the kernels other than `days_from_civil`, `divide_half_even` and `rescale_i128`. Live verification of the hybrid calendar (A2) and of the 112-bit wire behaviour (A7) needs a HANA server (#354).

## 11. Deviations

Approved deviations from the plan as written, recorded at spec sync.

| ID | Deviation | Approval |
|----|-----------|----------|
| DV-1 | `FLOATING_DECIMAL_PRECISION` and `FLOATING_DECIMAL_SCALE` live in `kernels::decimal` (builders re-export them `pub(crate)`) so the kernel does not depend on `builders` | impl-critic: in scope under NFR-MNT-009-001 |
| DV-2 (D-1) | `days_from_civil` is modelled on `Nat` with guards equal to the Rust intermediate bounds; the final value is formed in `Int`. Equivalent on `CivilDate` because year >= 1 makes Hinnant's `y` non-negative | architect ruling D-1 |
| DV-3 (D-2) | Witnesses are checked by `decide +kernel` (no extra axiom), with a derived `DecidableEq` for `Except` in a Spec file; this replaces `rfl` | architect ruling D-2 |
| DV-4 (D-3) | `parseDatetimeOnlyRendered` is also traced by FR-009-010 and carries "ok implies render"; `parseDatetimeRange` carries `Fits` and the `outOfRange` equivalence | architect ruling D-3 |
| DV-5 (D-4) | Statements over a big-integer mantissa carry `bitLen m.natAbs <= 4294967295` (`SmallMantissa`), recorded as assumption A5; no code fix, no follow-up | architect ruling D-4 option (b), approved by the user with the statements digest |
| DV-6 (D-5) | `Oracle.lean` decodes the string fields (`kind`, `column`, `rounding`, `kernel`) and passes typed arguments to the model; an unknown value is an `error`, never a default | architect ruling D-5 |
| DV-7 | `formal/` was written by the developer tracks, not by the sdd agent | user decision |
| DV-8 | The formal gate is fetched from the upstream repository at a pinned commit (ancestor of its `main`), not vendored | plan, user-approved |
| DV-9 | One PR instead of two stacked PRs, committed in a fixed order so it can be cut at commit boundaries | plan M7 |

## 12. Phase 2 (#417, #419)

| Decision | Choice |
|----------|--------|
| D5-D7 | Pure core `kernels/decimal_parameter.rs` (`shortened`, `fit_floating`, `fit_fixed`, `check`, `Layout`); `types/decimal_parameter.rs` keeps `DecimalParameter`. Model `Model/DecimalParameter.lean` mirrors it, over `Dec` for `BigDecimal` and a driver model `driverEncode` for the wire encoder |
| Driver check | The encoder is ported into `hdbconnect-formal-tests/src/upstream_wire_decimal.rs` and compared with `driverEncode` (`driver_encode` op) |
| Dates | `parse_date` reads the hybrid label and saturates; `days_from_civil` and `parse_datetime` stay byte-identical, so the datetime statements and proofs need no re-check. `HanaDate` is the only public crossing between labels and days; the Julian formula is private to `parse_date` |
| Spec-side inverse | `labelOfDay` and `renderHybrid` exist only in Lean (no Rust, no op); the differential test draws a raw day `r` and feeds `upstream_render(r)` to `parse_date` |
| Unchanged | The statements and models of FR-009-001..004 are byte-identical to commit 8f69b3a (`git diff 8f69b3a -- formal/Hdb/Spec/Decimal.lean formal/Hdb/Model/{Decimal,Rounding,Bounded}.lean` is empty) |
| Ownership | Until `statements_approved` the sdd agent owns every `sorry` stub in `formal/Hdb/Proofs/`; afterwards the developer proves them, and the sdd agent alone inserts proof bodies into `Proofs/DecimalParameter.lean` |

Risk R6: the proofs of D5 (a string grammar) and D6 (the driver model) may take long; if they still hold `sorry` once everything else is validated, the user chooses to wait or to lower FR-009-005..007 to `target: L1` and file the proofs as a follow-up.

## 13. See Also

- [[009-formal-numeric-kernels/spec|spec]]
- [[009-formal-numeric-kernels/tasks|tasks]]
