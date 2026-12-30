//! Trait definitions for HANA to Arrow conversion.
//!
//! This module contains the core trait hierarchy:
//!
//! - [`builder`] - Builder traits for Arrow array construction
//! - [`streaming`] - Batching configuration
//! - [`row`] - Row abstraction for testing without HANA connection

pub mod builder;
pub mod row;
pub(crate) mod sealed;
pub mod streaming;

pub use builder::HanaCompatibleBuilder;
pub use row::RowLike;
#[cfg(any(test, feature = "test-utils"))]
#[cfg_attr(docsrs, doc(cfg(feature = "test-utils")))]
pub use row::{MockRow, MockRowBuilder};
pub use streaming::BatchConfig;
