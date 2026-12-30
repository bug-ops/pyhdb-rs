//! Helper utilities for MCP server

use std::fmt::{self, Write as _};
use std::future::Future;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use deadpool::managed;
use hdbconnect_async::{Connection, HdbError, HdbValue, ResultSet, Row, TypeId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::Instrument;

use crate::access::Tool;
use crate::constants::{MAX_FETCH_BYTES, MAX_RESPONSE_BYTES, MAX_VALUE_BYTES};
use crate::pool::{Pool, SessionLease};
use crate::{Error, PoolError};

/// Get a connection from the pool, which HANA shows as working for `tool`.
pub async fn get_connection(pool: &Pool, tool: Tool) -> crate::Result<SessionLease> {
    let started = Instant::now();
    let result = Box::pin(pool.get())
        .instrument(tracing::info_span!("pool_wait"))
        .await;
    record_pool(pool, started.elapsed(), result.is_err());
    let lease = result.map(SessionLease::new).map_err(pool_error)?;
    // Sent along with the next request, so it costs no round trip.
    lease.set_application_source(tool.name()).await;
    Ok(lease)
}

#[cfg(feature = "metrics")]
fn record_pool(pool: &Pool, waited: Duration, failed: bool) {
    let status = pool.status();
    crate::observability::record_pool_wait_time(waited);
    crate::observability::set_pool_stats(
        status.max_size,
        status.size,
        status.available,
        status.waiting,
    );
    if failed {
        crate::observability::record_pool_error("acquire");
    }
}

#[cfg(not(feature = "metrics"))]
const fn record_pool(_: &Pool, _: Duration, _: bool) {}

fn pool_error(error: managed::PoolError<HdbError>) -> Error {
    match error {
        managed::PoolError::Backend(e) => Error::Connect(e.into()),
        managed::PoolError::Timeout(managed::TimeoutType::Wait) => {
            Error::Pool(PoolError::Exhausted)
        }
        managed::PoolError::Timeout(_) => Error::Pool(PoolError::Timeout),
        managed::PoolError::Closed => Error::Pool(PoolError::Closed),
        managed::PoolError::NoRuntimeSpecified | managed::PoolError::PostCreateHook(_) => {
            Error::Pool(PoolError::Internal)
        }
    }
}

/// Rows asked for by the first fetch of a result set, before their size is known.
pub const FIRST_FETCH_ROWS: usize = 32;
const MAX_FETCH_ROWS: usize = 1024;

/// Most rows one fetch of a result set asks for, judged by the column widths it declares.
///
/// [`fetch_size`] only sees the rows already read, so this is what bounds a fetch whose rows
/// are far wider than those before them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FetchCeiling(usize);

impl FetchCeiling {
    /// As many rows of the given `(type, precision)` columns as fit into [`MAX_FETCH_BYTES`],
    /// but no fewer than the first fetch of a result set asks for.
    fn of(columns: impl IntoIterator<Item = (TypeId, i16)>) -> Self {
        let row_bytes = columns
            .into_iter()
            .map(|(type_id, precision)| declared_bytes(type_id, precision))
            .fold(0, usize::saturating_add);
        Self((MAX_FETCH_BYTES / row_bytes.max(1)).clamp(FIRST_FETCH_ROWS, MAX_FETCH_ROWS))
    }
}

/// Most memory one value of a column takes in a fetched row, as far as its type declares it.
///
/// The content of a LOB, which the server prefetches in part, and the items of an array are
/// not declared and so not counted.
const fn declared_bytes(type_id: TypeId, precision: i16) -> usize {
    // Negative for LOB types, which declare no length.
    let declared = if precision < 0 {
        0
    } else {
        precision.unsigned_abs() as usize
    };
    let content = match type_id {
        // At most 3 bytes of UTF-8 for each declared character.
        TypeId::CHAR
        | TypeId::VARCHAR
        | TypeId::NCHAR
        | TypeId::NVARCHAR
        | TypeId::STRING
        | TypeId::NSTRING
        | TypeId::SHORTTEXT
        | TypeId::ALPHANUM => declared * 3,
        TypeId::BINARY | TypeId::VARBINARY | TypeId::BSTRING | TypeId::POINT => declared,
        // A geometry can be far longer than any width that `precision` can declare.
        TypeId::GEOMETRY => usize::MAX,
        TypeId::TINYINT
        | TypeId::SMALLINT
        | TypeId::INT
        | TypeId::BIGINT
        | TypeId::DECIMAL
        | TypeId::REAL
        | TypeId::DOUBLE
        | TypeId::CLOB
        | TypeId::NCLOB
        | TypeId::BLOB
        | TypeId::BOOLEAN
        | TypeId::BLOCATOR
        | TypeId::TEXT
        | TypeId::BINTEXT
        | TypeId::LONGDATE
        | TypeId::SECONDDATE
        | TypeId::DAYDATE
        | TypeId::SECONDTIME
        | TypeId::FIXED8
        | TypeId::FIXED12
        | TypeId::FIXED16 => 0,
    };
    size_of::<HdbValue<'static>>().saturating_add(content)
}

/// Pull at most `max` rows; the rest of the result set is never fetched.
pub async fn take_rows(mut result_set: ResultSet, max: usize) -> Result<Vec<Row>, HdbError> {
    let mut rows = Vec::new();
    while rows.len() < max {
        let Some(row) = result_set.next_row().await? else {
            break;
        };
        rows.push(row);
    }
    Ok(rows)
}

/// Convert `HdbValue` to `serde_json::Value`, reading LOB content from the server.
///
/// Temporal values become ISO 8601 strings, character LOBs their text and binary
/// data base64. Content above [`MAX_VALUE_BYTES`] is returned as an object that
/// reports the truncation.
pub async fn hdb_value_to_json(value: HdbValue<'_>) -> Result<Value, HdbError> {
    Ok(match value {
        // Streams exist only as input parameters, the server never returns one.
        HdbValue::NULL | HdbValue::ASYNC_LOBSTREAM(_) => Value::Null,
        HdbValue::TINYINT(v) => json!(v),
        HdbValue::SMALLINT(v) => json!(v),
        HdbValue::INT(v) => json!(v),
        HdbValue::BIGINT(v) => json!(v),
        HdbValue::DECIMAL(v) => json!(v.to_string()),
        HdbValue::REAL(v) => json!(v),
        HdbValue::DOUBLE(v) => json!(v),
        HdbValue::STRING(v) => json!(v),
        HdbValue::STR(v) => json!(v),
        HdbValue::BOOLEAN(v) => json!(v),
        HdbValue::LONGDATE(v) => json!(v.to_string()),
        HdbValue::SECONDDATE(v) => json!(v.to_string()),
        HdbValue::DAYDATE(v) => json!(v.to_string()),
        HdbValue::SECONDTIME(v) => json!(v.to_string()),
        HdbValue::BINARY(v)
        | HdbValue::DBSTRING(v)
        | HdbValue::GEOMETRY(v)
        | HdbValue::POINT(v) => binary_to_json(&v, v.len() as u64),
        HdbValue::ASYNC_BLOB(mut lob) => {
            let total = lob.total_byte_length();
            let data = match LobSlice::plan(total, total) {
                Some(slice) => lob.read_slice(0, slice.length).await?,
                None => lob.into_bytes().await?,
            };
            binary_to_json(&data, total)
        }
        HdbValue::ASYNC_CLOB(mut lob) => {
            let total = lob.total_byte_length();
            let (text, partial) = match LobSlice::plan(total, total) {
                Some(slice) => (lob.read_slice(0, slice.length).await?.data, slice.partial),
                None => (lob.into_string().await?, false),
            };
            text_to_json(text, partial, total)
        }
        HdbValue::ASYNC_NCLOB(mut lob) => {
            let total = lob.total_byte_length();
            // NCLOB slices are addressed in characters, not bytes.
            let (text, partial) = match LobSlice::plan(total, lob.total_char_length()) {
                Some(slice) => (lob.read_slice(0, slice.length).await?.data, slice.partial),
                None => (lob.into_string().await?, false),
            };
            text_to_json(text, partial, total)
        }
        HdbValue::ARRAY(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                values.push(Box::pin(hdb_value_to_json(item)).await?);
            }
            Value::Array(values)
        }
    })
}

/// Prefix to read of a LOB that is too large to be returned whole.
#[derive(Debug, PartialEq, Eq)]
struct LobSlice {
    /// In the units that address the LOB: bytes, or characters for NCLOB.
    length: u32,
    partial: bool,
}

impl LobSlice {
    fn plan(total_bytes: u64, total_units: u64) -> Option<Self> {
        let cap = MAX_VALUE_BYTES as u64;
        (total_bytes > cap).then(|| Self {
            length: u32::try_from(total_units.min(cap)).unwrap_or(u32::MAX),
            partial: total_units > cap,
        })
    }
}

fn binary_to_json(data: &[u8], total_bytes: u64) -> Value {
    let kept = &data[..data.len().min(MAX_VALUE_BYTES)];
    let truncated = (kept.len() as u64) < total_bytes;
    capped_json(BASE64.encode(kept), truncated, total_bytes)
}

fn text_to_json(mut text: String, partial: bool, total_bytes: u64) -> Value {
    let end = text.floor_char_boundary(MAX_VALUE_BYTES);
    let truncated = partial || end < text.len();
    text.truncate(end);
    capped_json(text, truncated, total_bytes)
}

fn capped_json(data: String, truncated: bool, total_bytes: u64) -> Value {
    if truncated {
        json!({ "truncated": true, "total_bytes": total_bytes, "data": data })
    } else {
        Value::String(data)
    }
}

/// Serialized length of `value`, without building the string.
fn json_len(value: &Value) -> usize {
    struct Counter(usize);

    impl fmt::Write for Counter {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.0 += s.len();
            Ok(())
        }
    }

    let mut counter = Counter(0);
    // A failure would leave the size unknown, so treat it as over any budget.
    match write!(counter, "{value}") {
        Ok(()) => counter.0,
        Err(fmt::Error) => usize::MAX,
    }
}

/// Size and time limits shared by all rows of one tool call.
#[derive(Debug)]
pub struct ResponseBudget {
    remaining_bytes: usize,
    timeout: Duration,
    time_left: Duration,
}

impl ResponseBudget {
    /// A full byte budget and `timeout` of conversion time.
    pub const fn new(timeout: Duration) -> Self {
        Self {
            remaining_bytes: MAX_RESPONSE_BYTES,
            timeout,
            time_left: timeout,
        }
    }

    /// Convert a single value, `None` if it does not fit into what is left.
    pub async fn convert_value(&mut self, value: HdbValue<'_>) -> crate::Result<Option<Value>> {
        let (mut rows, _) = self
            .convert_rows(1, FetchCeiling(MAX_FETCH_ROWS), std::iter::once([value]))
            .await?;
        Ok(rows.pop().and_then(|mut row| row.pop()))
    }

    /// Read and convert at most `max_rows` rows, reporting whether any row was left out.
    ///
    /// Each fetch asks for about as many rows as the byte budget still holds, and no more
    /// than the declared column widths allow, so that a wide result is not buffered before
    /// the limit applies. The first row that exceeds the budget ends the read.
    pub async fn read_rows(
        &mut self,
        conn: &Connection,
        result_set: ResultSet,
        max_rows: usize,
    ) -> crate::Result<(Vec<Vec<Value>>, bool)> {
        let ceiling = FetchCeiling::of(
            result_set
                .metadata()
                .iter()
                .map(|field| (field.type_id(), field.precision())),
        );
        let source = Fetching {
            conn,
            result_set,
            asked: None,
        };
        self.convert_rows(max_rows, ceiling, source).await
    }

    async fn convert_rows<'a, S>(
        &mut self,
        max_rows: usize,
        ceiling: FetchCeiling,
        mut source: S,
    ) -> crate::Result<(Vec<Vec<Value>>, bool)>
    where
        S: RowSource,
        S::Row: IntoIterator<Item = HdbValue<'a>>,
    {
        let (time_left, timeout) = (self.time_left, self.timeout);
        let at_start = self.remaining_bytes;
        let started = Instant::now();
        let conversion = async {
            let mut converted = Vec::new();
            loop {
                let used = at_start - self.remaining_bytes;
                let size = fetch_size(
                    self.remaining_bytes,
                    used,
                    converted.len(),
                    max_rows,
                    ceiling,
                );
                let Some(row) = source.next_row(size).await? else {
                    return Ok((converted, false));
                };
                if converted.len() >= max_rows {
                    return Ok((converted, true));
                }
                let mut values = Vec::new();
                for value in row {
                    let value = hdb_value_to_json(value).await?;
                    let size = json_len(&value);
                    let Some(remaining) = self.remaining_bytes.checked_sub(size) else {
                        self.remaining_bytes = 0;
                        return Ok((converted, true));
                    };
                    self.remaining_bytes = remaining;
                    values.push(value);
                }
                converted.push(values);
            }
        };
        let result: Result<Result<_, HdbError>, _> =
            tokio::time::timeout(time_left, conversion).await;
        self.time_left = time_left.saturating_sub(started.elapsed());
        result
            .map_err(|_| Error::QueryTimeout(timeout))?
            .map_err(|e| {
                tracing::error!(error = ?e, "Reading rows failed");
                Error::from(e)
            })
    }
}

/// Rows handed out one at a time.
trait RowSource {
    type Row;

    /// `fetch_size` is the number of rows to ask for, should the database have to be asked.
    fn next_row(
        &mut self,
        fetch_size: u32,
    ) -> impl Future<Output = Result<Option<Self::Row>, HdbError>> + Send;
}

/// The rows of a result set, fetched as they are asked for.
struct Fetching<'a> {
    conn: &'a Connection,
    result_set: ResultSet,
    /// What the session was last told, so that it is locked only for a change.
    asked: Option<u32>,
}

impl RowSource for Fetching<'_> {
    type Row = Row;

    async fn next_row(&mut self, fetch_size: u32) -> Result<Option<Row>, HdbError> {
        if self.asked != Some(fetch_size) {
            self.conn.set_fetch_size(fetch_size).await;
            self.asked = Some(fetch_size);
        }
        self.result_set.next_row().await
    }
}

/// Rows that are already there.
impl<I: Iterator + Send> RowSource for I
where
    I::Item: Send,
{
    type Row = I::Item;

    fn next_row(
        &mut self,
        _fetch_size: u32,
    ) -> impl Future<Output = Result<Option<I::Item>, HdbError>> + Send {
        std::future::ready(Ok(self.next()))
    }
}

/// Rows to fetch next: what the budget still holds, judged by the `read` rows that took
/// `used` bytes, and no more than one past `max_rows`, which tells that the result is longer.
///
/// The average misjudges rows that are far wider than those before them, so one fetch also
/// asks for no more than the largest power of two among the rows already read, and never
/// more than `ceiling`.
fn fetch_size(
    remaining: usize,
    used: usize,
    read: usize,
    max_rows: usize,
    ceiling: FetchCeiling,
) -> u32 {
    let cap = read
        .max(FIRST_FETCH_ROWS)
        .isolate_highest_one()
        .min(ceiling.0);
    let affordable = used.checked_div(read).map_or(FIRST_FETCH_ROWS, |row_size| {
        (remaining / row_size.max(1)).clamp(1, cap)
    });
    let wanted = max_rows.saturating_add(1).saturating_sub(read);
    u32::try_from(affordable.min(wanted).max(1)).unwrap_or(u32::MAX)
}

/// Try to get a value from cache, falling back to a fetch function.
/// Cache errors are logged but never propagate - always fallback to fetch.
pub async fn cached_or_fetch<T, F, Fut>(
    cache: &dyn crate::cache::CacheProvider,
    key: &crate::cache::CacheKey,
    ttl: Duration,
    fetch: F,
) -> crate::Result<T>
where
    T: Serialize + for<'de> Deserialize<'de>,
    F: FnOnce() -> Fut,
    Fut: Future<Output = crate::Result<T>>,
{
    // 1. Try cache first
    match cache.get(key).await {
        Ok(Some(data)) => match serde_json::from_slice::<T>(&data) {
            Ok(value) => {
                tracing::debug!(
                    cache.result = "hit",
                    cache.key = %key,
                    "Returning cached value"
                );
                return Ok(value);
            }
            Err(e) => {
                tracing::warn!(
                    cache.key = %key,
                    error = %e,
                    "Cache deserialization failed, fetching from source"
                );
            }
        },
        Ok(None) => {
            tracing::debug!(
                cache.result = "miss",
                cache.key = %key,
                "Cache miss, fetching from source"
            );
        }
        Err(e) => {
            tracing::warn!(
                cache.key = %key,
                error = %e,
                "Cache get failed, fetching from source"
            );
        }
    }

    // 2. Fetch from source
    let value = fetch().await?;

    // 3. Store in cache (fire-and-forget, errors logged but not propagated)
    match serde_json::to_vec(&value) {
        Ok(data) => {
            if let Err(e) = cache.set(key, &data, Some(ttl)).await {
                tracing::warn!(
                    cache.key = %key,
                    error = %e,
                    "Failed to cache value"
                );
            }
        }
        Err(e) => {
            tracing::warn!(
                cache.key = %key,
                error = %e,
                "Failed to serialize value for caching"
            );
        }
    }

    Ok(value)
}

#[cfg(test)]
#[expect(clippy::approx_constant, reason = "3.14 is arbitrary test data")]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    #[tokio::test]
    async fn a_value_over_the_remaining_budget_is_left_out() {
        let mut budget = ResponseBudget::new(Duration::from_secs(5));
        let small = budget.convert_value(HdbValue::INT(1)).await.unwrap();
        assert_eq!(small, Some(Value::from(1)));
        let large = HdbValue::STRING("a".repeat(MAX_RESPONSE_BYTES));
        assert_eq!(budget.convert_value(large).await.unwrap(), None);
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_null() {
        let result = hdb_value_to_json(HdbValue::NULL).await.unwrap();
        assert!(result.is_null());
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_tinyint() {
        let result = hdb_value_to_json(HdbValue::TINYINT(42)).await.unwrap();
        assert_eq!(result.as_u64(), Some(42));
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_smallint() {
        let result = hdb_value_to_json(HdbValue::SMALLINT(1234)).await.unwrap();
        assert_eq!(result.as_i64(), Some(1234));
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_int() {
        let result = hdb_value_to_json(HdbValue::INT(123_456)).await.unwrap();
        assert_eq!(result.as_i64(), Some(123_456));
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_bigint() {
        let result = hdb_value_to_json(HdbValue::BIGINT(9_876_543_210))
            .await
            .unwrap();
        assert_eq!(result.as_i64(), Some(9_876_543_210));
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_real() {
        let result = hdb_value_to_json(HdbValue::REAL(3.14)).await.unwrap();
        assert!(result.is_number());
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_double() {
        let result = hdb_value_to_json(HdbValue::DOUBLE(2.71828)).await.unwrap();
        assert_eq!(result.as_f64(), Some(2.71828));
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_string() {
        let result = hdb_value_to_json(HdbValue::STRING("hello world".to_string()))
            .await
            .unwrap();
        assert_eq!(result.as_str(), Some("hello world"));
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_boolean_true() {
        let result = hdb_value_to_json(HdbValue::BOOLEAN(true)).await.unwrap();
        assert_eq!(result.as_bool(), Some(true));
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_boolean_false() {
        let result = hdb_value_to_json(HdbValue::BOOLEAN(false)).await.unwrap();
        assert_eq!(result.as_bool(), Some(false));
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_binary_is_base64() {
        let result = hdb_value_to_json(HdbValue::BINARY(vec![1, 2, 255]))
            .await
            .unwrap();
        assert_eq!(result, json!("AQL/"));
    }

    #[tokio::test]
    async fn test_hdb_value_to_json_oversized_binary_reports_truncation() {
        let size = MAX_VALUE_BYTES + 1;
        let result = hdb_value_to_json(HdbValue::BINARY(vec![0; size]))
            .await
            .unwrap();
        assert_eq!(result["truncated"], json!(true));
        assert_eq!(result["total_bytes"], json!(size));
    }

    /// The ceiling of a result set whose columns declare no width.
    const WIDEST: FetchCeiling = FetchCeiling(MAX_FETCH_ROWS);

    async fn convert<const N: usize>(
        budget: &mut ResponseBudget,
        rows: [Vec<HdbValue<'static>>; N],
        max_rows: usize,
    ) -> (Vec<Vec<Value>>, bool) {
        budget
            .convert_rows(max_rows, WIDEST, rows.into_iter())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn test_response_budget_omits_rows_that_do_not_fit() {
        let row = || vec![HdbValue::BINARY(vec![0; MAX_VALUE_BYTES])];
        let mut budget = ResponseBudget::new(Duration::from_secs(5));

        let ten = std::array::from_fn::<_, 10, _>(|_| row());
        let (rows, truncated) = convert(&mut budget, ten, usize::MAX).await;
        assert!(truncated);
        assert_eq!(
            rows.len(),
            MAX_RESPONSE_BYTES / (MAX_VALUE_BYTES * 4 / 3 + 6)
        );

        let (rows, truncated) = convert(&mut budget, [row()], usize::MAX).await;
        assert!(truncated && rows.is_empty());
    }

    #[tokio::test]
    async fn test_rows_are_truncated_only_when_some_are_dropped() {
        for (max_rows, expected) in [(1, true), (2, false)] {
            let mut budget = ResponseBudget::new(Duration::from_secs(5));
            let rows = [vec![HdbValue::INT(1)], vec![HdbValue::INT(2)]];
            let (rows, truncated) = convert(&mut budget, rows, max_rows).await;
            assert_eq!(truncated, expected);
            assert_eq!(rows.len(), max_rows);
            assert_eq!(rows[0], vec![json!(1)]);
        }
    }

    #[test]
    fn fetch_size_follows_the_budget_and_the_row_limit() {
        let size =
            |remaining, used, read, max_rows| fetch_size(remaining, used, read, max_rows, WIDEST);
        assert_eq!(size(MAX_RESPONSE_BYTES, 0, 0, usize::MAX), 32);
        assert_eq!(size(MAX_RESPONSE_BYTES, 0, 0, 5), 6);
        assert_eq!(size(1000, 3200, 32, usize::MAX), 10);
        assert_eq!(size(50, 3200, 32, usize::MAX), 1);
        assert_eq!(size(MAX_RESPONSE_BYTES, 32, 32, 40), 9);
        assert_eq!(size(MAX_RESPONSE_BYTES, 32, 32, 32), 1);
        // The cap is the largest power of two among the rows read.
        for (read, expected) in [
            (1, 32),
            (32, 32),
            (63, 32),
            (64, 64),
            (1000, 512),
            (5000, 1024),
        ] {
            assert_eq!(
                size(MAX_RESPONSE_BYTES, read, read, usize::MAX),
                expected,
                "{read}"
            );
        }
        let ceiling = FetchCeiling(100);
        assert_eq!(
            fetch_size(MAX_RESPONSE_BYTES, 5000, 5000, usize::MAX, ceiling),
            100
        );
    }

    #[test]
    fn declared_widths_set_the_fetch_ceiling() {
        let narrow = [(TypeId::INT, 10), (TypeId::NVARCHAR, 20)];
        assert_eq!(FetchCeiling::of(narrow), WIDEST);
        let lobs = [(TypeId::NCLOB, -1), (TypeId::BLOB, -1)];
        assert_eq!(FetchCeiling::of(lobs), WIDEST);
        assert_eq!(FetchCeiling::of([]), WIDEST);

        let of_columns = |count, column| FetchCeiling::of(std::iter::repeat_n(column, count));
        let FetchCeiling(text) = of_columns(5, (TypeId::NVARCHAR, 5000));
        assert!((400..=MAX_FETCH_BYTES / 75_000).contains(&text), "{text}");
        let FetchCeiling(binary) = of_columns(10, (TypeId::VARBINARY, 5000));
        assert!(
            (600..=MAX_FETCH_BYTES / 50_000).contains(&binary),
            "{binary}"
        );
        // Fixed-width values declare no content, so only their own size counts.
        let FetchCeiling(fixed) = of_columns(2000, (TypeId::BIGINT, 19));
        assert!(
            (FIRST_FETCH_ROWS + 1..MAX_FETCH_ROWS).contains(&fixed),
            "{fixed}"
        );

        let smallest = FetchCeiling(FIRST_FETCH_ROWS);
        assert_eq!(of_columns(100, (TypeId::NVARCHAR, 5000)), smallest);
        let geometry = [(TypeId::GEOMETRY, 0), (TypeId::INT, 10)];
        assert_eq!(FetchCeiling::of(geometry), smallest);
        assert_eq!(FetchCeiling::of([(TypeId::POINT, 0)]), WIDEST);
    }

    /// A result set that hands out rows of the given widths and records the bytes of
    /// every fetch.
    struct Buffered<'a> {
        widths: std::vec::IntoIter<usize>,
        buffer: VecDeque<usize>,
        fetched: &'a mut Vec<usize>,
    }

    impl RowSource for Buffered<'_> {
        type Row = [HdbValue<'static>; 1];

        fn next_row(
            &mut self,
            fetch_size: u32,
        ) -> impl Future<Output = Result<Option<Self::Row>, HdbError>> + Send {
            if self.buffer.is_empty() {
                self.buffer
                    .extend(self.widths.by_ref().take(fetch_size as usize));
                if !self.buffer.is_empty() {
                    self.fetched.push(self.buffer.iter().sum());
                }
            }
            let row = self.buffer.pop_front();
            std::future::ready(Ok(row.map(|width| [HdbValue::STRING("x".repeat(width))])))
        }
    }

    /// Bytes per fetch of reading rows of `widths` under the default row limit.
    async fn fetched_bytes(widths: Vec<usize>, ceiling: FetchCeiling) -> Vec<usize> {
        let mut fetched = Vec::new();
        let source = Buffered {
            widths: widths.into_iter(),
            buffer: VecDeque::new(),
            fetched: &mut fetched,
        };
        let mut budget = ResponseBudget::new(Duration::from_mins(1));
        budget.convert_rows(10_000, ceiling, source).await.unwrap();
        fetched
    }

    #[tokio::test]
    async fn a_wide_first_row_keeps_the_fetches_small() {
        let widths = std::iter::once(1_000_000)
            .chain(std::iter::repeat_n(50, 10_000))
            .collect();
        let fetched = fetched_bytes(widths, WIDEST).await;
        assert!(fetched.len() <= 15, "{fetched:?}");
        assert!(
            fetched.iter().all(|&bytes| bytes < 1_100_000),
            "{fetched:?}"
        );
    }

    #[tokio::test]
    async fn wide_rows_after_the_first_batch_are_not_fetched_at_once() {
        let widths = std::iter::repeat_n(1, 32)
            .chain(std::iter::repeat_n(200_000, 1_000))
            .collect();
        let fetched = fetched_bytes(widths, WIDEST).await;
        assert_eq!(fetched.len(), 3, "{fetched:?}");
        assert!(
            fetched.iter().all(|&bytes| bytes <= 32 * 200_000),
            "{fetched:?}"
        );
    }

    #[tokio::test]
    async fn declared_widths_bound_a_fetch_after_many_narrow_rows() {
        let widths = std::iter::repeat_n(1, 2_000)
            .chain(std::iter::repeat_n(75_000, 2_000))
            .collect();
        // The widest rows fill five NVARCHAR(5000) columns with 3-byte characters.
        let ceiling = FetchCeiling::of([(TypeId::NVARCHAR, 5000); 5]);
        let fetched = fetched_bytes(widths, ceiling).await;
        assert!(
            fetched.iter().all(|&bytes| bytes <= MAX_FETCH_BYTES),
            "{fetched:?}"
        );
    }

    #[test]
    fn test_oversized_lob_slice_is_marked_partial() {
        let cap = MAX_VALUE_BYTES as u64;
        assert_eq!(LobSlice::plan(cap, cap), None);

        // CLOB and BLOB: units are bytes
        let slice = LobSlice::plan(cap + 1, cap + 1).unwrap();
        let text = "a".repeat(slice.length as usize);
        let result = text_to_json(text, slice.partial, cap + 1);
        assert_eq!(result["truncated"], json!(true));
        assert_eq!(result["total_bytes"], json!(cap + 1));

        // NCLOB with fewer characters than the cap is read whole
        assert!(!LobSlice::plan(cap + 1, cap / 2).unwrap().partial);
    }

    #[tokio::test]
    async fn test_time_between_conversions_is_not_charged() {
        let timeout = Duration::from_millis(200);
        let mut budget = ResponseBudget::new(timeout);
        tokio::time::sleep(timeout).await;
        convert(&mut budget, [vec![HdbValue::INT(1)]], 1).await;
        assert!(budget.time_left > timeout / 2);
    }

    #[test]
    fn test_json_len_matches_serialization() {
        let value = json!({ "a": ["é\n\"", 1.5, null] });
        assert_eq!(json_len(&value), value.to_string().len());
    }

    #[test]
    fn test_text_truncation_keeps_char_boundary() {
        let text = "é".repeat(MAX_VALUE_BYTES);
        let result = text_to_json(format!("a{text}"), false, 0);
        assert_eq!(result["data"].as_str().unwrap().len(), MAX_VALUE_BYTES - 1);
    }
}

#[cfg(test)]
mod cache_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use async_trait::async_trait;
    use parking_lot::RwLock;

    use super::*;
    use crate::cache::{CacheEntry, CacheError, CacheKey, CacheProvider, CacheResult, CacheScope};

    fn users_key() -> CacheKey {
        let entry = CacheEntry::TableSchema {
            schema: Some("test".to_owned()),
            table: "users".to_owned(),
        };
        CacheKey::new(CacheScope::Shared, entry)
    }

    #[derive(Default)]
    struct MockCache {
        get_calls: AtomicU64,
        set_calls: AtomicU64,
        stored: RwLock<std::collections::HashMap<CacheKey, Vec<u8>>>,
        fail_get: AtomicU64,
        fail_set: AtomicU64,
    }

    #[async_trait]
    impl CacheProvider for MockCache {
        async fn get(&self, key: &CacheKey) -> CacheResult<Option<Vec<u8>>> {
            self.get_calls.fetch_add(1, Ordering::Relaxed);
            if self.fail_get.load(Ordering::Relaxed) > 0 {
                self.fail_get.fetch_sub(1, Ordering::Relaxed);
                return Err(CacheError::Connection("mock failure".into()));
            }
            Ok(self.stored.read().get(key).cloned())
        }

        async fn set(
            &self,
            key: &CacheKey,
            value: &[u8],
            _ttl: Option<Duration>,
        ) -> CacheResult<()> {
            self.set_calls.fetch_add(1, Ordering::Relaxed);
            if self.fail_set.load(Ordering::Relaxed) > 0 {
                self.fail_set.fetch_sub(1, Ordering::Relaxed);
                return Err(CacheError::Connection("mock failure".into()));
            }
            self.stored.write().insert(key.clone(), value.to_vec());
            Ok(())
        }
    }

    #[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
    struct TestData {
        value: String,
    }

    #[tokio::test]
    async fn test_cached_or_fetch_cache_miss() {
        let cache = Arc::new(MockCache::default());
        let key = users_key();
        let fetch_count = Arc::new(AtomicU64::new(0));
        let fetch_count_clone = Arc::clone(&fetch_count);

        let result: TestData =
            cached_or_fetch(cache.as_ref(), &key, Duration::from_mins(1), || {
                let fetch_count = Arc::clone(&fetch_count_clone);
                async move {
                    fetch_count.fetch_add(1, Ordering::Relaxed);
                    Ok(TestData {
                        value: "from_fetch".to_string(),
                    })
                }
            })
            .await
            .unwrap();

        assert_eq!(result.value, "from_fetch");
        assert_eq!(fetch_count.load(Ordering::Relaxed), 1);
        assert_eq!(cache.get_calls.load(Ordering::Relaxed), 1);
        assert_eq!(cache.set_calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn test_cached_or_fetch_cache_hit() {
        let cache = Arc::new(MockCache::default());
        let key = users_key();
        let fetch_count = Arc::new(AtomicU64::new(0));

        // Pre-populate cache
        let cached_data = TestData {
            value: "cached".to_string(),
        };
        cache
            .set(&key, &serde_json::to_vec(&cached_data).unwrap(), None)
            .await
            .unwrap();
        cache.set_calls.store(0, Ordering::Relaxed);

        let fetch_count_clone = Arc::clone(&fetch_count);
        let result: TestData =
            cached_or_fetch(cache.as_ref(), &key, Duration::from_mins(1), || {
                let fetch_count = Arc::clone(&fetch_count_clone);
                async move {
                    fetch_count.fetch_add(1, Ordering::Relaxed);
                    Ok(TestData {
                        value: "from_fetch".to_string(),
                    })
                }
            })
            .await
            .unwrap();

        assert_eq!(result.value, "cached");
        assert_eq!(fetch_count.load(Ordering::Relaxed), 0);
        assert_eq!(cache.get_calls.load(Ordering::Relaxed), 1);
        assert_eq!(cache.set_calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn test_cached_or_fetch_cache_error_fallback() {
        let cache = Arc::new(MockCache::default());
        cache.fail_get.store(1, Ordering::Relaxed);
        let key = users_key();
        let fetch_count = Arc::new(AtomicU64::new(0));
        let fetch_count_clone = Arc::clone(&fetch_count);

        let result: TestData =
            cached_or_fetch(cache.as_ref(), &key, Duration::from_mins(1), || {
                let fetch_count = Arc::clone(&fetch_count_clone);
                async move {
                    fetch_count.fetch_add(1, Ordering::Relaxed);
                    Ok(TestData {
                        value: "from_fetch".to_string(),
                    })
                }
            })
            .await
            .unwrap();

        assert_eq!(result.value, "from_fetch");
        assert_eq!(fetch_count.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn test_cached_or_fetch_deserialization_error() {
        let cache = Arc::new(MockCache::default());
        let key = users_key();

        // Pre-populate cache with invalid data
        cache.set(&key, b"invalid json", None).await.unwrap();
        cache.set_calls.store(0, Ordering::Relaxed);

        let fetch_count = Arc::new(AtomicU64::new(0));
        let fetch_count_clone = Arc::clone(&fetch_count);

        let result: TestData =
            cached_or_fetch(cache.as_ref(), &key, Duration::from_mins(1), || {
                let fetch_count = Arc::clone(&fetch_count_clone);
                async move {
                    fetch_count.fetch_add(1, Ordering::Relaxed);
                    Ok(TestData {
                        value: "from_fetch".to_string(),
                    })
                }
            })
            .await
            .unwrap();

        assert_eq!(result.value, "from_fetch");
        assert_eq!(fetch_count.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn test_cached_or_fetch_set_error_still_returns_value() {
        let cache = Arc::new(MockCache::default());
        cache.fail_set.store(1, Ordering::Relaxed);
        let key = users_key();

        let result: TestData = cached_or_fetch(
            cache.as_ref(),
            &key,
            Duration::from_mins(1),
            || async move {
                Ok(TestData {
                    value: "from_fetch".to_string(),
                })
            },
        )
        .await
        .unwrap();

        assert_eq!(result.value, "from_fetch");
        assert_eq!(cache.set_calls.load(Ordering::Relaxed), 1);
        // Cache should be empty because set failed
        assert!(cache.stored.read().is_empty());
    }
}
