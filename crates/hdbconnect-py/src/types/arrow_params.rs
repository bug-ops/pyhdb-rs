//! Conversion of Arrow data into parameter batches, for `executemany_arrow`.
//!
//! The input stream is read lazily and cut into chunks, each sent as one batch execution,
//! so memory is bounded by the chunk and not by the data.

use std::iter::Fuse;

use arrow_array::cast::AsArray;
use arrow_array::types::{
    ByteArrayType, ByteViewType, Date32Type, Date64Type, Decimal128Type, Decimal256Type,
    Float32Type, Float64Type, Int8Type, Int16Type, Int32Type, Int64Type, Time32MillisecondType,
    Time32SecondType, Time64MicrosecondType, Time64NanosecondType, TimestampMicrosecondType,
    TimestampMillisecondType, TimestampNanosecondType, TimestampSecondType, UInt8Type, UInt16Type,
    UInt32Type, UInt64Type,
};
use arrow_array::{
    AnyDictionaryArray, Array, ArrayRef, GenericByteArray, GenericByteViewArray, NullArray,
    RecordBatch, RecordBatchReader,
};
use arrow_buffer::ArrowNativeType;
use arrow_schema::{ArrowError, DataType, TimeUnit};
use hdbconnect_arrow::HanaDate;
use hdbconnect_async::ParameterDescriptor;
use pyo3::prelude::*;
use pyo3::types::PyCapsule;
use pyo3_arrow::input::AnyRecordBatch;
use pyo3_arrow::{PyRecordBatch, PyRecordBatchReader};
use serde_db::ser::to_params;

use super::params::{BoundBatch, BoundRow, BoundValue, SqlValue};
use super::refusal::BindRefusal;
use super::target::{Binding, ParameterType, ValueClass};
use super::temporal::DayTicks;
use crate::error::PyHdbError;

/// Most rows of one batch execution.
const INGEST_CHUNK_ROWS: usize = 10_000;
/// Most memory the converted rows of one batch execution hold; a larger row is sent alone.
const INGEST_CHUNK_BYTES: usize = 16 * 1024 * 1024;

const SECONDS_PER_DAY: i64 = 86_400;
const MILLIS_PER_DAY: i64 = SECONDS_PER_DAY * 1000;
const NANOS_PER_SECOND: i64 = 1_000_000_000;
/// HANA timestamps resolve 100 ns.
const NANOS_PER_TICK: i64 = 100;
const TICKS_PER_SECOND: i64 = NANOS_PER_SECOND / NANOS_PER_TICK;

/// How the values of one column are read; one variant per supported Arrow layout.
#[derive(Debug, Clone, Copy)]
enum ColumnKind {
    Null,
    Boolean,
    Int8,
    Int16,
    Int32,
    Int64,
    UInt8,
    UInt16,
    UInt32,
    UInt64,
    Float32,
    Float64,
    Utf8,
    LargeUtf8,
    Utf8View,
    Binary,
    LargeBinary,
    BinaryView,
    FixedSizeBinary,
    Decimal128,
    Decimal256,
    Date32,
    Date64,
    Time32Second,
    Time32Millisecond,
    Time64Microsecond,
    Time64Nanosecond,
    Timestamp(TimeUnit),
}

impl ColumnKind {
    const fn of(data_type: &DataType) -> Option<Self> {
        Some(match data_type {
            DataType::Null => Self::Null,
            DataType::Boolean => Self::Boolean,
            DataType::Int8 => Self::Int8,
            DataType::Int16 => Self::Int16,
            DataType::Int32 => Self::Int32,
            DataType::Int64 => Self::Int64,
            DataType::UInt8 => Self::UInt8,
            DataType::UInt16 => Self::UInt16,
            DataType::UInt32 => Self::UInt32,
            DataType::UInt64 => Self::UInt64,
            DataType::Float32 => Self::Float32,
            DataType::Float64 => Self::Float64,
            DataType::Utf8 => Self::Utf8,
            DataType::LargeUtf8 => Self::LargeUtf8,
            DataType::Utf8View => Self::Utf8View,
            DataType::Binary => Self::Binary,
            DataType::LargeBinary => Self::LargeBinary,
            DataType::BinaryView => Self::BinaryView,
            DataType::FixedSizeBinary(_) => Self::FixedSizeBinary,
            DataType::Decimal128(..) => Self::Decimal128,
            DataType::Decimal256(..) => Self::Decimal256,
            DataType::Date32 => Self::Date32,
            DataType::Date64 => Self::Date64,
            DataType::Time32(TimeUnit::Second) => Self::Time32Second,
            DataType::Time32(TimeUnit::Millisecond) => Self::Time32Millisecond,
            DataType::Time64(TimeUnit::Microsecond) => Self::Time64Microsecond,
            DataType::Time64(TimeUnit::Nanosecond) => Self::Time64Nanosecond,
            DataType::Timestamp(unit, _) => Self::Timestamp(*unit),
            _ => return None,
        })
    }

    const fn class(self) -> ValueClass {
        match self {
            Self::Int8
            | Self::Int16
            | Self::Int32
            | Self::Int64
            | Self::UInt8
            | Self::UInt16
            | Self::UInt32
            | Self::UInt64 => ValueClass::Integer,
            Self::Float32 => ValueClass::Single,
            Self::Float64 => ValueClass::Float,
            Self::Date32 | Self::Date64 => ValueClass::Date,
            Self::Timestamp(_) => ValueClass::DateTime,
            _ => ValueClass::Other,
        }
    }

    /// The value at `row`; errors describe the problem without quoting the value.
    fn value(self, array: &dyn Array, row: usize) -> Result<SqlValue, BindRefusal> {
        macro_rules! primitive {
            ($arrow:ty) => {
                array.as_primitive::<$arrow>().value(row)
            };
        }
        if row >= array.len() {
            return Err(BindRefusal::MalformedArray);
        }
        if array.is_null(row) {
            return Ok(SqlValue::Null);
        }
        Ok(match self {
            Self::Null => SqlValue::Null,
            Self::Boolean => SqlValue::Bool(array.as_boolean().value(row)),
            Self::Int8 => SqlValue::Int(primitive!(Int8Type).into()),
            Self::Int16 => SqlValue::Int(primitive!(Int16Type).into()),
            Self::Int32 => SqlValue::Int(primitive!(Int32Type).into()),
            Self::Int64 => SqlValue::Int(primitive!(Int64Type)),
            Self::UInt8 => SqlValue::Int(primitive!(UInt8Type).into()),
            Self::UInt16 => SqlValue::Int(primitive!(UInt16Type).into()),
            Self::UInt32 => SqlValue::Int(primitive!(UInt32Type).into()),
            Self::UInt64 => unsigned(primitive!(UInt64Type)),
            Self::Float32 => SqlValue::Float(primitive!(Float32Type).into()),
            Self::Float64 => SqlValue::Float(primitive!(Float64Type)),
            Self::Utf8 => text(bytes_at(array.as_string::<i32>(), row)?)?,
            Self::LargeUtf8 => text(bytes_at(array.as_string::<i64>(), row)?)?,
            Self::Utf8View => text(view_at(array.as_string_view(), row)?)?,
            Self::Binary => SqlValue::Bytes(bytes_at(array.as_binary::<i32>(), row)?),
            Self::LargeBinary => SqlValue::Bytes(bytes_at(array.as_binary::<i64>(), row)?),
            Self::BinaryView => SqlValue::Bytes(view_at(array.as_binary_view(), row)?),
            Self::FixedSizeBinary => {
                SqlValue::Bytes(array.as_fixed_size_binary().value(row).to_vec())
            }
            Self::Decimal128 => {
                SqlValue::String(array.as_primitive::<Decimal128Type>().value_as_string(row))
            }
            Self::Decimal256 => {
                SqlValue::String(array.as_primitive::<Decimal256Type>().value_as_string(row))
            }
            Self::Date32 => date(i64::from(primitive!(Date32Type)))?,
            Self::Date64 => {
                let millis = primitive!(Date64Type);
                if millis % MILLIS_PER_DAY != 0 {
                    return Err(BindRefusal::DateNotMidnight);
                }
                date(millis / MILLIS_PER_DAY)?
            }
            Self::Time32Second => time(primitive!(Time32SecondType).into(), TimeUnit::Second)?,
            Self::Time32Millisecond => time(
                primitive!(Time32MillisecondType).into(),
                TimeUnit::Millisecond,
            )?,
            Self::Time64Microsecond => {
                time(primitive!(Time64MicrosecondType), TimeUnit::Microsecond)?
            }
            Self::Time64Nanosecond => time(primitive!(Time64NanosecondType), TimeUnit::Nanosecond)?,
            Self::Timestamp(unit) => {
                let value = match unit {
                    TimeUnit::Second => primitive!(TimestampSecondType),
                    TimeUnit::Millisecond => primitive!(TimestampMillisecondType),
                    TimeUnit::Microsecond => primitive!(TimestampMicrosecondType),
                    TimeUnit::Nanosecond => primitive!(TimestampNanosecondType),
                };
                timestamp(value, unit)?
            }
        })
    }
}

/// A copy of one variable-length value, with its offsets checked again: they were validated
/// per batch, but the memory belongs to the producer.
fn bytes_at<T: ByteArrayType>(
    array: &GenericByteArray<T>,
    row: usize,
) -> Result<Vec<u8>, BindRefusal> {
    let offsets = array.value_offsets();
    let offset = |index: usize| offsets.get(index).and_then(|offset| offset.to_usize());
    offset(row)
        .zip(offset(row + 1))
        .and_then(|(start, end)| array.value_data().get(start..end))
        .map(<[u8]>::to_vec)
        .ok_or(BindRefusal::MalformedArray)
}

/// [`bytes_at`] for the view layout: a length, then the value itself or where it is.
fn view_at<T: ByteViewType>(
    array: &GenericByteViewArray<T>,
    row: usize,
) -> Result<Vec<u8>, BindRefusal> {
    const INLINE: usize = 12;
    let view = array
        .views()
        .get(row)
        .ok_or(BindRefusal::MalformedArray)?
        .to_le_bytes();
    let word = |at: usize| {
        view[at..]
            .first_chunk()
            .and_then(|bytes| usize::try_from(u32::from_le_bytes(*bytes)).ok())
            .ok_or(BindRefusal::MalformedArray)
    };
    let length = word(0)?;
    let value = if length <= INLINE {
        view[4..].get(..length)
    } else {
        let start = word(12)?;
        array
            .data_buffers()
            .get(word(8)?)
            .zip(start.checked_add(length))
            .and_then(|(buffer, end)| buffer.get(start..end))
    };
    value.map(<[u8]>::to_vec).ok_or(BindRefusal::MalformedArray)
}

fn text(bytes: Vec<u8>) -> Result<SqlValue, BindRefusal> {
    String::from_utf8(bytes)
        .map(SqlValue::String)
        .map_err(|_| BindRefusal::MalformedArray)
}

/// A column as it is stored: the values themselves, or keys into a dictionary of them.
#[derive(Debug, Clone, Copy)]
enum ColumnLayout {
    Plain(ColumnKind),
    Dictionary(ColumnKind),
}

impl ColumnLayout {
    fn of(data_type: &DataType) -> Option<Self> {
        match data_type {
            DataType::Dictionary(_, values) => ColumnKind::of(values).map(Self::Dictionary),
            _ => ColumnKind::of(data_type).map(Self::Plain),
        }
    }

    const fn kind(self) -> ColumnKind {
        match self {
            Self::Plain(kind) | Self::Dictionary(kind) => kind,
        }
    }

    /// Dictionary values are looked up per row, so a batch is never decoded as a whole.
    fn value(self, array: &dyn Array, row: usize) -> Result<SqlValue, BindRefusal> {
        let Self::Dictionary(kind) = self else {
            return self.kind().value(array, row);
        };
        let dictionary = array.as_any_dictionary();
        let keys = dictionary.keys();
        match ColumnKind::of(keys.data_type())
            .ok_or(BindRefusal::BadDictionaryKey)?
            .value(keys, row)?
        {
            SqlValue::Null => Ok(SqlValue::Null),
            SqlValue::Int(key) => kind.value(
                dictionary.values().as_ref(),
                usize::try_from(key).map_err(|_| BindRefusal::BadDictionaryKey)?,
            ),
            _ => Err(BindRefusal::BadDictionaryKey),
        }
    }
}

/// Values above `BIGINT` are sent as text, which a `DECIMAL` column accepts.
fn unsigned(value: u64) -> SqlValue {
    i64::try_from(value).map_or_else(|_| SqlValue::String(value.to_string()), SqlValue::Int)
}

fn date(days: i64) -> Result<SqlValue, BindRefusal> {
    day(days).map(SqlValue::Date)
}

fn day(days: i64) -> Result<HanaDate, BindRefusal> {
    i32::try_from(days)
        .ok()
        .and_then(HanaDate::from_days)
        .ok_or(BindRefusal::DateOutOfRange)
}

/// Whole seconds and the remaining nanoseconds of a value counted in `unit`.
const fn split(value: i64, unit: TimeUnit) -> (i64, i64) {
    let per_second = match unit {
        TimeUnit::Second => 1,
        TimeUnit::Millisecond => 1_000,
        TimeUnit::Microsecond => 1_000_000,
        TimeUnit::Nanosecond => NANOS_PER_SECOND,
    };
    (
        value.div_euclid(per_second),
        value.rem_euclid(per_second) * (NANOS_PER_SECOND / per_second),
    )
}

fn time(value: i64, unit: TimeUnit) -> Result<SqlValue, BindRefusal> {
    let (seconds, nanos) = split(value, unit);
    if nanos != 0 {
        return Err(BindRefusal::TimeNotWholeSeconds);
    }
    if !(0..SECONDS_PER_DAY).contains(&seconds) {
        return Err(BindRefusal::TimeOutsideDay);
    }
    Ok(SqlValue::String(format!(
        "{:02}:{:02}:{:02}",
        seconds / 3_600,
        seconds % 3_600 / 60,
        seconds % 60
    )))
}

// ASSUMPTION: HANA timestamps carry no zone, so zoned values are stored as UTC.
fn timestamp(value: i64, unit: TimeUnit) -> Result<SqlValue, BindRefusal> {
    let (seconds, nanos) = split(value, unit);
    if nanos % NANOS_PER_TICK != 0 {
        return Err(BindRefusal::TimestampTooFine);
    }
    let date = day(seconds.div_euclid(SECONDS_PER_DAY))?;
    let ticks = seconds.rem_euclid(SECONDS_PER_DAY) * TICKS_PER_SECOND + nanos / NANOS_PER_TICK;
    // The ticks of a valid second and sub-second part are always within one day.
    let time = DayTicks::new(ticks).ok_or(BindRefusal::DateOutOfRange)?;
    Ok(SqlValue::DateTime { date, time })
}

/// Memory a converted value holds: the value itself and what it allocates.
const fn held_size(value: &BoundValue) -> usize {
    let allocated = match value {
        BoundValue::Null
        | BoundValue::Bool(_)
        | BoundValue::Int(_)
        | BoundValue::Float(_)
        | BoundValue::Real(_)
        | BoundValue::DayDate(_)
        | BoundValue::SecondDate(_)
        | BoundValue::SecondTime(_)
        | BoundValue::LongDate(_) => 0,
        BoundValue::String(text) => text.len(),
        BoundValue::Bytes(bytes) => bytes.len(),
    };
    size_of::<BoundValue>() + allocated
}

/// One column of the data and how its values are read and bound.
struct Column {
    name: String,
    layout: ColumnLayout,
    /// Dictionary values that passed validation. Holding them keeps their buffers
    /// allocated, so another array cannot appear at the same addresses.
    validated_values: Option<ArrayRef>,
}

/// A converted row and its payload size.
type SizedRow = (BoundRow, usize);

/// Import the data of an object that has one of the Arrow capsule methods.
///
/// Whatever the producer raises from that method is passed on unchanged.
fn import_reader(data: &Bound<'_, PyAny>) -> PyResult<Box<dyn RecordBatchReader + Send>> {
    let not_tabular = |error: PyErr| -> PyErr {
        PyHdbError::programming(format!(
            "executemany_arrow() takes tabular Arrow data: {}",
            error.value(data.py())
        ))
        .into()
    };
    let batches = if data.hasattr("__arrow_c_array__")? {
        let (schema, array) = data
            .call_method0("__arrow_c_array__")?
            .extract::<(Bound<'_, PyCapsule>, Bound<'_, PyCapsule>)>()?;
        AnyRecordBatch::RecordBatch(
            PyRecordBatch::from_arrow_pycapsule(&schema, &array).map_err(not_tabular)?,
        )
    } else {
        let stream = data
            .call_method0("__arrow_c_stream__")?
            .cast_into::<PyCapsule>()?;
        AnyRecordBatch::Stream(
            PyRecordBatchReader::from_arrow_pycapsule(&stream).map_err(not_tabular)?,
        )
    };
    batches.into_reader()
}

/// Arrow data being turned into parameter batches.
pub struct ArrowParameterStream {
    reader: Fuse<Box<dyn RecordBatchReader + Send>>,
    columns: Vec<Column>,
    /// The input batch being read and its next row.
    current: Option<(RecordBatch, usize)>,
}

/// A stream whose columns are matched to the parameters of a statement; only this yields
/// rows, so none is converted without the binding rules.
pub struct BoundParameterStream {
    source: ArrowParameterStream,
    /// One per column.
    bindings: Vec<Binding>,
    /// Rows converted so far, over the whole input.
    converted: usize,
    /// A row that did not fit the previous chunk.
    carried: Option<SizedRow>,
}

impl ArrowParameterStream {
    /// Import any object of the Arrow `PyCapsule` interface.
    ///
    /// Errors raised by the producer itself are passed on unchanged.
    pub(crate) fn from_python(data: &Bound<'_, PyAny>) -> PyResult<Self> {
        if !data.hasattr("__arrow_c_stream__")? && !data.hasattr("__arrow_c_array__")? {
            return Err(PyHdbError::programming(format!(
                "executemany_arrow() takes Arrow data (__arrow_c_stream__ or \
                 __arrow_c_array__), not {}",
                data.get_type().name()?
            ))
            .into());
        }
        let reader = import_reader(data)?;
        Ok(Self::new(reader)?)
    }

    /// Check every column type up front, so that nothing is sent for unsupported data.
    pub(crate) fn new(reader: Box<dyn RecordBatchReader + Send>) -> Result<Self, PyHdbError> {
        let columns = reader
            .schema()
            .fields()
            .iter()
            .map(|field| {
                ColumnLayout::of(field.data_type())
                    .map(|layout| Column {
                        name: field.name().clone(),
                        layout,
                        validated_values: None,
                    })
                    .ok_or_else(|| {
                        PyHdbError::not_supported(format!(
                            "column {:?} has unsupported Arrow type {}",
                            field.name(),
                            field.data_type()
                        ))
                    })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            reader: reader.fuse(),
            columns,
            current: None,
        })
    }

    /// Match the columns against the parameter types, one per column.
    pub(crate) fn bind(
        self,
        parameters: impl Iterator<Item = impl Into<ParameterType>>,
    ) -> Result<BoundParameterStream, PyHdbError> {
        let parameters: Vec<ParameterType> = parameters.map(Into::into).collect();
        if parameters.len() != self.columns.len() {
            return Err(PyHdbError::programming(format!(
                "statement has {} parameters but the data has {} columns",
                parameters.len(),
                self.columns.len()
            )));
        }
        let bindings = self
            .columns
            .iter()
            .zip(parameters)
            .map(|(column, parameter)| {
                Binding::of(column.layout.kind().class(), parameter).map_err(|unbindable| {
                    if unbindable.class == ValueClass::Integer {
                        PyHdbError::programming(format!(
                            "column {:?}: integers cannot be bound to a {:?} \
                             parameter; use an Arrow date, time or timestamp type",
                            column.name, parameter.id
                        ))
                    } else {
                        unbindable.refusal(&format!("column {:?}", column.name))
                    }
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(BoundParameterStream {
            source: self,
            bindings,
            converted: 0,
            carried: None,
        })
    }

    /// Whether any row is left; reads the input up to its first one.
    pub(crate) fn has_rows(&mut self) -> Result<bool, PyHdbError> {
        self.current = self.take_pending()?;
        Ok(self.current.is_some())
    }

    /// The batch and index of the next row, reading input as needed.
    fn take_pending(&mut self) -> Result<Option<(RecordBatch, usize)>, PyHdbError> {
        let mut current = self.current.take();
        loop {
            if let Some((batch, next)) = current
                && next < batch.num_rows()
            {
                return Ok(Some((batch, next)));
            }
            let Some(batch) = self.reader.next() else {
                return Ok(None);
            };
            let batch = batch
                .map_err(|e| PyHdbError::data(format!("reading the Arrow data failed: {e}")))?;
            validate(&mut self.columns, &batch)?;
            current = Some((batch, 0));
        }
    }
}

impl BoundParameterStream {
    /// The name of the first column of `row` that the driver would not take for its parameter.
    ///
    /// The driver does not say which value of a refused row it was.
    pub(crate) fn rejected_column<'a>(
        &self,
        row: &BoundRow,
        parameters: impl Iterator<Item = &'a ParameterDescriptor>,
    ) -> Option<&str> {
        row.values()
            .iter()
            .zip(parameters)
            .zip(&self.source.columns)
            .find(|((value, parameter), _)| {
                to_params(*value, &mut std::iter::once(*parameter)).is_err()
            })
            .map(|(_, column)| column.name.as_str())
    }

    /// The next rows to execute together, `None` at the end of the data.
    pub(crate) fn next_chunk(&mut self) -> Result<Option<BoundBatch>, PyHdbError> {
        let mut rows = Vec::new();
        let mut bytes = 0_usize;
        while rows.len() < INGEST_CHUNK_ROWS {
            let next = match self.carried.take() {
                Some(row) => Some(row),
                None => self.next_row()?,
            };
            let Some((row, size)) = next else { break };
            if !rows.is_empty() && bytes.saturating_add(size) > INGEST_CHUNK_BYTES {
                self.carried = Some((row, size));
                break;
            }
            bytes = bytes.saturating_add(size);
            rows.push(row);
        }
        Ok((!rows.is_empty()).then(|| BoundBatch::from(rows)))
    }

    fn next_row(&mut self) -> Result<Option<SizedRow>, PyHdbError> {
        let Some((batch, row)) = self.source.take_pending()? else {
            return Ok(None);
        };
        let converted = convert_row(&self.source.columns, &self.bindings, &batch, row);
        self.source.current = Some((batch, row + 1));
        self.converted += 1;
        converted
            .map(Some)
            .map_err(|error| error.in_row(self.converted))
    }
}

/// Check offsets, lengths and UTF-8 of an imported batch: the producer is not trusted, and
/// the accessors used on the values assume valid arrays.
///
/// Dictionary values shared with an earlier batch are not read again; the keys of every
/// batch are still checked against them.
// ASSUMPTION: buffers are immutable once exported, as the Arrow C data interface requires.
fn validate(columns: &mut [Column], batch: &RecordBatch) -> Result<(), PyHdbError> {
    for (column, array) in columns.iter_mut().zip(batch.columns()) {
        let values = array
            .as_any_dictionary_opt()
            .map(AnyDictionaryArray::values);
        let known = values
            .zip(column.validated_values.as_ref())
            .is_some_and(|(values, validated)| same_memory(values, validated));
        let checked = if known {
            validate_keys(array)
        } else {
            array.to_data().validate_full()
        };
        // The Arrow error is left out, as it can describe the data.
        checked.map_err(|_| {
            PyHdbError::data(format!(
                "column {:?}: the Arrow array is malformed",
                column.name
            ))
        })?;
        column.validated_values = values.cloned();
    }
    Ok(())
}

/// Whether two arrays without children are views of exactly the same memory.
fn same_memory(left: &ArrayRef, right: &ArrayRef) -> bool {
    let (left, right) = (left.to_data(), right.to_data());
    let same_nulls = match (left.nulls(), right.nulls()) {
        (Some(a), Some(b)) => a.null_count() == b.null_count() && a.inner().ptr_eq(b.inner()),
        (a, b) => a.is_none() && b.is_none(),
    };
    // `ArrayData::ptr_eq` ignores buffer lengths, which bound the offsets and views.
    same_nulls
        && left.data_type() == right.data_type()
        && left.len() == right.len()
        && left.offset() == right.offset()
        && left.child_data().is_empty()
        && right.child_data().is_empty()
        && left.buffers().len() == right.buffers().len()
        && left
            .buffers()
            .iter()
            .zip(right.buffers())
            .all(|(a, b)| a.ptr_eq(b))
}

/// Run the checks of Arrow on a dictionary array without reading its values: they are
/// replaced by nulls of the same number, which leaves the bounds of the keys unchanged.
fn validate_keys(array: &ArrayRef) -> Result<(), ArrowError> {
    let data = array.to_data();
    let DataType::Dictionary(key, _) = data.data_type() else {
        return data.validate_full();
    };
    let data_type = DataType::Dictionary(key.clone(), Box::new(DataType::Null));
    let values = NullArray::new(array.as_any_dictionary().values().len());
    data.into_builder()
        .data_type(data_type)
        .child_data(vec![values.into_data()])
        .build()
        .map(drop)
}

fn convert_row(
    columns: &[Column],
    bindings: &[Binding],
    batch: &RecordBatch,
    row: usize,
) -> Result<SizedRow, PyHdbError> {
    let mut size = size_of::<BoundRow>();
    let values = columns
        .iter()
        .zip(bindings)
        .zip(batch.columns())
        .map(|((column, binding), array)| {
            let refused = |problem: BindRefusal| {
                PyHdbError::data(problem.to_string()).in_column(&column.name)
            };
            let value = column.layout.value(array.as_ref(), row).map_err(refused)?;
            // Converted before it is measured: the text of a float can be long.
            let value = binding.bind(value).map_err(refused)?;
            size = size.saturating_add(held_size(&value));
            Ok(value)
        })
        .collect::<Result<Vec<_>, PyHdbError>>()?;
    Ok((values.into(), size))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::sync::Arc;

    use arrow_array::ffi_stream::{FFI_ArrowArrayStream, RecordBatchStreamReader};
    use arrow_array::{
        BinaryArray, BinaryViewArray, BooleanArray, Date64Array, DictionaryArray, Float32Array,
        Float64Array, Int8Array, Int32Array, Int64Array, RecordBatchIterator, StringArray,
        StringViewArray, TimestampNanosecondArray, UInt64Array,
    };
    use arrow_buffer::{BooleanBuffer, Buffer, NullBuffer, OffsetBuffer};
    use arrow_schema::Field;
    use hdbconnect_async::TypeId;
    use pyo3::types::PyList;
    use pyo3_arrow::PyArray;

    use super::*;
    use crate::error::ProgrammingError;
    use crate::types::target::Target;

    /// Bound to text parameters, which take every value as converted.
    fn stream(batches: Vec<RecordBatch>) -> BoundParameterStream {
        let columns = batches[0].num_columns();
        unbound(batches)
            .bind(std::iter::repeat_n(TypeId::NVARCHAR, columns))
            .unwrap()
    }

    fn unbound(batches: Vec<RecordBatch>) -> ArrowParameterStream {
        let schema = batches[0].schema();
        let reader = RecordBatchIterator::new(batches.into_iter().map(Ok), schema);
        ArrowParameterStream::new(Box::new(reader)).unwrap()
    }

    fn batch(array: ArrayRef) -> RecordBatch {
        RecordBatch::try_from_iter([("c", array)]).unwrap()
    }

    fn chunk_sizes(mut stream: BoundParameterStream) -> Vec<usize> {
        std::iter::from_fn(|| stream.next_chunk().unwrap())
            .map(|chunk| chunk.rows().len())
            .collect()
    }

    #[test]
    fn chunks_span_input_batches_and_respect_the_row_limit() {
        let part = batch(Arc::new(UInt64Array::from(vec![1; 7000])));
        assert_eq!(
            chunk_sizes(stream(vec![part.clone(), part.clone(), part])),
            [10_000, 10_000, 1_000]
        );
    }

    #[test]
    fn a_row_above_the_byte_budget_goes_alone() {
        let big = vec![0_u8; INGEST_CHUNK_BYTES + 1];
        let values: Vec<&[u8]> = vec![b"x", &big, b"z"];
        let data = stream(vec![batch(Arc::new(BinaryArray::from(values)))]);
        assert_eq!(chunk_sizes(data), [1, 1, 1]);
    }

    #[test]
    fn the_byte_budget_is_16_mib() {
        let overhead = size_of::<BoundRow>() + size_of::<BoundValue>();
        let half = vec![0_u8; INGEST_CHUNK_BYTES / 2 - overhead];
        let values: Vec<&[u8]> = vec![&half, &half, b"x"];
        let data = stream(vec![batch(Arc::new(BinaryArray::from(values)))]);
        assert_eq!(chunk_sizes(data), [2, 1]);
    }

    #[test]
    fn the_byte_budget_counts_every_value() {
        let columns = 1_000;
        let flags: ArrayRef = Arc::new(BooleanArray::from(vec![true; INGEST_CHUNK_ROWS]));
        let wide =
            RecordBatch::try_from_iter((0..columns).map(|i| (format!("c{i}"), flags.clone())))
                .unwrap();
        let row = size_of::<BoundRow>() + columns * size_of::<BoundValue>();
        assert_eq!(chunk_sizes(stream(vec![wide]))[0], INGEST_CHUNK_BYTES / row);
    }

    #[test]
    fn the_byte_budget_counts_the_decimal_text_of_floats() {
        let columns = 40;
        // The longest kind of text that is bound as it is.
        let huge: ArrayRef = Arc::new(Float64Array::from(vec![1e60; INGEST_CHUNK_ROWS]));
        let wide =
            RecordBatch::try_from_iter((0..columns).map(|i| (format!("c{i}"), huge.clone())))
                .unwrap();
        let data = unbound(vec![wide])
            .bind(std::iter::repeat_n(TypeId::DECIMAL, columns))
            .unwrap();
        let text = 1e60_f64.to_string().len();
        let row = size_of::<BoundRow>() + columns * (size_of::<BoundValue>() + text);
        assert_eq!(chunk_sizes(data)[0], INGEST_CHUNK_BYTES / row);
    }

    #[test]
    fn float_columns_reach_a_real_parameter_only_exactly() {
        let bind = |array: ArrayRef| {
            let mut data = unbound(vec![batch(array)])
                .bind(std::iter::once(TypeId::REAL))
                .unwrap();
            data.next_chunk()
                .map(|chunk| chunk.unwrap().rows_mut()[0].values_mut()[0].clone())
        };
        let columns: [ArrayRef; 2] = [
            Arc::new(Float32Array::from(vec![1.5])),
            Arc::new(Float64Array::from(vec![1.5])),
        ];
        for exact in columns {
            assert_matches!(bind(exact), Ok(BoundValue::Real(_)));
        }
        assert!(bind(Arc::new(Float64Array::from(vec![0.1]))).is_err());
    }

    #[test]
    fn float_columns_reach_a_decimal_parameter_in_their_own_precision() {
        let bind = |array: ArrayRef| {
            let mut data = unbound(vec![batch(array)])
                .bind(std::iter::once(TypeId::DECIMAL))
                .unwrap();
            let mut chunk = data.next_chunk().unwrap().unwrap();
            chunk.rows_mut()[0].values_mut()[0].clone()
        };
        let columns: [ArrayRef; 2] = [
            Arc::new(Float32Array::from(vec![0.1])),
            Arc::new(Float64Array::from(vec![0.1])),
        ];
        for column in columns {
            assert_matches!(bind(column), BoundValue::String(text) if text == "0.1");
        }
    }

    fn dictionary(keys: Vec<i32>, values: &ArrayRef) -> RecordBatch {
        batch(Arc::new(DictionaryArray::new(
            Int32Array::from(keys),
            values.clone(),
        )))
    }

    fn strings(values: &[&str]) -> ArrayRef {
        Arc::new(StringArray::from(values.to_vec()))
    }

    fn non_utf8() -> ArrayRef {
        let (offsets, values, nulls) = BinaryArray::from(vec![&[0xff_u8][..]]).into_parts();
        #[expect(
            unsafe_code,
            reason = "builds the array a malicious producer could send"
        )]
        // SAFETY: deliberately not UTF-8; the array is only validated, never read as text.
        let invalid = unsafe { StringArray::new_unchecked(offsets, values, nulls) };
        Arc::new(invalid)
    }

    #[test]
    fn keys_are_checked_against_a_shared_dictionary_in_every_batch() {
        let values = strings(&["a", "b"]);
        for bad_key in [2, -1] {
            #[expect(
                unsafe_code,
                reason = "builds the array a malicious producer could send"
            )]
            // SAFETY: deliberately out of bounds; the array is only validated, never read.
            let bad = unsafe {
                DictionaryArray::new_unchecked(Int32Array::from(vec![0, bad_key]), values.clone())
            };
            let mut data = stream(vec![dictionary(vec![0, 1], &values), batch(Arc::new(bad))]);
            let error = data.next_chunk().unwrap_err().to_string();
            assert!(error.contains("malformed"), "{error}");
        }
    }

    #[test]
    fn a_changed_dictionary_is_validated_again() {
        let first = dictionary(vec![0], &strings(&["a"]));
        let mut data = stream(vec![first.clone(), dictionary(vec![0], &non_utf8())]);
        let error = data.next_chunk().unwrap_err().to_string();
        assert!(error.contains("malformed"), "{error}");

        let mut chunk = stream(vec![first, dictionary(vec![0], &strings(&["z"]))])
            .next_chunk()
            .unwrap()
            .unwrap();
        assert_matches!(
            chunk.rows_mut()[1].values_mut(),
            [BoundValue::String(z)] if z == "z"
        );
    }

    #[test]
    fn imported_batches_share_their_dictionary_memory() {
        let values = strings(&["a", "b"]);
        let part = dictionary(vec![1], &values);
        let schema = part.schema();
        let exported = FFI_ArrowArrayStream::new(Box::new(RecordBatchIterator::new(
            vec![Ok(part.clone()), Ok(part)],
            schema,
        )));
        let imported: Vec<_> = RecordBatchStreamReader::try_new(exported)
            .unwrap()
            .map(|batch| {
                batch
                    .unwrap()
                    .column(0)
                    .as_any_dictionary()
                    .values()
                    .clone()
            })
            .collect();
        assert!(same_memory(&imported[0], &imported[1]));
    }

    #[test]
    fn a_view_of_other_extent_is_not_the_same_memory() {
        let values = strings(&["a", "b"]);
        assert!(same_memory(&values, &values.clone()));
        assert!(!same_memory(&values, &values.slice(0, 1)));
        assert!(!same_memory(&values, &values.slice(1, 1)));
        assert!(!same_memory(&values, &strings(&["a", "b"])));
    }

    /// `["a", "b"]` over the given buffers, so that only what a test varies differs.
    fn over(offsets: &OffsetBuffer<i32>, data: Buffer, nulls: Option<NullBuffer>) -> ArrayRef {
        Arc::new(StringArray::new(offsets.clone(), data, nulls))
    }

    #[test]
    fn a_shorter_data_buffer_is_not_the_same_memory() {
        let offsets = OffsetBuffer::from_lengths([1, 1]);
        let data = Buffer::from(b"abc".as_slice());
        let long = over(&offsets, data.clone(), None);
        let short = over(&offsets, data.slice_with_length(0, 2), None);
        assert!(!same_memory(&long, &short));
    }

    #[test]
    fn other_nulls_over_the_same_data_are_not_the_same_memory() {
        let offsets = OffsetBuffer::from_lengths([1, 1]);
        let data = Buffer::from(b"ab".as_slice());
        let array = |nulls| over(&offsets, data.clone(), nulls);
        let first_null = NullBuffer::from(vec![false, true]);
        let nulled = array(Some(first_null.clone()));
        assert!(same_memory(&nulled, &array(Some(first_null.clone()))));
        assert!(!same_memory(&nulled, &array(None)));
        assert!(!same_memory(&array(None), &nulled));
        let second_null = NullBuffer::from(vec![true, false]);
        assert!(!same_memory(&nulled, &array(Some(second_null))));

        let bits: BooleanBuffer = first_null.inner().clone();
        #[expect(
            unsafe_code,
            reason = "builds the null count a producer could misstate"
        )]
        // SAFETY: deliberately wrong; the array is only compared, never read.
        let miscounted = unsafe { NullBuffer::new_unchecked(bits, 2) };
        assert!(!same_memory(&nulled, &array(Some(miscounted))));
    }

    #[test]
    fn another_offset_into_the_same_buffer_is_not_the_same_memory() {
        let flags: ArrayRef = Arc::new(BooleanArray::from(vec![true, false, true]));
        assert!(!same_memory(&flags.slice(0, 2), &flags.slice(1, 2)));
    }

    #[test]
    fn dictionary_columns_bind_their_values() {
        let keys = Int8Array::from(vec![Some(1), None, Some(0), Some(2)]);
        let values = StringArray::from(vec![Some("a"), Some("b"), None]);
        let array = DictionaryArray::new(keys, Arc::new(values));
        let mut chunk = stream(vec![batch(Arc::new(array))])
            .next_chunk()
            .unwrap()
            .unwrap();
        let bound: Vec<_> = chunk
            .rows_mut()
            .iter_mut()
            .map(|row| row.values_mut()[0].clone())
            .collect();
        assert_matches!(
            bound.as_slice(),
            [BoundValue::String(b), BoundValue::Null, BoundValue::String(a), BoundValue::Null]
                if b == "b" && a == "a"
        );
    }

    #[test]
    fn dictionary_values_follow_the_rules_of_their_type() {
        let array = DictionaryArray::new(
            Int32Array::from(vec![0]),
            Arc::new(Int64Array::from(vec![20_240_101])),
        );
        let data = unbound(vec![batch(Arc::new(array))]);
        assert!(data.bind(std::iter::once(TypeId::LONGDATE)).is_err());
    }

    #[test]
    fn date64_at_midnight_is_a_date() {
        let array = Date64Array::from(vec![19_782 * MILLIS_PER_DAY]);
        assert_matches!(
            ColumnKind::Date64.value(&array, 0),
            Ok(SqlValue::Date(day)) if day.days() == 19_782
        );
    }

    #[test]
    fn a_non_arrow_argument_is_a_programming_error() {
        Python::initialize();
        Python::attach(|py| {
            let data = PyList::empty(py);
            let error = ArrowParameterStream::from_python(data.as_any())
                .err()
                .unwrap();
            assert!(error.is_instance_of::<ProgrammingError>(py), "{error}");
        });
    }

    #[test]
    fn a_non_tabular_arrow_object_is_a_programming_error() {
        Python::initialize();
        Python::attach(|py| {
            let field = Arc::new(Field::new("c", DataType::Int64, true));
            let array = PyArray::new(Arc::new(Int64Array::from(vec![1])), field);
            let data = Bound::new(py, array).unwrap();
            let error = ArrowParameterStream::from_python(data.as_any())
                .err()
                .unwrap();
            assert!(error.is_instance_of::<ProgrammingError>(py), "{error}");
        });
    }

    #[test]
    fn errors_of_the_producer_are_passed_on() {
        Python::initialize();
        Python::attach(|py| {
            let module = PyModule::from_code(
                py,
                c"
class ProducerError(ValueError):
    pass
class Producer:
    def __arrow_c_stream__(self, requested_schema=None):
        raise ProducerError('mixed types')
",
                c"producer.py",
                c"producer",
            )
            .unwrap();
            let data = module.getattr("Producer").unwrap().call0().unwrap();
            let error = ArrowParameterStream::from_python(&data).err().unwrap();
            let raised = module.getattr("ProducerError").unwrap();
            assert!(error.get_type(py).is(&raised), "{error}");
        });
    }

    #[test]
    fn integers_are_refused_for_temporal_parameters() {
        let data = || unbound(vec![batch(Arc::new(UInt64Array::from(vec![1])))]);
        for parameter in [
            TypeId::LONGDATE,
            TypeId::SECONDDATE,
            TypeId::DAYDATE,
            TypeId::SECONDTIME,
        ] {
            let error = data().bind(std::iter::once(parameter)).err().unwrap();
            assert!(error.to_string().contains("\"c\""), "{error}");
        }
        assert!(data().bind(std::iter::once(TypeId::BIGINT)).is_ok());
        assert!(data().bind(std::iter::empty::<TypeId>()).is_err());
        assert_eq!(
            Target::of(ColumnKind::Utf8.class(), TypeId::LONGDATE),
            Some(Target::AsConverted)
        );
    }

    #[test]
    fn numbers_reach_floating_parameters_only_exactly() {
        let apply = |target: Target, value: SqlValue| target.apply(value);
        assert_matches!(
            apply(Target::Double, SqlValue::Int(1 << 53)),
            Ok(BoundValue::Float(_))
        );
        assert!(apply(Target::Double, SqlValue::Int((1 << 53) + 1)).is_err());
        assert!(apply(Target::Double, unsigned(u64::MAX)).is_err());
        assert_matches!(
            apply(Target::Double, unsigned(1 << 63)),
            Ok(BoundValue::Float(_))
        );
        assert_matches!(
            apply(Target::Real, SqlValue::Int(-16_777_216)),
            Ok(BoundValue::Real(_))
        );
        assert!(apply(Target::Real, SqlValue::Int(16_777_217)).is_err());
        assert_matches!(
            apply(Target::Real, SqlValue::Float(1.5)),
            Ok(BoundValue::Real(_))
        );
        assert_matches!(
            apply(Target::Real, SqlValue::Float(f64::NAN)),
            Ok(BoundValue::Real(_))
        );
        assert!(apply(Target::Real, SqlValue::Float(0.1)).is_err());
        assert!(apply(Target::Real, SqlValue::Float(1e300)).is_err());
        assert_matches!(apply(Target::Real, SqlValue::Null), Ok(BoundValue::Null));
    }

    #[test]
    fn large_unsigned_values_are_sent_as_text() {
        assert_matches!(unsigned(7), SqlValue::Int(7));
        assert_matches!(unsigned(u64::MAX), SqlValue::String(text) if text == u64::MAX.to_string());
    }

    #[test]
    fn temporal_values_are_typed_or_rejected() {
        assert_matches!(date(-1), Ok(SqlValue::Date(day)) if day.days() == -1);
        assert!(date(i64::from(i32::MAX)).is_err());
        assert!(date(-719_163).is_err());
        assert_matches!(
            time(3_661, TimeUnit::Second),
            Ok(SqlValue::String(text)) if text == "01:01:01"
        );
        assert!(time(1, TimeUnit::Millisecond).is_err());
        assert!(time(SECONDS_PER_DAY, TimeUnit::Second).is_err());
        assert_matches!(
            timestamp(-100, TimeUnit::Nanosecond),
            Ok(SqlValue::DateTime { date, time })
                if date.days() == -1 && time.ticks() == 863_999_999_999
        );
        assert!(timestamp(1, TimeUnit::Nanosecond).is_err());
    }

    #[test]
    fn conversion_errors_name_the_column_and_not_the_value() {
        let values = TimestampNanosecondArray::from(vec![12_345]);
        let error = stream(vec![batch(Arc::new(values))])
            .next_chunk()
            .unwrap_err()
            .to_string();
        assert!(error.contains("\"c\""), "{error}");
        assert!(!error.contains("12345"), "{error}");
    }

    #[test]
    #[expect(
        unsafe_code,
        reason = "builds the malformed array a producer could send"
    )]
    fn a_malformed_array_is_refused() {
        let (offsets, values, nulls) = BinaryArray::from(vec![&[0xff_u8][..]]).into_parts();
        // SAFETY: deliberately not UTF-8; the array is only validated, never read as text.
        let invalid = unsafe { StringArray::new_unchecked(offsets, values, nulls) };
        let error = stream(vec![batch(Arc::new(invalid))])
            .next_chunk()
            .unwrap_err()
            .to_string();
        assert!(error.contains("malformed"), "{error}");
    }

    #[test]
    #[expect(
        unsafe_code,
        reason = "builds the arrays a producer could alter after validation"
    )]
    fn values_altered_after_validation_are_refused() {
        let offsets = |offsets: Vec<i32>| {
            // SAFETY: deliberately invalid; the values are only read through checked accessors.
            unsafe { OffsetBuffer::new_unchecked(offsets.into()) }
        };
        for bad in [vec![0, 9], vec![2, 1], vec![-1, 1]] {
            // SAFETY: as above.
            let array = unsafe {
                StringArray::new_unchecked(offsets(bad), Buffer::from(b"ab".as_slice()), None)
            };
            assert_matches!(
                ColumnKind::Utf8.value(&array, 0),
                Err(BindRefusal::MalformedArray)
            );
        }
        assert_matches!(
            ColumnKind::Utf8.value(non_utf8().as_ref(), 0),
            Err(BindRefusal::MalformedArray)
        );
        assert_matches!(
            ColumnKind::Utf8.value(strings(&["a"]).as_ref(), 1),
            Err(BindRefusal::MalformedArray)
        );

        let long = u128::from(20_u32) | (u128::from(7_u32) << 64);
        // SAFETY: as above; the view names a buffer that does not exist.
        let view = unsafe {
            BinaryViewArray::new_unchecked(vec![long].into(), Vec::<Buffer>::new().into(), None)
        };
        assert_matches!(
            ColumnKind::BinaryView.value(&view, 0),
            Err(BindRefusal::MalformedArray)
        );
    }

    #[test]
    fn views_are_read_inline_and_from_their_buffers() {
        let long = "x".repeat(40);
        let array = StringViewArray::from(vec!["", "twelve bytes", long.as_str()]);
        for (row, expected) in ["", "twelve bytes", long.as_str()].into_iter().enumerate() {
            assert_matches!(
                ColumnKind::Utf8View.value(&array, row),
                Ok(SqlValue::String(text)) if text == expected
            );
        }
    }

    #[test]
    fn refused_values_name_their_row_over_the_whole_input() {
        let part = |value: f64| batch(Arc::new(Float64Array::from(vec![1.5, value])));
        let mut data = unbound(vec![part(2.5), part(0.1)])
            .bind(std::iter::once(TypeId::REAL))
            .unwrap();
        let error = data.next_chunk().unwrap_err().to_string();
        assert!(error.contains("row 4: column \"c\""), "{error}");
    }

    #[test]
    fn float32_columns_reach_a_character_parameter_with_their_own_digits() {
        let mut chunk = stream(vec![batch(Arc::new(Float32Array::from(vec![0.1])))])
            .next_chunk()
            .unwrap()
            .unwrap();
        assert_matches!(
            chunk.rows_mut()[0].values_mut(),
            [BoundValue::String(text)] if text == "0.1"
        );
    }

    #[test]
    fn a_null_column_binds_nulls() {
        let mut chunk = stream(vec![batch(Arc::new(NullArray::new(2)))])
            .next_chunk()
            .unwrap()
            .unwrap();
        assert_eq!(chunk.rows().len(), 2);
        for row in chunk.rows_mut() {
            assert_matches!(row.values_mut(), [BoundValue::Null]);
        }
    }
}
