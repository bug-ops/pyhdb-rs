//! Conversion of Python parameter values into values the driver can bind.

use pyo3::prelude::*;
use pyo3::types::{PyByteArray, PyBytes, PyFloat, PyInt, PySequence, PyString};
use serde::{Serialize, Serializer};

use super::cache::{get_date_cls, get_datetime_cls, get_decimal_cls, get_time_cls};
use crate::error::PyHdbError;

/// One bound SQL parameter.
///
/// `Serialize` is implemented by hand: a derived `Vec<u8>` serializes as a
/// sequence, which the driver flattens into one parameter per byte.
#[derive(Debug, Clone)]
pub enum SqlValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// For a `REAL` parameter, which the driver binds only from an `f32`.
    Real(f32),
    String(String),
    Bytes(Vec<u8>),
}

impl Serialize for SqlValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_none(),
            Self::Bool(v) => serializer.serialize_bool(*v),
            Self::Int(v) => serializer.serialize_i64(*v),
            Self::Float(v) => serializer.serialize_f64(*v),
            Self::Real(v) => serializer.serialize_f32(*v),
            Self::String(v) => serializer.serialize_str(v),
            Self::Bytes(v) => serializer.serialize_bytes(v),
        }
    }
}

/// The values of one execution, in placeholder order.
#[derive(Debug, Clone)]
pub struct ParameterRow(Vec<SqlValue>);

impl Serialize for ParameterRow {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl From<Vec<SqlValue>> for ParameterRow {
    fn from(values: Vec<SqlValue>) -> Self {
        Self(values)
    }
}

impl ParameterRow {
    /// Convert a Python sequence; nothing has been sent to the server if this fails.
    pub(crate) fn from_python(params: &Bound<'_, PyAny>) -> PyResult<Self> {
        let sequence = params.cast::<PySequence>()?;
        (0..sequence.len()?)
            .map(|i| python_to_sql(&sequence.get_item(i)?))
            .collect::<PyResult<_>>()
            .map(Self)
    }

    pub(crate) fn values_mut(&mut self) -> &mut [SqlValue] {
        &mut self.0
    }

    pub(crate) const fn len(&self) -> usize {
        self.0.len()
    }
}

/// The rows of one `executemany`.
#[derive(Debug, Clone)]
pub struct ParameterBatch(Vec<ParameterRow>);

impl From<Vec<ParameterRow>> for ParameterBatch {
    fn from(rows: Vec<ParameterRow>) -> Self {
        Self(rows)
    }
}

impl ParameterBatch {
    pub(crate) fn from_python(rows: &Bound<'_, PyAny>) -> PyResult<Self> {
        let sequence = rows.cast::<PySequence>()?;
        (0..sequence.len()?)
            .map(|i| ParameterRow::from_python(&sequence.get_item(i)?))
            .collect::<PyResult<_>>()
            .map(Self)
    }

    pub(crate) fn rows_mut(&mut self) -> &mut [ParameterRow] {
        &mut self.0
    }

    pub(crate) fn rows(&self) -> &[ParameterRow] {
        &self.0
    }
}

/// Format a `datetime.datetime`; aware values are converted to UTC.
fn format_datetime(obj: &Bound<'_, PyAny>) -> PyResult<String> {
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
    let year: i32 = value.getattr("year")?.extract()?;
    let month: u32 = value.getattr("month")?.extract()?;
    let day: u32 = value.getattr("day")?.extract()?;
    let hour: u32 = value.getattr("hour")?.extract()?;
    let minute: u32 = value.getattr("minute")?.extract()?;
    let second: u32 = value.getattr("second")?.extract()?;
    let microsecond: u32 = value.getattr("microsecond")?.extract()?;

    let seconds = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}");
    Ok(if microsecond > 0 {
        format!("{seconds}.{microsecond:06}")
    } else {
        seconds
    })
}

/// Format a `datetime.time`, rejecting what HANA `TIME` cannot hold.
fn format_time(obj: &Bound<'_, PyAny>) -> PyResult<String> {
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
fn python_to_sql(obj: &Bound<'_, PyAny>) -> PyResult<SqlValue> {
    if obj.is_none() {
        return Ok(SqlValue::Null);
    }
    let py = obj.py();

    // datetime before date: datetime is a subclass of date
    if obj.is_instance(get_datetime_cls(py)?.as_any())? {
        return Ok(SqlValue::String(format_datetime(obj)?));
    }
    if obj.is_instance(get_date_cls(py)?.as_any())? {
        let year: i32 = obj.getattr("year")?.extract()?;
        let month: u32 = obj.getattr("month")?.extract()?;
        let day: u32 = obj.getattr("day")?.extract()?;
        return Ok(SqlValue::String(format!("{year:04}-{month:02}-{day:02}")));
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
            .extract()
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
