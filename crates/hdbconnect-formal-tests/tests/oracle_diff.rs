//! Differential tests: the Rust kernels and builders against the Lean oracle (#411).
//!
//! Every test is `#[ignore]`d because it needs the oracle executable. Run them with
//! `mise run formal:diff`, which builds the oracle, sets `FORMAL_ORACLE` and passes
//! `-- --ignored`. A missing or failing oracle fails the test with the command to fix it;
//! a test never passes silently without having compared anything.

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use hdbconnect_formal_tests::oracle::{Oracle, OracleError};
use hdbconnect_formal_tests::rust_side::evaluate;
use hdbconnect_formal_tests::strategy::{
    column, convert_request, decimal_text_edges, driver_encode_request, edge_mantissas,
    fit_fixed_request, fit_floating_request, parse_decimal_request, rescale_request, round_request,
    scale_diff_edges, shortened_request, target_scale, temporal_edges, temporal_request,
    timestamp_micros_request,
};
use hdbconnect_formal_tests::upstream_render::{DAYDATE_RAW_MAX, render_daydate};
use hdbconnect_formal_tests::wire::{
    ConvertInput, Request, RescaleInput, RescaleKernel, RoundInput, Rounding, TemporalInput,
    TemporalKind, TextInput,
};
use proptest::prelude::*;
use proptest::test_runner::{FileFailurePersistence, TestRunner};

const COLUMN_SAMPLES: usize = 40;

static ORACLE: OnceLock<Result<Mutex<Oracle>, OracleError>> = OnceLock::new();

fn oracle() -> MutexGuard<'static, Oracle> {
    match ORACLE.get_or_init(|| Oracle::from_env().map(Mutex::new)) {
        Ok(oracle) => oracle.lock().unwrap_or_else(PoisonError::into_inner),
        Err(error) => panic!("{error}"),
    }
}

/// Compares both implementations on `request`.
fn agree(request: &Request) -> Result<(), TestCaseError> {
    let rust = evaluate(request).map_err(|error| TestCaseError::fail(error.to_string()))?;
    let lean = oracle()
        .evaluate(request)
        .map_err(|error| TestCaseError::fail(format!("{error} for {request:?}")))?;
    prop_assert_eq!(rust, lean, "request {:?}", request);
    Ok(())
}

fn config() -> ProptestConfig {
    ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Off)),
        ..ProptestConfig::default()
    }
}

/// Compares both implementations on `request` and fails the test on a difference.
fn check(request: &Request) {
    if let Err(error) = agree(request) {
        panic!("{error}");
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn rescale_matches_oracle(request in rescale_request()) {
        agree(&request)?;
    }

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn round_half_even_matches_oracle(request in round_request()) {
        agree(&request)?;
    }

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn convert_matches_oracle(request in convert_request()) {
        agree(&request)?;
    }

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn parse_temporal_matches_oracle(request in temporal_request()) {
        agree(&request)?;
    }

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn timestamp_micros_matches_oracle(request in timestamp_micros_request()) {
        agree(&request)?;
    }

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn parse_decimal_matches_oracle(request in parse_decimal_request()) {
        agree(&request)?;
    }

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn shortened_matches_oracle(request in shortened_request()) {
        agree(&request)?;
    }

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn fit_floating_matches_oracle(request in fit_floating_request()) {
        agree(&request)?;
    }

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn fit_fixed_matches_oracle(request in fit_fixed_request()) {
        agree(&request)?;
    }

    #[test]
    #[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
    fn driver_encode_matches_oracle(request in driver_encode_request()) {
        agree(&request)?;
    }
}

#[test]
#[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
fn every_rescale_edge_matches_oracle() {
    for mantissa in edge_mantissas() {
        let kernels = [RescaleKernel::ToI128, RescaleKernel::ToI256]
            .into_iter()
            .chain(
                i128::try_from(&mantissa)
                    .is_ok()
                    .then_some(RescaleKernel::I128),
            );
        for kernel in kernels {
            for diff in scale_diff_edges(&mantissa) {
                check(&Request::Rescale(RescaleInput {
                    kernel,
                    mantissa: mantissa.clone().into(),
                    scale_diff: diff.into(),
                }));
            }
        }
    }
}

#[test]
#[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
fn every_rounding_edge_matches_oracle() {
    for mantissa in edge_mantissas() {
        let bits = mantissa.bits();
        for dropped in [
            0,
            1,
            2,
            38,
            39,
            bits.saturating_sub(1),
            bits,
            bits + 1,
            u64::MAX,
        ] {
            check(&Request::RoundHalfEven(RoundInput {
                mantissa: mantissa.clone().into(),
                dropped: dropped.into(),
            }));
        }
    }
}

#[test]
#[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
fn every_conversion_edge_matches_oracle() {
    let mut runner = TestRunner::deterministic();
    let columns: Vec<_> = (0..COLUMN_SAMPLES)
        .map(|_| {
            column()
                .new_tree(&mut runner)
                .expect("a column strategy never rejects")
                .current()
        })
        .collect();
    assert_eq!(columns.len(), COLUMN_SAMPLES);
    for column in columns {
        for mantissa in edge_mantissas() {
            for diff in scale_diff_edges(&mantissa) {
                for rounding in [Rounding::Exact, Rounding::HalfEven] {
                    check(&Request::Convert(ConvertInput {
                        column,
                        rounding,
                        mantissa: mantissa.clone().into(),
                        exponent: target_scale(column).saturating_sub(diff).into(),
                    }));
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
fn every_temporal_edge_matches_oracle() {
    for kind in [
        TemporalKind::Date,
        TemporalKind::Time,
        TemporalKind::Datetime,
    ] {
        for text in temporal_edges(kind) {
            check(&Request::ParseTemporal(TemporalInput { kind, text }));
        }
    }
}

#[test]
#[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
fn every_timestamp_micros_edge_matches_oracle() {
    for text in temporal_edges(TemporalKind::Datetime) {
        check(&Request::TimestampMicros(TextInput { text }));
    }
}

#[test]
#[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
fn every_decimal_text_edge_matches_oracle() {
    for text in decimal_text_edges() {
        for request in [
            Request::ParseDecimal(TextInput { text: text.clone() }),
            Request::Shortened(TextInput { text }),
        ] {
            check(&request);
        }
    }
}

/// Raw values per oracle round of the exhaustive `DAYDATE` comparison.
const DAYDATE_CHUNK: i32 = 65_536;

/// Every raw `DAYDATE`, 0 to 3 652 061, rendered as `hdbconnect` renders it and parsed by
/// both implementations; raw 0 to 2 saturate to 0001-01-01 in both.
#[test]
#[ignore = "needs the Lean oracle: run `mise run formal:diff`"]
fn every_daydate_label_matches_oracle() {
    let mut first = 0_i32;
    while first <= DAYDATE_RAW_MAX {
        let last = first.saturating_add(DAYDATE_CHUNK - 1).min(DAYDATE_RAW_MAX);
        let requests: Vec<Request> = (first..=last)
            .map(|raw| {
                Request::ParseTemporal(TemporalInput {
                    kind: TemporalKind::Date,
                    text: render_daydate(raw),
                })
            })
            .collect();
        let lean = oracle()
            .evaluate_batch(&requests)
            .unwrap_or_else(|error| panic!("{error} in raw {first}..={last}"));
        assert_eq!(lean.len(), requests.len());
        for ((raw, request), lean) in (first..=last).zip(&requests).zip(lean) {
            let rust = evaluate(request).expect("a date text is a valid request");
            assert_eq!(rust, lean, "raw {raw}, text {request:?}");
        }
        first = last + 1;
    }
}
