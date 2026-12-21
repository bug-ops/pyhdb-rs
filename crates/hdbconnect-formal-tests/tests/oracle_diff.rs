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
    column, convert_request, edge_mantissas, rescale_request, round_request, scale_diff_edges,
    target_scale, temporal_edges, temporal_request,
};
use hdbconnect_formal_tests::wire::{
    ConvertInput, Request, RescaleInput, RescaleKernel, RoundInput, Rounding, TemporalInput,
    TemporalKind,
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
