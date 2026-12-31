//! Import of Arrow data from Python, for `executemany_arrow`.

use arrow_array::RecordBatchReader;
use hdbconnect_session::arrow_params::ArrowParameterStream;
use hdbconnect_session::session::IngestStatement;
use pyo3::prelude::*;
use pyo3::types::PyCapsule;
use pyo3_arrow::input::AnyRecordBatch;
use pyo3_arrow::{PyRecordBatch, PyRecordBatchReader};

use super::FromPython;
use crate::error::PyHdbError;

/// Import the data of an object that has one of the Arrow capsule methods.
///
/// Whatever the producer raises from that method is passed on unchanged.
fn import_reader(data: &Bound<'_, PyAny>) -> PyResult<Box<dyn RecordBatchReader + Send>> {
    let not_tabular = |error: PyErr| -> PyErr {
        PyHdbError::programming(format!(
            "executemany_arrow() takes tabular Arrow data: {}",
            error.value(data.py())
        ))
        .into()
    };
    let batches = if data.hasattr("__arrow_c_array__")? {
        let (schema, array) = data
            .call_method0("__arrow_c_array__")?
            .extract::<(Bound<'_, PyCapsule>, Bound<'_, PyCapsule>)>()?;
        AnyRecordBatch::RecordBatch(
            PyRecordBatch::from_arrow_pycapsule(&schema, &array).map_err(not_tabular)?,
        )
    } else {
        let stream = data
            .call_method0("__arrow_c_stream__")?
            .cast_into::<PyCapsule>()?;
        AnyRecordBatch::Stream(
            PyRecordBatchReader::from_arrow_pycapsule(&stream).map_err(not_tabular)?,
        )
    };
    batches.into_reader()
}

/// The statement of `executemany_arrow`.
pub fn ingest_statement(sql: &str) -> Result<IngestStatement<'_>, PyHdbError> {
    IngestStatement::parse(sql).map_err(|_| {
        PyHdbError::programming(
            "executemany_arrow() takes an INSERT, UPSERT, REPLACE, UPDATE, DELETE or \
             MERGE statement",
        )
    })
}

impl FromPython for ArrowParameterStream {
    type Error = PyErr;

    /// Import any object of the Arrow `PyCapsule` interface.
    ///
    /// Errors raised by the producer itself are passed on unchanged.
    fn from_python(data: &Bound<'_, PyAny>) -> PyResult<Self> {
        if !data.hasattr("__arrow_c_stream__")? && !data.hasattr("__arrow_c_array__")? {
            return Err(PyHdbError::programming(format!(
                "executemany_arrow() takes Arrow data (__arrow_c_stream__ or \
                 __arrow_c_array__), not {}",
                data.get_type().name()?
            ))
            .into());
        }
        let reader = import_reader(data)?;
        Ok(Self::new(reader).map_err(PyHdbError::from)?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow_array::Int64Array;
    use arrow_schema::{DataType, Field};
    use pyo3::types::PyList;
    use pyo3_arrow::PyArray;

    use super::*;
    use crate::error::ProgrammingError;

    #[test]
    fn a_non_arrow_argument_is_a_programming_error() {
        Python::initialize();
        Python::attach(|py| {
            let data = PyList::empty(py);
            let error = ArrowParameterStream::from_python(data.as_any())
                .err()
                .unwrap();
            assert!(error.is_instance_of::<ProgrammingError>(py), "{error}");
        });
    }

    #[test]
    fn a_non_tabular_arrow_object_is_a_programming_error() {
        Python::initialize();
        Python::attach(|py| {
            let field = Arc::new(Field::new("c", DataType::Int64, true));
            let array = PyArray::new(Arc::new(Int64Array::from(vec![1])), field);
            let data = Bound::new(py, array).unwrap();
            let error = ArrowParameterStream::from_python(data.as_any())
                .err()
                .unwrap();
            assert!(error.is_instance_of::<ProgrammingError>(py), "{error}");
        });
    }

    #[test]
    fn errors_of_the_producer_are_passed_on() {
        Python::initialize();
        Python::attach(|py| {
            let module = PyModule::from_code(
                py,
                c"
class ProducerError(ValueError):
    pass
class Producer:
    def __arrow_c_stream__(self, requested_schema=None):
        raise ProducerError('mixed types')
",
                c"producer.py",
                c"producer",
            )
            .unwrap();
            let data = module.getattr("Producer").unwrap().call0().unwrap();
            let error = ArrowParameterStream::from_python(&data).err().unwrap();
            let raised = module.getattr("ProducerError").unwrap();
            assert!(error.get_type(py).is(&raised), "{error}");
        });
    }
}
