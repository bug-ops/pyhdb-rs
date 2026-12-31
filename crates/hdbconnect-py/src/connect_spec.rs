//! Python settings applied to the shared connection recipe.

use hdbconnect_session::connect_spec::{BuildError, ConnectSpec, ConnectSpecBuilder};

use crate::config::PyConnectionConfig;
use crate::error::PyHdbError;

/// Use the driver settings and the cache size of `config`.
pub fn apply_config(spec: &mut ConnectSpecBuilder, config: &PyConnectionConfig) {
    spec.config = config.to_hdbconnect_config();
    spec.statement_cache_size = config.statement_cache_size();
}

/// [`ConnectSpecBuilder::build`], naming the Python method that sets a missing setting.
pub fn build_spec(spec: &ConnectSpecBuilder) -> Result<ConnectSpec, PyHdbError> {
    spec.build().map_err(|error| match error {
        BuildError::MissingHost => {
            PyHdbError::interface("host not set - call .host() before .build()")
        }
        BuildError::MissingCredentials => {
            PyHdbError::interface("credentials not set - call .credentials() before .build()")
        }
        BuildError::Invalid(error) => error.into(),
    })
}
