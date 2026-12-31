//! Types module for Python-HANA type conversion.

pub(crate) mod arrow_params;
pub mod conversion;
pub(crate) mod params;

pub use conversion::hana_value_to_python;
use pyo3::prelude::*;

/// Conversion of a Python object into a type of the shared crate, which the orphan rule
/// keeps from having such a method of its own.
pub(crate) trait FromPython: Sized {
    /// What a refused object is reported as.
    type Error;

    /// Convert `obj`; nothing has been sent to the server if this fails.
    fn from_python(obj: &Bound<'_, PyAny>) -> Result<Self, Self::Error>;
}
