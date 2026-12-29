//! Temporal type builders for date and time Arrow arrays.
//!
//! Implements builders for:
//! - Date32 (HANA DAYDATE)
//! - Time64(Nanosecond) (HANA SECONDTIME)
//! - Timestamp(Nanosecond or Microsecond, None) (HANA LONGDATE, SECONDDATE)
//!
//! # Conversion Approach
//!
//! HANA temporal types expose their values via Display trait as ISO strings.
//! We parse these strings to extract the numeric values for Arrow.

use std::sync::Arc;

use arrow_array::ArrayRef;
use arrow_array::builder::{
    ArrayBuilder, Date32Builder, Time64NanosecondBuilder, TimestampMicrosecondBuilder,
    TimestampNanosecondBuilder,
};

use crate::Result;
use crate::kernels::temporal::{self as kernels, TemporalError};
use crate::traits::builder::HanaCompatibleBuilder;
use crate::traits::sealed::private::Sealed;
use crate::types::conversion::value_kind;

/// A parse error that names the failing part, never the parsed row data.
fn temporal_error(kind: &str, expected: &str, error: TemporalError) -> crate::ArrowConversionError {
    let message = match error {
        TemporalError::Malformed => format!("expected {expected} in {kind} value"),
        TemporalError::InvalidDate => format!("invalid date in {kind} value"),
        TemporalError::InvalidTime => format!("invalid time in {kind} value"),
        TemporalError::OutOfRange => "value is out of range for a nanosecond timestamp; \
                                      select the microsecond timestamp unit"
            .to_string(),
    };
    crate::ArrowConversionError::conversion_with_source(message, error)
}

// ═══════════════════════════════════════════════════════════════════════════
// Date32 Builder (Days since Unix epoch)
// ═══════════════════════════════════════════════════════════════════════════

/// Builder for Arrow Date32 arrays (HANA DAYDATE).
///
/// Date32 represents days since Unix epoch (1970-01-01).
#[derive(Debug)]
pub struct Date32BuilderWrapper {
    builder: Date32Builder,
}

impl Date32BuilderWrapper {
    /// Create a new date builder.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            builder: Date32Builder::with_capacity(capacity),
        }
    }

    /// Parse `YYYY-MM-DD` and convert to days since Unix epoch.
    fn parse_date_string(s: &str) -> Result<i32> {
        kernels::parse_date(s).map_err(|error| temporal_error("DAYDATE", "YYYY-MM-DD", error))
    }

    /// Convert HANA date value to days since epoch.
    fn hana_date_to_days(value: &hdbconnect_async::HdbValue) -> Result<i32> {
        use hdbconnect_async::HdbValue;

        match value {
            HdbValue::DAYDATE(dd) => {
                // DayDate implements Display as "YYYY-MM-DD"
                let s = dd.to_string();
                Self::parse_date_string(&s)
            }
            other => Err(crate::ArrowConversionError::conversion(format!(
                "expected date type, got {}",
                value_kind(other)
            ))),
        }
    }
}

impl Sealed for Date32BuilderWrapper {}

impl HanaCompatibleBuilder for Date32BuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        let days = Self::hana_date_to_days(value)?;
        self.builder.append_value(days);
        Ok(())
    }

    fn append_null(&mut self) {
        self.builder.append_null();
    }

    fn finish(&mut self) -> ArrayRef {
        Arc::new(self.builder.finish())
    }

    fn len(&self) -> usize {
        ArrayBuilder::len(&self.builder)
    }

    fn capacity(&self) -> Option<usize> {
        Some(self.builder.capacity())
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// Time64 Builder (Nanoseconds since midnight)
// ═══════════════════════════════════════════════════════════════════════════

/// Builder for Arrow Time64(Nanosecond) arrays (HANA SECONDTIME).
///
/// Time64 represents nanoseconds since midnight.
#[derive(Debug)]
pub struct Time64NanosecondBuilderWrapper {
    builder: Time64NanosecondBuilder,
}

impl Time64NanosecondBuilderWrapper {
    /// Create a new time builder.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            builder: Time64NanosecondBuilder::with_capacity(capacity),
        }
    }

    /// Parse `HH:MM:SS` and convert to nanoseconds since midnight.
    fn parse_time_string(s: &str) -> Result<i64> {
        kernels::parse_time(s).map_err(|error| temporal_error("SECONDTIME", "HH:MM:SS", error))
    }

    /// Convert HANA time to nanoseconds since midnight.
    fn hana_time_to_nanos(value: &hdbconnect_async::HdbValue) -> Result<i64> {
        use hdbconnect_async::HdbValue;

        match value {
            HdbValue::SECONDTIME(st) => {
                // SecondTime implements Display as "HH:MM:SS"
                let s = st.to_string();
                Self::parse_time_string(&s)
            }
            other => Err(crate::ArrowConversionError::conversion(format!(
                "expected time type, got {}",
                value_kind(other)
            ))),
        }
    }
}

impl Sealed for Time64NanosecondBuilderWrapper {}

impl HanaCompatibleBuilder for Time64NanosecondBuilderWrapper {
    fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
        let nanos = Self::hana_time_to_nanos(value)?;
        self.builder.append_value(nanos);
        Ok(())
    }

    fn append_null(&mut self) {
        self.builder.append_null();
    }

    fn finish(&mut self) -> ArrayRef {
        Arc::new(self.builder.finish())
    }

    fn len(&self) -> usize {
        ArrayBuilder::len(&self.builder)
    }

    fn capacity(&self) -> Option<usize> {
        Some(self.builder.capacity())
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// Timestamp Builders (since the Unix epoch)
// ═══════════════════════════════════════════════════════════════════════════

/// Defines a timestamp builder of one Arrow time unit over its datetime parser.
macro_rules! impl_timestamp_builder {
    ($(#[$doc:meta])* $name:ident, $builder:ty, $parse:path) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $name {
            builder: $builder,
        }

        impl $name {
            /// Create a new timestamp builder.
            #[must_use]
            pub fn new(capacity: usize) -> Self {
                Self {
                    builder: <$builder>::with_capacity(capacity),
                }
            }

            /// Value of `YYYY-MM-DDTHH:MM:SS[.FFFFFFF]`, the text of `SECONDDATE` and
            /// `LONGDATE`, since the epoch.
            fn parse_datetime_string(s: &str) -> Result<i64> {
                $parse(s).map_err(|error| {
                    temporal_error("timestamp", "YYYY-MM-DDTHH:MM:SS[.FFFFFFF]", error)
                })
            }

            fn hana_timestamp(value: &hdbconnect_async::HdbValue) -> Result<i64> {
                use hdbconnect_async::HdbValue;

                match value {
                    HdbValue::LONGDATE(ld) => Self::parse_datetime_string(&ld.to_string()),
                    HdbValue::SECONDDATE(sd) => Self::parse_datetime_string(&sd.to_string()),
                    other => Err(crate::ArrowConversionError::conversion(format!(
                        "expected timestamp type, got {}",
                        value_kind(other)
                    ))),
                }
            }
        }

        impl Sealed for $name {}

        impl HanaCompatibleBuilder for $name {
            fn append_hana_value(&mut self, value: &hdbconnect_async::HdbValue) -> Result<()> {
                let timestamp = Self::hana_timestamp(value)?;
                self.builder.append_value(timestamp);
                Ok(())
            }

            fn append_null(&mut self) {
                self.builder.append_null();
            }

            fn finish(&mut self) -> ArrayRef {
                Arc::new(self.builder.finish())
            }

            fn len(&self) -> usize {
                ArrayBuilder::len(&self.builder)
            }

            fn capacity(&self) -> Option<usize> {
                Some(self.builder.capacity())
            }
        }
    };
}

impl_timestamp_builder!(
    /// Builder for Arrow Timestamp(Nanosecond, None) arrays (HANA LONGDATE, SECONDDATE).
    ///
    /// Holds 1677-09-21 to 2262-04-11; a value outside that range is an error.
    TimestampNanosecondBuilderWrapper,
    TimestampNanosecondBuilder,
    kernels::parse_datetime
);

impl_timestamp_builder!(
    /// Builder for Arrow Timestamp(Microsecond, None) arrays (HANA LONGDATE, SECONDDATE).
    ///
    /// Holds every day from year 1 to 9999. The seventh fraction digit is dropped, toward the
    /// earlier instant, and the date is read on HANA's hybrid calendar as `DAYDATE` is.
    TimestampMicrosecondBuilderWrapper,
    TimestampMicrosecondBuilder,
    kernels::parse_datetime_micros
);

#[cfg(test)]
mod tests {
    use arrow_array::{Array, Date32Array, Time64NanosecondArray, TimestampNanosecondArray};

    use super::*;

    // ═══════════════════════════════════════════════════════════════════════════
    // Date32 Builder Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_date32_builder_creation() {
        let builder = Date32BuilderWrapper::new(100);
        assert_eq!(builder.len(), 0);
        assert!(builder.is_empty());
    }

    #[test]
    fn test_date32_builder_capacity() {
        let builder = Date32BuilderWrapper::new(100);
        assert!(builder.capacity().is_some());
    }

    #[test]
    fn test_date32_builder_append_null() {
        let mut builder = Date32BuilderWrapper::new(10);
        builder.append_null();
        assert_eq!(builder.len(), 1);

        let array = builder.finish();
        let date_array = array.as_any().downcast_ref::<Date32Array>().unwrap();
        assert!(date_array.is_null(0));
    }

    #[test]
    fn test_date32_builder_finish_resets_len() {
        let mut builder = Date32BuilderWrapper::new(10);
        builder.append_null();
        assert_eq!(builder.len(), 1);

        let _array = builder.finish();
        assert_eq!(builder.len(), 0);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Time64 Builder Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_time64_builder_creation() {
        let builder = Time64NanosecondBuilderWrapper::new(100);
        assert_eq!(builder.len(), 0);
    }

    #[test]
    fn test_time64_builder_capacity() {
        let builder = Time64NanosecondBuilderWrapper::new(100);
        assert!(builder.capacity().is_some());
    }

    #[test]
    fn test_time64_builder_append_null() {
        let mut builder = Time64NanosecondBuilderWrapper::new(10);
        builder.append_null();
        assert_eq!(builder.len(), 1);

        let array = builder.finish();
        let time_array = array
            .as_any()
            .downcast_ref::<Time64NanosecondArray>()
            .unwrap();
        assert!(time_array.is_null(0));
    }

    #[test]
    fn test_time64_builder_finish_resets_len() {
        let mut builder = Time64NanosecondBuilderWrapper::new(10);
        builder.append_null();
        let _array = builder.finish();
        assert_eq!(builder.len(), 0);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Timestamp Builder Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_timestamp_builder_creation() {
        let builder = TimestampNanosecondBuilderWrapper::new(100);
        assert_eq!(builder.len(), 0);
    }

    #[test]
    fn test_timestamp_builder_capacity() {
        let builder = TimestampNanosecondBuilderWrapper::new(100);
        assert!(builder.capacity().is_some());
    }

    #[test]
    fn test_timestamp_builder_append_null() {
        let mut builder = TimestampNanosecondBuilderWrapper::new(10);
        builder.append_null();
        assert_eq!(builder.len(), 1);

        let array = builder.finish();
        let ts_array = array
            .as_any()
            .downcast_ref::<TimestampNanosecondArray>()
            .unwrap();
        assert!(ts_array.is_null(0));
    }

    #[test]
    fn test_timestamp_builder_finish_resets_len() {
        let mut builder = TimestampNanosecondBuilderWrapper::new(10);
        builder.append_null();
        let _array = builder.finish();
        assert_eq!(builder.len(), 0);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // parse_date_string Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_parse_date_string_epoch() {
        assert_eq!(
            Date32BuilderWrapper::parse_date_string("1970-01-01").unwrap(),
            0
        );
    }

    #[test]
    fn test_parse_date_string_future() {
        assert_eq!(
            Date32BuilderWrapper::parse_date_string("2024-06-15").unwrap(),
            19889
        );
    }

    #[test]
    fn test_parse_date_string_invalid_format() {
        let result = Date32BuilderWrapper::parse_date_string("2024/06/15");
        assert!(result.is_err());
        assert!(result.unwrap_err().is_value_conversion());
    }

    #[test]
    fn test_parse_date_string_invalid_year() {
        let result = Date32BuilderWrapper::parse_date_string("XXXX-01-01");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_date_string_invalid_month() {
        let result = Date32BuilderWrapper::parse_date_string("2024-XX-01");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_date_string_invalid_day() {
        let result = Date32BuilderWrapper::parse_date_string("2024-06-XX");
        assert!(result.is_err());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // parse_time_string Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_parse_time_string_midnight() {
        assert_eq!(
            Time64NanosecondBuilderWrapper::parse_time_string("00:00:00").unwrap(),
            0
        );
    }

    #[test]
    fn test_parse_time_string_midday() {
        let expected = 12 * 3600 * 1_000_000_000_i64;
        assert_eq!(
            Time64NanosecondBuilderWrapper::parse_time_string("12:00:00").unwrap(),
            expected
        );
    }

    #[test]
    fn test_parse_time_string_with_minutes_seconds() {
        let expected = (12 * 3600 + 30 * 60 + 45) * 1_000_000_000_i64;
        assert_eq!(
            Time64NanosecondBuilderWrapper::parse_time_string("12:30:45").unwrap(),
            expected
        );
    }

    #[test]
    fn test_parse_time_string_end_of_day() {
        let expected = (23 * 3600 + 59 * 60 + 59) * 1_000_000_000_i64;
        assert_eq!(
            Time64NanosecondBuilderWrapper::parse_time_string("23:59:59").unwrap(),
            expected
        );
    }

    #[test]
    fn test_parse_time_string_invalid_format() {
        let result = Time64NanosecondBuilderWrapper::parse_time_string("12-30-45");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_time_string_invalid_hour() {
        let result = Time64NanosecondBuilderWrapper::parse_time_string("XX:00:00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_time_string_invalid_minute() {
        let result = Time64NanosecondBuilderWrapper::parse_time_string("12:XX:00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_time_string_invalid_second() {
        let result = Time64NanosecondBuilderWrapper::parse_time_string("12:00:XX");
        assert!(result.is_err());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // parse_datetime_string Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_parse_datetime_string_outside_nanosecond_range() {
        for value in [
            "9999-12-31T00:00:00",
            "2262-04-11T23:47:16.8547759",
            "0001-01-01T00:00:00.0000000",
            "1677-09-21T00:12:43.1452241",
        ] {
            let err = TimestampNanosecondBuilderWrapper::parse_datetime_string(value).unwrap_err();
            assert!(err.to_string().contains("out of range"), "{value}: {err}");
        }
    }

    #[test]
    fn test_parse_datetime_string_nanosecond_range_limits() {
        let parse = TimestampNanosecondBuilderWrapper::parse_datetime_string;
        assert_eq!(
            parse("2262-04-11T23:47:16.8547758").unwrap(),
            9_223_372_036_854_775_800
        );
        assert_eq!(
            parse("1677-09-21T00:12:43.1452242").unwrap(),
            -9_223_372_036_854_775_800
        );
    }

    #[test]
    fn test_parse_datetime_string_epoch() {
        assert_eq!(
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-01T00:00:00")
                .unwrap(),
            0
        );
    }

    #[test]
    fn test_parse_datetime_string_with_fractional_seconds() {
        // 0.1 seconds = 100M nanoseconds
        assert_eq!(
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-01T00:00:00.1000000")
                .unwrap(),
            100_000_000
        );
    }

    #[test]
    fn test_parse_datetime_string_with_milliseconds() {
        // 0.5 seconds = 500M nanoseconds
        assert_eq!(
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-01T00:00:00.5000000")
                .unwrap(),
            500_000_000
        );
    }

    #[test]
    fn test_parse_datetime_string_invalid_format_no_t() {
        let result =
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-01 00:00:00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_datetime_string_invalid_date() {
        let result =
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970/01/01T00:00:00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_datetime_string_invalid_year() {
        let result =
            TimestampNanosecondBuilderWrapper::parse_datetime_string("XXXX-01-01T00:00:00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_datetime_string_invalid_month() {
        let result =
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-XX-01T00:00:00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_datetime_string_invalid_day() {
        let result =
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-XXT00:00:00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_datetime_string_invalid_time() {
        let result =
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-01T00-00-00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_datetime_string_invalid_hour() {
        let result =
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-01TXX:00:00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_datetime_string_invalid_minute() {
        let result =
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-01T00:XX:00");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_datetime_string_invalid_second() {
        let result =
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-01T00:00:XX");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_datetime_string_one_day_after_epoch() {
        let expected = 86_400 * 1_000_000_000_i64; // 1 day in nanoseconds
        assert_eq!(
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-02T00:00:00")
                .unwrap(),
            expected
        );
    }

    #[test]
    fn test_parse_datetime_string_one_hour_after_epoch() {
        let expected = 3_600 * 1_000_000_000_i64; // 1 hour in nanoseconds
        assert_eq!(
            TimestampNanosecondBuilderWrapper::parse_datetime_string("1970-01-01T01:00:00")
                .unwrap(),
            expected
        );
    }

    #[test]
    fn test_parse_errors_do_not_echo_the_input() {
        let date = Date32BuilderWrapper::parse_date_string;
        let time = Time64NanosecondBuilderWrapper::parse_time_string;
        let timestamp = TimestampNanosecondBuilderWrapper::parse_datetime_string;
        let errors = [
            date("secret").unwrap_err(),
            date("secret-01-01").unwrap_err(),
            date("2024-secret-01").unwrap_err(),
            date("2024-01-secret").unwrap_err(),
            time("secret").unwrap_err(),
            time("secret:00:00").unwrap_err(),
            time("00:secret:00").unwrap_err(),
            time("00:00:secret").unwrap_err(),
            timestamp("secret").unwrap_err(),
            timestamp("secretTsecret").unwrap_err(),
            timestamp("secret-01-01T00:00:00").unwrap_err(),
            timestamp("2024-secret-01T00:00:00").unwrap_err(),
            timestamp("2024-01-secretT00:00:00").unwrap_err(),
            timestamp("2024-01-01Tsecret").unwrap_err(),
            timestamp("2024-01-01Tsecret:00:00").unwrap_err(),
            timestamp("2024-01-01T00:secret:00").unwrap_err(),
            timestamp("2024-01-01T00:00:secret").unwrap_err(),
        ];
        for error in errors {
            assert!(!error.to_string().contains("secret"), "{error}");
        }
        let error = timestamp("9999-12-31T00:00:00").unwrap_err();
        assert!(!error.to_string().contains("9999"), "{error}");
    }
}
