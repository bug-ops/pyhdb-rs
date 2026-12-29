//! Error hierarchy for hdbconnect-arrow.
//!
//! Follows the "canonical error struct" pattern from Microsoft Rust Guidelines.
//! Exposes `is_xxx()` methods rather than internal `ErrorKind` for future-proofing.

use std::error::Error as StdError;
use std::fmt;

use thiserror::Error;

type BoxError = Box<dyn StdError + Send + Sync>;

/// Root error type for hdbconnect-arrow crate.
///
/// This error type captures all possible failure modes during HANA to Arrow
/// conversion. Exposes predicate methods (`is_xxx()`) for error classification
/// without exposing internals.
///
/// An error of [`HanaBatchProcessor`](crate::HanaBatchProcessor) names the column that
/// failed, and [`source`](std::error::Error::source) is the underlying driver, parser or
/// Arrow error. No message holds a value of a row.
///
/// # Example
///
/// ```
/// use hdbconnect_arrow::types::hana::DecimalPrecision;
///
/// let error = DecimalPrecision::new(39).unwrap_err();
/// assert!(error.is_invalid_precision());
/// assert!(!error.is_schema_mismatch());
/// ```
#[derive(Debug)]
pub struct ArrowConversionError {
    kind: ErrorKind,
    // Not a `String`: its layout made appending decimals and NULLs 20-50% slower.
    column: Option<Box<str>>,
}

impl fmt::Display for ArrowConversionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.kind, &self.column) {
            (ErrorKind::ValueConversion { message, .. }, Some(column)) => {
                write!(
                    f,
                    "value conversion failed for column '{column}': {message}"
                )
            }
            (kind, Some(column)) => write!(f, "{kind} in column '{column}'"),
            (kind, None) => fmt::Display::fmt(kind, f),
        }
    }
}

impl StdError for ArrowConversionError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.kind.source()
    }
}

/// Internal error classification.
///
/// This enum is `pub(crate)` to allow adding variants without breaking changes.
/// External code should use the `is_xxx()` predicate methods instead.
#[derive(Error, Debug)]
#[non_exhaustive]
pub(crate) enum ErrorKind {
    /// A HANA type that cannot be mapped to Arrow.
    #[error("unsupported HANA type: {type_id:?}")]
    UnsupportedType { type_id: i16 },

    /// Column count mismatch between expected and actual.
    #[error("schema mismatch: expected {expected} columns, got {actual}")]
    SchemaMismatch { expected: usize, actual: usize },

    /// Value conversion failure.
    #[error("value conversion failed: {message}")]
    ValueConversion {
        message: String,
        #[source]
        source: Option<BoxError>,
    },

    /// A row failed earlier, so the buffered columns differ in length.
    #[error("processor failed: an earlier row could not be converted, create a new processor")]
    ProcessorFailed,

    /// Decimal value exceeds Arrow Decimal128 capacity.
    #[error("decimal overflow: precision {precision}, scale {scale}")]
    DecimalOverflow { precision: u8, scale: i8 },

    /// Decimal value has more fractional digits than the column holds.
    #[error("decimal scale loss: precision {precision}, scale {scale}")]
    DecimalScaleLoss { precision: u8, scale: i8 },

    /// An Arrow type without a HANA value builder.
    #[error("unsupported Arrow type: {0:?}")]
    UnsupportedArrowType(arrow_schema::DataType),

    /// Error from Arrow library operations.
    #[error("arrow error")]
    Arrow(
        #[source]
        #[from]
        arrow_schema::ArrowError,
    ),

    /// Error from hdbconnect library.
    #[error("hdbconnect error: {message}")]
    Hdbconnect {
        message: String,
        #[source]
        source: Option<BoxError>,
    },

    /// Error during LOB streaming operations.
    #[error("LOB streaming error: {message}")]
    LobStreaming {
        message: String,
        #[source]
        source: Option<BoxError>,
    },

    /// Invalid precision value for DECIMAL type.
    #[error("invalid precision: {0}")]
    InvalidPrecision(String),

    /// Invalid scale value for DECIMAL type.
    #[error("invalid scale: {0}")]
    InvalidScale(String),
}

impl ArrowConversionError {
    // ═══════════════════════════════════════════════════════════════════════
    // Constructors
    // ═══════════════════════════════════════════════════════════════════════

    /// Create error for unsupported HANA type.
    #[must_use]
    pub const fn unsupported_type(type_id: i16) -> Self {
        Self {
            kind: ErrorKind::UnsupportedType { type_id },
            column: None,
        }
    }

    /// Create error for schema mismatch.
    #[must_use]
    pub const fn schema_mismatch(expected: usize, actual: usize) -> Self {
        Self {
            kind: ErrorKind::SchemaMismatch { expected, actual },
            column: None,
        }
    }

    /// Create error for value conversion failure.
    #[must_use]
    pub fn value_conversion(column: impl Into<String>, message: impl Into<String>) -> Self {
        Self::conversion(message).in_column(column)
    }

    /// Create error for value conversion failure with source error.
    #[must_use]
    pub fn value_conversion_with_source<E>(
        column: impl Into<String>,
        message: impl Into<String>,
        source: E,
    ) -> Self
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        Self::conversion_with_source(message, source).in_column(column)
    }

    /// A value conversion failure of a builder, which does not know its column.
    pub(crate) fn conversion(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::ValueConversion {
                message: message.into(),
                source: None,
            },
            column: None,
        }
    }

    /// [`Self::conversion`] that keeps its cause.
    pub(crate) fn conversion_with_source(
        message: impl Into<String>,
        source: impl Into<BoxError>,
    ) -> Self {
        Self {
            kind: ErrorKind::ValueConversion {
                message: message.into(),
                source: Some(source.into()),
            },
            column: None,
        }
    }

    /// A LOB that the driver could not read.
    pub(crate) fn lob_read(source: hdbconnect_async::HdbError) -> Self {
        Self {
            kind: ErrorKind::LobStreaming {
                message: source.to_string(),
                source: Some(Box::new(source)),
            },
            column: None,
        }
    }

    /// Use of a processor after one of its rows failed.
    pub(crate) const fn processor_failed() -> Self {
        Self {
            kind: ErrorKind::ProcessorFailed,
            column: None,
        }
    }

    /// Names the column the error belongs to.
    pub(crate) fn in_column(mut self, column: impl Into<String>) -> Self {
        self.column = Some(column.into().into_boxed_str());
        self
    }

    /// Create error for decimal overflow.
    #[must_use]
    pub const fn decimal_overflow(precision: u8, scale: i8) -> Self {
        Self {
            kind: ErrorKind::DecimalOverflow { precision, scale },
            column: None,
        }
    }

    /// Create error for a decimal that would lose fractional digits.
    #[must_use]
    pub const fn decimal_scale_loss(precision: u8, scale: i8) -> Self {
        Self {
            kind: ErrorKind::DecimalScaleLoss { precision, scale },
            column: None,
        }
    }

    /// Create error for an Arrow type without a builder.
    #[must_use]
    pub const fn unsupported_arrow_type(data_type: arrow_schema::DataType) -> Self {
        Self {
            kind: ErrorKind::UnsupportedArrowType(data_type),
            column: None,
        }
    }

    /// Create error for LOB streaming failure.
    #[must_use]
    pub fn lob_streaming(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::LobStreaming {
                message: message.into(),
                source: None,
            },
            column: None,
        }
    }

    /// Create error for invalid precision.
    #[must_use]
    pub fn invalid_precision(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::InvalidPrecision(message.into()),
            column: None,
        }
    }

    /// Create error for invalid scale.
    #[must_use]
    pub fn invalid_scale(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::InvalidScale(message.into()),
            column: None,
        }
    }

    // ═══════════════════════════════════════════════════════════════════════
    // Predicate Methods (is_xxx)
    // ═══════════════════════════════════════════════════════════════════════

    /// Returns true if this is an unsupported type error.
    #[must_use]
    pub const fn is_unsupported_type(&self) -> bool {
        matches!(self.kind, ErrorKind::UnsupportedType { .. })
    }

    /// Returns true if this is a schema mismatch error.
    #[must_use]
    pub const fn is_schema_mismatch(&self) -> bool {
        matches!(self.kind, ErrorKind::SchemaMismatch { .. })
    }

    /// Returns true if the processor refused the call because an earlier row or batch failed.
    ///
    /// The cause is the error that the failing call returned; a new processor is needed.
    #[must_use]
    pub const fn is_processor_failed(&self) -> bool {
        matches!(self.kind, ErrorKind::ProcessorFailed)
    }

    /// Returns true if this is a value conversion error.
    #[must_use]
    pub const fn is_value_conversion(&self) -> bool {
        matches!(self.kind, ErrorKind::ValueConversion { .. })
    }

    /// Returns true if a decimal had more fractional digits than its column.
    #[must_use]
    pub const fn is_decimal_scale_loss(&self) -> bool {
        matches!(self.kind, ErrorKind::DecimalScaleLoss { .. })
    }

    /// Returns true if a schema field has an Arrow type without a builder.
    #[must_use]
    pub const fn is_unsupported_arrow_type(&self) -> bool {
        matches!(self.kind, ErrorKind::UnsupportedArrowType(_))
    }

    /// Returns true if this is a decimal overflow error.
    #[must_use]
    pub const fn is_decimal_overflow(&self) -> bool {
        matches!(self.kind, ErrorKind::DecimalOverflow { .. })
    }

    /// Returns true if this is an Arrow library error.
    #[must_use]
    pub const fn is_arrow_error(&self) -> bool {
        matches!(self.kind, ErrorKind::Arrow(_))
    }

    /// Returns true if this is an hdbconnect error.
    #[must_use]
    pub const fn is_hdbconnect_error(&self) -> bool {
        matches!(self.kind, ErrorKind::Hdbconnect { .. })
    }

    /// Returns true if this is a LOB streaming error.
    #[must_use]
    pub const fn is_lob_streaming(&self) -> bool {
        matches!(self.kind, ErrorKind::LobStreaming { .. })
    }

    /// Returns true if this is an invalid precision error.
    #[must_use]
    pub const fn is_invalid_precision(&self) -> bool {
        matches!(self.kind, ErrorKind::InvalidPrecision(_))
    }

    /// Returns true if this is an invalid scale error.
    #[must_use]
    pub const fn is_invalid_scale(&self) -> bool {
        matches!(self.kind, ErrorKind::InvalidScale(_))
    }

    // ═══════════════════════════════════════════════════════════════════════
    // Error Classification Methods
    // ═══════════════════════════════════════════════════════════════════════

    /// Returns true if this error is potentially recoverable.
    ///
    /// Recoverable errors are typically transient issues that might
    /// succeed if retried (e.g., network timeouts, temporary failures).
    ///
    /// Non-recoverable errors indicate permanent failures like schema
    /// mismatches, unsupported types, or data corruption.
    ///
    /// # Example
    ///
    /// ```
    /// use hdbconnect_arrow::Result;
    ///
    /// fn process_with_retry<T>(f: impl Fn() -> Result<T>) -> Result<T> {
    ///     for _ in 0..3 {
    ///         match f() {
    ///             Ok(v) => return Ok(v),
    ///             Err(e) if e.is_recoverable() => continue,
    ///             Err(e) => return Err(e),
    ///         }
    ///     }
    ///     f() // Final attempt
    /// }
    ///
    /// assert_eq!(process_with_retry(|| Ok(42))?, 42);
    /// # Ok::<(), hdbconnect_arrow::ArrowConversionError>(())
    /// ```
    #[must_use]
    #[expect(clippy::match_same_arms, reason = "arms are grouped by error category")]
    pub const fn is_recoverable(&self) -> bool {
        match &self.kind {
            // Configuration/data errors - not recoverable
            ErrorKind::UnsupportedType { .. } => false,
            ErrorKind::SchemaMismatch { .. } => false,
            ErrorKind::ValueConversion { .. } => false,
            ErrorKind::ProcessorFailed => false,
            ErrorKind::DecimalOverflow { .. } => false,
            ErrorKind::DecimalScaleLoss { .. } => false,
            ErrorKind::UnsupportedArrowType(_) => false,
            ErrorKind::InvalidPrecision(_) => false,
            ErrorKind::InvalidScale(_) => false,

            // Arrow errors - generally not recoverable
            ErrorKind::Arrow(_) => false,

            // LOB streaming might be recoverable (network issues)
            ErrorKind::LobStreaming { .. } => true,

            // HANA errors need inspection - some might be transient
            // Default to recoverable to allow retry logic
            ErrorKind::Hdbconnect { .. } => true,
        }
    }

    /// Returns true if this error is a configuration error.
    ///
    /// Configuration errors indicate incorrect setup that won't
    /// be fixed by retrying.
    #[must_use]
    pub const fn is_configuration_error(&self) -> bool {
        matches!(
            &self.kind,
            ErrorKind::UnsupportedType { .. }
                | ErrorKind::UnsupportedArrowType(_)
                | ErrorKind::SchemaMismatch { .. }
                | ErrorKind::InvalidPrecision(_)
                | ErrorKind::InvalidScale(_)
        )
    }

    /// Returns true if this error is a data error.
    ///
    /// Data errors indicate issues with the data being processed.
    #[must_use]
    pub const fn is_data_error(&self) -> bool {
        matches!(
            &self.kind,
            ErrorKind::ValueConversion { .. }
                | ErrorKind::DecimalOverflow { .. }
                | ErrorKind::DecimalScaleLoss { .. }
        )
    }
}

impl From<hdbconnect_async::HdbError> for ArrowConversionError {
    fn from(err: hdbconnect_async::HdbError) -> Self {
        Self {
            kind: ErrorKind::Hdbconnect {
                message: err.to_string(),
                source: Some(Box::new(err)),
            },
            column: None,
        }
    }
}

impl From<arrow_schema::ArrowError> for ArrowConversionError {
    fn from(err: arrow_schema::ArrowError) -> Self {
        Self {
            kind: ErrorKind::Arrow(err),
            column: None,
        }
    }
}

/// Result type alias for Arrow conversion operations.
pub type Result<T> = std::result::Result<T, ArrowConversionError>;

#[cfg(test)]
mod tests {
    use super::*;

    // ═══════════════════════════════════════════════════════════════════════════
    // Constructor Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_unsupported_type_creation() {
        let err = ArrowConversionError::unsupported_type(42);
        assert!(err.is_unsupported_type());
        assert!(!err.is_schema_mismatch());
        assert!(!err.is_value_conversion());
        assert!(!err.is_decimal_overflow());
        assert!(!err.is_arrow_error());
        assert!(!err.is_hdbconnect_error());
        assert!(!err.is_lob_streaming());
        assert!(!err.is_invalid_precision());
        assert!(!err.is_invalid_scale());
    }

    #[test]
    fn test_schema_mismatch_creation() {
        let err = ArrowConversionError::schema_mismatch(5, 3);
        assert!(err.is_schema_mismatch());
        assert!(!err.is_unsupported_type());
        assert!(err.to_string().contains("expected 5 columns, got 3"));
    }

    #[test]
    fn test_processor_failed_creation() {
        let err = ArrowConversionError::processor_failed();
        assert!(err.is_processor_failed());
        assert!(!err.is_recoverable());
        assert!(!ArrowConversionError::schema_mismatch(5, 3).is_processor_failed());
    }

    #[test]
    fn test_value_conversion_creation() {
        let err = ArrowConversionError::value_conversion("col1", "invalid integer");
        assert!(err.is_value_conversion());
        assert!(!err.is_unsupported_type());
        assert!(err.to_string().contains("col1"));
        assert!(err.to_string().contains("invalid integer"));
    }

    #[test]
    fn test_decimal_overflow_creation() {
        let err = ArrowConversionError::decimal_overflow(38, 10);
        assert!(err.is_decimal_overflow());
        assert!(!err.is_unsupported_type());
        assert!(err.to_string().contains("precision 38"));
        assert!(err.to_string().contains("scale 10"));
    }

    #[test]
    fn test_lob_streaming_creation() {
        let err = ArrowConversionError::lob_streaming("connection lost");
        assert!(err.is_lob_streaming());
        assert!(!err.is_unsupported_type());
        assert!(err.to_string().contains("LOB streaming error"));
        assert!(err.to_string().contains("connection lost"));
    }

    #[test]
    fn test_invalid_precision_creation() {
        let err = ArrowConversionError::invalid_precision("precision must be positive");
        assert!(err.is_invalid_precision());
        assert!(!err.is_unsupported_type());
        assert!(err.to_string().contains("invalid precision"));
    }

    #[test]
    fn test_invalid_scale_creation() {
        let err = ArrowConversionError::invalid_scale("scale exceeds precision");
        assert!(err.is_invalid_scale());
        assert!(!err.is_unsupported_type());
        assert!(err.to_string().contains("invalid scale"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // From Conversion Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_from_arrow_error() {
        let arrow_err = arrow_schema::ArrowError::SchemaError("test error".to_string());
        let err: ArrowConversionError = arrow_err.into();
        assert!(err.is_arrow_error());
        assert!(!err.is_unsupported_type());
        assert!(err.to_string().contains("arrow error"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Display and Debug Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_error_debug() {
        let err = ArrowConversionError::unsupported_type(99);
        let debug_str = format!("{err:?}");
        assert!(debug_str.contains("ArrowConversionError"));
        assert!(debug_str.contains("UnsupportedType"));
    }

    #[test]
    fn test_unsupported_type_display() {
        let err = ArrowConversionError::unsupported_type(127);
        let display = err.to_string();
        assert!(display.contains("unsupported HANA type"));
        assert!(display.contains("127"));
    }

    #[test]
    fn test_schema_mismatch_display() {
        let err = ArrowConversionError::schema_mismatch(10, 5);
        let display = err.to_string();
        assert!(display.contains("schema mismatch"));
        assert!(display.contains("expected 10 columns"));
        assert!(display.contains("got 5"));
    }

    #[test]
    fn test_value_conversion_display() {
        let err = ArrowConversionError::value_conversion("my_column", "parse error");
        let display = err.to_string();
        assert!(display.contains("value conversion failed"));
        assert!(display.contains("my_column"));
        assert!(display.contains("parse error"));
    }

    #[test]
    fn test_decimal_overflow_display() {
        let err = ArrowConversionError::decimal_overflow(50, 20);
        let display = err.to_string();
        assert!(display.contains("decimal overflow"));
        assert!(display.contains("precision 50"));
        assert!(display.contains("scale 20"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Predicate Exhaustive Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_all_predicates_false_for_unsupported_type() {
        let err = ArrowConversionError::unsupported_type(1);
        assert!(err.is_unsupported_type());
        assert!(!err.is_schema_mismatch());
        assert!(!err.is_value_conversion());
        assert!(!err.is_decimal_overflow());
        assert!(!err.is_arrow_error());
        assert!(!err.is_hdbconnect_error());
        assert!(!err.is_lob_streaming());
        assert!(!err.is_invalid_precision());
        assert!(!err.is_invalid_scale());
    }

    #[test]
    fn test_all_predicates_false_for_schema_mismatch() {
        let err = ArrowConversionError::schema_mismatch(1, 2);
        assert!(!err.is_unsupported_type());
        assert!(err.is_schema_mismatch());
        assert!(!err.is_value_conversion());
        assert!(!err.is_decimal_overflow());
        assert!(!err.is_arrow_error());
        assert!(!err.is_hdbconnect_error());
        assert!(!err.is_lob_streaming());
        assert!(!err.is_invalid_precision());
        assert!(!err.is_invalid_scale());
    }

    #[test]
    fn test_all_predicates_false_for_lob_streaming() {
        let err = ArrowConversionError::lob_streaming("test");
        assert!(!err.is_unsupported_type());
        assert!(!err.is_schema_mismatch());
        assert!(!err.is_value_conversion());
        assert!(!err.is_decimal_overflow());
        assert!(!err.is_arrow_error());
        assert!(!err.is_hdbconnect_error());
        assert!(err.is_lob_streaming());
        assert!(!err.is_invalid_precision());
        assert!(!err.is_invalid_scale());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Edge Case Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_empty_column_name() {
        let err = ArrowConversionError::value_conversion("", "error");
        assert!(err.is_value_conversion());
    }

    #[test]
    fn test_empty_message() {
        let err = ArrowConversionError::lob_streaming("");
        assert!(err.is_lob_streaming());
    }

    #[test]
    fn test_unicode_in_messages() {
        let err = ArrowConversionError::value_conversion("列名", "无效数据");
        assert!(err.is_value_conversion());
        assert!(err.to_string().contains("列名"));
    }

    #[test]
    fn test_zero_schema_mismatch() {
        let err = ArrowConversionError::schema_mismatch(0, 0);
        assert!(err.is_schema_mismatch());
    }

    #[test]
    fn test_negative_type_id() {
        let err = ArrowConversionError::unsupported_type(-1);
        assert!(err.is_unsupported_type());
    }

    #[test]
    fn test_negative_scale() {
        let err = ArrowConversionError::decimal_overflow(10, -5);
        assert!(err.is_decimal_overflow());
        assert!(err.to_string().contains("scale -5"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Error Classification Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_is_recoverable() {
        // Non-recoverable errors
        assert!(!ArrowConversionError::unsupported_type(42).is_recoverable());
        assert!(!ArrowConversionError::schema_mismatch(1, 2).is_recoverable());
        assert!(!ArrowConversionError::value_conversion("col", "msg").is_recoverable());
        assert!(!ArrowConversionError::decimal_overflow(38, 10).is_recoverable());
        assert!(!ArrowConversionError::invalid_precision("msg").is_recoverable());
        assert!(!ArrowConversionError::invalid_scale("msg").is_recoverable());

        // Recoverable errors
        assert!(ArrowConversionError::lob_streaming("network timeout").is_recoverable());
    }

    #[test]
    fn test_is_configuration_error() {
        // Configuration errors
        assert!(ArrowConversionError::unsupported_type(42).is_configuration_error());
        assert!(ArrowConversionError::schema_mismatch(1, 2).is_configuration_error());
        assert!(ArrowConversionError::invalid_precision("msg").is_configuration_error());
        assert!(ArrowConversionError::invalid_scale("msg").is_configuration_error());

        // Non-configuration errors
        assert!(!ArrowConversionError::value_conversion("col", "msg").is_configuration_error());
        assert!(!ArrowConversionError::decimal_overflow(38, 10).is_configuration_error());
        assert!(!ArrowConversionError::lob_streaming("msg").is_configuration_error());
    }

    #[test]
    fn test_is_data_error() {
        // Data errors
        assert!(ArrowConversionError::value_conversion("col", "msg").is_data_error());
        assert!(ArrowConversionError::decimal_overflow(38, 10).is_data_error());

        // Non-data errors
        assert!(!ArrowConversionError::unsupported_type(42).is_data_error());
        assert!(!ArrowConversionError::schema_mismatch(1, 2).is_data_error());
        assert!(!ArrowConversionError::lob_streaming("msg").is_data_error());
        assert!(!ArrowConversionError::invalid_precision("msg").is_data_error());
    }

    #[test]
    fn test_error_classification_mutual_exclusivity() {
        // Each error should be in exactly one classification category
        let config_err = ArrowConversionError::unsupported_type(42);
        assert!(config_err.is_configuration_error());
        assert!(!config_err.is_data_error());
        assert!(!config_err.is_recoverable());

        let data_err = ArrowConversionError::value_conversion("col", "msg");
        assert!(!data_err.is_configuration_error());
        assert!(data_err.is_data_error());
        assert!(!data_err.is_recoverable());

        let recoverable = ArrowConversionError::lob_streaming("timeout");
        assert!(!recoverable.is_configuration_error());
        assert!(!recoverable.is_data_error());
        assert!(recoverable.is_recoverable());
    }

    #[test]
    fn test_value_conversion_with_source() {
        let source = std::io::Error::other("parse failed");
        let err = ArrowConversionError::value_conversion_with_source("col1", "failed", source);
        assert!(err.is_value_conversion());
        assert!(err.is_data_error());
        assert!(err.to_string().contains("col1"));
        assert_eq!(
            err.source().map(ToString::to_string).as_deref(),
            Some("parse failed")
        );
    }

    #[test]
    fn test_in_column_names_the_column_of_any_error() {
        let error = ArrowConversionError::decimal_overflow(5, 2).in_column("AMOUNT");
        assert_eq!(
            error.to_string(),
            "decimal overflow: precision 5, scale 2 in column 'AMOUNT'"
        );
        assert!(error.is_decimal_overflow());

        let error = ArrowConversionError::conversion("expected INT, got STRING");
        assert_eq!(
            error.to_string(),
            "value conversion failed: expected INT, got STRING"
        );
        assert_eq!(
            error.in_column("d").to_string(),
            "value conversion failed for column 'd': expected INT, got STRING"
        );
    }
}
