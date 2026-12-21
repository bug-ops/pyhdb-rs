//! Conversion between Python and HANA types.

use hdbconnect_arrow::HanaDate;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};

use super::cache::{get_date_cls, get_datetime_cls, get_decimal_cls, get_time_cls};
use super::temporal::{DayTicks, NANOS_PER_TICK, ORDINAL_OF_EPOCH};
use crate::error::PyHdbError;

/// `datetime.date` of the day a HANA label names.
///
/// HANA prints a day before 1582-10-15 on the Julian calendar; the Python date is the same
/// day on the proleptic Gregorian one, so `1500-02-20` of HANA is `date(1500, 3, 1)`. The
/// labels of the empty date and of the two days before 0001-01-03 read as `date(1, 1, 1)`.
fn python_date<'py>(py: Python<'py>, label: &str) -> PyResult<Bound<'py, PyAny>> {
    get_date_cls(py)?.call_method1("fromordinal", (day_of(label)?.days() + ORDINAL_OF_EPOCH,))
}

fn day_of(label: &str) -> PyResult<HanaDate> {
    label
        .parse::<HanaDate>()
        .map_err(|_| PyHdbError::data("the server sent a date that cannot be read").into())
}

/// `datetime.datetime` of a `YYYY-MM-DDTHH:MM:SS[.FFFFFFF]` label; the date part is read as
/// in [`python_date`] and the fraction is cut to microseconds.
fn python_datetime<'py>(py: Python<'py>, label: &str) -> PyResult<Bound<'py, PyAny>> {
    let unreadable = || PyHdbError::data("the server sent a timestamp that cannot be read");
    let (date, time) = HanaDate::from_datetime_label(label).map_err(|_| unreadable())?;
    let ticks = i64::try_from(time.as_nanos() / u128::from(NANOS_PER_TICK))
        .ok()
        .and_then(DayTicks::new)
        .ok_or_else(unreadable)?;
    let (hour, minute, second, microsecond) = ticks.clock();
    let midnight =
        get_datetime_cls(py)?.call_method1("fromordinal", (date.days() + ORDINAL_OF_EPOCH,))?;
    let clock = PyDict::new(py);
    clock.set_item("hour", hour)?;
    clock.set_item("minute", minute)?;
    clock.set_item("second", second)?;
    clock.set_item("microsecond", microsecond)?;
    midnight.call_method("replace", (), Some(&clock))
}

/// Convert a HANA value to a Python object.
pub fn hana_value_to_python<'py>(
    py: Python<'py>,
    value: &hdbconnect_async::HdbValue,
) -> PyResult<Bound<'py, PyAny>> {
    use hdbconnect_async::HdbValue;

    match value {
        HdbValue::NULL => Ok(py.None().into_bound(py)),
        HdbValue::BOOLEAN(b) => Ok(b.into_pyobject(py)?.to_owned().into_any()),
        HdbValue::TINYINT(v) => Ok(v.into_pyobject(py)?.clone().into_any()),
        HdbValue::SMALLINT(v) => Ok(v.into_pyobject(py)?.clone().into_any()),
        HdbValue::INT(v) => Ok(v.into_pyobject(py)?.clone().into_any()),
        HdbValue::BIGINT(v) => Ok(v.into_pyobject(py)?.clone().into_any()),
        HdbValue::REAL(v) => Ok(v.into_pyobject(py)?.clone().into_any()),
        HdbValue::DOUBLE(v) => Ok(v.into_pyobject(py)?.clone().into_any()),
        HdbValue::STRING(s) => Ok(s.into_pyobject(py)?.clone().into_any()),
        HdbValue::BINARY(b) => Ok(PyBytes::new(py, b).clone().into_any()),
        // Decimal: convert to Python Decimal
        HdbValue::DECIMAL(d) => {
            let decimal_cls = get_decimal_cls(py)?;
            let s = d.to_string();
            decimal_cls.call1((s,))
        }
        HdbValue::DAYDATE(d) => python_date(py, &d.to_string()),
        // Time: convert to Python datetime.time
        HdbValue::SECONDTIME(t) => {
            let time_cls = get_time_cls(py)?;
            // SecondTime displays as "HH:MM:SS"
            let s = t.to_string();
            let parts: Vec<&str> = s.split(':').collect();
            if parts.len() == 3 {
                // Fallback to midnight on parse failure
                let hour: u32 = parts[0].parse().unwrap_or(0);
                let minute: u32 = parts[1].parse().unwrap_or(0);
                let second: u32 = parts[2].parse().unwrap_or(0);
                time_cls.call1((hour, minute, second))
            } else {
                // Fallback to string for non-standard formats
                Ok(s.into_pyobject(py)?.clone().into_any())
            }
        }
        // Timestamp types: convert to Python datetime.datetime
        HdbValue::LONGDATE(ts) => python_datetime(py, &ts.to_string()),
        HdbValue::SECONDDATE(sd) => python_datetime(py, &sd.to_string()),
        // LOB types: materialize and convert to Python str/bytes
        HdbValue::ASYNC_CLOB(clob) => {
            let content = crate::runtime::blocking(py, clob.clone().into_string())
                .map_err(|e| PyHdbError::data(format!("CLOB read failed: {e}")))?;
            Ok(content.into_pyobject(py)?.clone().into_any())
        }
        HdbValue::ASYNC_NCLOB(nclob) => {
            let content = crate::runtime::blocking(py, nclob.clone().into_string())
                .map_err(|e| PyHdbError::data(format!("NCLOB read failed: {e}")))?;
            Ok(content.into_pyobject(py)?.clone().into_any())
        }
        HdbValue::ASYNC_BLOB(blob) => {
            let content = crate::runtime::blocking(py, blob.clone().into_bytes())
                .map_err(|e| PyHdbError::data(format!("BLOB read failed: {e}")))?;
            Ok(PyBytes::new(py, &content).clone().into_any())
        }
        // Fallback for other types: Debug representation
        other => {
            let s = format!("{other:?}");
            Ok(s.into_pyobject(py)?.clone().into_any())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &Bound<'_, PyAny>) -> String {
        value.str().unwrap().extract().unwrap()
    }

    #[test]
    fn labels_are_read_as_the_days_they_name() {
        Python::initialize();
        Python::attach(|py| {
            for (label, expected) in [
                ("2023-12-30", "2023-12-30"),
                ("1582-10-04", "1582-10-14"),
                ("1582-10-15", "1582-10-15"),
                ("1500-02-20", "1500-03-01"),
                ("1500-02-29", "1500-03-10"),
                ("0001-01-01", "0001-01-01"),
                ("0001-01-02", "0001-01-01"),
                ("0001-01-03", "0001-01-01"),
                ("0001-01-04", "0001-01-02"),
                ("9999-12-31", "9999-12-31"),
            ] {
                assert_eq!(text(&python_date(py, label).unwrap()), expected, "{label}");
            }
            assert!(python_date(py, "1582-10-10").is_err());
            assert!(python_date(py, "garbage").is_err());
        });
    }

    #[test]
    fn timestamp_labels_keep_their_time_and_cut_to_microseconds() {
        Python::initialize();
        Python::attach(|py| {
            for (label, expected) in [
                ("2023-12-30T01:02:03", "2023-12-30 01:02:03"),
                ("2023-12-30T01:02:03.1234567", "2023-12-30 01:02:03.123456"),
                ("1500-02-20T23:59:59.9999999", "1500-03-01 23:59:59.999999"),
                ("0001-01-02T00:00:01", "0001-01-01 00:00:01"),
            ] {
                assert_eq!(
                    text(&python_datetime(py, label).unwrap()),
                    expected,
                    "{label}"
                );
            }
            for bad in ["2023-12-30", "2023-12-30T25:00:00", "2023-12-30T01:02"] {
                assert!(python_datetime(py, bad).is_err(), "{bad}");
            }
        });
    }
}
