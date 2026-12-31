//! Conversion of Python parameter values into values the driver can bind.

use hdbconnect_arrow::HanaDate;
use hdbconnect_session::HanaError;
use hdbconnect_session::params::{ParameterBatch, ParameterRow, Precision, SqlValue};
use hdbconnect_session::refusal::BindRefusal;
use hdbconnect_session::temporal::{DayTicks, NANOS_PER_TICK, ORDINAL_OF_EPOCH};
use pyo3::PyTypeInfo;
use pyo3::exceptions::{PyOverflowError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{
    PyByteArray, PyBytes, PyDate, PyDateTime, PyFloat, PyInt, PySequence, PyString, PyTime,
    PyTimeAccess, PyTzInfo,
};

use super::FromPython;
use super::conversion::decimal_class;
use crate::error::PyHdbError;

/// Why a Python value was not converted.
#[derive(Debug)]
pub enum ConversionError {
    /// The value has no SQL representation.
    Refused(HanaError),
    /// Python refused to represent the value; it becomes the cause of the refusal.
    Unrepresentable { refusal: HanaError, cause: PyErr },
    /// Python raised something else while the value was read.
    Raised(PyErr),
}

impl From<PyErr> for ConversionError {
    fn from(error: PyErr) -> Self {
        Self::Raised(error)
    }
}

impl From<HanaError> for ConversionError {
    fn from(error: HanaError) -> Self {
        Self::Refused(error)
    }
}

impl From<ConversionError> for PyErr {
    fn from(error: ConversionError) -> Self {
        match error {
            ConversionError::Refused(refusal) => PyHdbError::from(refusal).into(),
            ConversionError::Unrepresentable { refusal, cause } => {
                Python::attach(|py| with_cause(py, refusal, cause))
            }
            ConversionError::Raised(error) => error,
        }
    }
}

fn with_cause(py: Python<'_>, refusal: HanaError, cause: PyErr) -> PyErr {
    let error = PyErr::from(PyHdbError::from(refusal));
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
                    refusal: HanaError::data(format!(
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
            Self::Refused(refusal) => PyHdbError::from(refusal.in_row(row)).into(),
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

impl FromPython for ParameterRow {
    type Error = ConversionError;

    /// Convert a Python sequence; nothing has been sent to the server if this fails.
    fn from_python(params: &Bound<'_, PyAny>) -> Result<Self, ConversionError> {
        let sequence = as_sequence(params)?;
        (0..sequence.len()?)
            .map(|i| {
                python_to_sql(&sequence.get_item(i)?)
                    .map_err(|error| error.for_parameter(params.py(), i + 1))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Self::from)
    }
}

impl FromPython for ParameterBatch {
    type Error = PyErr;

    fn from_python(rows: &Bound<'_, PyAny>) -> PyResult<Self> {
        let sequence = as_sequence(rows).map_err(PyHdbError::from)?;
        (0..sequence.len()?)
            .map(|i| {
                ParameterRow::from_python(&sequence.get_item(i)?)
                    .map_err(|error| error.in_row(rows.py(), i + 1))
            })
            .collect::<PyResult<Vec<_>>>()
            .map(Self::from)
    }
}

/// The parameters of one execution, or the rows of a batch.
fn as_sequence<'a, 'py>(
    params: &'a Bound<'py, PyAny>,
) -> Result<&'a Bound<'py, PySequence>, HanaError> {
    params
        .cast::<PySequence>()
        .map_err(|_| HanaError::programming("parameters must be a sequence"))
}

/// The day of a `datetime.date`.
fn python_date(obj: &Bound<'_, PyAny>) -> Result<HanaDate, ConversionError> {
    let ordinal: i32 = obj.call_method0("toordinal")?.extract()?;
    ordinal
        .checked_sub(ORDINAL_OF_EPOCH)
        .and_then(HanaDate::from_days)
        .ok_or_else(|| HanaError::data(BindRefusal::DateOutOfRange.to_string()).into())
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
        obj.call_method1("astimezone", (PyTzInfo::utc(obj.py())?,))?
    };
    let (hour, minute, second, microsecond) = clock_fields(&value)?;
    let time = DayTicks::from_clock(hour, minute, second, microsecond)
        .ok_or_else(|| HanaError::data("time of day is out of range"))?;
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
        return Err(HanaError::data(BindRefusal::TimestampTooFine.to_string()).into());
    }
    DayTicks::new(time.ticks() + i64::from(nanosecond / NANOS_PER_TICK))
        .ok_or_else(|| HanaError::data("time of day is out of range").into())
}

/// Format a `datetime.time`, rejecting what HANA `TIME` cannot hold.
fn format_time(obj: &Bound<'_, PyAny>) -> Result<String, ConversionError> {
    let (hour, minute, second, microsecond) = clock_fields(obj)?;
    if microsecond > 0 {
        return Err(HanaError::data(
            "TIME has second precision; remove the microseconds from the value",
        )
        .into());
    }
    if !obj.getattr("tzinfo")?.is_none() {
        return Err(HanaError::data("TIME has no time zone; bind a naive datetime.time").into());
    }
    Ok(format!("{hour:02}:{minute:02}:{second:02}"))
}

fn python_int(obj: &Bound<'_, PyAny>) -> Result<SqlValue, ConversionError> {
    obj.extract::<i64>()
        .map(SqlValue::Int)
        .map_err(|_| HanaError::data("integer is outside the 64-bit range").into())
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
        return Ok(SqlValue::DateTime {
            date,
            time,
            precision: Precision::CutOff,
        });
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
        return Err(HanaError::data(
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

    Err(HanaError::data(format!(
        "cannot convert Python type {} to SQL parameter",
        obj.get_type().name()?
    ))
    .into())
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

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
                SqlValue::DateTime { date, time, .. }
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
                    refused.starts_with("Err(Refused(HanaError { kind: Data,"),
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
