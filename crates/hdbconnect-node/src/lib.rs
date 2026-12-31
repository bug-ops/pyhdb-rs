//! Node.js addon behind the TypeScript layer of the `pyhdb-rs` package.
//!
//! The native module is private to that package. It exports nothing yet.

/// Sets up the process as the other bindings do, when the addon is loaded.
#[napi_derive::module_init]
fn init() {
    hdbconnect_session::init();
}
