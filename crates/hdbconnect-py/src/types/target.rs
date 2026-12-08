//! Matching bound values against the parameter types of a prepared statement.
//!
//! Shared by the row-wise methods and `executemany_arrow`, so both apply the same rules.

use std::fmt::Display;

use hdbconnect_arrow::{DecimalBindError, DecimalParameter, float_text_overflows};
use hdbconnect_async::{ParameterDescriptor, TypeId};

use super::params::SqlValue;

/// What the binding rules need to know about a parameter of a prepared statement.
#[derive(Debug, Clone, Copy)]
pub struct ParameterType {
    pub(crate) id: TypeId,
    scale: i16,
}

impl From<&ParameterDescriptor> for ParameterType {
    fn from(descriptor: &ParameterDescriptor) -> Self {
        Self {
            id: descriptor.type_id(),
            scale: descriptor.scale(),
        }
    }
}

#[cfg(test)]
impl From<TypeId> for ParameterType {
    fn from(id: TypeId) -> Self {
        Self { id, scale: 0 }
    }
}

/// The rules for binding one value or column to one parameter.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    target: Target,
    decimal: Option<DecimalParameter>,
}

impl Binding {
    /// `None` if values of this class must not be bound to this parameter.
    pub(crate) fn of(class: ValueClass, parameter: ParameterType) -> Option<Self> {
        Some(Self {
            target: Target::of(class, parameter.id)?,
            decimal: DecimalParameter::new(parameter.id, parameter.scale),
        })
    }

    /// The value to bind instead of `value`, `None` to bind it as it is.
    pub(crate) fn apply(self, value: &SqlValue) -> Result<Option<SqlValue>, &'static str> {
        let converted = self.target.apply(value)?;
        let Some(decimal) = self.decimal else {
            return Ok(converted);
        };
        let fitted = fit_decimal(decimal, converted.as_ref().unwrap_or(value))?;
        Ok(fitted.or(converted))
    }
}

/// The value to bind instead of `value`, `None` to bind it as it is.
fn fit_decimal(
    parameter: DecimalParameter,
    value: &SqlValue,
) -> Result<Option<SqlValue>, &'static str> {
    let fit = match value {
        SqlValue::Int(v) => parameter.check(&v.to_string()),
        SqlValue::String(text) => parameter.check(text),
        _ => return Ok(None),
    };
    fit.map(|fit| fit.replacement().map(SqlValue::String))
        .map_err(DecimalBindError::reason)
}

/// The kind of number a value or column holds, as far as binding rules care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueClass {
    Integer,
    /// A single precision column, widened to `f64` on conversion.
    Single,
    Float,
    Other,
}

/// What a value needs before the driver can bind it to its parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    AsConverted,
    Double,
    Real,
    /// A float for a `DECIMAL`, which the driver would cut off after 15 decimal places.
    Decimal,
    SingleDecimal,
    /// A single precision float for a character parameter, written with its own digits.
    SingleText,
    /// Text for a float parameter, which the driver would parse to infinity when too large.
    TextDouble,
    TextReal,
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
            (ValueClass::Integer | ValueClass::Single | ValueClass::Float, TypeId::REAL) => {
                Some(Self::Real)
            }
            (
                ValueClass::Float,
                TypeId::DECIMAL | TypeId::FIXED8 | TypeId::FIXED12 | TypeId::FIXED16,
            ) => Some(Self::Decimal),
            (
                ValueClass::Single,
                TypeId::DECIMAL | TypeId::FIXED8 | TypeId::FIXED12 | TypeId::FIXED16,
            ) => Some(Self::SingleDecimal),
            // The types the driver itself writes a float to as text.
            (
                ValueClass::Single,
                TypeId::VARCHAR | TypeId::NVARCHAR | TypeId::TEXT | TypeId::SHORTTEXT,
            ) => Some(Self::SingleText),
            (ValueClass::Other, TypeId::DOUBLE) => Some(Self::TextDouble),
            (ValueClass::Other, TypeId::REAL) => Some(Self::TextReal),
            _ => Some(Self::AsConverted),
        }
    }

    /// The value to bind instead of `value`, `None` to bind it as it is.
    pub(crate) fn apply(self, value: &SqlValue) -> Result<Option<SqlValue>, &'static str> {
        Ok(match (self, value) {
            (Self::Double | Self::Real, SqlValue::Int(v)) => {
                Some(self.float(exact_double(i128::from(*v))?)?)
            }
            // An unsigned Arrow value above BIGINT.
            (Self::Double | Self::Real, SqlValue::String(v)) => match v.parse::<i128>() {
                Ok(integer) => Some(self.float(exact_double(integer)?)?),
                Err(_) => None,
            },
            (Self::Real, SqlValue::Float(v)) => Some(self.float(*v)?),
            (Self::Decimal, SqlValue::Float(v)) => Some(decimal_text(v, v.is_finite())?),
            (Self::SingleDecimal, SqlValue::Float(v)) => {
                Some(decimal_text(single(*v), v.is_finite())?)
            }
            (Self::SingleText, SqlValue::Float(v)) => {
                Some(SqlValue::String(single(*v).to_string()))
            }
            (Self::TextDouble, SqlValue::String(v)) => {
                in_range(TypeId::DOUBLE, v)?;
                None
            }
            (Self::TextReal, SqlValue::String(v)) => {
                in_range(TypeId::REAL, v)?;
                None
            }
            _ => None,
        })
    }

    fn float(self, double: f64) -> Result<SqlValue, &'static str> {
        if self == Self::Real {
            exact_real(double).map(SqlValue::Real)
        } else {
            Ok(SqlValue::Float(double))
        }
    }
}

/// The shortest text that reads back as the same float.
fn decimal_text(value: impl Display, finite: bool) -> Result<SqlValue, &'static str> {
    if finite {
        Ok(SqlValue::String(value.to_string()))
    } else {
        Err("NaN and infinity cannot be stored in a DECIMAL parameter")
    }
}

fn in_range(parameter: TypeId, text: &str) -> Result<(), &'static str> {
    if float_text_overflows(parameter, text) {
        Err("number is out of range for the floating-point parameter")
    } else {
        Ok(())
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the value was widened from an f32"
)]
const fn single(value: f64) -> f32 {
    value as f32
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
