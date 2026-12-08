//! Parameter validation utilities.

use std::time::Duration;

use pyo3::prelude::*;

use crate::error::PyHdbError;

/// Lightweight validation query for connection health checks.
///
/// SAP HANA's `DUMMY` table is equivalent to Oracle's `DUAL` - a special
/// single-row, single-column table designed for this purpose.
pub const VALIDATION_QUERY: &str = "SELECT 1 FROM DUMMY";

/// Validates that a u32 parameter is positive (greater than 0).
///
/// # Arguments
///
/// * `value` - The value to validate
/// * `param_name` - The parameter name for error messages
///
/// # Errors
///
/// Returns `ProgrammingError` if value is 0.
pub fn validate_positive_u32(value: u32, param_name: &str) -> PyResult<()> {
    if value == 0 {
        return Err(PyHdbError::programming(format!("{param_name} must be > 0")).into());
    }
    Ok(())
}

/// Parses a timeout given in seconds; `None` and `0.0` both mean "no timeout".
///
/// # Errors
///
/// Returns `ProgrammingError` naming `param_name` if the value is negative, not finite,
/// too large for a [`Duration`], or positive but shorter than a nanosecond.
pub fn parse_timeout_secs(
    value: Option<f64>,
    param_name: &'static str,
) -> PyResult<Option<Duration>> {
    let Some(seconds) = value.filter(|&seconds| seconds != 0.0) else {
        return Ok(None);
    };
    Duration::try_from_secs_f64(seconds)
        .ok()
        .filter(|duration| !duration.is_zero())
        .map(Some)
        .ok_or_else(|| {
            PyHdbError::programming(format!(
                "{param_name} must be 0 or a finite number of seconds of at least one nanosecond \
                 that fits a duration"
            ))
            .into()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validation_query_constant() {
        assert_eq!(VALIDATION_QUERY, "SELECT 1 FROM DUMMY");
    }

    #[test]
    fn test_validate_positive_u32_valid() {
        assert!(validate_positive_u32(1, "test").is_ok());
        assert!(validate_positive_u32(100, "test").is_ok());
    }

    #[test]
    fn test_validate_positive_u32_zero() {
        assert!(validate_positive_u32(0, "test").is_err());
    }

    #[test]
    fn timeouts_are_parsed_or_rejected() {
        let parse = |value| parse_timeout_secs(value, "read_timeout");
        assert_eq!(parse(None).unwrap(), None);
        assert_eq!(parse(Some(0.0)).unwrap(), None);
        assert_eq!(parse(Some(-0.0)).unwrap(), None);
        assert_eq!(parse(Some(1.5)).unwrap(), Some(Duration::from_millis(1500)));
        assert_eq!(parse(Some(1e-9)).unwrap(), Some(Duration::from_nanos(1)));
        for value in [
            -1.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            1e30,
            1e-10,
        ] {
            assert!(parse(Some(value)).is_err(), "{value}");
        }
    }
}
