//! Shared utilities for connection management.
//!
//! This module centralizes common functionality used across sync and async
//! connection implementations to eliminate code duplication.

mod procedure;
pub mod validation;

pub use hdbconnect_session::url_parser::{ClientLocale, ParsedConnectionUrl};
pub(crate) use procedure::procedure_call;
pub use validation::{VALIDATION_QUERY, parse_timeout_secs, validate_positive_u32};
