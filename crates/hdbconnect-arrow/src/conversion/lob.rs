//! Loading of LOB content ahead of the synchronous Arrow builders.
//!
//! HANA delivers large objects as locators whose remaining data must be read
//! through the connection, which only an async step can do.

use hdbconnect_async::HdbValue;

use crate::builders::string::{check_lob_size, is_lob_locator};
use crate::traits::row::RowLike;
use crate::{ArrowConversionError, Result};

/// Whether the row needs [`load_lobs`]; rows without LOBs are converted in place.
pub(super) fn has_lob_locator(row: &impl RowLike) -> bool {
    (0..row.len()).any(|i| is_lob_locator(row.get(i)))
}

/// Replace every LOB locator with its content as `STRING` or `BINARY`.
///
/// The server-reported size is checked first, so oversized LOBs are not downloaded.
pub(super) async fn load_lobs(
    values: impl Iterator<Item = HdbValue<'static>>,
    max_lob_bytes: Option<usize>,
) -> Result<Vec<HdbValue<'static>>> {
    let read_error =
        |e: hdbconnect_async::HdbError| ArrowConversionError::lob_streaming(e.to_string());
    let mut loaded = Vec::with_capacity(values.size_hint().0);

    for value in values {
        loaded.push(match value {
            HdbValue::ASYNC_CLOB(clob) => {
                check_lob_size(clob.total_byte_length(), max_lob_bytes)?;
                HdbValue::STRING(clob.into_string().await.map_err(read_error)?)
            }
            HdbValue::ASYNC_NCLOB(nclob) => {
                check_lob_size(nclob.total_byte_length(), max_lob_bytes)?;
                HdbValue::STRING(nclob.into_string().await.map_err(read_error)?)
            }
            HdbValue::ASYNC_BLOB(blob) => {
                check_lob_size(blob.total_byte_length(), max_lob_bytes)?;
                HdbValue::BINARY(blob.into_bytes().await.map_err(read_error)?)
            }
            other => other,
        });
    }

    Ok(loaded)
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;
    use crate::HanaBatchProcessor;

    #[test]
    fn test_load_lobs_keeps_other_values() {
        let values = vec![HdbValue::INT(7), HdbValue::NULL];
        let future = pin!(load_lobs(values.into_iter(), Some(0)));

        let Poll::Ready(loaded) = future.poll(&mut Context::from_waker(Waker::noop())) else {
            panic!("no LOB to wait for");
        };
        assert_matches!(
            loaded.unwrap().as_slice(),
            [HdbValue::INT(7), HdbValue::NULL]
        );
    }

    #[test]
    fn test_row_without_lob_needs_no_loading() {
        assert!(!has_lob_locator(&vec![HdbValue::INT(7), HdbValue::NULL]));
    }

    // Callers spawn this future on multi-threaded runtimes.
    const _: fn(&mut HanaBatchProcessor, hdbconnect_async::Row) = |processor, row| {
        fn assert_send(_: impl Send) {}
        assert_send(processor.process_row_async(row));
    };
}
