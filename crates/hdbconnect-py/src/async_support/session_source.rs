//! Where an async connection or cursor gets its session from, and the operations that
//! `AsyncConnection` and `PooledConnection` share.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use parking_lot::Mutex;
use pyo3::prelude::*;
use tokio::sync::watch;

use super::future_into_py;
use super::pool::PooledObject;
use crate::config::PyArrowConfig;
use crate::connection::PyCacheStats;
use crate::connection_statistics::PyConnectionStatistics;
use crate::error::PyHdbError;
use crate::reader::PyRecordBatchReader;
use crate::session::{self, Session};
use crate::types::params::ParameterRow;
use crate::utils::{VALIDATION_QUERY, parse_timeout_secs, validate_positive_u32};

/// One borrow of a pool object.
pub struct Lease {
    object: PooledObject,
    released: watch::Sender<bool>,
}

impl Lease {
    pub(crate) fn new(object: PooledObject) -> Arc<Self> {
        Arc::new(Self {
            object,
            released: watch::Sender::new(false),
        })
    }
}

/// A borrowed pool object; `None` once it was returned.
pub type PooledSlot = Arc<Mutex<Option<Arc<Lease>>>>;

/// End the borrow: readers stop, and the object returns once nothing uses it.
pub fn release(slot: &PooledSlot) {
    let lease = slot.lock().take();
    if let Some(lease) = lease {
        lease.released.send_replace(true);
    }
}

/// Tells a reader that its connection may no longer be used.
pub struct Revocation {
    pub(crate) signal: watch::Receiver<bool>,
    pub(crate) reason: &'static str,
}

/// The owner of the session an operation runs on.
#[derive(Clone)]
pub enum SessionSource {
    Direct(Arc<Session>),
    Pooled(PooledSlot),
}

/// A session in use. A pooled one is not handed out again while this exists.
pub struct SessionRef {
    pub(crate) session: Arc<Session>,
    lease: Option<Arc<Lease>>,
}

impl SessionRef {
    /// Keep a pooled session whose client info changed from being lent again.
    fn mark_client_info_changed(&self) {
        if let Some(lease) = &self.lease {
            lease.object.mark_client_info_changed();
        }
    }

    pub(crate) fn revocation(&self) -> Revocation {
        self.lease.as_ref().map_or_else(
            || Revocation {
                signal: self.session.closed_signal(),
                reason: "connection is closed",
            },
            |lease| Revocation {
                signal: lease.released.subscribe(),
                reason: "connection returned to pool",
            },
        )
    }
}

impl SessionSource {
    pub(crate) fn get(&self) -> Result<SessionRef, PyHdbError> {
        match self {
            Self::Direct(session) => Ok(SessionRef {
                session: Arc::clone(session),
                lease: None,
            }),
            Self::Pooled(slot) => {
                let lease = slot
                    .lock()
                    .clone()
                    .ok_or_else(|| PyHdbError::operational("connection returned to pool"))?;
                Ok(SessionRef {
                    session: Arc::clone(lease.object.session()),
                    lease: Some(lease),
                })
            }
        }
    }

    /// Run an operation on the session; its round trips take turns with those of others.
    pub(crate) fn run<'py, T, F, Fut>(
        &self,
        py: Python<'py>,
        operation: F,
    ) -> PyResult<Bound<'py, PyAny>>
    where
        F: FnOnce(SessionRef) -> Fut + Send + 'static,
        Fut: Future<Output = PyResult<T>> + Send + 'static,
        T: for<'a> IntoPyObject<'a> + Send + 'static,
    {
        let source = self.clone();
        future_into_py(py, async move { operation(source.get()?).await })
    }

    pub(crate) fn commit<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            lease
                .session
                .exchange(connection.commit())
                .await?
                .map_err(PyHdbError::from)?;
            Ok(())
        })
    }

    pub(crate) fn rollback<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            lease
                .session
                .exchange(connection.rollback())
                .await?
                .map_err(PyHdbError::from)?;
            Ok(())
        })
    }

    pub(crate) fn fetch_size<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            Ok(connection.fetch_size().await)
        })
    }

    pub(crate) fn set_fetch_size<'py>(
        &self,
        py: Python<'py>,
        value: u32,
    ) -> PyResult<Bound<'py, PyAny>> {
        validate_positive_u32(value, "fetch_size")?;
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            connection.set_fetch_size(value).await;
            Ok(())
        })
    }

    pub(crate) fn lob_read_length<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            Ok(connection.lob_read_length().await)
        })
    }

    pub(crate) fn set_lob_read_length<'py>(
        &self,
        py: Python<'py>,
        value: u32,
    ) -> PyResult<Bound<'py, PyAny>> {
        validate_positive_u32(value, "lob_read_length")?;
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            connection.set_lob_read_length(value).await;
            Ok(())
        })
    }

    pub(crate) fn lob_write_length<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            Ok(connection.lob_write_length().await)
        })
    }

    pub(crate) fn set_lob_write_length<'py>(
        &self,
        py: Python<'py>,
        value: u32,
    ) -> PyResult<Bound<'py, PyAny>> {
        validate_positive_u32(value, "lob_write_length")?;
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            connection.set_lob_write_length(value).await;
            Ok(())
        })
    }

    pub(crate) fn read_timeout<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            let timeout = connection.read_timeout().await.map_err(PyHdbError::from)?;
            Ok(timeout.map(|d| d.as_secs_f64()))
        })
    }

    pub(crate) fn set_read_timeout<'py>(
        &self,
        py: Python<'py>,
        value: Option<f64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let timeout = parse_timeout_secs(value, "read_timeout")?;
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            connection
                .set_read_timeout(timeout)
                .await
                .map_err(PyHdbError::from)?;
            Ok(())
        })
    }

    pub(crate) fn set_application<'py>(
        &self,
        py: Python<'py>,
        name: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            lease.mark_client_info_changed();
            connection.set_application(&name).await;
            Ok(())
        })
    }

    pub(crate) fn set_application_user<'py>(
        &self,
        py: Python<'py>,
        user: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            lease.mark_client_info_changed();
            connection.set_application_user(&user).await;
            Ok(())
        })
    }

    pub(crate) fn set_application_version<'py>(
        &self,
        py: Python<'py>,
        version: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            lease.mark_client_info_changed();
            connection.set_application_version(&version).await;
            Ok(())
        })
    }

    pub(crate) fn set_application_source<'py>(
        &self,
        py: Python<'py>,
        source: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            lease.mark_client_info_changed();
            connection.set_application_source(&source).await;
            Ok(())
        })
    }

    pub(crate) fn client_info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            let info: HashMap<String, String> =
                connection.client_info().await.into_iter().collect();
            Ok(info)
        })
    }

    pub(crate) fn connection_id<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            Ok(connection.id().await)
        })
    }

    pub(crate) fn server_memory_usage<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            Ok(session::server_memory_usage(&connection).await)
        })
    }

    pub(crate) fn server_processing_time<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            Ok(session::server_processing_time(&connection).await)
        })
    }

    pub(crate) fn statistics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            Ok(PyConnectionStatistics::from(connection.statistics().await))
        })
    }

    pub(crate) fn reset_statistics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, move |lease| async move {
            let connection = lease.session.connection()?;
            connection.reset_statistics().await;
            Ok(())
        })
    }

    /// Resolves to `False` instead of failing when there is no usable connection.
    pub(crate) fn is_valid<'py>(
        &self,
        py: Python<'py>,
        check_connection: bool,
    ) -> PyResult<Bound<'py, PyAny>> {
        let source = self.clone();
        future_into_py(py, async move {
            let Ok(lease) = source.get() else {
                return Ok(false);
            };
            let Ok(connection) = lease.session.connection() else {
                return Ok(false);
            };
            if !check_connection {
                return Ok(true);
            }
            let query = connection.query(VALIDATION_QUERY);
            Ok(matches!(lease.session.exchange(query).await, Ok(Ok(_))))
        })
    }

    pub(crate) fn cache_stats<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, |lease| async move {
            Ok(PyCacheStats::from(lease.session.cache_stats()))
        })
    }

    pub(crate) fn clear_cache<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.run(py, |lease| async move {
            lease.session.clear_cache();
            Ok(())
        })
    }

    pub(crate) fn execute_arrow<'py>(
        &self,
        py: Python<'py>,
        sql: String,
        config: Option<&PyArrowConfig>,
        parameters: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let row = parameters.map(ParameterRow::from_python).transpose()?;
        let config = PyArrowConfig::reader_config(config);
        self.run(py, |lease| async move {
            let executed = lease.session.execute(&sql, row).await?;
            Ok(PyRecordBatchReader::from_execution(
                lease, executed, config,
            )?)
        })
    }
}
