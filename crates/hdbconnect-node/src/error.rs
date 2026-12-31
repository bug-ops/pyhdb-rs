//! Errors as the JavaScript side receives them.

use hdbconnect_session::{ErrorKind, HanaError};
use napi::bindgen_prelude::{Env, JsObjectValue, JsValue};

/// A JavaScript `Error` with `code` and, for a server error, `serverCode`.
///
/// The TypeScript layer turns it into its `HanaError` class.
pub fn js_error(env: Env, error: HanaError) -> napi::Error {
    build(env, error).unwrap_or_else(|failure| failure)
}

fn build(env: Env, error: HanaError) -> napi::Result<napi::Error> {
    // Arrow conversion failures are data errors, as in the Python binding.
    let code = match error.kind() {
        ErrorKind::Arrow => ErrorKind::Data,
        kind => kind,
    };
    let server_code = error.server_code();
    let mut object = env.create_error(napi::Error::from_reason(error.into_message()))?;
    object.set_named_property("code", code.to_string())?;
    if let Some(server_code) = server_code {
        object.set_named_property("serverCode", server_code)?;
    }
    Ok(napi::Error::from(object.to_unknown()))
}
