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

use std::borrow::Cow;
use std::ops::RangeInclusive;
use std::str::FromStr;

use bigdecimal::{BigDecimal, ToPrimitive, Zero};
use hdbconnect_async::TypeId;

/// Exponents of the wire format of a floating `DECIMAL`.
const EXPONENTS: RangeInclusive<i128> = -6143..=6144;
/// Bits of its mantissa; the driver drops the digits that do not fit.
const MANTISSA_BITS: u64 = 113;
/// The driver writes the exponent over the highest of them, so only these arrive (#390).
const INTACT_BITS: u64 = 112;
/// Most digits a mantissa of `MANTISSA_BITS` has.
const MANTISSA_DIGITS: u64 = 35;
/// Digits of `i128::MAX`.
const FIXED_DIGITS: i128 = 39;
/// Longest text handed on as it is.
const PLAIN_LENGTH: usize = 64;
/// Digits kept of longer text: more than either layout can send.
const KEPT_DIGITS: usize = 40;

/// Why a value must not be bound to a `DECIMAL` parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.reason())]
#[non_exhaustive]
pub enum DecimalBindError {
    /// The text is not a finite number.
    NotANumber,
    /// The number does not fit the wire format of the parameter.
    OutOfRange,
    /// The driver would not truncate the number, yet send another one.
    Corrupted,
}

impl DecimalBindError {
    /// The message of the error, for callers that keep static reasons.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::NotANumber => "value is not a number a DECIMAL parameter can hold",
            Self::OutOfRange => "number is out of range for the DECIMAL parameter",
            Self::Corrupted => {
                "the driver would send a different number for these digits to the DECIMAL parameter"
            }
        }
    }
}

/// What to bind for an accepted value.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecimalFit {
    /// The text itself.
    AsIs,
    /// `"0"`: a zero, or a number cut off to zero at the scale of the parameter, whose
    /// own text the driver may be unable to encode.
    Zero,
    /// This shorter text: the number without the digits that do not arrive.
    Shortened(String),
}

impl DecimalFit {
    /// The text to bind instead of the checked one, `None` to bind that one.
    #[must_use]
    pub fn replacement(self) -> Option<String> {
        match self {
            Self::AsIs => None,
            Self::Zero => Some("0".to_owned()),
            Self::Shortened(text) => Some(text),
        }
    }
}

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

/// How the driver encodes a number for a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    Floating,
    /// An integer of at most `max` in magnitude, counting units of `10^-scale`.
    Fixed {
        max: i128,
        scale: i16,
    },
}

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
        let short = shortened(text).ok_or(DecimalBindError::NotANumber)?;
        let number = BigDecimal::from_str(&short).map_err(|_| DecimalBindError::NotANumber)?;
        let fit = match self.0 {
            Layout::Floating => fit_floating(&number),
            Layout::Fixed { max, scale } => fit_fixed(&number, max, scale),
        }?;
        Ok(match (fit, short) {
            (DecimalFit::AsIs, Cow::Owned(short)) => DecimalFit::Shortened(short),
            (fit, _) => fit,
        })
    }
}

/// `text` if it is short, else a short number that every layout treats the same.
///
/// Accepts what `BigDecimal` parses; `None` for long text that is no such number.
fn shortened(text: &str) -> Option<Cow<'_, str>> {
    if text.len() <= PLAIN_LENGTH {
        return Some(Cow::Borrowed(text));
    }
    let (base, exponent) = match text.split_once(['e', 'E']) {
        Some((base, exponent)) => (base, exponent.parse::<i128>().ok()?),
        None => (text, 0),
    };
    let (sign, base) = base.strip_prefix('-').map_or_else(
        || ("", base.strip_prefix('+').unwrap_or(base)),
        |rest| ("-", rest),
    );

    let mut kept = String::with_capacity(KEPT_DIGITS + 1);
    let (mut point, mut digits) = (false, false);
    // Digits after the point, significant digits, and those up to the last non-zero one.
    let (mut fraction, mut significant, mut used) = (0_i128, 0_usize, 0_usize);
    for byte in base.bytes() {
        match byte {
            b'0'..=b'9' => {
                digits = true;
                fraction += i128::from(point);
                if significant == 0 && byte == b'0' {
                    continue;
                }
                significant += 1;
                if byte != b'0' {
                    used = significant;
                }
                if kept.len() < KEPT_DIGITS {
                    kept.push(char::from(byte));
                }
            }
            b'_' if digits => {}
            b'.' if !point => point = true,
            _ => return None,
        }
    }
    let scale = i64::try_from(fraction.checked_sub(exponent)?).ok()?;
    if !digits {
        return None;
    }
    if used == 0 {
        return Some(Cow::Owned(format!("0e{}", -i128::from(scale))));
    }
    kept.truncate(used);
    let mut cut = significant - kept.len();
    if used > KEPT_DIGITS {
        // Stands for the non-zero digits left out, so that they still count as dropped.
        kept.push('1');
        cut -= 1;
    }
    let exponent = i128::try_from(cut).ok()? - i128::from(scale);
    Some(Cow::Owned(format!("{sign}{kept}e{exponent}")))
}

fn fit_floating(number: &BigDecimal) -> Result<DecimalFit, DecimalBindError> {
    let scale = i128::from(number.fractional_digit_count());
    if number.is_zero() {
        return Ok(if EXPONENTS.contains(&-scale) {
            DecimalFit::AsIs
        } else {
            DecimalFit::Zero
        });
    }
    // The exponent of the leading digit; the wire exponent is at most 34 below it.
    let leading = i128::from(number.digits()) - 1 - scale;
    let reachable = *EXPONENTS.start()..=*EXPONENTS.end() + i128::from(MANTISSA_DIGITS);
    if !reachable.contains(&leading) {
        return Err(DecimalBindError::OutOfRange);
    }
    let number = number.normalized();
    let excess = number.digits().saturating_sub(MANTISSA_DIGITS);
    let mut scale = number.fractional_digit_count()
        - i64::try_from(excess).map_err(|_| DecimalBindError::OutOfRange)?;
    let mut mantissa = number.with_scale(scale).as_bigint_and_exponent().0;
    while mantissa.bits() > MANTISSA_BITS {
        scale -= 1;
        mantissa = number.with_scale(scale).as_bigint_and_exponent().0;
    }
    let in_range = |scale: i64| EXPONENTS.contains(&-i128::from(scale));
    // A normalized number ends in no zero, so every digit the driver drops changes it.
    let cut = scale < number.fractional_digit_count();
    if mantissa.bits() > INTACT_BITS {
        if !cut {
            return Err(if in_range(scale) {
                DecimalBindError::Corrupted
            } else {
                DecimalBindError::OutOfRange
            });
        }
        scale -= 1;
        mantissa = number.with_scale(scale).as_bigint_and_exponent().0;
    } else if !cut {
        return if in_range(scale) {
            Ok(DecimalFit::AsIs)
        } else {
            Err(DecimalBindError::OutOfRange)
        };
    }
    // The driver strips trailing zeros before it checks the exponent.
    let short = BigDecimal::new(mantissa, scale).normalized();
    if !in_range(short.fractional_digit_count()) {
        return Err(DecimalBindError::OutOfRange);
    }
    let (mantissa, scale) = short.into_bigint_and_exponent();
    Ok(DecimalFit::Shortened(format!(
        "{mantissa}e{}",
        -i128::from(scale)
    )))
}

fn fit_fixed(number: &BigDecimal, max: i128, scale: i16) -> Result<DecimalFit, DecimalBindError> {
    if number.is_zero() {
        return Ok(DecimalFit::AsIs);
    }
    // Checked first: rescaling computes a power of ten as large as the exponent.
    let digits = i128::from(number.digits()) + i128::from(scale)
        - i128::from(number.fractional_digit_count());
    if digits > FIXED_DIGITS {
        return Err(DecimalBindError::OutOfRange);
    }
    if digits <= 0 {
        return Ok(DecimalFit::Zero);
    }
    number
        .with_scale(i64::from(scale))
        .as_bigint_and_exponent()
        .0
        .to_i128()
        .filter(|units| (-max - 1..=max).contains(units))
        .map(|_| DecimalFit::AsIs)
        .ok_or(DecimalBindError::OutOfRange)
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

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
