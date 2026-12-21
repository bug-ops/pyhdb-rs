//! The range of numbers each `DECIMAL` parameter type can be sent as.
//!
//! The driver finds a value it cannot encode only while it writes the request, which leaves
//! the connection broken, and it silently changes some others. Every caller that binds
//! parameters checks with [`DecimalParameter`] before the driver sees the value.
//!
//! A floating `DECIMAL` is sent with a mantissa of 113 bits, to which the driver truncates
//! longer numbers, but only 112 of them arrive. A number that is truncated anyway is cut by
//! one more digit; one that the driver would not truncate is refused.
//!
//! Parsing a number costs the driver time quadratic in its length, so long text is first
//! shortened in one pass, and the driver is handed the short form.

use hdbconnect_async::TypeId;

pub use crate::kernels::decimal_parameter::{DecimalBindError, DecimalFit};
use crate::kernels::decimal_parameter::{Layout, check};

/// A parameter of one of the `DECIMAL` types of a prepared statement.
///
/// # Examples
///
/// ```
/// use hdbconnect_arrow::{DecimalBindError, DecimalFit, DecimalParameter};
/// use hdbconnect_async::TypeId;
///
/// let parameter = DecimalParameter::new(TypeId::FIXED8, 2).expect("a DECIMAL type");
/// assert_eq!(parameter.check("12.50"), Ok(DecimalFit::AsIs));
/// assert_eq!(parameter.check("1e30"), Err(DecimalBindError::OutOfRange));
/// assert!(DecimalParameter::new(TypeId::INT, 0).is_none());
///
/// let floating = DecimalParameter::new(TypeId::DECIMAL, 0).expect("a DECIMAL type");
/// // 40 digits are truncated in any case, 34 sevens would arrive as another number.
/// let long = "1000000000000000055511151231257827021181";
/// let cut = "1000000000000000055511151231257827e6".to_owned();
/// assert_eq!(floating.check(long), Ok(DecimalFit::Shortened(cut)));
/// assert_eq!(
///     floating.check(&"7".repeat(34)),
///     Err(DecimalBindError::Corrupted)
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecimalParameter(Layout);

impl DecimalParameter {
    /// The parameter described by `type_id` and `scale`, `None` if it is no `DECIMAL`.
    #[must_use]
    pub const fn new(type_id: TypeId, scale: i16) -> Option<Self> {
        let max = match type_id {
            TypeId::DECIMAL => return Some(Self(Layout::Floating)),
            TypeId::FIXED8 => i64::MAX as i128,
            TypeId::FIXED12 => (1 << 95) - 1,
            TypeId::FIXED16 => i128::MAX,
            _ => return None,
        };
        Some(Self(Layout::Fixed { max, scale }))
    }

    /// Check the text of a number before it is handed to the driver.
    ///
    /// # Errors
    ///
    /// [`DecimalBindError`] if the driver cannot send this number, apart from the
    /// truncation to the precision of the parameter that it always applies.
    pub fn check(self, text: &str) -> Result<DecimalFit, DecimalBindError> {
        check(self.0, text)
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::str::FromStr;

    use bigdecimal::BigDecimal;

    use super::*;
    use crate::kernels::decimal_parameter::PLAIN_LENGTH;

    const FLOATING: DecimalParameter = DecimalParameter(Layout::Floating);

    fn fit(parameter: DecimalParameter, text: &str) -> Result<DecimalFit, DecimalBindError> {
        parameter.check(text)
    }

    fn fixed(id: TypeId, scale: i16) -> DecimalParameter {
        DecimalParameter::new(id, scale).unwrap()
    }

    #[test]
    fn floating_decimals_are_limited_by_their_exponent() {
        for kept in [
            "1e6144",
            "-1e-6143",
            "123.456",
            "0",
            "0e6144",
            "0e-6143",
            "12e6144",
            "1.2e-6142",
        ] {
            assert_matches!(fit(FLOATING, kept), Ok(DecimalFit::AsIs), "{kept}");
        }
        for refused in [
            "1e6145",
            "1e7000",
            "-1e7000",
            "1e-6144",
            "10e6144",
            "1.2e-6143",
            "1e1000000000000",
            "1e9223372036854775807",
            &format!("{}e6120", "9".repeat(60)),
        ] {
            assert!(fit(FLOATING, refused).is_err(), "{refused}");
        }
        assert_matches!(fit(FLOATING, "0e7000"), Ok(DecimalFit::Zero));
    }

    #[test]
    fn floating_decimals_are_refused_where_only_the_driver_would_change_them() {
        let limit = 1_u128 << 112;
        let largest = (limit - 1).to_string();
        for kept in [largest.clone(), format!("-{largest}000e-7")] {
            assert_matches!(fit(FLOATING, &kept), Ok(DecimalFit::AsIs), "{kept}");
        }
        for refused in [
            limit.to_string(),
            format!("-{limit}e5"),
            "7".repeat(34),
            // 35 digits within 113 bits, which the driver does not truncate.
            format!("1{}1", "0".repeat(33)),
        ] {
            assert_matches!(
                fit(FLOATING, &refused),
                Err(DecimalBindError::Corrupted),
                "{refused}"
            );
        }
    }

    #[test]
    fn numbers_truncated_anyway_are_handed_over_shortened() {
        let limit = 1_u128 << 112;
        let largest = limit - 1;
        // `Decimal(0.3)` of Python.
        let third = "0.299999999999999988897769753748434595763683319091796875";
        // `Decimal(0.1)` of Python.
        let tenth = "0.1000000000000000055511151231257827021181583404541015625";
        for (text, expected) in [
            (
                third.to_owned(),
                "2999999999999999888977697537484345e-34".to_owned(),
            ),
            // Truncated by the driver to just below the limit.
            (format!("{largest}999999"), format!("{largest}e6")),
            // Above 113 bits, so the driver truncates one digit more.
            ("2".repeat(60), format!("{}e26", "2".repeat(34))),
            (
                tenth.to_owned(),
                "1000000000000000055511151231257827e-34".to_owned(),
            ),
            (
                format!("-{tenth}"),
                "-1000000000000000055511151231257827e-34".to_owned(),
            ),
            // 34 digits are left after the driver's cut, still above the limit.
            ("7".repeat(60), format!("{}e27", "7".repeat(33))),
            (format!("{limit}000001"), format!("{}e7", limit / 10)),
        ] {
            assert_eq!(
                fit(FLOATING, &text),
                Ok(DecimalFit::Shortened(expected)),
                "{text}"
            );
        }
        let out_of_range = format!("{}e6120", "7".repeat(60));
        assert_eq!(
            fit(FLOATING, &out_of_range),
            Err(DecimalBindError::OutOfRange)
        );

        let fixed = fixed(TypeId::FIXED16, 0);
        assert_matches!(fit(fixed, &limit.to_string()), Ok(DecimalFit::AsIs));
    }

    #[test]
    fn fixed_decimals_are_limited_by_their_width_and_scale() {
        let eight = fixed(TypeId::FIXED8, 2);
        assert_matches!(fit(eight, "92233720368547758.07"), Ok(DecimalFit::AsIs));
        assert_matches!(fit(eight, "-92233720368547758.08"), Ok(DecimalFit::AsIs));
        assert!(fit(eight, "92233720368547758.08").is_err());
        assert!(fit(eight, &i64::MAX.to_string()).is_err());

        let twelve = fixed(TypeId::FIXED12, 0);
        assert_matches!(
            fit(twelve, "39614081257132168796771975167"),
            Ok(DecimalFit::AsIs)
        );
        assert!(fit(twelve, "39614081257132168796771975168").is_err());

        let sixteen = fixed(TypeId::FIXED16, 0);
        assert_matches!(fit(sixteen, &i128::MAX.to_string()), Ok(DecimalFit::AsIs));
        assert!(fit(sixteen, "1e39").is_err());
        assert!(fit(sixteen, "1e1000000000000").is_err());
        assert_matches!(fit(sixteen, "1e-1000000000000"), Ok(DecimalFit::Zero));
    }

    #[test]
    fn long_text_is_shortened_without_changing_what_is_sent() {
        let zeros = "0".repeat(100);
        let eight = fixed(TypeId::FIXED8, 2);
        for (parameter, text, expected) in [
            (FLOATING, format!("{zeros}12.5"), "125e-1"),
            (FLOATING, format!("-12{zeros}"), "-12e100"),
            (FLOATING, format!("+1_2.5{zeros}"), "125e-1"),
            (eight, format!("-12.349{zeros}9"), "-1234900000"),
            (eight, format!("0.{zeros}5e101"), "5e0"),
        ] {
            let Ok(DecimalFit::Shortened(short)) = fit(parameter, &text) else {
                panic!("{text}");
            };
            if parameter == FLOATING {
                assert_eq!(short, expected, "{text}");
            }
            assert_eq!(
                BigDecimal::from_str(&short).unwrap().with_scale(2),
                BigDecimal::from_str(&text).unwrap().with_scale(2),
                "{text}"
            );
        }
        assert_matches!(fit(eight, &format!("0.{zeros}1")), Ok(DecimalFit::Zero));
        for text in [
            format!("{zeros}x"),
            format!("{zeros}.1.2"),
            format!("_{zeros}"),
            format!("-+{zeros}"),
            format!("{zeros}e"),
        ] {
            assert_eq!(
                fit(FLOATING, &text),
                Err(DecimalBindError::NotANumber),
                "{text}"
            );
        }
    }

    #[test]
    fn a_huge_exponent_is_out_of_range_with_or_without_shortening() {
        let exponent = format!("e{}", i64::MAX);
        let short = format!("1{exponent}");
        let long = format!("1{}{exponent}", "7".repeat(80));
        for parameter in [FLOATING, fixed(TypeId::FIXED16, 0)] {
            for text in [&short, &long] {
                assert_eq!(
                    fit(parameter, text),
                    Err(DecimalBindError::OutOfRange),
                    "{parameter:?} {text}"
                );
            }
        }
    }

    #[test]
    fn a_sign_after_a_leading_point_is_read_as_by_bigdecimal() {
        for sign in ["+", "-"] {
            let text = format!(".{sign}{}", "5".repeat(70));
            let Ok(DecimalFit::Shortened(short)) = fit(FLOATING, &text) else {
                panic!("{text}");
            };
            let long = BigDecimal::from_str(&text).unwrap();
            assert_eq!(
                BigDecimal::from_str(&short).unwrap().with_scale(10),
                long.with_scale(10)
            );
            assert_eq!(fit(FLOATING, &format!(".{sign}5")), Ok(DecimalFit::AsIs));
        }
        let zeros = format!(".+{}", "0".repeat(70));
        assert_eq!(
            fit(FLOATING, &zeros),
            Ok(DecimalFit::Shortened("0e-71".to_owned()))
        );
    }

    #[test]
    fn a_second_or_misplaced_sign_is_not_a_number() {
        let digits = "5".repeat(70);
        for text in [
            format!("+.+{digits}"),
            format!(".++{digits}"),
            format!(".+_{digits}"),
            format!("-.-{digits}"),
        ] {
            assert_eq!(
                fit(FLOATING, &text),
                Err(DecimalBindError::NotANumber),
                "{text}"
            );
        }
    }

    #[test]
    fn very_long_numbers_cost_linear_time() {
        let digits = "1".repeat(2_000_000);
        let started = std::time::Instant::now();
        for text in [format!("0.{digits}"), format!("{digits}e-1999990")] {
            for parameter in [FLOATING, fixed(TypeId::FIXED16, 2)] {
                let fit = fit(parameter, &text).unwrap().replacement().unwrap();
                assert!(fit.len() < PLAIN_LENGTH, "{fit}");
            }
        }
        assert!(
            fit(fixed(TypeId::FIXED8, 0), &digits).is_err(),
            "too many digits"
        );
        // Quadratic parsing of this input takes minutes.
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
    }

    #[test]
    fn text_that_is_no_number_is_refused() {
        for text in ["NaN", "Infinity", "abc", ""] {
            assert!(fit(FLOATING, text).is_err(), "{text}");
        }
    }
}
