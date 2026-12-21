//! Pure numeric and temporal kernels shared by the Arrow builders.
//!
//! The kernels hold the arithmetic of the HANA to Arrow conversion with no I/O, no
//! HANA values and no builders, so each one is a total function that the formal model
//! in `formal/` mirrors and the differential tests compare against.

pub mod decimal;
pub mod decimal_parameter;
pub mod temporal;
