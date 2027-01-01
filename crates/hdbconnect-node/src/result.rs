//! Result sets as Arrow IPC streams, one batch at a time.

use std::future::Future;
use std::sync::Arc;

use arrow_array::{Array, RecordBatch};
use arrow_ipc::writer::StreamWriter;
use arrow_schema::{ArrowError, DataType, Schema};
use hdbconnect_arrow::SchemaMapper;
use hdbconnect_async::ResultSet;
use hdbconnect_session::HanaError;
use hdbconnect_session::pool::SessionRef;
use hdbconnect_session::runtime::InRuntime;
use hdbconnect_session::session::CheckedOut;
use hdbconnect_session::stream::{
    BatchReceiver, InFlight, ReaderConfig, ResultStatement, Start, StreamError,
};
use napi::bindgen_prelude::{Buffer, Env, Object};
use napi_derive::napi;
use tokio::sync::{mpsc, oneshot, watch};

use crate::connection::Core;
use crate::promise::settle;

/// Where the next chunk is sent; `None` after the last one.
type Reply = oneshot::Sender<Result<Option<Vec<u8>>, HanaError>>;

/// One result set of a statement.
#[napi]
#[derive(Debug)]
pub struct QueryResult {
    core: Arc<Core>,
    /// `None` for a statement without a result set.
    requests: Option<mpsc::UnboundedSender<Reply>>,
    closed: watch::Sender<bool>,
}

impl QueryResult {
    /// The result of a statement that has no result set.
    pub fn empty(core: &Arc<Core>) -> Self {
        Self {
            core: Arc::clone(core),
            requests: None,
            closed: watch::Sender::new(false),
        }
    }

    /// Spawns the task that encodes what `receiver` fetches.
    fn new(core: &Arc<Core>, receiver: BatchReceiver) -> Self {
        let (requests, incoming) = mpsc::unbounded_channel();
        let closed = watch::Sender::new(false);
        tokio::task::spawn(serve(
            receiver,
            incoming,
            core.closing(),
            closed.subscribe(),
        ));
        Self {
            core: Arc::clone(core),
            requests: Some(requests),
            closed,
        }
    }
}

/// The result sets of one statement; must be called inside the runtime.
///
/// With several of them none is fetched before it is read, and the prepared statement is not
/// cached: another call must not run it while a result set of this one is still read.
pub fn results(
    core: &Arc<Core>,
    session: &SessionRef,
    sets: Vec<InRuntime<ResultSet>>,
    statement: Option<CheckedOut>,
    config: &ReaderConfig,
) -> Result<Vec<QueryResult>, HanaError> {
    for set in &sets {
        let schema = SchemaMapper::schema_ref_from_result_set(set, config.types)?;
        reject_decimal256(&schema)?;
    }
    let (mut only, shared, start) = if sets.len() > 1 {
        (None, statement.map(Arc::new), Start::OnFirstRead)
    } else {
        (statement, None, Start::Immediately)
    };
    sets.into_iter()
        .map(|set| {
            let statement = shared.as_ref().map_or_else(
                || {
                    only.take()
                        .map(|statement| ResultStatement::Cached(Box::new(statement)))
                },
                |statement| Some(ResultStatement::Shared(Arc::clone(statement))),
            );
            let receiver = BatchReceiver::spawn(
                session.clone(),
                set,
                statement,
                config.clone(),
                start,
                InFlight::Finish,
                core.activity(),
            )?;
            Ok(QueryResult::new(core, receiver))
        })
        .collect()
}

/// `nodejs-polars` cannot read `Decimal256`.
fn reject_decimal256(schema: &Schema) -> Result<(), HanaError> {
    schema
        .fields()
        .iter()
        .find(|field| matches!(field.data_type(), DataType::Decimal256(..)))
        .map_or(Ok(()), |field| {
            Err(HanaError::programming(format!(
                "the statement ran, but column {} is a floating DECIMAL; \
                 set the floatingDecimalScale option",
                field.name()
            )))
        })
}

/// At least the length of the stream of `batch`, so that it is written without growing: on macOS
/// the regions that a growing `Vec` leaves behind stay resident.
fn chunk_capacity(schema: &Schema, batch: Option<&RecordBatch>) -> Result<usize, ArrowError> {
    // The message framing, and per column its description and the padding of its buffers.
    let framing: usize = schema
        .fields()
        .iter()
        .map(|field| 512 + field.name().len())
        .sum();
    batch
        .into_iter()
        .flat_map(RecordBatch::columns)
        .try_fold(1024 + framing, |total, column| {
            Ok(total + column.to_data().get_slice_memory_size()?)
        })
}

/// One complete IPC stream holding `batch`, or the schema alone.
fn encode(schema: &Schema, batch: Option<&RecordBatch>) -> Result<Vec<u8>, ArrowError> {
    let buffer = Vec::with_capacity(chunk_capacity(schema, batch)?);
    let mut writer = StreamWriter::try_new(buffer, schema)?;
    if let Some(batch) = batch {
        writer.write(batch)?;
    }
    writer.finish()?;
    writer.into_inner()
}

fn stream_error(error: StreamError) -> HanaError {
    match error {
        StreamError::Fetch(error) => error.into(),
        StreamError::Convert(error) => error.into(),
        StreamError::Interrupted(error) => error,
    }
}

/// `None` if the connection or the result was closed before `work` was done.
async fn unless_stopped<F: Future>(
    closing: &mut watch::Receiver<bool>,
    closed: &mut watch::Receiver<bool>,
    work: F,
) -> Option<F::Output> {
    tokio::select! {
        biased;
        _ = closing.wait_for(|closing| *closing) => None,
        // A dropped result counts as closed.
        _ = closed.wait_for(|closed| *closed) => None,
        output = work => Some(output),
    }
}

/// Answer the reads of one result until it is closed, dropped or has failed.
///
/// Returning drops the receiver, which stops the fetching after the fetch in flight.
async fn serve(
    mut receiver: BatchReceiver,
    mut requests: mpsc::UnboundedReceiver<Reply>,
    mut closing: watch::Receiver<bool>,
    mut closed: watch::Receiver<bool>,
) {
    let mut emitted = false;
    while let Some(Some(reply)) = unless_stopped(&mut closing, &mut closed, requests.recv()).await {
        let Some(next) = unless_stopped(&mut closing, &mut closed, receiver.next()).await else {
            break;
        };
        let encode_error = |e: ArrowError| HanaError::data(e.to_string());
        let chunk = match next {
            Some(Ok(batch)) => encode(receiver.schema(), Some(&batch))
                .map(Some)
                .map_err(encode_error),
            Some(Err(error)) => Err(stream_error(error)),
            // A result without rows still has a schema.
            None if !emitted => encode(receiver.schema(), None)
                .map(Some)
                .map_err(encode_error),
            None => Ok(None),
        };
        emitted = true;
        let failed = chunk.is_err();
        // Fails only if the reader is gone.
        let _reader_gone = reply.send(chunk);
        if failed {
            break;
        }
    }
}

/// Why a read can no longer be answered.
fn stopped_reason(closing: &watch::Receiver<bool>, closed: &watch::Receiver<bool>) -> HanaError {
    if *closing.borrow() {
        HanaError::operational("connection is closed")
    } else if *closed.borrow() {
        HanaError::programming("result is closed")
    } else {
        HanaError::operational("result stream was interrupted")
    }
}

#[napi]
impl QueryResult {
    /// The next chunk, `null` after the last one.
    #[napi(catch_unwind, ts_return_type = "Promise<Buffer | null>")]
    pub fn next<'env>(&self, env: &'env Env) -> napi::Result<Object<'env>> {
        let requests = self.requests.clone();
        let closing = self.core.closing();
        let closed = self.closed.subscribe();
        let (reply, answer) = oneshot::channel();
        settle(env, async move {
            if *closing.borrow() || *closed.borrow() {
                return Err(stopped_reason(&closing, &closed));
            }
            let Some(requests) = requests else {
                return Ok(None);
            };
            if requests.send(reply).is_err() {
                return Err(stopped_reason(&closing, &closed));
            }
            answer.await.map_or_else(
                |_| Err(stopped_reason(&closing, &closed)),
                |chunk| chunk.map(|chunk| chunk.map(Buffer::from)),
            )
        })
    }

    /// Stops reading without waiting for the server.
    #[napi(catch_unwind)]
    pub fn close(&self) {
        self.closed.send_replace(true);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow_array::{ArrayRef, Int32Array, StringArray};
    use arrow_ipc::reader::StreamReader;
    use arrow_schema::Field;

    use super::*;

    fn read(chunk: &[u8]) -> (Arc<Schema>, Vec<RecordBatch>) {
        let reader = StreamReader::try_new(chunk, None).unwrap();
        let schema = reader.schema();
        (schema, reader.map(Result::unwrap).collect())
    }

    #[test]
    fn each_chunk_is_a_complete_stream() {
        let schema = Arc::new(Schema::new(vec![Field::new("N", DataType::Int32, false)]));
        let batch = RecordBatch::try_new(
            Arc::clone(&schema),
            vec![Arc::new(Int32Array::from(vec![1, 2]))],
        )
        .unwrap();
        let (_, batches) = read(&encode(&schema, Some(&batch)).unwrap());
        assert_eq!(batches, [batch]);
        let (decoded, batches) = read(&encode(&schema, None).unwrap());
        assert_eq!(decoded, schema);
        assert_eq!(batches, [] as [RecordBatch; 0]);
    }

    #[test]
    fn a_chunk_is_written_without_growing_its_buffer() {
        for (columns, rows) in [(1, 0), (1, 1), (10, 4096), (2000, 3)] {
            let (fields, arrays): (Vec<_>, Vec<ArrayRef>) = (0..columns)
                .map(|index| {
                    let name = format!("{index:0>127}");
                    let values = (0..rows).map(|row| (row % 2 == 0).then(|| "x".repeat(row % 40)));
                    let array: ArrayRef = Arc::new(values.collect::<StringArray>());
                    (Field::new(name, DataType::Utf8, true), array)
                })
                .unzip();
            let schema = Arc::new(Schema::new(fields));
            let batch = RecordBatch::try_new(Arc::clone(&schema), arrays).unwrap();
            for batch in [Some(&batch), None] {
                let chunk = encode(&schema, batch).unwrap();
                let capacity = chunk_capacity(&schema, batch).unwrap();
                assert_eq!(chunk.capacity(), capacity, "{columns} x {rows}");
            }
        }
    }

    #[test]
    fn a_floating_decimal_without_scale_is_refused_by_column_name() {
        let field = |data_type| Schema::new(vec![Field::new("AMOUNT", data_type, true)]);
        assert!(reject_decimal256(&field(DataType::Decimal128(38, 2))).is_ok());
        let error = reject_decimal256(&field(DataType::Decimal256(76, 38))).unwrap_err();
        assert!(error.into_message().contains("AMOUNT"));
    }
}
