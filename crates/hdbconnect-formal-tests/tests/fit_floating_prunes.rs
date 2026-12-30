//! #427: the range pre-check and the starting scale of `fit_floating` are performance prunes.
//!
//! They change no result the oracle can see, so only time and arithmetic overflow tell that they
//! are still there: without the starting scale a huge mantissa runs the digit-dropping loop
//! quadratically, and without the range pre-check the extreme scales overflow. Each case runs on
//! its own thread with a deadline far above the pruned running time.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use bigdecimal::BigDecimal;
use bigdecimal::num_bigint::BigInt;
use hdbconnect_arrow::formal::{DecimalBindError, DecimalFit, fit_floating};

const DEADLINE: Duration = Duration::from_secs(20);

/// Digits of a number that is far longer than any wire mantissa.
const HUGE_DIGITS: u32 = 100_000;

/// `fit_floating(number)`, or a panic if it does not finish within [`DEADLINE`].
fn fit_within_deadline(number: BigDecimal) -> Result<DecimalFit, DecimalBindError> {
    let (send, receive) = mpsc::channel();
    let started = Instant::now();
    thread::spawn(move || {
        let _ = send.send(fit_floating(&number));
    });
    receive.recv_timeout(DEADLINE).unwrap_or_else(|_| {
        panic!(
            "fit_floating did not finish in {DEADLINE:?} (waited {:?}): a prune is gone",
            started.elapsed()
        )
    })
}

/// The digit `7` repeated `count` times.
fn sevens(count: u32) -> BigInt {
    (BigInt::from(10_u8).pow(count) - 1_u8) / 9_u8 * 7_u8
}

#[test]
fn fit_floating_shortens_a_huge_mantissa_with_an_in_range_exponent_in_bounded_time() {
    // 7777777777.777...: 100000 digits, leading exponent 9.
    let number = BigDecimal::new(sevens(HUGE_DIGITS), i64::from(HUGE_DIGITS) - 10);

    let fit = fit_within_deadline(number);

    assert!(
        matches!(&fit, Ok(DecimalFit::Shortened(text)) if text.starts_with("7777777777777777")),
        "{fit:?}"
    );
}

#[test]
fn fit_floating_refuses_a_huge_mantissa_with_a_huge_exponent_in_bounded_time() {
    let number = BigDecimal::new(sevens(HUGE_DIGITS), -(i64::MAX / 4));

    assert_eq!(
        fit_within_deadline(number),
        Err(DecimalBindError::OutOfRange)
    );
}

#[test]
fn fit_floating_refuses_the_extreme_scales_without_overflowing() {
    for scale in [i64::MIN, i64::MIN + 1, i64::MAX] {
        let number = BigDecimal::new(sevens(100), scale);

        assert_eq!(
            fit_within_deadline(number),
            Err(DecimalBindError::OutOfRange),
            "scale {scale}"
        );
    }
}
