//! Arrow C stream export that tolerates concurrent calls.
//!
//! The C stream interface does not ask a producer to tolerate them, and arrow's exporter does
//! not: two threads in `get_next` alias one mutable reader. Python code gets there by sharing
//! an imported stream between threads, and the interpreter crashes. Here the calls are
//! serialized, each batch is delivered once, and the first error is final.
//!
//! Nothing that runs under the stream lock, `Drop` included, may attach to the interpreter:
//! a consumer may call `get_next` with the GIL held and wait for the lock.

#![expect(
    unsafe_code,
    reason = "the callbacks of the Arrow C stream are foreign functions"
)]

use std::ffi::{CStr, CString, c_char, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;

use arrow_array::ffi::{FFI_ArrowArray, FFI_ArrowSchema};
use arrow_array::ffi_stream::FFI_ArrowArrayStream;
use arrow_array::{Array, RecordBatchReader, StructArray};
use arrow_schema::SchemaRef;
use parking_lot::Mutex;
use pyo3::prelude::*;
use pyo3::types::PyCapsule;

/// A reader that can be exported.
pub type BoxedReader = Box<dyn RecordBatchReader + Send>;

/// The capsule name the Arrow `PyCapsule` interface prescribes.
const CAPSULE_NAME: &CStr = c"arrow_array_stream";

/// `errno` value of every failure; consumers report it as invalid data.
const EINVAL: c_int = 22;

/// The private data of an exported stream.
struct ExportedStream {
    schema: SchemaRef,
    /// `None` once the reader is exhausted or failed.
    reader: Mutex<Option<BoxedReader>>,
    /// The first error. Never replaced, so its message stays valid until `release`.
    error: OnceLock<CString>,
}

impl ExportedStream {
    /// Records `message` unless there is an earlier error, and returns the error code.
    fn fail(&self, message: &str) -> c_int {
        let _later = self
            .error
            .set(CString::new(message.replace('\0', " ")).unwrap_or_default());
        EINVAL
    }

    /// The next batch, or a released array at the end of the stream.
    fn next_array(&self) -> Result<FFI_ArrowArray, c_int> {
        let mut reader = self.reader.lock();
        if self.error.get().is_some() {
            return Err(EINVAL);
        }
        // A panic must not unwind into the consumer, which is not Rust.
        let step = catch_unwind(AssertUnwindSafe(|| {
            let step = reader.as_mut().and_then(Iterator::next).map(|item| {
                item.map(|batch| FFI_ArrowArray::new(&StructArray::from(batch).into_data()))
            });
            if !matches!(step, Some(Ok(_))) {
                *reader = None;
            }
            step
        }));
        match step {
            Ok(Some(Ok(array))) => Ok(array),
            Ok(None) => Ok(FFI_ArrowArray::empty()),
            Ok(Some(Err(error))) => Err(self.fail(&error.to_string())),
            Err(_panic) => Err(self.fail("reading the result panicked")),
        }
    }
}

/// The stream of `reader` in the capsule of the Arrow `PyCapsule` interface.
pub fn export_capsule(py: Python<'_>, reader: BoxedReader) -> PyResult<Bound<'_, PyCapsule>> {
    PyCapsule::new_with_value(py, export(reader), CAPSULE_NAME)
}

fn export(reader: BoxedReader) -> FFI_ArrowArrayStream {
    let stream = Box::new(ExportedStream {
        schema: reader.schema(),
        reader: Mutex::new(Some(reader)),
        error: OnceLock::new(),
    });
    // SAFETY: the callbacks implement the C stream interface over `private_data`, which only
    // they read and which `release` frees once before it marks the stream released.
    unsafe {
        FFI_ArrowArrayStream::new_unchecked(
            Some(get_schema),
            Some(get_next),
            Some(get_last_error),
            Some(release),
            Box::into_raw(stream).cast(),
        )
    }
}

/// # Safety
///
/// `stream` must come from [`export`] and must not be released while the result is used.
unsafe fn exported<'a>(stream: *mut FFI_ArrowArrayStream) -> &'a ExportedStream {
    // SAFETY: per the contract above, `private_data` points to a live `ExportedStream`, to
    // which only shared references are made.
    unsafe { &*(*stream).private_data().cast::<ExportedStream>() }
}

unsafe extern "C" fn get_schema(
    stream: *mut FFI_ArrowArrayStream,
    out: *mut FFI_ArrowSchema,
) -> c_int {
    // SAFETY: the consumer passes the stream this callback belongs to, not yet released.
    let exported = unsafe { exported(stream) };
    match FFI_ArrowSchema::try_from(exported.schema.as_ref()) {
        Ok(schema) => {
            // SAFETY: `out` is valid for writes; the schema is moved there without a drop.
            unsafe { out.write_unaligned(schema) };
            0
        }
        Err(error) => exported.fail(&error.to_string()),
    }
}

unsafe extern "C" fn get_next(
    stream: *mut FFI_ArrowArrayStream,
    out: *mut FFI_ArrowArray,
) -> c_int {
    // SAFETY: the consumer passes the stream this callback belongs to, not yet released.
    match unsafe { exported(stream) }.next_array() {
        Ok(array) => {
            // SAFETY: `out` is valid for writes; the array is moved there without a drop.
            unsafe { out.write_unaligned(array) };
            0
        }
        Err(code) => code,
    }
}

unsafe extern "C" fn get_last_error(stream: *mut FFI_ArrowArrayStream) -> *const c_char {
    // SAFETY: the consumer passes the stream this callback belongs to, not yet released.
    let exported = unsafe { exported(stream) };
    exported
        .error
        .get()
        .map_or(std::ptr::null(), |message| message.as_ptr())
}

unsafe extern "C" fn release(stream: *mut FFI_ArrowArrayStream) {
    // SAFETY: the consumer releases a stream once and uses it no further, so this is the only
    // access; `private_data` comes from `Box::into_raw` in `export`. Overwriting the stream
    // without a drop marks it released.
    let private = unsafe {
        let private = (*stream).private_data().cast::<ExportedStream>();
        stream.write(FFI_ArrowArrayStream::empty());
        Box::from_raw(private)
    };
    drop(private);
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;

    use arrow_array::Int32Array;
    use arrow_array::cast::AsArray;
    use arrow_array::types::Int32Type;
    use arrow_schema::{ArrowError, DataType, Field, Schema};

    use super::*;

    /// One step of a [`Scripted`] reader.
    enum Step {
        Batch(i32),
        Error,
        Panic,
    }

    struct Scripted(VecDeque<Step>);

    fn schema() -> SchemaRef {
        Arc::new(Schema::new(vec![Field::new("N", DataType::Int32, false)]))
    }

    impl Iterator for Scripted {
        type Item = Result<arrow_array::RecordBatch, ArrowError>;

        fn next(&mut self) -> Option<Self::Item> {
            // A concurrent caller would find the script half used.
            std::thread::yield_now();
            Some(match self.0.pop_front()? {
                Step::Batch(value) => arrow_array::RecordBatch::try_new(
                    schema(),
                    vec![Arc::new(Int32Array::from(vec![value]))],
                ),
                Step::Error => Err(ArrowError::ComputeError("scripted".to_owned())),
                Step::Panic => panic!("scripted panic"),
            })
        }
    }

    impl RecordBatchReader for Scripted {
        fn schema(&self) -> SchemaRef {
            schema()
        }
    }

    /// An exported stream that several threads call, as a C consumer may.
    struct Consumer(FFI_ArrowArrayStream);

    // SAFETY: the callbacks under test tolerate concurrent calls.
    unsafe impl Sync for Consumer {}

    impl Consumer {
        fn new(steps: impl IntoIterator<Item = Step>) -> Self {
            Self(export(Box::new(Scripted(steps.into_iter().collect()))))
        }

        const fn pointer(&self) -> *mut FFI_ArrowArrayStream {
            (&raw const self.0).cast_mut()
        }

        /// The value of the next batch, `None` at the end, or the error code.
        fn next(&self) -> Result<Option<i32>, c_int> {
            let mut array = FFI_ArrowArray::empty();
            let get_next = self.0.get_next().unwrap();
            // SAFETY: the stream is live and `array` is valid for writes.
            let code = unsafe { get_next(self.pointer(), &raw mut array) };
            if code != 0 {
                return Err(code);
            }
            if array.is_released() {
                return Ok(None);
            }
            let data_type = DataType::Struct(schema().fields().clone());
            // SAFETY: the array was just exported with this data type.
            let data = unsafe { arrow_array::ffi::from_ffi_and_data_type(array, data_type) };
            let batch = StructArray::from(data.unwrap());
            Ok(Some(batch.column(0).as_primitive::<Int32Type>().value(0)))
        }

        fn last_error(&self) -> *const c_char {
            let get_last_error = self.0.get_last_error().unwrap();
            // SAFETY: the stream is live.
            unsafe { get_last_error(self.pointer()) }
        }

        fn message(&self) -> String {
            // SAFETY: called after a failed call, so the pointer is a live C string.
            unsafe { CStr::from_ptr(self.last_error()) }
                .to_string_lossy()
                .into_owned()
        }
    }

    #[test]
    fn the_first_error_is_final_and_keeps_its_message() {
        let consumer = Consumer::new([Step::Batch(1), Step::Error, Step::Batch(2)]);
        assert_eq!(consumer.next(), Ok(Some(1)));
        assert_eq!(consumer.next(), Err(EINVAL));
        let message = consumer.last_error();
        assert_eq!(consumer.message(), "Compute error: scripted");
        assert_eq!(consumer.next(), Err(EINVAL));
        assert_eq!(consumer.last_error(), message);
    }

    #[test]
    fn a_panic_of_the_reader_is_an_error_code() {
        let consumer = Consumer::new([Step::Panic, Step::Batch(1)]);
        assert_eq!(consumer.next(), Err(EINVAL));
        assert_eq!(consumer.message(), "reading the result panicked");
        assert_eq!(consumer.next(), Err(EINVAL));
    }

    #[test]
    fn concurrent_calls_deliver_each_batch_once() {
        let consumer = Consumer::new((0..2_000).map(Step::Batch));
        let mut values: Vec<i32> = std::thread::scope(|scope| {
            let threads: [_; 8] = std::array::from_fn(|_| {
                scope.spawn(|| std::iter::from_fn(|| consumer.next().unwrap()).collect::<Vec<_>>())
            });
            threads
                .into_iter()
                .flat_map(|thread| thread.join().unwrap())
                .collect()
        });
        values.sort_unstable();
        assert_eq!(values, (0..2_000).collect::<Vec<_>>());
    }

    #[test]
    fn an_exported_stream_is_read_by_arrow() {
        let stream = export(Box::new(Scripted([Step::Batch(7)].into())));
        let reader = arrow_array::ffi_stream::RecordBatchStreamReader::try_new(stream).unwrap();
        assert_eq!(reader.schema(), schema());
        assert_eq!(reader.map(Result::unwrap).count(), 1);
    }

    #[test]
    fn an_exported_stream_can_be_shared() {
        const fn assert_sync<T: Send + Sync>() {}
        assert_sync::<ExportedStream>();
    }
}
