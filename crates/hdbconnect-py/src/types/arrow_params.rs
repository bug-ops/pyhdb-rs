//! Conversion of Arrow data into parameter batches, for `executemany_arrow`.
//!
//! The input stream is read lazily and cut into chunks, each sent as one batch execution,
//! so memory is bounded by the chunk and not by the data.

use std::iter::Fuse;

use arrow_array::cast::AsArray;
use arrow_array::temporal_conversions::timestamp_s_to_datetime;
use arrow_array::types::{
    Date32Type, Date64Type, Decimal128Type, Decimal256Type, Float32Type, Float64Type, Int8Type,
    Int16Type, Int32Type, Int64Type, Time32MillisecondType, Time32SecondType,
    Time64MicrosecondType, Time64NanosecondType, TimestampMicrosecondType,
    TimestampMillisecondType, TimestampNanosecondType, TimestampSecondType, UInt8Type, UInt16Type,
    UInt32Type, UInt64Type,
};
use arrow_array::{Array, RecordBatch, RecordBatchReader};
use arrow_schema::{DataType, TimeUnit};
use hdbconnect_async::TypeId;
use pyo3::prelude::*;
use pyo3::types::PyCapsule;
use pyo3_arrow::input::AnyRecordBatch;
use pyo3_arrow::{PyRecordBatch, PyRecordBatchReader};

use super::params::{ParameterBatch, ParameterRow, SqlValue};
use super::target::{Target, ValueClass};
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
            Self::Float32 | Self::Float64 => ValueClass::Float,
            _ => ValueClass::Other,
        }
    }

    /// The value at `row`; errors describe the problem without quoting the value.
    fn value(self, array: &dyn Array, row: usize) -> Result<SqlValue, &'static str> {
        macro_rules! primitive {
            ($arrow:ty) => {
                array.as_primitive::<$arrow>().value(row)
            };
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
            Self::Utf8 => SqlValue::String(array.as_string::<i32>().value(row).to_owned()),
            Self::LargeUtf8 => SqlValue::String(array.as_string::<i64>().value(row).to_owned()),
            Self::Utf8View => SqlValue::String(array.as_string_view().value(row).to_owned()),
            Self::Binary => SqlValue::Bytes(array.as_binary::<i32>().value(row).to_vec()),
            Self::LargeBinary => SqlValue::Bytes(array.as_binary::<i64>().value(row).to_vec()),
            Self::BinaryView => SqlValue::Bytes(array.as_binary_view().value(row).to_vec()),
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
                    return Err("DATE value is not at midnight");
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
    fn value(self, array: &dyn Array, row: usize) -> Result<SqlValue, &'static str> {
        const BAD_KEY: &str = "dictionary key is not a valid index";
        let Self::Dictionary(kind) = self else {
            return self.kind().value(array, row);
        };
        let dictionary = array.as_any_dictionary();
        let keys = dictionary.keys();
        match ColumnKind::of(keys.data_type())
            .ok_or(BAD_KEY)?
            .value(keys, row)?
        {
            SqlValue::Null => Ok(SqlValue::Null),
            SqlValue::Int(key) => kind.value(
                dictionary.values().as_ref(),
                usize::try_from(key).map_err(|_| BAD_KEY)?,
            ),
            _ => Err(BAD_KEY),
        }
    }
}

/// Values above `BIGINT` are sent as text, which a `DECIMAL` column accepts.
fn unsigned(value: u64) -> SqlValue {
    i64::try_from(value).map_or_else(|_| SqlValue::String(value.to_string()), SqlValue::Int)
}

/// `YYYY-MM-DD` and `HH:MM:SS` of a point `seconds` after the epoch.
fn calendar(seconds: i64) -> Result<(String, String), &'static str> {
    const OUT_OF_RANGE: &str = "date is outside the years 0000 to 9999";
    let datetime = timestamp_s_to_datetime(seconds).ok_or(OUT_OF_RANGE)?;
    let date = datetime.date().to_string();
    // Years beyond four digits are written with a sign.
    if date.len() != "YYYY-MM-DD".len() {
        return Err(OUT_OF_RANGE);
    }
    Ok((date, datetime.time().to_string()))
}

fn date(days: i64) -> Result<SqlValue, &'static str> {
    let (date, _) = calendar(days.saturating_mul(SECONDS_PER_DAY))?;
    Ok(SqlValue::String(date))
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

fn time(value: i64, unit: TimeUnit) -> Result<SqlValue, &'static str> {
    let (seconds, nanos) = split(value, unit);
    if nanos != 0 {
        return Err("TIME has second precision");
    }
    if !(0..SECONDS_PER_DAY).contains(&seconds) {
        return Err("TIME value is outside one day");
    }
    let (_, time) = calendar(seconds)?;
    Ok(SqlValue::String(time))
}

// ASSUMPTION: HANA timestamps carry no zone, so zoned values are stored as UTC.
fn timestamp(value: i64, unit: TimeUnit) -> Result<SqlValue, &'static str> {
    let (seconds, nanos) = split(value, unit);
    if nanos % NANOS_PER_TICK != 0 {
        return Err("timestamp is finer than 100 nanoseconds");
    }
    let (date, time) = calendar(seconds)?;
    let mut text = format!("{date}T{time}");
    if nanos != 0 {
        text = format!("{text}.{:07}", nanos / NANOS_PER_TICK);
    }
    Ok(SqlValue::String(text))
}

/// Memory a converted value holds: the value itself and what it allocates.
const fn held_size(value: &SqlValue) -> usize {
    let allocated = match value {
        SqlValue::Null
        | SqlValue::Bool(_)
        | SqlValue::Int(_)
        | SqlValue::Float(_)
        | SqlValue::Real(_) => 0,
        SqlValue::String(text) => text.len(),
        SqlValue::Bytes(bytes) => bytes.len(),
    };
    size_of::<SqlValue>() + allocated
}

/// The columns of the data matched against the parameters of the prepared statement.
pub struct ColumnTargets(Vec<(String, Target)>);

impl ColumnTargets {
    /// Convert the values whose parameter type needs another representation.
    pub(crate) fn apply(&self, batch: &mut ParameterBatch) -> Result<(), PyHdbError> {
        for row in batch.rows_mut() {
            for ((name, target), value) in self.0.iter().zip(row.values_mut()) {
                target
                    .apply(value)
                    .map_err(|problem| PyHdbError::data(format!("column {name:?}: {problem}")))?;
            }
        }
        Ok(())
    }
}

/// A converted row and its payload size.
type SizedRow = (ParameterRow, usize);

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
    columns: Vec<(String, ColumnLayout)>,
    /// The input batch being read and its next row.
    current: Option<(RecordBatch, usize)>,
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
                    .map(|layout| (field.name().clone(), layout))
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
            carried: None,
        })
    }

    pub(crate) const fn column_count(&self) -> usize {
        self.columns.len()
    }

    /// Match the columns against the parameter types, one per column.
    pub(crate) fn targets(
        &self,
        parameters: impl Iterator<Item = TypeId>,
    ) -> Result<ColumnTargets, PyHdbError> {
        self.columns
            .iter()
            .zip(parameters)
            .map(|((name, layout), parameter)| {
                Target::of(layout.kind().class(), parameter)
                    .map(|target| (name.clone(), target))
                    .ok_or_else(|| {
                        PyHdbError::programming(format!(
                            "column {name:?}: integers cannot be bound to a {parameter:?} \
                             parameter; use an Arrow date, time or timestamp type"
                        ))
                    })
            })
            .collect::<Result<_, _>>()
            .map(ColumnTargets)
    }

    /// The next rows to execute together, `None` at the end of the data.
    pub(crate) fn next_chunk(&mut self) -> Result<Option<ParameterBatch>, PyHdbError> {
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
        Ok((!rows.is_empty()).then(|| ParameterBatch::from(rows)))
    }

    fn next_row(&mut self) -> Result<Option<SizedRow>, PyHdbError> {
        loop {
            if let Some((batch, next)) = &mut self.current
                && *next < batch.num_rows()
            {
                let row = *next;
                *next += 1;
                return convert_row(&self.columns, batch, row).map(Some);
            }
            let Some(batch) = self.reader.next() else {
                return Ok(None);
            };
            let batch = batch
                .map_err(|e| PyHdbError::data(format!("reading the Arrow data failed: {e}")))?;
            validate(&self.columns, &batch)?;
            self.current = Some((batch, 0));
        }
    }
}

/// Check offsets, lengths and UTF-8 of an imported batch: the producer is not trusted, and
/// the accessors used on the values assume valid arrays.
fn validate(columns: &[(String, ColumnLayout)], batch: &RecordBatch) -> Result<(), PyHdbError> {
    for ((name, _), array) in columns.iter().zip(batch.columns()) {
        // The Arrow error is left out, as it can describe the data.
        array.to_data().validate_full().map_err(|_| {
            PyHdbError::data(format!("column {name:?}: the Arrow array is malformed"))
        })?;
    }
    Ok(())
}

fn convert_row(
    columns: &[(String, ColumnLayout)],
    batch: &RecordBatch,
    row: usize,
) -> Result<SizedRow, PyHdbError> {
    let mut size = size_of::<ParameterRow>();
    let values = columns
        .iter()
        .zip(batch.columns())
        .map(|((name, layout), array)| {
            let value = layout
                .value(array.as_ref(), row)
                .map_err(|problem| PyHdbError::data(format!("column {name:?}: {problem}")))?;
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

    use arrow_array::{
        ArrayRef, BinaryArray, BooleanArray, Date64Array, DictionaryArray, Float32Array,
        Float64Array, Int8Array, Int32Array, Int64Array, NullArray, RecordBatchIterator,
        StringArray, TimestampNanosecondArray, UInt64Array,
    };
    use arrow_schema::Field;
    use pyo3::types::PyList;
    use pyo3_arrow::PyArray;

    use super::*;
    use crate::error::ProgrammingError;

    fn stream(batches: Vec<RecordBatch>) -> ArrowParameterStream {
        let schema = batches[0].schema();
        let reader = RecordBatchIterator::new(batches.into_iter().map(Ok), schema);
        ArrowParameterStream::new(Box::new(reader)).unwrap()
    }

    fn batch(array: ArrayRef) -> RecordBatch {
        RecordBatch::try_from_iter([("c", array)]).unwrap()
    }

    fn chunk_sizes(mut stream: ArrowParameterStream) -> Vec<usize> {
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
        let overhead = size_of::<ParameterRow>() + size_of::<SqlValue>();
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
        let row = size_of::<ParameterRow>() + columns * size_of::<SqlValue>();
        assert_eq!(chunk_sizes(stream(vec![wide]))[0], INGEST_CHUNK_BYTES / row);
    }

    #[test]
    fn float_columns_reach_a_real_parameter_only_exactly() {
        let bind = |array: ArrayRef| {
            let mut data = stream(vec![batch(array)]);
            let targets = data.targets(std::iter::once(TypeId::REAL)).unwrap();
            let mut chunk = data.next_chunk().unwrap().unwrap();
            targets
                .apply(&mut chunk)
                .map(|()| chunk.rows_mut()[0].values_mut()[0].clone())
        };
        let columns: [ArrayRef; 2] = [
            Arc::new(Float32Array::from(vec![1.5])),
            Arc::new(Float64Array::from(vec![1.5])),
        ];
        for exact in columns {
            assert_matches!(bind(exact), Ok(SqlValue::Real(_)));
        }
        assert!(bind(Arc::new(Float64Array::from(vec![0.1]))).is_err());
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
            [SqlValue::String(b), SqlValue::Null, SqlValue::String(a), SqlValue::Null]
                if b == "b" && a == "a"
        );
    }

    #[test]
    fn dictionary_values_follow_the_rules_of_their_type() {
        let array = DictionaryArray::new(
            Int32Array::from(vec![0]),
            Arc::new(Int64Array::from(vec![20_240_101])),
        );
        let data = stream(vec![batch(Arc::new(array))]);
        assert!(data.targets(std::iter::once(TypeId::LONGDATE)).is_err());
    }

    #[test]
    fn date64_at_midnight_is_a_date() {
        let array = Date64Array::from(vec![19_782 * MILLIS_PER_DAY]);
        assert_matches!(
            ColumnKind::Date64.value(&array, 0),
            Ok(SqlValue::String(text)) if text == "2024-02-29"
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
        let data = stream(vec![batch(Arc::new(UInt64Array::from(vec![1])))]);
        for parameter in [
            TypeId::LONGDATE,
            TypeId::SECONDDATE,
            TypeId::DAYDATE,
            TypeId::SECONDTIME,
        ] {
            let error = data.targets(std::iter::once(parameter)).err().unwrap();
            assert!(error.to_string().contains("\"c\""), "{error}");
        }
        assert!(data.targets(std::iter::once(TypeId::BIGINT)).is_ok());
        assert_eq!(
            Target::of(ColumnKind::Utf8.class(), TypeId::LONGDATE),
            Some(Target::AsConverted)
        );
    }

    #[test]
    fn numbers_reach_floating_parameters_only_exactly() {
        let apply = |target: Target, mut value| target.apply(&mut value).map(|()| value);
        assert_matches!(
            apply(Target::Double, SqlValue::Int(1 << 53)),
            Ok(SqlValue::Float(_))
        );
        assert!(apply(Target::Double, SqlValue::Int((1 << 53) + 1)).is_err());
        assert!(apply(Target::Double, unsigned(u64::MAX)).is_err());
        assert_matches!(
            apply(Target::Double, unsigned(1 << 63)),
            Ok(SqlValue::Float(_))
        );
        assert_matches!(
            apply(Target::Real, SqlValue::Int(-16_777_216)),
            Ok(SqlValue::Real(_))
        );
        assert!(apply(Target::Real, SqlValue::Int(16_777_217)).is_err());
        assert_matches!(
            apply(Target::Real, SqlValue::Float(1.5)),
            Ok(SqlValue::Real(_))
        );
        assert_matches!(
            apply(Target::Real, SqlValue::Float(f64::NAN)),
            Ok(SqlValue::Real(_))
        );
        assert!(apply(Target::Real, SqlValue::Float(0.1)).is_err());
        assert!(apply(Target::Real, SqlValue::Float(1e300)).is_err());
        assert_matches!(apply(Target::Real, SqlValue::Null), Ok(SqlValue::Null));
    }

    #[test]
    fn large_unsigned_values_are_sent_as_text() {
        assert_matches!(unsigned(7), SqlValue::Int(7));
        assert_matches!(unsigned(u64::MAX), SqlValue::String(text) if text == u64::MAX.to_string());
    }

    #[test]
    fn temporal_values_are_formatted_or_rejected() {
        assert_matches!(date(-1), Ok(SqlValue::String(text)) if text == "1969-12-31");
        assert!(date(i64::from(i32::MAX)).is_err());
        assert_matches!(
            time(3_661, TimeUnit::Second),
            Ok(SqlValue::String(text)) if text == "01:01:01"
        );
        assert!(time(1, TimeUnit::Millisecond).is_err());
        assert!(time(SECONDS_PER_DAY, TimeUnit::Second).is_err());
        assert_matches!(
            timestamp(-100, TimeUnit::Nanosecond),
            Ok(SqlValue::String(text)) if text == "1969-12-31T23:59:59.9999999"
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
    fn a_null_column_binds_nulls() {
        let mut chunk = stream(vec![batch(Arc::new(NullArray::new(2)))])
            .next_chunk()
            .unwrap()
            .unwrap();
        assert_eq!(chunk.rows().len(), 2);
        for row in chunk.rows_mut() {
            assert_matches!(row.values_mut(), [SqlValue::Null]);
        }
    }
}
