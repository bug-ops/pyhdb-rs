//! Offline checks of the decimal parameter kernel against the ported driver encoding.
//!
//! The oracle tests compare the kernel with the Lean model; these tests compare it with the
//! driver itself (`upstream_wire_decimal`), so the borders of the wire format (112 intact
//! bits, 113 mantissa bits, exponents -6143 and 6144) are pinned without Lean.

use std::str::FromStr;

use bigdecimal::BigDecimal;
use bigdecimal::num_bigint::BigInt;
use hdbconnect_arrow::formal::{DecimalBindError, DecimalFit, fit_floating};
use hdbconnect_formal_tests::strategy::edge_mantissas;
use hdbconnect_formal_tests::upstream_wire_decimal::{big_decimal_to_wire_decimal, wire_elements};

/// The number the server reads back from what the driver writes for `number`.
fn arrives(number: &BigDecimal) -> Option<BigDecimal> {
    let wire = wire_elements(big_decimal_to_wire_decimal(number).ok()?);
    let magnitude = BigDecimal::new(wire.mantissa.clone(), -wire.exponent);
    Some(if wire.negative { -magnitude } else { magnitude })
}

fn equal(left: &BigDecimal, right: &BigDecimal) -> bool {
    left.normalized() == right.normalized()
}

#[test]
fn fit_floating_agrees_with_what_the_driver_sends() {
    let exponents = [
        -6_145_i64, -6_144, -6_143, -6_142, -1, 0, 1, 33, 34, 35, 6_142, 6_143, 6_144, 6_145,
    ];
    for mantissa in edge_mantissas() {
        for exponent in exponents {
            let number = BigDecimal::new(mantissa.clone(), -exponent);
            let context = format!("{mantissa}e{exponent}");
            match fit_floating(&number) {
                Ok(DecimalFit::AsIs) => {
                    let sent = arrives(&number).unwrap_or_else(|| panic!("{context} is refused"));
                    assert!(equal(&sent, &number), "{context} arrives as {sent}");
                }
                Ok(DecimalFit::Shortened(text)) => {
                    let short = BigDecimal::from_str(&text).expect("a shortened text is a number");
                    let sent = arrives(&short).unwrap_or_else(|| panic!("{text} is refused"));
                    assert!(
                        equal(&sent, &short),
                        "{context} shortened to {text}: {sent}"
                    );
                    assert_ne!(text, "0", "{context}");
                }
                Ok(DecimalFit::Zero) => assert!(equal(&number, &BigDecimal::from(0)), "{context}"),
                Err(DecimalBindError::Corrupted) => {
                    let sent = arrives(&number).unwrap_or_else(|| panic!("{context} is refused"));
                    assert!(!equal(&sent, &number), "{context} is intact: {sent}");
                }
                Err(DecimalBindError::OutOfRange) => {}
                Ok(_) | Err(_) => panic!("unknown variant for {context}"),
            }
        }
    }
}

#[test]
fn fit_floating_borders_of_the_mantissa_and_the_exponent() {
    let power = |bits: u32| BigInt::from(2_u8).pow(bits);
    let fit = |mantissa: BigInt, exponent: i64| fit_floating(&BigDecimal::new(mantissa, -exponent));
    let one = BigInt::from(1_u8);
    assert_eq!(fit(power(112) - &one, 0), Ok(DecimalFit::AsIs));
    assert_eq!(fit(power(112), 0), Err(DecimalBindError::Corrupted));
    assert!(matches!(fit(power(113), 0), Ok(DecimalFit::Shortened(_))));
    assert_eq!(fit(one.clone(), 6_144), Ok(DecimalFit::AsIs));
    assert_eq!(fit(one.clone(), 6_145), Err(DecimalBindError::OutOfRange));
    assert_eq!(fit(one.clone(), -6_143), Ok(DecimalFit::AsIs));
    assert_eq!(fit(one, -6_144), Err(DecimalBindError::OutOfRange));
}

#[test]
fn bind_error_reasons_and_replacements_are_distinct_and_exact() {
    let reasons = [
        DecimalBindError::NotANumber,
        DecimalBindError::OutOfRange,
        DecimalBindError::Corrupted,
    ]
    .map(DecimalBindError::reason);
    assert!(reasons.iter().all(|reason| reason.len() > 20));
    assert_ne!(reasons[0], reasons[1]);
    assert_ne!(reasons[1], reasons[2]);
    assert_eq!(DecimalBindError::OutOfRange.to_string(), reasons[1]);

    assert_eq!(DecimalFit::AsIs.replacement(), None);
    assert_eq!(DecimalFit::Zero.replacement().as_deref(), Some("0"));
    assert_eq!(
        DecimalFit::Shortened("12e3".to_owned())
            .replacement()
            .as_deref(),
        Some("12e3")
    );
}
