//! Python exception mapping.
//!
//! Errors and their classes come from [`hdbconnect_session`]; this module turns each class
//! into the DB-API 2.0 exception of the same name, Arrow errors into `DataError`.

use hdbconnect_async::HdbError;
use hdbconnect_session::{ErrorKind, HanaError};
use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::{PyErr, create_exception};
use thiserror::Error;

// DB-API 2.0 exception hierarchy
create_exception!(pyhdb_rs, Error, PyException, "Base HANA error.");
create_exception!(pyhdb_rs, Warning, PyException, "Database warning.");
create_exception!(pyhdb_rs, InterfaceError, Error, "Interface error.");
create_exception!(pyhdb_rs, DatabaseError, Error, "Database error.");
create_exception!(pyhdb_rs, DataError, DatabaseError, "Data error.");
create_exception!(
    pyhdb_rs,
    OperationalError,
    DatabaseError,
    "Operational error."
);
create_exception!(pyhdb_rs, IntegrityError, DatabaseError, "Integrity error.");
create_exception!(pyhdb_rs, InternalError, DatabaseError, "Internal error.");
create_exception!(
    pyhdb_rs,
    ProgrammingError,
    DatabaseError,
    "Programming error."
);
create_exception!(
    pyhdb_rs,
    NotSupportedError,
    DatabaseError,
    "Not supported error."
);

/// A [`HanaError`] on its way to Python.
///
/// # Examples
///
/// ```
/// use hdbconnect::PyHdbError;
/// use hdbconnect_session::HanaError;
///
/// let error = PyHdbError::from(HanaError::programming("no active result set"));
/// assert_eq!(error.to_string(), "ProgrammingError: no active result set");
/// ```
#[derive(Debug, Error)]
#[error(transparent)]
pub struct PyHdbError(#[from] HanaError);

impl PyHdbError {
    /// Create an interface error.
    #[must_use]
    pub fn interface(msg: impl Into<String>) -> Self {
        Self(HanaError::interface(msg))
    }

    /// Create an operational error.
    #[must_use]
    pub fn operational(msg: impl Into<String>) -> Self {
        Self(HanaError::operational(msg))
    }

    /// Create a programming error.
    #[must_use]
    pub fn programming(msg: impl Into<String>) -> Self {
        Self(HanaError::programming(msg))
    }

    /// Create a data error.
    #[must_use]
    pub fn data(msg: impl Into<String>) -> Self {
        Self(HanaError::data(msg))
    }

    /// Create a not supported error.
    #[must_use]
    pub fn not_supported(msg: impl Into<String>) -> Self {
        Self(HanaError::not_supported(msg))
    }
}

impl From<HdbError> for PyHdbError {
    fn from(err: HdbError) -> Self {
        Self(err.into())
    }
}

impl From<PyHdbError> for PyErr {
    fn from(err: PyHdbError) -> Self {
        let kind = err.0.kind();
        let msg = err.0.into_message();
        match kind {
            ErrorKind::Interface => InterfaceError::new_err(msg),
            ErrorKind::Operational => OperationalError::new_err(msg),
            ErrorKind::Programming => ProgrammingError::new_err(msg),
            ErrorKind::Integrity => IntegrityError::new_err(msg),
            ErrorKind::Data | ErrorKind::Arrow => DataError::new_err(msg),
            ErrorKind::NotSupported => NotSupportedError::new_err(msg),
            ErrorKind::Internal => InternalError::new_err(msg),
        }
    }
}

/// Register exception types with the Python module.
pub fn register_exceptions(py: Python<'_>, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("Error", py.get_type::<Error>())?;
    m.add("Warning", py.get_type::<Warning>())?;
    m.add("InterfaceError", py.get_type::<InterfaceError>())?;
    m.add("DatabaseError", py.get_type::<DatabaseError>())?;
    m.add("DataError", py.get_type::<DataError>())?;
    m.add("OperationalError", py.get_type::<OperationalError>())?;
    m.add("IntegrityError", py.get_type::<IntegrityError>())?;
    m.add("InternalError", py.get_type::<InternalError>())?;
    m.add("ProgrammingError", py.get_type::<ProgrammingError>())?;
    m.add("NotSupportedError", py.get_type::<NotSupportedError>())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_class_raises_the_exception_of_its_name() {
        Python::initialize();
        Python::attach(|py| {
            for error in [
                HanaError::interface("m"),
                HanaError::operational("m"),
                HanaError::programming("m"),
                HanaError::integrity("m"),
                HanaError::data("m"),
                HanaError::not_supported("m"),
                HanaError::internal("m"),
                HanaError::arrow("m"),
            ] {
                let expected = match error.kind() {
                    ErrorKind::Arrow => "DataError".to_string(),
                    kind => kind.to_string(),
                };
                let raised = PyErr::from(PyHdbError::from(error));
                assert_eq!(raised.get_type(py).name().unwrap(), expected.as_str());
                assert_eq!(raised.value(py).to_string(), "m");
            }
        });
    }
}
