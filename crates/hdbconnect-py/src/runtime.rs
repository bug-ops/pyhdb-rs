//! The sync bridge of the Python API.

use std::future::Future;

use hdbconnect_session::runtime::block_on;
use pyo3::Python;

use crate::error::PyHdbError;

/// Run a future of the sync API with the GIL released.
///
/// Every sync network call goes through this, so that other Python threads keep running
/// while one waits for the server.
pub fn blocking<F>(py: Python<'_>, f: F) -> Result<F::Output, PyHdbError>
where
    F: Future + Send,
    F::Output: Send,
{
    Ok(py.detach(|| block_on(f))?)
}
