//! Opening a session of its own.

use std::sync::Arc;

use hdbconnect_session::HanaError;
use hdbconnect_session::connect_spec::{BuildError, ConnectSpec, ConnectSpecBuilder};
use hdbconnect_session::pool::SessionSource;
use napi::bindgen_prelude::{Env, Object};
use napi_derive::napi;

use crate::connection::NativeConnection;
use crate::error::js_error;
use crate::options::{ConnectInput, ConnectSettings};
use crate::promise::settle;

/// The validated settings, with their trust anchors loaded; reads files, so it blocks.
pub fn build(builder: &ConnectSpecBuilder) -> Result<ConnectSpec, HanaError> {
    builder.build().map_err(|error| match error {
        BuildError::Invalid(error) => error,
        missing @ (BuildError::MissingHost | BuildError::MissingCredentials) => {
            HanaError::interface(missing.to_string())
        }
    })
}

/// Resolves to an open session.
#[napi(catch_unwind, ts_return_type = "Promise<NativeConnection>")]
pub fn connect(env: &Env, input: ConnectInput) -> napi::Result<Object<'_>> {
    let ConnectSettings { builder, timeout } =
        ConnectSettings::try_from(input).map_err(|error| js_error(*env, error))?;
    settle(env, async move {
        let attempt = async {
            let spec = tokio::task::spawn_blocking(move || build(&builder))
                .await
                .map_err(|e| HanaError::internal(e.to_string()))??;
            spec.connect().await
        };
        let session = tokio::time::timeout(timeout, attempt).await.map_err(|_| {
            HanaError::operational(format!(
                "timed out after {} ms while connecting",
                timeout.as_millis()
            ))
        })??;
        Ok(NativeConnection::new(SessionSource::Direct(Arc::clone(
            &session,
        ))))
    })
}
