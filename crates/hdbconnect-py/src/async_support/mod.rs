//! Async support module for SAP HANA Python driver.
//!
//! Provides async/await support using tokio runtime and pyo3-async-runtimes.
//! Feature-gated behind `async` feature.
//!
//! # Example
//!
//! ```python
//! import asyncio
//! from pyhdb_rs.aio import AsyncConnectionBuilder, ConnectionPoolBuilder
//!
//! async def main():
//!     url = "hdbsql://user:pass@host:30015"
//!     async with await AsyncConnectionBuilder.from_url(url).build() as conn:
//!         reader = await conn.execute_arrow("SELECT * FROM sales")
//!         df = pl.DataFrame(reader)
//!
//!     pool = ConnectionPoolBuilder().url(url).max_size(10).build()
//!     async with pool.acquire() as conn:
//!         await conn.cursor().execute("SELECT * FROM products")
//!
//! asyncio.run(main())
//! ```
//!
//! # Statement Cache
//!
//! Both `AsyncConnection` and `PooledConnection` include prepared statement
//! caching. Configure via `ConnectionConfig(max_cached_statements=N)`.

mod bridge;
pub mod connection;
pub mod cursor;
pub mod pool;
mod session_source;

pub(crate) use bridge::{future_into_py, register_exit_hook};
pub use connection::AsyncPyConnection;
pub use cursor::AsyncPyCursor;
pub use pool::{
    AcquireGuard, HanaConnectionManager, PoolConfig, PooledConnection, PyConnectionPool,
    PyConnectionPoolBuilder,
};
pub(crate) use session_source::{Revocation, SessionRef};
