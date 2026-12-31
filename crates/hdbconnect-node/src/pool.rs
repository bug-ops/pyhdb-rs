//! A pool of sessions as JavaScript sees it.

use std::time::Duration;

use hdbconnect_session::HanaError;
use hdbconnect_session::pool::{
    AcquireError, Pool, PooledSlot, SessionSource, acquire, lend, new_pool,
};
use napi::bindgen_prelude::{Env, Object};
use napi_derive::napi;

use crate::connect::build;
use crate::connection::NativeConnection;
use crate::error::js_error;
use crate::options::{PoolInput, PoolSettings};
use crate::promise::settle;

/// Occupancy of a pool.
#[napi(object, object_from_js = false)]
#[derive(Debug)]
pub struct PoolState {
    /// Sessions the pool holds now, lent and idle.
    pub size: u32,
    /// Idle sessions ready to be lent.
    pub available: u32,
    /// The configured largest number of sessions.
    pub max_size: u32,
}

/// Sessions kept open for reuse.
#[napi]
#[derive(Debug)]
pub struct NativePool {
    pool: Pool,
    max_size: usize,
    acquire_timeout: Duration,
}

/// Creates a pool without any network I/O; bad options and trust anchors throw.
#[napi(catch_unwind)]
pub fn create_pool(env: Env, input: PoolInput) -> napi::Result<NativePool> {
    PoolSettings::try_from(input)
        .and_then(|settings| {
            let spec = build(&settings.builder)?;
            Ok(NativePool {
                pool: new_pool(spec, settings.max_size)?,
                max_size: settings.max_size.get(),
                acquire_timeout: settings.acquire_timeout,
            })
        })
        .map_err(|error| js_error(env, error))
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[napi]
impl NativePool {
    /// The occupancy at the moment of reading.
    #[napi(getter, catch_unwind)]
    pub fn status(&self) -> PoolState {
        let status = self.pool.status();
        PoolState {
            size: count(status.size),
            available: count(status.available),
            // The status of a closed pool says 0.
            max_size: count(self.max_size),
        }
    }

    /// Resolves to a borrowed session.
    #[napi(catch_unwind, ts_return_type = "Promise<NativeConnection>")]
    pub fn acquire<'env>(&self, env: &'env Env) -> napi::Result<Object<'env>> {
        let pool = self.pool.clone();
        let timeout = self.acquire_timeout;
        settle(env, async move {
            let object = acquire(&pool, timeout).await.map_err(|error| match error {
                AcquireError::TimedOut(timeout) => HanaError::operational(format!(
                    "timed out after {} ms acquiring a pooled connection",
                    timeout.as_millis()
                )),
                AcquireError::Failed(error) => error,
            })?;
            let slot = PooledSlot::default();
            lend(&slot, object);
            Ok(NativeConnection::new(SessionSource::Pooled(slot)))
        })
    }

    /// Refuses new acquisitions and drops the idle sessions.
    #[napi(catch_unwind)]
    pub fn close(&self) {
        self.pool.close();
    }
}
