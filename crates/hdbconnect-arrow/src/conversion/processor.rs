//! Batch processor for streaming conversion of HANA rows to `RecordBatch`es.
//!
//! Implements buffered batch creation with configurable batch size.

use std::sync::Arc;

use arrow_array::RecordBatch;
use arrow_schema::SchemaRef;

use crate::Result;
use crate::builders::dispatch::{BuilderEnum, BuilderKind};
use crate::builders::factory::BuilderFactory;
use crate::conversion::lob::{has_lob_locator, load_lobs};
use crate::traits::builder::HanaCompatibleBuilder;
use crate::traits::row::RowLike;
use crate::traits::streaming::BatchConfig;

/// Appends one value, handling NULL, and returns from the row if that fails.
///
/// A macro because [`BuilderEnum`] and the concrete builders share no trait. Every `match` arm
/// tests its own result: one test after the `match` made single-column conversion slower.
macro_rules! append_value {
    ($builder:expr, $value:expr, $schema:expr, $column:expr) => {{
        let appended = match $value {
            hdbconnect_async::HdbValue::NULL => {
                $builder.append_null();
                Ok(())
            }
            value => $builder.append_hana_value(value),
        };
        if let Err(error) = appended {
            return Err(column_error(error, &$schema, $column));
        }
    }};
}

/// Names the column of a failed append, out of the per-value loop.
#[cold]
#[inline(never)]
fn column_error(
    error: crate::ArrowConversionError,
    schema: &SchemaRef,
    column: usize,
) -> crate::ArrowConversionError {
    error.in_column(schema.field(column).name())
}

/// Column loop with the concrete builder type of a homogeneous schema hoisted out.
macro_rules! specialize_homogeneous_loop {
    ($self:expr, $row:expr, $variant:ident, $b:ident => $concrete:expr) => {{
        for (i, builder) in $self.builders.iter_mut().enumerate() {
            let value = $row.get(i);
            match builder {
                BuilderEnum::$variant($b) => append_value!($concrete, value, $self.schema, i),
                other => append_value!(other, value, $self.schema, i),
            }
        }
        Ok(())
    }};
}

/// Schema profile for processor optimization.
///
/// Classifies schemas as homogeneous (all columns same type) or mixed
/// to enable specialized processing paths.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum SchemaProfile {
    /// All columns share the same type.
    Homogeneous {
        /// Number of columns in the schema.
        column_count: usize,
        /// The common builder kind for all columns.
        kind: BuilderKind,
    },
    /// Columns have different types.
    Mixed,
}

impl SchemaProfile {
    /// Profile of the builders that will process the rows.
    ///
    /// Deriving it from the created builders, not from the schema, keeps the
    /// specialized loops consistent with them.
    ///
    /// # Examples
    ///
    /// ```
    /// use hdbconnect_arrow::builders::BuilderKind;
    /// use hdbconnect_arrow::conversion::SchemaProfile;
    ///
    /// let profile = SchemaProfile::from_kinds([BuilderKind::Int64, BuilderKind::Int64]);
    /// assert!(profile.is_homogeneous());
    /// ```
    #[must_use]
    pub fn from_kinds(kinds: impl IntoIterator<Item = BuilderKind>) -> Self {
        let mut kinds = kinds.into_iter();
        let Some(kind) = kinds.next() else {
            return Self::Mixed;
        };
        let mut column_count = 1;
        for other in kinds {
            if other != kind {
                return Self::Mixed;
            }
            column_count += 1;
        }
        Self::Homogeneous { column_count, kind }
    }

    /// Returns true if the schema is homogeneous.
    #[must_use]
    pub const fn is_homogeneous(&self) -> bool {
        matches!(self, Self::Homogeneous { .. })
    }
}

/// What the next row goes through: picked from the [`SchemaProfile`] once, so that a row costs
/// one dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowLoop {
    // `Int32` and `Int64` lead: the order shapes the compare tree, and these rows are the
    // cheapest to convert (#570).
    Int32,
    Int64,
    Decimal128,
    Utf8,
    Float64,
    /// Enum dispatch per column.
    Mixed,
    /// A row or a batch failed: the columns may differ in length.
    Failed,
}

impl RowLoop {
    const fn for_profile(profile: &SchemaProfile) -> Self {
        let SchemaProfile::Homogeneous { kind, .. } = profile else {
            return Self::Mixed;
        };
        match kind {
            BuilderKind::Int64 => Self::Int64,
            BuilderKind::Decimal128 => Self::Decimal128,
            BuilderKind::Utf8 => Self::Utf8,
            BuilderKind::Int32 => Self::Int32,
            BuilderKind::Float64 => Self::Float64,
            _ => Self::Mixed,
        }
    }
}

/// Processor that converts HANA rows into Arrow `RecordBatch`es.
///
/// Buffers rows until `batch_size` is reached, then emits a `RecordBatch`.
/// Uses enum-based dispatch to eliminate vtable overhead.
///
/// A row that cannot be converted, or a batch that cannot be assembled, leaves the processor
/// failed: the rows buffered so far are not emitted, and every later
/// [`process_row`](Self::process_row) or [`flush`](Self::flush) returns an error. A row with the
/// wrong number of columns is refused before anything is appended and does not fail it.
///
/// # Example
///
/// ```rust,no_run
/// use hdbconnect_arrow::conversion::HanaBatchProcessor;
/// use hdbconnect_arrow::traits::streaming::BatchConfig;
/// use hdbconnect_arrow::{ArrowTypeOptions, SchemaMapper};
///
/// # async fn convert(mut result_set: hdbconnect_async::ResultSet) -> hdbconnect_arrow::Result<()> {
/// let schema = SchemaMapper::schema_ref_from_result_set(&result_set, ArrowTypeOptions::default())?;
/// let config = BatchConfig::with_batch_size(10_000);
/// let mut processor = HanaBatchProcessor::new(schema, config)?;
///
/// while let Some(row) = result_set.next_row().await? {
///     if let Some(batch) = processor.process_row(&row)? {
///         println!("{} rows", batch.num_rows());
///     }
/// }
///
/// // Don't forget to flush remaining rows
/// if let Some(batch) = processor.flush()? {
///     println!("{} rows", batch.num_rows());
/// }
/// # Ok(())
/// # }
/// ```
pub struct HanaBatchProcessor {
    schema: SchemaRef,
    config: BatchConfig,
    builders: Vec<BuilderEnum>,
    profile: SchemaProfile,
    row_count: usize,
    columns: usize,
    row_loop: RowLoop,
}

impl std::fmt::Debug for HanaBatchProcessor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HanaBatchProcessor")
            .field("schema", &self.schema)
            .field("config", &self.config)
            .field("builders", &format!("[{} builders]", self.builders.len()))
            .field("profile", &self.profile)
            .field("row_count", &self.row_count)
            .field("columns", &self.columns)
            .field("row_loop", &self.row_loop)
            .finish()
    }
}

impl HanaBatchProcessor {
    /// Create a new batch processor.
    ///
    /// # Arguments
    ///
    /// * `schema` - Arrow schema for the batches
    /// * `config` - Batch processing configuration
    ///
    /// # Errors
    ///
    /// Returns an error if a field has an Arrow type without a builder or an
    /// invalid decimal precision or scale.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use arrow_schema::{DataType, Field, Schema};
    /// use hdbconnect_arrow::{BatchConfig, HanaBatchProcessor};
    ///
    /// # fn main() -> hdbconnect_arrow::Result<()> {
    /// let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
    /// let processor = HanaBatchProcessor::new(schema, BatchConfig::default())?;
    /// assert_eq!(processor.buffered_rows(), 0);
    /// # Ok(())
    /// # }
    /// ```
    pub fn new(schema: SchemaRef, config: BatchConfig) -> Result<Self> {
        let factory = BuilderFactory::from_config(&config);
        let builders = factory.create_builders_enum_for_schema_with_metadata(&schema)?;
        let profile = SchemaProfile::from_kinds(builders.iter().map(BuilderEnum::kind));

        let columns = builders.len();
        let row_loop = RowLoop::for_profile(&profile);

        Ok(Self {
            schema,
            config,
            builders,
            profile,
            row_count: 0,
            columns,
            row_loop,
        })
    }

    /// Create with default configuration.
    ///
    /// # Errors
    ///
    /// Same as [`new`](Self::new).
    pub fn with_defaults(schema: SchemaRef) -> Result<Self> {
        Self::new(schema, BatchConfig::default())
    }

    /// Process a single row without LOB locators.
    ///
    /// Rows with CLOB, NCLOB or BLOB values need
    /// [`process_row_async`](Self::process_row_async).
    ///
    /// Returns `Ok(Some(batch))` when a batch is ready, `Ok(None)` when more
    /// rows are needed to fill a batch.
    ///
    /// # Errors
    ///
    /// Returns error if value conversion fails, the row has the wrong number of columns or the
    /// processor failed earlier.
    pub fn process_row(&mut self, row: &hdbconnect_async::Row) -> Result<Option<RecordBatch>> {
        self.process_row_generic(row)
    }

    /// Process a single row, first loading its LOB content from the server.
    ///
    /// This is the entry point for result sets that may contain CLOB, NCLOB or
    /// BLOB columns. LOBs larger than [`BatchConfig::max_lob_bytes`] are rejected
    /// before they are downloaded. Batching behaves as in
    /// [`process_row`](Self::process_row). Must be awaited inside the Tokio
    /// runtime that drives the connection.
    ///
    /// # Errors
    ///
    /// Returns error if a LOB exceeds the size limit or cannot be read, or if value conversion
    /// fails. A LOB that cannot be loaded leaves the processor failed: the row is consumed, so it
    /// cannot be retried. A row with the wrong number of columns or an earlier failure is refused
    /// as by [`process_row`](Self::process_row).
    ///
    /// # Examples
    ///
    /// ```rust,no_run
    /// # use hdbconnect_arrow::{HanaBatchProcessor, Result};
    /// # async fn convert(
    /// #     processor: &mut HanaBatchProcessor,
    /// #     row: hdbconnect_async::Row,
    /// # ) -> Result<()> {
    /// if let Some(batch) = processor.process_row_async(row).await? {
    ///     println!("{} rows", batch.num_rows());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn process_row_async(
        &mut self,
        row: hdbconnect_async::Row,
    ) -> Result<Option<RecordBatch>> {
        if !has_lob_locator(&row) {
            return self.process_row_generic(&row);
        }
        self.accept(RowLike::len(&row))?;
        self.ensure_open()?;
        let loaded = load_lobs(row, self.schema.fields(), self.config.max_lob_bytes).await;
        let values = self.fail_on_error(loaded)?;
        self.process_row_generic(&values)
    }

    /// Process a single row using the generic `RowLike` trait.
    ///
    /// This method enables unit testing with rows built in memory instead of requiring
    /// a HANA connection.
    ///
    /// Returns `Ok(Some(batch))` when a batch is ready, `Ok(None)` when more
    /// rows are needed to fill a batch.
    ///
    /// # Errors
    ///
    /// As [`process_row`](Self::process_row).
    ///
    /// # Example
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use arrow_schema::{DataType, Field, Schema};
    /// use hdbconnect_arrow::{BatchConfig, HanaBatchProcessor};
    /// use hdbconnect_async::HdbValue;
    ///
    /// let schema = Arc::new(Schema::new(vec![
    ///     Field::new("id", DataType::Int32, false),
    ///     Field::new("name", DataType::Utf8, false),
    /// ]));
    /// let mut processor = HanaBatchProcessor::new(schema, BatchConfig::default())?;
    ///
    /// let row = vec![HdbValue::INT(42), HdbValue::STRING("test".to_string())];
    /// assert!(processor.process_row_generic(&row)?.is_none());
    /// assert_eq!(processor.buffered_rows(), 1);
    /// # Ok::<(), hdbconnect_arrow::ArrowConversionError>(())
    /// ```
    pub fn process_row_generic<R: RowLike>(&mut self, row: &R) -> Result<Option<RecordBatch>> {
        self.accept(row.len())?;

        let appended = self.append_row(row);
        self.fail_on_error(appended)?;

        self.row_count += 1;

        if self.row_count >= self.config.batch_size.get() {
            return Ok(Some(self.finish_current_batch()?));
        }

        Ok(None)
    }

    /// Refuses a row of the wrong width before anything of it is appended.
    ///
    /// A failed processor is left to [`append_row`](Self::append_row), so that an open one admits
    /// a row by one comparison.
    const fn accept(&self, columns: usize) -> Result<()> {
        if columns == self.columns {
            Ok(())
        } else {
            Err(self.refusal(columns))
        }
    }

    #[cold]
    #[inline(never)]
    const fn refusal(&self, columns: usize) -> crate::ArrowConversionError {
        if matches!(self.row_loop, RowLoop::Failed) {
            crate::ArrowConversionError::processor_failed()
        } else {
            crate::ArrowConversionError::schema_mismatch(self.columns, columns)
        }
    }

    const fn ensure_open(&self) -> Result<()> {
        if matches!(self.row_loop, RowLoop::Failed) {
            Err(crate::ArrowConversionError::processor_failed())
        } else {
            Ok(())
        }
    }

    const fn fail_on_error<T>(&mut self, result: Result<T>) -> Result<T> {
        if result.is_err() {
            self.row_loop = RowLoop::Failed;
        }
        result
    }

    /// Appends a row of the right width, unless the processor has failed.
    ///
    /// The five most common HANA types have a loop with the concrete builder type hoisted out of
    /// the enum dispatch.
    fn append_row<R: RowLike>(&mut self, row: &R) -> Result<()> {
        match self.row_loop {
            RowLoop::Int64 => {
                specialize_homogeneous_loop!(self, row, Int64, b => b)
            }
            RowLoop::Decimal128 => {
                specialize_homogeneous_loop!(self, row, Decimal128, b => b.as_mut())
            }
            RowLoop::Utf8 => {
                specialize_homogeneous_loop!(self, row, Utf8, b => b.as_mut())
            }
            RowLoop::Int32 => {
                specialize_homogeneous_loop!(self, row, Int32, b => b)
            }
            RowLoop::Float64 => {
                specialize_homogeneous_loop!(self, row, Float64, b => b)
            }
            RowLoop::Mixed => self.process_row_mixed(row),
            RowLoop::Failed => Err(crate::ArrowConversionError::processor_failed()),
        }
    }

    /// Process row for mixed schemas with enum dispatch per column.
    fn process_row_mixed<R: RowLike>(&mut self, row: &R) -> Result<()> {
        for (i, builder) in self.builders.iter_mut().enumerate() {
            append_value!(builder, row.get(i), self.schema, i);
        }
        Ok(())
    }

    /// Flush any remaining rows as a final batch.
    ///
    /// # Errors
    ///
    /// Returns error if `RecordBatch` creation fails or the processor failed earlier.
    pub fn flush(&mut self) -> Result<Option<RecordBatch>> {
        self.ensure_open()?;
        if self.row_count == 0 {
            return Ok(None);
        }

        Ok(Some(self.finish_current_batch()?))
    }

    /// Returns the schema of batches produced by this processor.
    #[must_use]
    pub fn schema(&self) -> SchemaRef {
        Arc::clone(&self.schema)
    }

    /// Returns the current row count in the buffer.
    #[must_use]
    pub const fn buffered_rows(&self) -> usize {
        self.row_count
    }

    /// Returns the schema profile for this processor.
    #[must_use]
    pub const fn profile(&self) -> &SchemaProfile {
        &self.profile
    }

    /// Finishes the current batch.
    ///
    /// The buffers move into the arrays; the variable-length builders size their next buffers
    /// from what this batch used.
    ///
    /// # Errors
    ///
    /// Returns error if `RecordBatch` creation fails.
    fn finish_current_batch(&mut self) -> Result<RecordBatch> {
        let arrays: Vec<_> = self.builders.iter_mut().map(BuilderEnum::finish).collect();

        let assembled = RecordBatch::try_new(Arc::clone(&self.schema), arrays).map_err(|error| {
            crate::ArrowConversionError::conversion_with_source(error.to_string(), error)
        });
        let batch = self.fail_on_error(assembled)?;

        self.row_count = 0;

        Ok(batch)
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use arrow_schema::{DataType, Field, Schema, TimeUnit};

    use super::*;

    fn profile_of(schema: &Schema) -> SchemaProfile {
        let builders = BuilderFactory::new(1)
            .create_builders_enum_for_schema(schema)
            .unwrap();
        SchemaProfile::from_kinds(builders.iter().map(BuilderEnum::kind))
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // SchemaProfile Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_schema_profile_homogeneous_int64() {
        let schema = Schema::new(vec![
            Field::new("col1", DataType::Int64, false),
            Field::new("col2", DataType::Int64, false),
            Field::new("col3", DataType::Int64, false),
        ]);

        let profile = profile_of(&schema);
        assert!(profile.is_homogeneous());
        match profile {
            SchemaProfile::Homogeneous { column_count, kind } => {
                assert_eq!(column_count, 3);
                assert_eq!(kind, BuilderKind::Int64);
            }
            SchemaProfile::Mixed => panic!("Expected homogeneous profile"),
        }
    }

    #[test]
    fn test_schema_profile_homogeneous_utf8() {
        let schema = Schema::new(vec![
            Field::new("col1", DataType::Utf8, true),
            Field::new("col2", DataType::Utf8, true),
        ]);

        let profile = profile_of(&schema);
        assert!(profile.is_homogeneous());
        match profile {
            SchemaProfile::Homogeneous { column_count, kind } => {
                assert_eq!(column_count, 2);
                assert_eq!(kind, BuilderKind::Utf8);
            }
            SchemaProfile::Mixed => panic!("Expected homogeneous profile"),
        }
    }

    #[test]
    fn test_schema_profile_mixed() {
        let schema = Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("name", DataType::Utf8, true),
            Field::new("active", DataType::Boolean, false),
        ]);

        let profile = profile_of(&schema);
        assert!(!profile.is_homogeneous());
        assert_matches!(profile, SchemaProfile::Mixed);
    }

    #[test]
    fn test_schema_profile_single_column() {
        let schema = Schema::new(vec![Field::new("id", DataType::Int32, false)]);

        let profile = profile_of(&schema);
        assert!(profile.is_homogeneous());
        match profile {
            SchemaProfile::Homogeneous { column_count, kind } => {
                assert_eq!(column_count, 1);
                assert_eq!(kind, BuilderKind::Int32);
            }
            SchemaProfile::Mixed => panic!("Expected homogeneous profile"),
        }
    }

    #[test]
    fn test_schema_profile_empty() {
        let fields: Vec<Field> = vec![];
        let schema = Schema::new(fields);

        let profile = profile_of(&schema);
        assert!(!profile.is_homogeneous());
        assert_matches!(profile, SchemaProfile::Mixed);
    }

    #[test]
    fn test_schema_profile_decimal_same_precision_scale() {
        let schema = Schema::new(vec![
            Field::new("price1", DataType::Decimal128(18, 2), false),
            Field::new("price2", DataType::Decimal128(18, 2), false),
        ]);

        let profile = profile_of(&schema);
        assert!(profile.is_homogeneous());
    }

    #[test]
    fn test_schema_profile_decimal_different_precision() {
        let schema = Schema::new(vec![
            Field::new("price1", DataType::Decimal128(18, 2), false),
            Field::new("price2", DataType::Decimal128(10, 4), false),
        ]);

        let profile = profile_of(&schema);
        assert!(profile.is_homogeneous());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Processor Creation Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_processor_creation() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let config = BatchConfig::with_batch_size(100);

        let processor = HanaBatchProcessor::new(schema, config).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_with_defaults() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_schema() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("name", DataType::Utf8, true),
        ]));
        let processor = HanaBatchProcessor::with_defaults(Arc::clone(&schema)).unwrap();

        let returned_schema = processor.schema();
        assert_eq!(returned_schema.fields().len(), 2);
        assert_eq!(returned_schema.field(0).name(), "id");
        assert_eq!(returned_schema.field(1).name(), "name");
    }

    #[test]
    fn test_processor_initial_buffered_rows() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_profile_homogeneous() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Int64, false),
            Field::new("col2", DataType::Int64, false),
        ]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert!(processor.profile().is_homogeneous());
    }

    #[test]
    fn test_processor_profile_mixed() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("name", DataType::Utf8, true),
        ]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert!(!processor.profile().is_homogeneous());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Processor with Different Configs
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_processor_with_small_batch_size() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let config = BatchConfig::with_batch_size(10);
        let processor = HanaBatchProcessor::new(schema, config).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_with_large_batch_size() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let config = BatchConfig::with_batch_size(100_000);
        let processor = HanaBatchProcessor::new(schema, config).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_with_custom_config() {
        let schema = Arc::new(Schema::new(vec![Field::new("data", DataType::Utf8, true)]));
        let config = BatchConfig::with_batch_size(500)
            .string_capacity(10000)
            .binary_capacity(5000);
        let processor = HanaBatchProcessor::new(schema, config).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Processor with Different Schema Types
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_processor_with_empty_schema() {
        let fields: Vec<Field> = vec![];
        let schema = Arc::new(Schema::new(fields));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_with_single_column_schema() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int64, false)]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_with_multi_column_schema() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("name", DataType::Utf8, true),
            Field::new("price", DataType::Decimal128(18, 2), false),
            Field::new("is_active", DataType::Boolean, false),
        ]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_with_all_numeric_types() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("tiny", DataType::UInt8, false),
            Field::new("small", DataType::Int16, false),
            Field::new("int", DataType::Int32, false),
            Field::new("big", DataType::Int64, false),
            Field::new("real", DataType::Float32, false),
            Field::new("double", DataType::Float64, false),
        ]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_with_string_types() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("small_str", DataType::Utf8, true),
            Field::new("large_str", DataType::LargeUtf8, true),
        ]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_with_binary_types() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("bin", DataType::Binary, true),
            Field::new("large_bin", DataType::LargeBinary, true),
            Field::new("fixed_bin", DataType::FixedSizeBinary(16), true),
        ]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();
        assert_eq!(processor.buffered_rows(), 0);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Flush Tests (without rows - tests empty flush)
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_processor_flush_empty() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let mut processor = HanaBatchProcessor::with_defaults(schema).unwrap();

        let result = processor.flush();
        assert!(result.is_ok());
        assert!(result.unwrap().is_none());
    }

    #[test]
    fn test_processor_flush_multiple_times_when_empty() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let mut processor = HanaBatchProcessor::with_defaults(schema).unwrap();

        assert!(processor.flush().unwrap().is_none());
        assert!(processor.flush().unwrap().is_none());
        assert!(processor.flush().unwrap().is_none());
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Debug Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_processor_debug() {
        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let processor = HanaBatchProcessor::with_defaults(schema).unwrap();

        let debug_str = format!("{processor:?}");
        assert!(debug_str.contains("HanaBatchProcessor"));
        assert!(debug_str.contains("row_count"));
        assert!(debug_str.contains("builders"));
        assert!(debug_str.contains("profile"));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Schema Ref Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_processor_schema_returns_same_schema() {
        let original_schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("value", DataType::Float64, true),
        ]));
        let processor = HanaBatchProcessor::with_defaults(Arc::clone(&original_schema)).unwrap();

        let schema1 = processor.schema();
        let schema2 = processor.schema();

        assert!(Arc::ptr_eq(&schema1, &schema2));
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // MockRow Tests (unit testing without HANA connection)
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_process_row_generic_with_mock_row() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("name", DataType::Utf8, true),
        ]));
        let config = BatchConfig::with_batch_size(10);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        let row = MockRowBuilder::new().int(42).string("test").build();

        let result = processor.process_row_generic(&row);
        assert!(result.is_ok());
        assert!(result.unwrap().is_none()); // Not enough rows for batch
        assert_eq!(processor.buffered_rows(), 1);
    }

    #[test]
    fn test_process_row_generic_batch_ready() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let config = BatchConfig::with_batch_size(3);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        // Add rows until batch is ready
        for i in 0..3 {
            let row = MockRowBuilder::new().int(i).build();
            let result = processor.process_row_generic(&row).unwrap();
            if i < 2 {
                assert!(result.is_none());
            } else {
                // Third row should trigger batch
                let batch = result.expect("batch should be ready");
                assert_eq!(batch.num_rows(), 3);
            }
        }
    }

    #[test]
    fn test_process_row_generic_with_nulls() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, true),
            Field::new("name", DataType::Utf8, true),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        // Row with null values
        let row = MockRowBuilder::new().null().null().build();

        let result = processor.process_row_generic(&row);
        assert!(result.is_ok());
        assert_eq!(processor.buffered_rows(), 1);
    }

    #[test]
    fn test_process_row_generic_schema_mismatch() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let mut processor = HanaBatchProcessor::with_defaults(schema).unwrap();

        // Row with wrong number of columns
        let row = MockRowBuilder::new().int(1).string("extra").build();

        let result = processor.process_row_generic(&row);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.is_schema_mismatch());
    }

    #[test]
    fn test_process_row_generic_flush() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let config = BatchConfig::with_batch_size(100);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        // Add some rows (less than batch size)
        for i in 0..5 {
            let row = MockRowBuilder::new().int(i).build();
            processor.process_row_generic(&row).unwrap();
        }

        assert_eq!(processor.buffered_rows(), 5);

        // Flush remaining rows
        let batch = processor
            .flush()
            .unwrap()
            .expect("should have remaining rows");
        assert_eq!(batch.num_rows(), 5);
        assert_eq!(processor.buffered_rows(), 0);
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Builder Reuse Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_builder_reuse_after_finish() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("name", DataType::Utf8, true),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        // Process first batch
        for i in 0..2 {
            let row = MockRowBuilder::new().int(i).string("test").build();
            let result = processor.process_row_generic(&row).unwrap();
            if i == 1 {
                assert!(result.is_some(), "First batch should be ready");
            }
        }

        // Verify processor can continue processing (builders reused)
        for i in 2..4 {
            let row = MockRowBuilder::new().int(i).string("test2").build();
            let result = processor.process_row_generic(&row).unwrap();
            if i == 3 {
                let batch = result.expect("Second batch should be ready");
                assert_eq!(batch.num_rows(), 2);
                // Verify data is from second batch, not first
                let id_array = batch
                    .column(0)
                    .as_any()
                    .downcast_ref::<arrow_array::Int32Array>()
                    .unwrap();
                assert_eq!(id_array.value(0), 2);
                assert_eq!(id_array.value(1), 3);
            }
        }
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Homogeneous Schema Processing Tests
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_processor_homogeneous_int64() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Int64, false),
            Field::new("col2", DataType::Int64, false),
            Field::new("col3", DataType::Int64, false),
        ]));
        let config = BatchConfig::with_batch_size(3);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        // Process rows
        processor
            .process_row_generic(&MockRowBuilder::new().bigint(1).bigint(2).bigint(3).build())
            .unwrap();
        processor
            .process_row_generic(&MockRowBuilder::new().bigint(4).bigint(5).bigint(6).build())
            .unwrap();
        let result = processor
            .process_row_generic(&MockRowBuilder::new().bigint(7).bigint(8).bigint(9).build())
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 3);
        assert_eq!(batch.num_columns(), 3);
    }

    #[test]
    fn test_processor_homogeneous_int32() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Int32, false),
            Field::new("col2", DataType::Int32, false),
            Field::new("col3", DataType::Int32, false),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        processor
            .process_row_generic(&MockRowBuilder::new().int(10).int(20).int(30).build())
            .unwrap();
        let result = processor
            .process_row_generic(&MockRowBuilder::new().int(40).int(50).int(60).build())
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 2);
        assert_eq!(batch.num_columns(), 3);
    }

    #[test]
    fn test_processor_homogeneous_float64() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Float64, false),
            Field::new("col2", DataType::Float64, false),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        processor
            .process_row_generic(&MockRowBuilder::new().double(1.5).double(2.5).build())
            .unwrap();
        let result = processor
            .process_row_generic(&MockRowBuilder::new().double(3.5).double(4.5).build())
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 2);
        assert_eq!(batch.num_columns(), 2);
    }

    #[test]
    #[cfg(feature = "test-utils")]
    fn test_processor_homogeneous_decimal128() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Decimal128(18, 2), false),
            Field::new("col2", DataType::Decimal128(18, 2), false),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        processor
            .process_row_generic(
                &MockRowBuilder::new()
                    .decimal_str("100.50")
                    .decimal_str("200.75")
                    .build(),
            )
            .unwrap();
        let result = processor
            .process_row_generic(
                &MockRowBuilder::new()
                    .decimal_str("300.25")
                    .decimal_str("400.99")
                    .build(),
            )
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 2);
        assert_eq!(batch.num_columns(), 2);
    }

    #[test]
    fn test_processor_homogeneous_utf8() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Utf8, true),
            Field::new("col2", DataType::Utf8, true),
            Field::new("col3", DataType::Utf8, true),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        processor
            .process_row_generic(
                &MockRowBuilder::new()
                    .string("alice")
                    .string("bob")
                    .string("charlie")
                    .build(),
            )
            .unwrap();
        let result = processor
            .process_row_generic(
                &MockRowBuilder::new()
                    .string("diana")
                    .string("eve")
                    .string("frank")
                    .build(),
            )
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 2);
        assert_eq!(batch.num_columns(), 3);
    }

    #[test]
    fn test_processor_mixed_schema() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("name", DataType::Utf8, true),
            Field::new("active", DataType::Boolean, false),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(!processor.profile().is_homogeneous());

        // Process rows
        processor
            .process_row_generic(
                &MockRowBuilder::new()
                    .bigint(1)
                    .string("Alice")
                    .boolean(true)
                    .build(),
            )
            .unwrap();
        let result = processor
            .process_row_generic(
                &MockRowBuilder::new()
                    .bigint(2)
                    .string("Bob")
                    .boolean(false)
                    .build(),
            )
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 2);
        assert_eq!(batch.num_columns(), 3);
    }

    #[test]
    fn test_processor_homogeneous_with_nulls() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Int64, true),
            Field::new("col2", DataType::Int64, true),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        processor
            .process_row_generic(&MockRowBuilder::new().bigint(1).null().build())
            .unwrap();
        let result = processor
            .process_row_generic(&MockRowBuilder::new().null().bigint(2).build())
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 2);
    }

    #[test]
    fn test_processor_homogeneous_int32_with_nulls() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Int32, true),
            Field::new("col2", DataType::Int32, true),
            Field::new("col3", DataType::Int32, true),
        ]));
        let config = BatchConfig::with_batch_size(3);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        processor
            .process_row_generic(&MockRowBuilder::new().int(1).null().int(3).build())
            .unwrap();
        processor
            .process_row_generic(&MockRowBuilder::new().null().int(5).null().build())
            .unwrap();
        let result = processor
            .process_row_generic(&MockRowBuilder::new().int(7).int(8).null().build())
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 3);
        assert_eq!(batch.num_columns(), 3);
    }

    #[test]
    fn test_processor_homogeneous_float64_with_nulls() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Float64, true),
            Field::new("col2", DataType::Float64, true),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        processor
            .process_row_generic(&MockRowBuilder::new().double(1.5).null().build())
            .unwrap();
        let result = processor
            .process_row_generic(&MockRowBuilder::new().null().double(3.5).build())
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 2);
    }

    #[test]
    #[cfg(feature = "test-utils")]
    fn test_processor_homogeneous_decimal128_with_nulls() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Decimal128(18, 2), true),
            Field::new("col2", DataType::Decimal128(18, 2), true),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        processor
            .process_row_generic(&MockRowBuilder::new().decimal_str("100.50").null().build())
            .unwrap();
        let result = processor
            .process_row_generic(&MockRowBuilder::new().null().decimal_str("400.99").build())
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 2);
    }

    #[test]
    fn test_processor_homogeneous_utf8_with_nulls() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Utf8, true),
            Field::new("col2", DataType::Utf8, true),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        processor
            .process_row_generic(&MockRowBuilder::new().string("hello").null().build())
            .unwrap();
        let result = processor
            .process_row_generic(&MockRowBuilder::new().null().string("world").build())
            .unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 2);
    }

    #[test]
    fn test_processor_homogeneous_wide_schema() {
        use crate::traits::row::MockRowBuilder;

        let mut fields = vec![];
        for i in 0..100 {
            fields.push(Field::new(format!("col{i}"), DataType::Int64, false));
        }

        let schema = Arc::new(Schema::new(fields));
        let config = BatchConfig::with_batch_size(1);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        let mut row_builder = MockRowBuilder::new();
        for i in 0..100 {
            row_builder = row_builder.bigint(i64::from(i));
        }

        let result = processor.process_row_generic(&row_builder.build()).unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 1);
        assert_eq!(batch.num_columns(), 100);
    }

    #[test]
    fn test_processor_homogeneous_unsupported_type_fallback() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Boolean, false),
            Field::new("col2", DataType::Boolean, false),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());
    }

    #[test]
    fn test_processor_multiple_batches_homogeneous() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("col1", DataType::Int64, false),
            Field::new("col2", DataType::Int64, false),
        ]));
        let config = BatchConfig::with_batch_size(2);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        // First batch
        processor
            .process_row_generic(&MockRowBuilder::new().bigint(1).bigint(2).build())
            .unwrap();
        let batch1 = processor
            .process_row_generic(&MockRowBuilder::new().bigint(3).bigint(4).build())
            .unwrap();
        assert!(batch1.is_some());

        // Second batch
        processor
            .process_row_generic(&MockRowBuilder::new().bigint(5).bigint(6).build())
            .unwrap();
        let batch2 = processor
            .process_row_generic(&MockRowBuilder::new().bigint(7).bigint(8).build())
            .unwrap();
        assert!(batch2.is_some());

        // Verify both batches
        assert_eq!(processor.buffered_rows(), 0);
    }

    #[test]
    fn test_processor_homogeneous_int32_wide() {
        use crate::traits::row::MockRowBuilder;

        let mut fields = vec![];
        for i in 0..50 {
            fields.push(Field::new(format!("col{i}"), DataType::Int32, false));
        }

        let schema = Arc::new(Schema::new(fields));
        let config = BatchConfig::with_batch_size(1);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        let mut row_builder = MockRowBuilder::new();
        for i in 0..50 {
            row_builder = row_builder.int(i);
        }

        let result = processor.process_row_generic(&row_builder.build()).unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 1);
        assert_eq!(batch.num_columns(), 50);
    }

    #[test]
    fn test_processor_homogeneous_float64_wide() {
        use crate::traits::row::MockRowBuilder;

        let mut fields = vec![];
        for i in 0..30 {
            fields.push(Field::new(format!("col{i}"), DataType::Float64, false));
        }

        let schema = Arc::new(Schema::new(fields));
        let config = BatchConfig::with_batch_size(1);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        let mut row_builder = MockRowBuilder::new();
        for i in 0..30 {
            row_builder = row_builder.double(f64::from(i) * 1.5);
        }

        let result = processor.process_row_generic(&row_builder.build()).unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 1);
        assert_eq!(batch.num_columns(), 30);
    }

    #[test]
    fn test_processor_homogeneous_utf8_wide() {
        use crate::traits::row::MockRowBuilder;

        let mut fields = vec![];
        for i in 0..20 {
            fields.push(Field::new(format!("col{i}"), DataType::Utf8, true));
        }

        let schema = Arc::new(Schema::new(fields));
        let config = BatchConfig::with_batch_size(1);
        let mut processor = HanaBatchProcessor::new(schema, config).unwrap();

        assert!(processor.profile().is_homogeneous());

        let mut row_builder = MockRowBuilder::new();
        for i in 0..20 {
            row_builder = row_builder.string(format!("value{i}"));
        }

        let result = processor.process_row_generic(&row_builder.build()).unwrap();

        let batch = result.expect("batch should be ready");
        assert_eq!(batch.num_rows(), 1);
        assert_eq!(batch.num_columns(), 20);
    }

    #[test]
    #[cfg(feature = "test-utils")]
    fn test_fixed_transported_decimals_convert_to_decimal128() {
        use arrow_array::{Array, Decimal128Array};
        use hdbconnect_async::TypeId;

        use crate::traits::row::MockRowBuilder;
        use crate::types::arrow::hana_field_to_arrow;
        use crate::types::hana::ArrowTypeOptions;

        for type_id in [TypeId::FIXED8, TypeId::FIXED12, TypeId::FIXED16] {
            let field = hana_field_to_arrow(
                "amount",
                type_id,
                true,
                Some(15),
                Some(2),
                ArrowTypeOptions::default(),
            )
            .unwrap();
            let schema = Arc::new(Schema::new(vec![field]));
            let mut processor = HanaBatchProcessor::with_defaults(schema).unwrap();
            for value in ["1.00", "2.50", "-9.99"] {
                let row = MockRowBuilder::new().decimal_str(value).build();
                processor.process_row_generic(&row).unwrap();
            }

            let batch = processor.flush().unwrap().unwrap();
            assert_eq!(batch.column(0).data_type(), &DataType::Decimal128(15, 2));
            let column = batch
                .column(0)
                .as_any()
                .downcast_ref::<Decimal128Array>()
                .unwrap();
            assert_eq!(column.values(), &[100, 250, -999]);
        }
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // Unsupported schema regression tests (#299)
    // ═══════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_unsupported_timestamp_unit_is_rejected() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("a", DataType::Timestamp(TimeUnit::Millisecond, None), true),
            Field::new("b", DataType::Timestamp(TimeUnit::Nanosecond, None), true),
        ]));
        let error = HanaBatchProcessor::new(schema, BatchConfig::default()).unwrap_err();
        assert!(error.is_unsupported_arrow_type());
    }

    #[test]
    fn test_batch_that_cannot_be_assembled_fails_the_processor() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, false)]));
        let mut processor =
            HanaBatchProcessor::new(schema, BatchConfig::with_batch_size(10)).unwrap();
        processor
            .process_row_generic(&MockRowBuilder::new().null().build())
            .unwrap();

        let error = processor.flush().unwrap_err();
        assert!(std::error::Error::source(&error).is_some(), "{error}");
        let error = processor.flush().unwrap_err();
        assert!(error.to_string().contains("processor failed"), "{error}");
    }

    #[test]
    fn test_error_of_a_homogeneous_schema_names_the_column() {
        use crate::traits::row::MockRowBuilder;

        let schema = Arc::new(Schema::new(vec![
            Field::new("a", DataType::Int64, false),
            Field::new("b", DataType::Int64, false),
        ]));
        let mut processor = HanaBatchProcessor::with_defaults(schema).unwrap();

        let error = processor
            .process_row_generic(&MockRowBuilder::new().bigint(1).string("x").build())
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "value conversion failed for column 'b': expected BIGINT, got STRING"
        );
    }

    #[test]
    fn test_failed_processor_refuses_rows_of_any_width() {
        use crate::traits::row::MockRowBuilder;

        for data_type in [DataType::Int64, DataType::Boolean] {
            let schema = Arc::new(Schema::new(vec![Field::new("a", data_type, false)]));
            let mut processor = HanaBatchProcessor::with_defaults(schema).unwrap();
            processor
                .process_row_generic(&MockRowBuilder::new().string("x").build())
                .unwrap_err();

            for row in [
                MockRowBuilder::new().null().build(),
                MockRowBuilder::new().null().null().build(),
                MockRowBuilder::new().build(),
            ] {
                let error = processor.process_row_generic(&row).unwrap_err();
                assert!(error.is_processor_failed(), "{error}");
            }
            assert_eq!(processor.buffered_rows(), 0);
            assert!(processor.flush().unwrap_err().is_processor_failed());
        }
    }

    #[test]
    fn test_invalid_decimal_schema_is_rejected() {
        let schema = Arc::new(Schema::new(vec![Field::new(
            "d",
            DataType::Decimal128(10, -2),
            true,
        )]));
        assert!(HanaBatchProcessor::with_defaults(schema).is_err());
    }
}
