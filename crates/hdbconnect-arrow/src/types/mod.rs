//! Type definitions for HANA to Arrow conversion.
//!
//! This module contains:
//!
//! - [`hana`] - Validated `DECIMAL` parameters and conversion options
//! - [`arrow`] - Arrow type mappings from HANA types
//! - [`conversion`] - Type conversion implementations
//! - [`decimal_parameter`] - Range checks for bound `DECIMAL` parameters
//! - [`hana_date`] - A calendar day as HANA stores it
//! - [`float_parameter`] - Range check for text bound to `REAL` and `DOUBLE`

pub mod arrow;
pub mod conversion;
pub mod decimal_parameter;
pub mod float_parameter;
pub mod hana;
pub mod hana_date;

pub use arrow::{FieldMetadataExt, hana_field_to_arrow, hana_type_to_arrow};
pub use conversion::TypeCategory;
pub use decimal_parameter::{DecimalBindError, DecimalFit, DecimalParameter};
pub use float_parameter::float_text_overflows;
pub use hana::{DecimalPrecision, DecimalRounding, DecimalScale, FloatingDecimalType};
pub use hana_date::{HanaDate, TemporalError};
