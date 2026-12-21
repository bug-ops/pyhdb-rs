//! The range of numbers each `DECIMAL` parameter layout can be sent as.
//!
//! This is the pure core of [`crate::DecimalParameter`]: text in, the decision what to bind
//! out, with no HANA types, so the formal model in `formal/` mirrors it and the differential
//! tests compare against it.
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
pub const PLAIN_LENGTH: usize = 64;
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

/// How the driver encodes a number for a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// A floating `DECIMAL`.
    Floating,
    /// An integer of at most `max` in magnitude, counting units of `10^-scale`.
    Fixed {
        /// The largest unit count; the smallest is `-max - 1`.
        max: i128,
        /// Fractional digits of the parameter.
        scale: i16,
    },
}

/// Checks the text of a number against `layout` before it is handed to the driver.
///
/// # Errors
///
/// [`DecimalBindError`] if the driver cannot send this number, apart from the truncation to
/// the precision of the parameter that it always applies.
pub fn check(layout: Layout, text: &str) -> Result<DecimalFit, DecimalBindError> {
    let short = shortened(text).ok_or(DecimalBindError::NotANumber)?;
    let number = BigDecimal::from_str(&short).map_err(|_| DecimalBindError::NotANumber)?;
    let fit = match layout {
        Layout::Floating => fit_floating(&number),
        Layout::Fixed { max, scale } => fit_fixed(&number, max, scale),
    }?;
    Ok(match (fit, short) {
        (DecimalFit::AsIs, Cow::Owned(short)) => DecimalFit::Shortened(short),
        (fit, _) => fit,
    })
}

/// The sign, the rest, whether the point is already seen and the fractional digits so far.
///
/// `BigDecimal` also reads a sign right after a leading point, counting it as a fractional
/// position.
fn split_sign(base: &str) -> (&'static str, &str, bool, i128) {
    if let Some(rest) = base.strip_prefix(".-") {
        return ("-", rest, true, 1);
    }
    if let Some(rest) = base.strip_prefix(".+") {
        return ("", rest, true, 1);
    }
    if let Some(rest) = base.strip_prefix('-') {
        return ("-", rest, false, 0);
    }
    ("", base.strip_prefix('+').unwrap_or(base), false, 0)
}

/// `text` if it is short, else a short number that every layout treats the same.
///
/// Accepts what `BigDecimal` parses; `None` for long text that is no such number.
pub fn shortened(text: &str) -> Option<Cow<'_, str>> {
    if text.len() <= PLAIN_LENGTH {
        return Some(Cow::Borrowed(text));
    }
    let (base, exponent) = match text.split_once(['e', 'E']) {
        Some((base, exponent)) => (base, exponent.parse::<i128>().ok()?),
        None => (text, 0),
    };
    let (sign, base, mut point, mut fraction) = split_sign(base);

    let mut kept = String::with_capacity(KEPT_DIGITS + 1);
    let mut digits = false;
    // Significant digits, and those up to the last non-zero one.
    let (mut significant, mut used) = (0_usize, 0_usize);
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
    // Clamped to `i64::MAX` so that the scale of the short text still fits `i64`.
    let exponent = (i128::try_from(cut).ok()? - i128::from(scale)).min(i128::from(i64::MAX));
    Some(Cow::Owned(format!("{sign}{kept}e{exponent}")))
}

/// Fit of a number to a floating `DECIMAL`: as it is, a shorter number that arrives intact,
/// or why none does.
///
/// # Errors
///
/// [`DecimalBindError::OutOfRange`] when no exponent of the wire format reaches the number,
/// [`DecimalBindError::Corrupted`] when the driver would send other digits without truncating.
pub fn fit_floating(number: &BigDecimal) -> Result<DecimalFit, DecimalBindError> {
    let scale = i128::from(number.fractional_digit_count());
    if number.is_zero() {
        return Ok(if EXPONENTS.contains(&-scale) {
            DecimalFit::AsIs
        } else {
            DecimalFit::Zero
        });
    }
    // Prune, not a rule: a leading exponent outside this range ends out of range below anyway, so
    // this only skips the work. Guarded by `fit_floating_prunes.rs` (removal panics or times out).
    // The exponent of the leading digit; the wire exponent is at most 34 below it.
    let leading = i128::from(number.digits()) - 1 - scale;
    let reachable = *EXPONENTS.start()..=*EXPONENTS.end() + i128::from(MANTISSA_DIGITS);
    if !reachable.contains(&leading) {
        return Err(DecimalBindError::OutOfRange);
    }
    let number = number.normalized();
    // Prune: the loop below reaches the same scale from any start above it, but would take one step
    // per surplus digit; starting at the cut keeps huge mantissas fast.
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

/// Fit of a number to a fixed `DECIMAL` of at most `max` units of `10^-scale`.
///
/// # Errors
///
/// [`DecimalBindError::OutOfRange`] when the units do not fit.
pub fn fit_fixed(
    number: &BigDecimal,
    max: i128,
    scale: i16,
) -> Result<DecimalFit, DecimalBindError> {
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
