//! The range of numbers a `REAL` or `DOUBLE` parameter accepts as text.
//!
//! The driver parses such text with `str::parse`, which turns a number that is too large
//! into infinity instead of failing, so every caller that binds text checks it first.

use hdbconnect_async::TypeId;

/// Whether the driver would bind the number in `text` as infinity.
///
/// Text without digits, such as `"inf"` or `"NaN"`, spells the value it is bound as. The
/// answer is `false` for every parameter type other than `REAL` and `DOUBLE`.
///
/// # Examples
///
/// ```
/// use hdbconnect_arrow::float_text_overflows;
/// use hdbconnect_async::TypeId;
///
/// assert!(float_text_overflows(TypeId::REAL, "1e39"));
/// assert!(!float_text_overflows(TypeId::DOUBLE, "1e39"));
/// assert!(!float_text_overflows(TypeId::REAL, "-inf"));
/// ```
#[must_use]
pub fn float_text_overflows(type_id: TypeId, text: &str) -> bool {
    let infinite = match type_id {
        TypeId::REAL => text.parse().is_ok_and(f32::is_infinite),
        TypeId::DOUBLE => text.parse().is_ok_and(f64::is_infinite),
        _ => false,
    };
    infinite && text.bytes().any(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_numbers_out_of_range_for_a_float_type_overflow() {
        for (type_id, text) in [
            (TypeId::REAL, "1e39"),
            (TypeId::REAL, "-1e39"),
            (TypeId::DOUBLE, "1e309"),
        ] {
            assert!(float_text_overflows(type_id, text), "{type_id} {text}");
        }
        for (type_id, text) in [
            (TypeId::REAL, "3.4e38"),
            (TypeId::DOUBLE, "1e39"),
            (TypeId::REAL, "inf"),
            (TypeId::DOUBLE, "-Infinity"),
            (TypeId::DOUBLE, "NaN"),
            (TypeId::DOUBLE, "1e309x"),
            (TypeId::DECIMAL, "1e309"),
        ] {
            assert!(!float_text_overflows(type_id, text), "{type_id} {text}");
        }
    }
}
