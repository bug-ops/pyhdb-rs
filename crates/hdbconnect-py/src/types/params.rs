//! Conversion of Python parameter values into values the driver can bind.

use hdbconnect_arrow::HanaDate;
use pyo3::PyTypeInfo;
use pyo3::exceptions::{PyOverflowError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{
    PyByteArray, PyBytes, PyDate, PyDateTime, PyFloat, PyInt, PySequence, PyString, PyTime,
    PyTimeAccess,
};
use serde::{Serialize, Serializer};

use super::conversion::decimal_class;
use super::refusal::BindRefusal;
use super::target::{Binding, ParameterType, ValueClass};
use super::temporal::{DayTicks, NANOS_PER_TICK, ORDINAL_OF_EPOCH};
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
    /// Python refused to represent the value; it becomes the cause of the refusal.
    Unrepresentable { refusal: PyHdbError, cause: PyErr },
    /// Python raised something else while the value was read.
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
            ConversionError::Unrepresentable { refusal, cause } => {
                Python::attach(|py| with_cause(py, refusal, cause))
            }
            ConversionError::Raised(error) => error,
        }
    }
}

fn with_cause(py: Python<'_>, refusal: PyHdbError, cause: PyErr) -> PyErr {
    let error = PyErr::from(refusal);
    error.set_cause(py, Some(cause));
    error
}

impl ConversionError {
    /// Turn an exception that means "not representable" into a refusal of the 1-based
    /// parameter. Its text may quote the value, so it stays in the cause only.
    fn for_parameter(self, py: Python<'_>, position: usize) -> Self {
        match self {
            Self::Raised(cause)
                if cause.is_instance_of::<PyValueError>(py)
                    || cause.is_instance_of::<PyOverflowError>(py) =>
            {
                Self::Unrepresentable {
                    refusal: PyHdbError::data(format!(
                        "parameter {position}: the value cannot be represented"
                    )),
                    cause,
                }
            }
            other => other,
        }
    }

    /// Name the 1-based `executemany` row; an exception of Python keeps its type and gets
    /// a note.
    fn in_row(self, py: Python<'_>, row: usize) -> PyErr {
        match self {
            Self::Refused(refusal) => refusal.in_row(row).into(),
            Self::Unrepresentable { refusal, cause } => with_cause(py, refusal.in_row(row), cause),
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
        let sequence = as_sequence(params)?;
        (0..sequence.len()?)
            .map(|i| {
                python_to_sql(&sequence.get_item(i)?)
                    .map_err(|error| error.for_parameter(params.py(), i + 1))
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// The row as the IN parameters of the prepared statement take it, one value each.
    ///
    /// The server splits the values of a batch by the parameters alone, so a row of another
    /// length is refused here: it would shift the values of the rows after it.
    pub(crate) fn bound_to(self, parameters: &[ParameterType]) -> Result<BoundRow, PyHdbError> {
        if self.0.len() != parameters.len() {
            return Err(PyHdbError::programming(format!(
                "statement has {} parameters but the row has {} values",
                parameters.len(),
                self.0.len()
            )));
        }
        self.0
            .into_iter()
            .zip(parameters)
            .enumerate()
            .map(|(index, (value, &parameter))| {
                let position = index + 1;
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
        let sequence = as_sequence(rows)?;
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

/// The parameters of one execution, or the rows of a batch.
fn as_sequence<'a, 'py>(
    params: &'a Bound<'py, PyAny>,
) -> Result<&'a Bound<'py, PySequence>, PyHdbError> {
    params
        .cast::<PySequence>()
        .map_err(|_| PyHdbError::programming("parameters must be a sequence"))
}

/// The day of a `datetime.date`.
fn python_date(obj: &Bound<'_, PyAny>) -> Result<HanaDate, ConversionError> {
    let ordinal: i32 = obj.call_method0("toordinal")?.extract()?;
    ordinal
        .checked_sub(ORDINAL_OF_EPOCH)
        .and_then(HanaDate::from_days)
        .ok_or_else(|| PyHdbError::data(BindRefusal::DateOutOfRange.to_string()).into())
}

/// Hour, minute, second and microsecond of a `datetime` or `time`.
///
/// The accessors of the base class give zero for an object that claims the class only through
/// `__class__`, such as a proxy, so its fields are read by name.
fn clock_fields(obj: &Bound<'_, PyAny>) -> PyResult<(u32, u32, u32, u32)> {
    fn read(value: &impl PyTimeAccess) -> (u32, u32, u32, u32) {
        (
            value.get_hour().into(),
            value.get_minute().into(),
            value.get_second().into(),
            value.get_microsecond(),
        )
    }
    if let Ok(datetime) = obj.cast::<PyDateTime>() {
        return Ok(read(datetime));
    }
    if let Ok(time) = obj.cast::<PyTime>() {
        return Ok(read(time));
    }
    let field = |name: &str| obj.getattr(name)?.extract::<u32>();
    Ok((
        field("hour")?,
        field("minute")?,
        field("second")?,
        field("microsecond")?,
    ))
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
    let (hour, minute, second, microsecond) = clock_fields(&value)?;
    let time = DayTicks::from_clock(hour, minute, second, microsecond)
        .ok_or_else(|| PyHdbError::data("time of day is out of range"))?;
    let time = with_nanoseconds(&value, time)?;
    Ok((python_date(&value)?, time))
}

/// Add the nanoseconds a `datetime` subclass such as `pandas.Timestamp` holds beyond its
/// microseconds.
fn with_nanoseconds(obj: &Bound<'_, PyAny>, time: DayTicks) -> Result<DayTicks, ConversionError> {
    if obj.is_exact_instance_of::<PyDateTime>() {
        return Ok(time);
    }
    let Some(nanosecond) = obj.getattr_opt("nanosecond")? else {
        return Ok(time);
    };
    let nanosecond: u32 = nanosecond.extract()?;
    if !nanosecond.is_multiple_of(NANOS_PER_TICK) {
        return Err(PyHdbError::data(BindRefusal::TimestampTooFine.to_string()).into());
    }
    DayTicks::new(time.ticks() + i64::from(nanosecond / NANOS_PER_TICK))
        .ok_or_else(|| PyHdbError::data("time of day is out of range").into())
}

/// Format a `datetime.time`, rejecting what HANA `TIME` cannot hold.
fn format_time(obj: &Bound<'_, PyAny>) -> Result<String, ConversionError> {
    let (hour, minute, second, microsecond) = clock_fields(obj)?;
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

fn python_int(obj: &Bound<'_, PyAny>) -> Result<SqlValue, ConversionError> {
    obj.extract::<i64>()
        .map(SqlValue::Int)
        .map_err(|_| PyHdbError::data("integer is outside the 64-bit range").into())
}

/// Whether `obj` is the `NumPy` scalar type `name`, told without importing `NumPy`.
fn is_numpy_scalar(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<bool> {
    let class = obj.get_type();
    Ok(class.name()? == name && class.module()? == "numpy")
}

/// Convert a single Python value.
fn python_to_sql(obj: &Bound<'_, PyAny>) -> Result<SqlValue, ConversionError> {
    if obj.is_none() {
        return Ok(SqlValue::Null);
    }
    let py = obj.py();

    // `is_instance`, unlike a type check, accepts a proxy of these classes.
    // datetime before date: datetime is a subclass of date
    if obj.is_instance(&PyDateTime::type_object(py))? {
        // `pandas.NaT` is a datetime subclass that, like NaN, is unequal to itself. It has no
        // fields to read, so this check comes before the accessors.
        if !obj.is_exact_instance_of::<PyDateTime>() && obj.ne(obj)? {
            return Ok(SqlValue::Null);
        }
        let (date, time) = python_datetime(obj)?;
        return Ok(SqlValue::DateTime { date, time });
    }
    if obj.is_instance(&PyDate::type_object(py))? {
        return Ok(SqlValue::Date(python_date(obj)?));
    }
    if obj.is_instance(&PyTime::type_object(py))? {
        return Ok(SqlValue::String(format_time(obj)?));
    }
    if obj.is_instance(decimal_class(py)?)? {
        return Ok(SqlValue::String(obj.str()?.extract()?));
    }
    // bool before int: bool is a subclass of int
    if let Ok(b) = obj.extract::<bool>() {
        return Ok(SqlValue::Bool(b));
    }
    if obj.is_instance_of::<PyInt>() {
        return python_int(obj);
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
    if is_numpy_scalar(obj, "float32")? {
        return Ok(SqlValue::Float(obj.extract()?));
    }
    if is_numpy_scalar(obj, "datetime64")? {
        return Err(PyHdbError::data(
            "numpy.datetime64 cannot be bound; convert it with .item() (second to microsecond \
             units) or to pandas.Timestamp",
        )
        .into());
    }
    // NumPy arrays have `__index__` too, but only integer scalars are meant to use it.
    let class = obj.get_type();
    if class.hasattr("__index__")? && !class.hasattr("__len__")? {
        return python_int(&py.import("operator")?.call_method1("index", (obj,))?);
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

    /// The object named `value` after running `code`.
    fn evaluate<'py>(py: Python<'py>, code: &str) -> Bound<'py, PyAny> {
        let globals = pyo3::types::PyDict::new(py);
        let code = std::ffi::CString::new(code).unwrap();
        py.run(&code, Some(&globals), None).unwrap();
        globals.get_item("value").unwrap().unwrap()
    }

    #[test]
    fn nanoseconds_of_a_datetime_subclass_are_kept_to_100_ns() {
        Python::initialize();
        Python::attach(|py| {
            let timestamp = |nanosecond: u32| {
                evaluate(
                    py,
                    &format!(
                        "import datetime\nclass T(datetime.datetime):\n    nanosecond = {nanosecond}\nvalue = T(2024, 1, 1, 0, 0, 1)"
                    ),
                )
            };
            assert_matches!(
                python_to_sql(&timestamp(100)),
                Ok(SqlValue::DateTime { time, .. }) if time.ticks() == 10_000_001
            );
            assert_matches!(
                python_to_sql(&timestamp(1)),
                Err(ConversionError::Refused(_))
            );
        });
    }

    /// `wrapt` and Django's `SimpleLazyObject` pass `isinstance` through `__class__` only.
    #[test]
    fn a_proxy_of_a_date_time_or_decimal_binds_like_the_value_itself() {
        Python::initialize();
        Python::attach(|py| {
            let convert = |value: &str| {
                let code = format!(
                    "import datetime as dt, decimal
class Proxy:
    def __init__(self, wrapped):
        self.wrapped = wrapped
    __class__ = property(lambda self: type(self.wrapped))
    def __getattr__(self, name):
        return getattr(self.wrapped, name)
    def __str__(self):
        return str(self.wrapped)
value = {value}"
                );
                format!("{:?}", python_to_sql(&evaluate(py, &code)))
            };
            for value in [
                "dt.datetime(2024, 1, 2, 12, 30, 45, 123456)",
                "dt.datetime(2024, 1, 2, 12, 30, 45, tzinfo=dt.timezone(dt.timedelta(hours=2)))",
                "dt.date(2024, 1, 2)",
                "dt.time(12, 30, 45)",
                "decimal.Decimal('1.50')",
            ] {
                let expected = convert(value);
                assert!(expected.starts_with("Ok("), "{value}: {expected}");
                assert_eq!(convert(&format!("Proxy({value})")), expected, "{value}");
            }
            for value in [
                "dt.time(12, 30, 45, 1)",
                "dt.time(12, 30, tzinfo=dt.timezone.utc)",
            ] {
                let refused = convert(&format!("Proxy({value})"));
                assert!(
                    refused.starts_with("Err(Refused(Data("),
                    "{value}: {refused}"
                );
            }
        });
    }

    #[test]
    fn only_value_and_overflow_errors_of_a_value_become_data_errors() {
        Python::initialize();
        Python::attach(|py| {
            for (raised, becomes_data_error) in [
                ("ValueError", true),
                ("OverflowError", true),
                ("TypeError", false),
                ("RuntimeError", false),
            ] {
                let params = evaluate(
                    py,
                    &format!(
                        "class I:\n    def __index__(self):\n        raise {raised}('mine')\nvalue = [I()]"
                    ),
                );
                let error = PyErr::from(ParameterRow::from_python(&params).unwrap_err());
                assert_eq!(
                    error.is_instance_of::<crate::error::DataError>(py),
                    becomes_data_error,
                    "{raised}"
                );
                assert_eq!(error.cause(py).is_some(), becomes_data_error, "{raised}");
            }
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
