//! Connection module for SAP HANA database connections.
//!
//! Provides:
//! - `PyConnection`: `PyO3` class for DB-API 2.0 compliant connections
//! - `PyCacheStats`: Python-exposed cache statistics
//! - `PyConnectionBuilder`: Python-facing builder with runtime validation
//! - `PyAsyncConnectionBuilder`: Python-facing async builder (async feature)

pub mod py_builder;
pub mod wrapper;

#[cfg(feature = "async")]
pub use py_builder::PyAsyncConnectionBuilder;
pub use py_builder::PyConnectionBuilder;
pub use wrapper::{PyCacheStats, PyConnection};
