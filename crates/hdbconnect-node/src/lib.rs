//! Node.js addon behind the TypeScript layer of the `pyhdb-rs` package.
//!
//! The native module is private to that package. The TypeScript layer checks the shape of
//! the arguments and owns the public types; this crate checks values and runs the calls on the
//! shared tokio runtime, settling a promise for each.

// napi registers the exports outside of test builds only, so there they look unused.
#![cfg_attr(test, expect(dead_code, reason = "test builds register no export"))]

mod connect;
mod connection;
mod error;
mod options;
mod params;
mod pool;
mod promise;
mod result;

/// Sets up the process as the other bindings do, when the addon is loaded.
#[napi_derive::module_init]
fn init() {
    hdbconnect_session::init();
}
