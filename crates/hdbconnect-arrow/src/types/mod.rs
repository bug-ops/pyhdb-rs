//! Type definitions for HANA to Arrow conversion.
//!
//! This module contains:
//!
//! - [`hana`] - Validated `DECIMAL` parameters and schema options
//! - [`arrow`] - Arrow type mappings from HANA types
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
pub use decimal_parameter::{DecimalBindError, DecimalFit, DecimalParameter};
pub use float_parameter::float_text_overflows;
pub use hana::{
    ArrowTypeOptions, DecimalPrecision, DecimalRounding, DecimalScale, FloatingDecimalType,
    TimestampUnit,
};
pub use hana_date::{HanaDate, TemporalError};
