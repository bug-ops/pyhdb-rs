//! Why a value or Arrow column was refused as a statement parameter.

use hdbconnect_arrow::DecimalBindError;

/// A refusal to bind a value to a parameter.
///
/// The message of each variant reaches the caller unchanged as the text of a `DataError`; it
/// never quotes the refused value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BindRefusal {
    /// A float that is NaN or infinite, bound to a `DECIMAL` parameter.
    #[error("NaN and infinity cannot be stored in a DECIMAL parameter")]
    NonFiniteDecimal,
    /// An integer a `DOUBLE` parameter cannot hold without rounding.
    #[error("integer cannot be stored exactly in a floating-point parameter")]
    InexactDouble,
    /// A number a `REAL` parameter cannot hold without rounding.
    #[error("number cannot be stored exactly in a REAL parameter")]
    InexactReal,
    /// Text whose number overflows the floating-point parameter.
    #[error("number is out of range for the floating-point parameter")]
    FloatOutOfRange,
    /// A number with more digits than the `DECIMAL` parameter holds, under
    /// [`Precision::Refuse`](crate::params::Precision::Refuse).
    #[error("number cannot be stored exactly in the DECIMAL parameter")]
    InexactDecimal,
    /// The `DECIMAL` parameter rejects the number, see [`DecimalBindError`].
    #[error(transparent)]
    Decimal(#[from] DecimalBindError),
    /// A day outside the years 0001 to 9999.
    #[error("date is outside the years 0001 to 9999")]
    DateOutOfRange,
    /// An Arrow `Date64` value that is not a whole number of days.
    #[error("DATE value is not at midnight")]
    DateNotMidnight,
    /// A datetime with a time of day, bound to `DATE` under
    /// [`Precision::Refuse`](crate::params::Precision::Refuse).
    #[error("DATE cannot hold a time of day; pass a 'YYYY-MM-DD' string")]
    TimeOfDayInDate,
    /// A datetime bound to `TIME` under [`Precision::Refuse`](crate::params::Precision::Refuse):
    /// its date would be dropped.
    #[error("a date and time cannot be bound to TIME; pass an 'HH:MM:SS' string")]
    DateInTime,
    /// A datetime with a fraction of a second, bound to `SECONDDATE` under
    /// [`Precision::Refuse`](crate::params::Precision::Refuse).
    #[error("SECONDDATE cannot hold a fraction of a second; pass a 'YYYY-MM-DD HH:MM:SS' string")]
    FractionInSecondDate,
    /// An Arrow time with a sub-second part, which HANA `TIME` cannot hold.
    #[error("TIME has second precision")]
    TimeNotWholeSeconds,
    /// An Arrow time outside the 24 hours of one day.
    #[error("TIME value is outside one day")]
    TimeOutsideDay,
    /// An Arrow timestamp finer than the 100 ns tick of HANA.
    #[error("timestamp is finer than 100 nanoseconds")]
    TimestampTooFine,
    /// A date or datetime for a parameter that no temporal rule covers.
    #[error("a date or datetime has no parameter type to be bound to")]
    UnboundTemporal,
    /// An Arrow array whose offsets, views or text are invalid.
    #[error("the Arrow array is malformed")]
    MalformedArray,
    /// An Arrow dictionary key that is negative or not an integer.
    #[error("dictionary key is not a valid index")]
    BadDictionaryKey,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_keeps_its_message() {
        for (refusal, message) in [
            (
                BindRefusal::NonFiniteDecimal,
                "NaN and infinity cannot be stored in a DECIMAL parameter",
            ),
            (
                BindRefusal::InexactDouble,
                "integer cannot be stored exactly in a floating-point parameter",
            ),
            (
                BindRefusal::InexactReal,
                "number cannot be stored exactly in a REAL parameter",
            ),
            (
                BindRefusal::InexactDecimal,
                "number cannot be stored exactly in the DECIMAL parameter",
            ),
            (
                BindRefusal::FloatOutOfRange,
                "number is out of range for the floating-point parameter",
            ),
            (
                BindRefusal::DateOutOfRange,
                "date is outside the years 0001 to 9999",
            ),
            (
                BindRefusal::DateNotMidnight,
                "DATE value is not at midnight",
            ),
            (
                BindRefusal::TimeNotWholeSeconds,
                "TIME has second precision",
            ),
            (BindRefusal::TimeOutsideDay, "TIME value is outside one day"),
            (
                BindRefusal::TimestampTooFine,
                "timestamp is finer than 100 nanoseconds",
            ),
            (
                BindRefusal::UnboundTemporal,
                "a date or datetime has no parameter type to be bound to",
            ),
            (BindRefusal::MalformedArray, "the Arrow array is malformed"),
            (
                BindRefusal::BadDictionaryKey,
                "dictionary key is not a valid index",
            ),
        ] {
            assert_eq!(refusal.to_string(), message);
        }
    }

    #[test]
    fn a_decimal_refusal_keeps_the_message_of_the_decimal_error() {
        for error in [
            DecimalBindError::NotANumber,
            DecimalBindError::OutOfRange,
            DecimalBindError::Corrupted,
        ] {
            assert_eq!(BindRefusal::from(error).to_string(), error.reason());
        }
    }
}
