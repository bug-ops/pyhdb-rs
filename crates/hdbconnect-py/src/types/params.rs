//! Conversion of Python parameter values into values the driver can bind.

use hdbconnect_arrow::HanaDate;
use pyo3::prelude::*;
use pyo3::types::{PyByteArray, PyBytes, PyFloat, PyInt, PySequence, PyString};
use serde::{Serialize, Serializer};

use super::cache::{get_date_cls, get_datetime_cls, get_decimal_cls, get_time_cls};
use super::refusal::BindRefusal;
use super::target::{Binding, ParameterType, ValueClass};
use super::temporal::{DayTicks, ORDINAL_OF_EPOCH};
use crate::error::PyHdbError;

/// One parameter as Python gave it, before it is matched to the type of its placeholder.
///
/// It cannot be serialized: a date or datetime reaches the driver only as the raw integer of
/// the parameter type it is bound to, see [`BoundValue`].
#[derive(Debug, Clone)]
pub enum SqlValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Bytes(Vec<u8>),
    Date(HanaDate),
    DateTime { date: HanaDate, time: DayTicks },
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
pub enum BoundValue {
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

/// Why a Python value was not converted.
#[derive(Debug)]
pub enum ConversionError {
    /// The value has no SQL representation.
    Refused(PyHdbError),
    /// Python raised while the value was read.
    Raised(PyErr),
}

impl From<PyErr> for ConversionError {
    fn from(error: PyErr) -> Self {
        Self::Raised(error)
    }
}

impl From<PyHdbError> for ConversionError {
    fn from(error: PyHdbError) -> Self {
        Self::Refused(error)
    }
}

impl From<ConversionError> for PyErr {
    fn from(error: ConversionError) -> Self {
        match error {
            ConversionError::Refused(refusal) => refusal.into(),
            ConversionError::Raised(error) => error,
        }
    }
}

impl ConversionError {
    /// Name the 1-based `executemany` row; an exception of Python keeps its type and gets
    /// a note.
    fn in_row(self, py: Python<'_>, row: usize) -> PyErr {
        match self {
            Self::Refused(refusal) => refusal.in_row(row).into(),
            Self::Raised(error) => {
                match error
                    .value(py)
                    .call_method1("add_note", (format!("row {row}"),))
                {
                    Ok(_) => error,
                    Err(failed) => failed,
                }
            }
        }
    }
}

/// The values of one execution, in placeholder order, as Python gave them.
#[derive(Debug, Clone)]
pub struct ParameterRow(Vec<SqlValue>);

impl From<Vec<SqlValue>> for ParameterRow {
    fn from(values: Vec<SqlValue>) -> Self {
        Self(values)
    }
}

impl ParameterRow {
    /// Convert a Python sequence; nothing has been sent to the server if this fails.
    pub(crate) fn from_python(params: &Bound<'_, PyAny>) -> Result<Self, ConversionError> {
        let sequence = params.cast::<PySequence>().map_err(PyErr::from)?;
        (0..sequence.len()?)
            .map(|i| python_to_sql(&sequence.get_item(i)?))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// The row as the parameters of the prepared statement take it.
    pub(crate) fn bound_to(
        self,
        parameters: impl Iterator<Item = impl Into<ParameterType>>,
    ) -> Result<BoundRow, PyHdbError> {
        let mut parameters = parameters.fuse();
        self.0
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                let position = index + 1;
                let Some(parameter) = parameters.next().map(Into::into) else {
                    // The driver reports the surplus value.
                    return value.into_bound().map_err(|problem| {
                        PyHdbError::data(format!("parameter {position}: {problem}"))
                    });
                };
                let binding = Binding::of(value.class(), parameter).map_err(|unbindable| {
                    if unbindable.class == ValueClass::Integer {
                        PyHdbError::programming(format!(
                            "parameter {position}: an integer cannot be bound to a {:?} \
                             parameter; bind a date, time or datetime value",
                            parameter.id
                        ))
                    } else {
                        unbindable.refusal(&format!("parameter {position}"))
                    }
                })?;
                binding
                    .bind(value)
                    .map_err(|problem| PyHdbError::data(format!("parameter {position}: {problem}")))
            })
            .collect::<Result<_, _>>()
            .map(BoundRow)
    }

    pub(crate) const fn len(&self) -> usize {
        self.0.len()
    }
}

/// A row in the form the driver binds.
#[derive(Debug, Clone)]
pub struct BoundRow(Vec<BoundValue>);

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
pub struct BoundBatch(Vec<BoundRow>);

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

/// The rows of one `executemany`, as Python gave them.
#[derive(Debug, Clone)]
pub struct ParameterBatch(Vec<ParameterRow>);

impl ParameterBatch {
    pub(crate) fn from_python(rows: &Bound<'_, PyAny>) -> PyResult<Self> {
        let sequence = rows.cast::<PySequence>()?;
        (0..sequence.len()?)
            .map(|i| {
                ParameterRow::from_python(&sequence.get_item(i)?)
                    .map_err(|error| error.in_row(rows.py(), i + 1))
            })
            .collect::<PyResult<_>>()
            .map(Self)
    }

    pub(crate) fn into_rows(self) -> Vec<ParameterRow> {
        self.0
    }
}

/// The day of a `datetime.date`.
fn python_date(obj: &Bound<'_, PyAny>) -> Result<HanaDate, ConversionError> {
    let ordinal: i32 = obj.call_method0("toordinal")?.extract()?;
    ordinal
        .checked_sub(ORDINAL_OF_EPOCH)
        .and_then(HanaDate::from_days)
        .ok_or_else(|| PyHdbError::data(BindRefusal::DateOutOfRange.to_string()).into())
}

/// The day and time of a `datetime.datetime`; aware values are converted to UTC.
fn python_datetime(obj: &Bound<'_, PyAny>) -> Result<(HanaDate, DayTicks), ConversionError> {
    // ASSUMPTION: HANA timestamps carry no zone, so aware values are stored as UTC.
    let value = if obj.call_method0("utcoffset")?.is_none() {
        obj.clone()
    } else {
        let utc = obj
            .py()
            .import("datetime")?
            .getattr("timezone")?
            .getattr("utc")?;
        obj.call_method1("astimezone", (utc,))?
    };
    let field = |name: &str| value.getattr(name)?.extract::<u32>();
    let time = DayTicks::from_clock(
        field("hour")?,
        field("minute")?,
        field("second")?,
        field("microsecond")?,
    )
    .ok_or_else(|| PyHdbError::data("time of day is out of range"))?;
    Ok((python_date(&value)?, time))
}

/// Format a `datetime.time`, rejecting what HANA `TIME` cannot hold.
fn format_time(obj: &Bound<'_, PyAny>) -> Result<String, ConversionError> {
    let hour: u32 = obj.getattr("hour")?.extract()?;
    let minute: u32 = obj.getattr("minute")?.extract()?;
    let second: u32 = obj.getattr("second")?.extract()?;
    let microsecond: u32 = obj.getattr("microsecond")?.extract()?;

    if microsecond > 0 {
        return Err(PyHdbError::data(
            "TIME has second precision; remove the microseconds from the value",
        )
        .into());
    }
    if !obj.getattr("tzinfo")?.is_none() {
        return Err(PyHdbError::data("TIME has no time zone; bind a naive datetime.time").into());
    }
    Ok(format!("{hour:02}:{minute:02}:{second:02}"))
}

/// Convert a single Python value.
fn python_to_sql(obj: &Bound<'_, PyAny>) -> Result<SqlValue, ConversionError> {
    if obj.is_none() {
        return Ok(SqlValue::Null);
    }
    let py = obj.py();

    // datetime before date: datetime is a subclass of date
    if obj.is_instance(get_datetime_cls(py)?.as_any())? {
        let (date, time) = python_datetime(obj)?;
        return Ok(SqlValue::DateTime { date, time });
    }
    if obj.is_instance(get_date_cls(py)?.as_any())? {
        return Ok(SqlValue::Date(python_date(obj)?));
    }
    if obj.is_instance(get_time_cls(py)?.as_any())? {
        return Ok(SqlValue::String(format_time(obj)?));
    }
    if obj.is_instance(get_decimal_cls(py)?.as_any())? {
        return Ok(SqlValue::String(obj.str()?.extract()?));
    }
    // bool before int: bool is a subclass of int
    if let Ok(b) = obj.extract::<bool>() {
        return Ok(SqlValue::Bool(b));
    }
    if obj.is_instance_of::<PyInt>() {
        return obj
            .extract::<i64>()
            .map(SqlValue::Int)
            .map_err(|_| PyHdbError::data("integer is outside the 64-bit range").into());
    }
    if obj.is_instance_of::<PyFloat>() {
        return Ok(SqlValue::Float(obj.extract()?));
    }
    if obj.is_instance_of::<PyString>() {
        return Ok(SqlValue::String(obj.extract()?));
    }
    if obj.is_instance_of::<PyBytes>() || obj.is_instance_of::<PyByteArray>() {
        return Ok(SqlValue::Bytes(obj.extract()?));
    }

    Err(PyHdbError::data(format!(
        "cannot convert Python type {} to SQL parameter",
        obj.get_type().name()?
    ))
    .into())
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use hdbconnect_async::TypeId;

    use super::*;

    fn bind(value: SqlValue, parameter: TypeId) -> Result<BoundValue, PyHdbError> {
        let row = ParameterRow::from(vec![value]);
        let bound = row.bound_to(std::iter::once(parameter))?;
        Ok(bound.0[0].clone())
    }

    #[test]
    fn binding_moves_text_and_bytes_without_copying() {
        let text = "x".repeat(1 << 16);
        let bytes = vec![7_u8; 1 << 16];
        let (text_ptr, bytes_ptr) = (text.as_ptr(), bytes.as_ptr());
        let row = ParameterRow::from(vec![SqlValue::String(text), SqlValue::Bytes(bytes)]);

        let bound = row
            .bound_to([TypeId::NVARCHAR, TypeId::BLOB].into_iter())
            .unwrap();

        assert_matches!(
            bound.values(),
            [BoundValue::String(text), BoundValue::Bytes(bytes)]
                if text.as_ptr() == text_ptr && bytes.as_ptr() == bytes_ptr
        );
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

    #[test]
    fn python_dates_become_days_and_datetimes_keep_their_clock() {
        Python::initialize();
        Python::attach(|py| {
            let datetime = py.import("datetime").unwrap();
            let make = |class: &str, args: &[i32]| {
                let args = pyo3::types::PyTuple::new(py, args).unwrap();
                python_to_sql(&datetime.getattr(class).unwrap().call1(args).unwrap()).unwrap()
            };
            assert_matches!(make("date", &[1500, 3, 1]), SqlValue::Date(day) if day.days() == -171_605);
            assert_matches!(make("date", &[1, 1, 1]), SqlValue::Date(day) if day == HanaDate::MIN);
            assert_matches!(make("date", &[9999, 12, 31]), SqlValue::Date(day) if day == HanaDate::MAX);
            assert_matches!(
                make("datetime", &[2023, 12, 30, 1, 2, 3, 400_000]),
                SqlValue::DateTime { date, time }
                    if date.days() == 19_721 && time.ticks() == 37_234_000_000
            );
        });
    }

    #[test]
    fn a_date_with_an_extreme_ordinal_is_refused_not_overflowed() {
        Python::initialize();
        Python::attach(|py| {
            for ordinal in [i32::MIN, i32::MIN + 719_162, i32::MAX, 0] {
                let code = std::ffi::CString::new(format!(
                    "import datetime\nclass D(datetime.date):\n    def toordinal(self):\n        return {ordinal}\nvalue = D(2024, 1, 1)"
                ))
                .unwrap();
                let globals = pyo3::types::PyDict::new(py);
                py.run(&code, Some(&globals), None).unwrap();
                let value = globals.get_item("value").unwrap().unwrap();
                assert!(python_to_sql(&value).is_err(), "{ordinal}");
            }
        });
    }
}
