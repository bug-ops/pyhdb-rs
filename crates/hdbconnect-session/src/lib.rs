//! Connection core of the `pyhdb-rs` language bindings.
//!
//! Everything about talking to SAP HANA that does not depend on a host language lives here:
//! opening connections, the statement cache, parameter binding, Arrow ingest and export, the
//! pool and the classification of errors. A binding converts its own values, calls in and
//! maps [`HanaError`] to its own exceptions.
//!
//! A binding calls [`init`] when it is loaded.

pub mod arrow_params;
pub mod connect_spec;
pub mod error;
pub mod params;
pub mod pool;
pub mod prepared_cache;
pub mod procedure;
pub mod refusal;
pub mod runtime;
pub mod session;
pub mod statement;
pub mod stream;
mod target;
pub mod temporal;
pub mod tls;
pub mod url_parser;

use std::sync::Once;

pub use error::{ErrorKind, HanaError};
use rustls::crypto::aws_lc_rs;

/// Lightweight validation query for connection health checks.
///
/// SAP HANA's `DUMMY` table is equivalent to Oracle's `DUAL` - a special
/// single-row, single-column table designed for this purpose.
pub const VALIDATION_QUERY: &str = "SELECT 1 FROM DUMMY";

/// Prepare the process for using this crate; later calls do nothing.
///
/// Installs the `aws-lc-rs` TLS provider and keeps the panics of the driver that are turned
/// into errors off stderr.
///
/// # Examples
///
/// ```
/// hdbconnect_session::init();
/// ```
pub fn init() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        // rustls 0.23 requires an explicit CryptoProvider; hdbconnect_impl uses
        // default-features=false so no provider is auto-registered. `Err` means that one
        // is set already.
        let _ = aws_lc_rs::default_provider().install_default();
        runtime::silence_contained_panics();
    });
}
