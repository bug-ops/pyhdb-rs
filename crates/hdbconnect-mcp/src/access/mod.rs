//! Per-caller authorization of the server binary: who is calling, and what that caller may do.
//!
//! With `[auth]` settings the HTTP transport authenticates every request and hands a
//! [`Caller`] to the tools, which refuse calls without one.

mod caller;
#[cfg(all(feature = "auth", feature = "http"))]
mod config;
#[cfg(all(feature = "auth", feature = "http"))]
mod middleware;

pub use caller::{AccessLevel, AccessMode, Caller, SchemaScope, TenantSchema, Tool};
#[cfg(all(feature = "auth", feature = "http"))]
pub use config::JwtAccess;
#[cfg(all(feature = "auth", feature = "http"))]
pub use middleware::AccessGate;
