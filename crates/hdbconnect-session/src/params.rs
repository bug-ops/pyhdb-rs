//! Parameter values of a statement, and their binding to the placeholder types.

use hdbconnect_arrow::HanaDate;
use serde::{Serialize, Serializer};

use crate::error::HanaError;
use crate::refusal::BindRefusal;
use crate::target::{Binding, ParameterType, ValueClass};
use crate::temporal::DayTicks;

/// What a value does where the parameter type cannot hold it exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    /// Drop what does not fit: the time for `DATE`, the fraction for `TIME` and `SECONDDATE`,
    /// the digits beyond the scale or precision of a `DECIMAL`.
    CutOff,
    /// Refuse the value.
    Refuse,
}

/// One parameter as the caller gave it, before it is matched to the type of its placeholder.
///
/// It cannot be serialized: a date or datetime reaches the driver only as the raw integer of
/// the parameter type it is bound to.
///
/// # Examples
///
/// ```
/// use hdbconnect_session::params::{ParameterRow, SqlValue};
///
/// let row = ParameterRow::from(vec![SqlValue::Int(1), SqlValue::String("a".into())]);
/// assert_eq!(row.len(), 2);
/// ```
#[derive(Debug, Clone)]
pub enum SqlValue {
    /// SQL `NULL`.
    Null,
    /// A truth value.
    Bool(bool),
    /// An integer of up to 64 bits.
    Int(i64),
    /// A floating point number.
    Float(f64),
    /// Text.
    String(String),
    /// Binary data.
    Bytes(Vec<u8>),
    /// A day without a time.
    Date(HanaDate),
    /// A day and a time of day, without a zone.
    DateTime {
        /// The day.
        date: HanaDate,
        /// The time of that day.
        time: DayTicks,
    },
}

impl SqlValue {
    pub(crate) const fn class(&self) -> ValueClass {
        match self {
            Self::Int(_) => ValueClass::Integer,
            Self::Float(_) => ValueClass::Float,
            Self::Date(_) => ValueClass::Date,
            Self::DateTime { .. } => ValueClass::DateTime,
            Self::Null | Self::Bool(_) | Self::String(_) | Self::Bytes(_) => ValueClass::Other,
        }
    }

    /// The value as the driver takes it, for a value no rule of a parameter type changes.
    ///
    /// A date or datetime has no such form: it is refused.
    pub(crate) fn into_bound(self) -> Result<BoundValue, BindRefusal> {
        Ok(match self {
            Self::Null => BoundValue::Null,
            Self::Bool(v) => BoundValue::Bool(v),
            Self::Int(v) => BoundValue::Int(v),
            Self::Float(v) => BoundValue::Float(v),
            Self::String(v) => BoundValue::String(v),
            Self::Bytes(v) => BoundValue::Bytes(v),
            Self::Date(_) | Self::DateTime { .. } => {
                return Err(BindRefusal::UnboundTemporal);
            }
        })
    }
}

/// One value in the form the driver binds: the only values that can be serialized.
///
/// `Serialize` is implemented by hand: a derived `Vec<u8>` serializes as a
/// sequence, which the driver flattens into one parameter per byte.
#[derive(Debug, Clone)]
pub(crate) enum BoundValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// For a `REAL` parameter, which the driver binds only from an `f32`.
    Real(f32),
    String(String),
    Bytes(Vec<u8>),
    /// The raw value of a `DAYDATE` parameter.
    DayDate(i32),
    /// The raw value of a `SECONDDATE` parameter.
    SecondDate(i64),
    /// The raw value of a `SECONDTIME` parameter.
    SecondTime(i32),
    /// The raw value of a `LONGDATE` parameter.
    LongDate(i64),
}

impl Serialize for BoundValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_none(),
            Self::Bool(v) => serializer.serialize_bool(*v),
            Self::Int(v) | Self::SecondDate(v) | Self::LongDate(v) => serializer.serialize_i64(*v),
            Self::Float(v) => serializer.serialize_f64(*v),
            Self::Real(v) => serializer.serialize_f32(*v),
            Self::String(v) => serializer.serialize_str(v),
            Self::Bytes(v) => serializer.serialize_bytes(v),
            Self::DayDate(v) | Self::SecondTime(v) => serializer.serialize_i32(*v),
        }
    }
}

/// The values of one execution, in placeholder order, as the caller gave them.
#[derive(Debug, Clone)]
pub struct ParameterRow {
    values: Vec<SqlValue>,
    precision: Precision,
}

/// A row whose values are cut to what their parameters hold, see [`Precision::CutOff`].
impl From<Vec<SqlValue>> for ParameterRow {
    fn from(values: Vec<SqlValue>) -> Self {
        Self {
            values,
            precision: Precision::CutOff,
        }
    }
}

impl ParameterRow {
    /// The same row, refused where a parameter cannot hold one of its values exactly, see
    /// [`Precision::Refuse`].
    ///
    /// # Examples
    ///
    /// ```
    /// use hdbconnect_session::params::{ParameterRow, SqlValue};
    ///
    /// let row = ParameterRow::from(vec![SqlValue::String("2.999".into())]).refusing_loss();
    /// assert_eq!(row.len(), 1);
    /// ```
    #[must_use]
    pub const fn refusing_loss(mut self) -> Self {
        self.precision = Precision::Refuse;
        self
    }

    /// The row as the IN parameters of the prepared statement take it, one value each.
    ///
    /// The server splits the values of a batch by the parameters alone, so a row of another
    /// length is refused here: it would shift the values of the rows after it.
    pub(crate) fn bound_to(self, parameters: &[ParameterType]) -> Result<BoundRow, HanaError> {
        if self.values.len() != parameters.len() {
            return Err(HanaError::programming(format!(
                "statement has {} parameters but the row has {} values",
                parameters.len(),
                self.values.len()
            )));
        }
        let precision = self.precision;
        self.values
            .into_iter()
            .zip(parameters)
            .enumerate()
            .map(|(index, (value, &parameter))| {
                let position = index + 1;
                let binding = Binding::of(value.class(), parameter).map_err(|unbindable| {
                    if unbindable.class == ValueClass::Integer {
                        HanaError::programming(format!(
                            "parameter {position}: an integer cannot be bound to a {:?} \
                             parameter; bind a date, time or datetime value",
                            parameter.id
                        ))
                    } else {
                        unbindable.refusal(&format!("parameter {position}"))
                    }
                })?;
                binding
                    .bind(value, precision)
                    .map_err(|problem| HanaError::data(format!("parameter {position}: {problem}")))
            })
            .collect::<Result<_, _>>()
            .map(BoundRow)
    }

    /// Number of values.
    pub const fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether the row holds no value.
    pub const fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// A row in the form the driver binds.
#[derive(Debug, Clone)]
pub(crate) struct BoundRow(Vec<BoundValue>);

impl Serialize for BoundRow {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl From<Vec<BoundValue>> for BoundRow {
    fn from(values: Vec<BoundValue>) -> Self {
        Self(values)
    }
}

impl BoundRow {
    pub(crate) fn values(&self) -> &[BoundValue] {
        &self.0
    }

    #[cfg(test)]
    pub(crate) fn values_mut(&mut self) -> &mut [BoundValue] {
        &mut self.0
    }
}

/// The rows of one batch execution, in the form the driver binds.
#[derive(Debug, Clone)]
pub(crate) struct BoundBatch(Vec<BoundRow>);

impl From<Vec<BoundRow>> for BoundBatch {
    fn from(rows: Vec<BoundRow>) -> Self {
        Self(rows)
    }
}

impl BoundBatch {
    #[cfg(test)]
    pub(crate) fn rows_mut(&mut self) -> &mut [BoundRow] {
        &mut self.0
    }

    pub(crate) fn rows(&self) -> &[BoundRow] {
        &self.0
    }
}

/// The rows of one batch execution, as the caller gave them.
#[derive(Debug, Clone)]
pub struct ParameterBatch(Vec<ParameterRow>);

impl From<Vec<ParameterRow>> for ParameterBatch {
    fn from(rows: Vec<ParameterRow>) -> Self {
        Self(rows)
    }
}

impl ParameterBatch {
    pub(crate) fn into_rows(self) -> Vec<ParameterRow> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use hdbconnect_async::TypeId;

    use super::*;

    fn bind(value: SqlValue, parameter: TypeId) -> Result<BoundValue, HanaError> {
        let row = ParameterRow::from(vec![value]);
        let bound = row.bound_to(&[parameter.into()])?;
        Ok(bound.0[0].clone())
    }

    #[test]
    fn binding_moves_text_and_bytes_without_copying() {
        let text = "x".repeat(1 << 16);
        let bytes = vec![7_u8; 1 << 16];
        let (text_ptr, bytes_ptr) = (text.as_ptr(), bytes.as_ptr());
        let row = ParameterRow::from(vec![SqlValue::String(text), SqlValue::Bytes(bytes)]);

        let bound = row
            .bound_to(&[TypeId::NVARCHAR, TypeId::BLOB].map(Into::into))
            .unwrap();

        assert_matches!(
            bound.values(),
            [BoundValue::String(text), BoundValue::Bytes(bytes)]
                if text.as_ptr() == text_ptr && bytes.as_ptr() == bytes_ptr
        );
    }

    #[test]
    fn a_row_of_another_length_than_the_parameters_is_refused() {
        let parameters = [TypeId::INT, TypeId::INT].map(ParameterType::from);
        for length in [0, 1, 3] {
            let row = ParameterRow::from(vec![SqlValue::Int(1); length]);
            assert_eq!(
                row.bound_to(&parameters).unwrap_err().to_string(),
                format!(
                    "ProgrammingError: statement has 2 parameters but the row has {length} values"
                )
            );
        }
    }

    #[test]
    fn integers_are_refused_for_temporal_parameters() {
        for parameter in [
            TypeId::LONGDATE,
            TypeId::SECONDDATE,
            TypeId::DAYDATE,
            TypeId::SECONDTIME,
        ] {
            let error = bind(SqlValue::Int(20_240_101), parameter).unwrap_err();
            assert!(error.to_string().contains("parameter 1"), "{error}");
            assert!(!error.to_string().contains("20240101"), "{error}");
        }
    }

    #[test]
    fn an_unbindable_integer_is_a_programming_error_naming_the_parameter_type() {
        let error = bind(SqlValue::Int(20_240_101), TypeId::DAYDATE).unwrap_err();

        assert_eq!(
            error.to_string(),
            "ProgrammingError: parameter 1: an integer cannot be bound to a DAYDATE parameter; \
             bind a date, time or datetime value"
        );
    }

    #[test]
    fn an_unbindable_date_or_datetime_is_a_data_error_naming_the_parameter_type() {
        let date = SqlValue::Date(HanaDate::MIN);
        let datetime = SqlValue::DateTime {
            date: HanaDate::MIN,
            time: DayTicks::MIDNIGHT,
        };

        assert_eq!(
            bind(date, TypeId::INT).unwrap_err().to_string(),
            "DataError: parameter 1: a date cannot be bound to a INT parameter"
        );
        assert_eq!(
            bind(datetime, TypeId::INT).unwrap_err().to_string(),
            "DataError: parameter 1: a datetime cannot be bound to a INT parameter"
        );
    }

    #[test]
    fn numbers_reach_a_real_parameter_only_exactly() {
        assert_matches!(
            bind(SqlValue::Float(1.5), TypeId::REAL),
            Ok(BoundValue::Real(_))
        );
        assert_matches!(
            bind(SqlValue::Int(2), TypeId::REAL),
            Ok(BoundValue::Real(_))
        );
        assert!(bind(SqlValue::Float(0.1), TypeId::REAL).is_err());
    }

    #[test]
    fn integers_reach_a_double_parameter_only_exactly() {
        assert_matches!(
            bind(SqlValue::Int(3), TypeId::DOUBLE),
            Ok(BoundValue::Float(double)) if double.to_bits() == 3.0_f64.to_bits()
        );
        assert!(bind(SqlValue::Int((1 << 53) + 1), TypeId::DOUBLE).is_err());
    }

    #[test]
    fn floats_reach_a_decimal_parameter_as_shortest_text() {
        for (value, expected) in [
            (1e-20, "0.00000000000000000001"),
            (1.5e-16, "0.00000000000000015"),
            (123.456, "123.456"),
        ] {
            assert_matches!(
                bind(SqlValue::Float(value), TypeId::DECIMAL),
                Ok(BoundValue::String(text)) if text == expected
            );
        }
        for parameter in [TypeId::FIXED8, TypeId::FIXED12, TypeId::FIXED16] {
            assert_matches!(
                bind(SqlValue::Float(123.456), parameter),
                Ok(BoundValue::String(text)) if text == "123.456"
            );
        }
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(bind(SqlValue::Float(value), TypeId::FIXED8).is_err());
        }
    }

    #[test]
    fn text_out_of_range_for_a_float_parameter_is_refused() {
        let text = |value: &str| SqlValue::String(value.into());
        assert!(bind(text("1e39"), TypeId::REAL).is_err());
        assert!(bind(text("-1e39"), TypeId::REAL).is_err());
        assert!(bind(text("1e309"), TypeId::DOUBLE).is_err());
        assert!(bind(text("1e39"), TypeId::DOUBLE).is_ok());
        for value in ["16777217", "inf", "-Infinity", "NaN", "abc"] {
            assert_matches!(
                bind(text(value), TypeId::REAL),
                Ok(BoundValue::String(kept)) if kept == value
            );
        }
    }

    #[test]
    fn numbers_a_decimal_parameter_cannot_hold_are_refused() {
        for parameter in [TypeId::DECIMAL, TypeId::FIXED8, TypeId::FIXED16] {
            let error = bind(SqlValue::String("1E+7000".into()), parameter).unwrap_err();
            assert!(error.to_string().contains("parameter 1"), "{error}");
            assert!(error.to_string().contains("out of range"), "{error}");
        }
    }

    #[test]
    fn text_is_left_for_the_driver_to_parse() {
        assert_matches!(
            bind(SqlValue::String("0.1".into()), TypeId::REAL),
            Ok(BoundValue::String(text)) if text == "0.1"
        );
    }
}
