//! Matching bound values against the parameter types of a prepared statement.
//!
//! Shared by the row-wise methods and `executemany_arrow`, so both apply the same rules.

use hdbconnect_async::TypeId;

use super::params::SqlValue;

/// The kind of number a value or column holds, as far as binding rules care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueClass {
    Integer,
    Float,
    Other,
}

/// What a value needs before the driver can bind it to its parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    AsConverted,
    Double,
    Real,
}

impl Target {
    /// `None` if values of this class must not be bound to a parameter of this type.
    pub(crate) const fn of(class: ValueClass, parameter: TypeId) -> Option<Self> {
        match (class, parameter) {
            // The driver would take an integer as the internal tick count of the type.
            (
                ValueClass::Integer,
                TypeId::LONGDATE | TypeId::SECONDDATE | TypeId::DAYDATE | TypeId::SECONDTIME,
            ) => None,
            (ValueClass::Integer, TypeId::DOUBLE) => Some(Self::Double),
            (ValueClass::Integer | ValueClass::Float, TypeId::REAL) => Some(Self::Real),
            _ => Some(Self::AsConverted),
        }
    }

    /// Convert the value in place, refusing any loss of precision.
    pub(crate) fn apply(self, value: &mut SqlValue) -> Result<(), &'static str> {
        if self == Self::AsConverted {
            return Ok(());
        }
        let integer = match value {
            SqlValue::Int(v) => Some(i128::from(*v)),
            // An unsigned Arrow value above BIGINT.
            SqlValue::String(v) => v.parse::<i128>().ok(),
            _ => None,
        };
        if let Some(integer) = integer {
            *value = SqlValue::Float(exact_double(integer)?);
        }
        if self == Self::Real
            && let SqlValue::Float(double) = *value
        {
            *value = SqlValue::Real(exact_real(double)?);
        }
        Ok(())
    }
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "the round trip detects any loss"
)]
const fn exact_double(value: i128) -> Result<f64, &'static str> {
    let double = value as f64;
    if double as i128 == value {
        Ok(double)
    } else {
        Err("integer cannot be stored exactly in a floating-point parameter")
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the round trip detects any loss"
)]
fn exact_real(value: f64) -> Result<f32, &'static str> {
    let real = value as f32;
    if value.is_nan() || f64::from(real).to_bits() == value.to_bits() {
        Ok(real)
    } else {
        Err("number cannot be stored exactly in a REAL parameter")
    }
}
