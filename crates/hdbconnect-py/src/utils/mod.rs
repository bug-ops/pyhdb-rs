//! Shared utilities for connection management.
//!
//! This module centralizes common functionality used across sync and async
//! connection implementations to eliminate code duplication.

mod procedure;
pub mod url_parser;
pub mod validation;

pub(crate) use procedure::procedure_call;
pub use url_parser::{ClientLocale, ParsedConnectionUrl};
pub use validation::{VALIDATION_QUERY, validate_non_negative_f64, validate_positive_u32};
