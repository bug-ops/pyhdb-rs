//! Matching bound values against the parameter types of a prepared statement.
//!
//! Shared by row-wise execution and Arrow ingest, so both apply the same rules.

use std::borrow::Cow;
use std::fmt::Display;

use hdbconnect_arrow::{DecimalParameter, float_text_overflows};
use hdbconnect_async::{ParameterDescriptor, TypeId};

use super::params::{BoundValue, Precision, SqlValue};
use super::refusal::BindRefusal;
use super::temporal::{
    DayTicks, daydate_raw, iso_date, iso_datetime, longdate_raw, seconddate_raw, secondtime_raw,
};
use crate::error::HanaError;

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

/// A value that must not be bound to a parameter of this type.
#[derive(Debug, Clone, Copy)]
pub struct Unbindable {
    pub(crate) class: ValueClass,
    parameter: TypeId,
}

impl Unbindable {
    /// The error for a date or datetime, which names the type and never the value.
    pub(crate) fn refusal(self, subject: &str) -> HanaError {
        let noun = match self.class {
            ValueClass::Date => "a date",
            ValueClass::DateTime => "a datetime",
            _ => "a value",
        };
        HanaError::data(format!(
            "{subject}: {noun} cannot be bound to a {:?} parameter",
            self.parameter
        ))
    }
}

/// The rules for binding one value or column to one parameter.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    target: Target,
    decimal: Option<DecimalTarget>,
}

impl Binding {
    /// `Err` if values of this class must not be bound to this parameter.
    pub(crate) fn of(class: ValueClass, parameter: ParameterType) -> Result<Self, Unbindable> {
        let target = Target::of(class, parameter.id).ok_or(Unbindable {
            class,
            parameter: parameter.id,
        })?;
        Ok(Self {
            target,
            decimal: DecimalTarget::new(parameter),
        })
    }

    /// The value in the form the driver binds to the parameter.
    pub(crate) fn bind(
        self,
        value: SqlValue,
        precision: Precision,
    ) -> Result<BoundValue, BindRefusal> {
        let converted = self.target.apply(value, precision)?;
        let Some(decimal) = self.decimal else {
            return Ok(converted);
        };
        Ok(decimal.fit(&converted, precision)?.unwrap_or(converted))
    }
}

/// A `DECIMAL` parameter and the number of fractional digits it holds.
#[derive(Debug, Clone, Copy)]
struct DecimalTarget {
    parameter: DecimalParameter,
    /// `None` for a floating `DECIMAL`, which has no fixed scale.
    scale: Option<i16>,
}

impl DecimalTarget {
    fn new(parameter: ParameterType) -> Option<Self> {
        DecimalParameter::new(parameter.id, parameter.scale).map(|decimal| Self {
            parameter: decimal,
            scale: (parameter.id != TypeId::DECIMAL).then_some(parameter.scale),
        })
    }

    /// The value to bind instead of `value`, `None` to bind it as it is.
    fn fit(
        self,
        value: &BoundValue,
        precision: Precision,
    ) -> Result<Option<BoundValue>, BindRefusal> {
        let text = match value {
            BoundValue::Int(v) => Cow::Owned(v.to_string()),
            BoundValue::String(text) => Cow::Borrowed(text.as_str()),
            _ => return Ok(None),
        };
        let replacement = self.parameter.check(&text)?.replacement();
        let sent = replacement.as_deref().unwrap_or(&text);
        if precision == Precision::Refuse && !self.holds(&text, sent) {
            return Err(BindRefusal::InexactDecimal);
        }
        Ok(replacement.map(BoundValue::String))
    }

    /// Whether sending `sent` stores the number written in `given`.
    fn holds(self, given: &str, sent: &str) -> bool {
        Number::parse(given).is_some_and(|number| {
            // The driver cuts a fixed DECIMAL off at its scale.
            self.scale.is_none_or(|scale| number.fits_scale(scale))
                && (given == sent || Number::parse(sent) == Some(number))
        })
    }
}

/// A number written in decimal, in the one form all its spellings share.
#[derive(Debug, PartialEq, Eq)]
struct Number {
    negative: bool,
    /// Without leading and trailing zeros; empty for zero.
    digits: String,
    /// The power of ten of the last digit.
    exponent: i128,
}

impl Number {
    /// `None` for a spelling that is not understood.
    fn parse(text: &str) -> Option<Self> {
        let (base, exponent) = match text.split_once(['e', 'E']) {
            Some((base, exponent)) => (base, exponent.parse::<i128>().ok()?),
            None => (text, 0),
        };
        let (negative, base) = base
            .strip_prefix('-')
            .map_or_else(|| (false, base.trim_prefix('+')), |rest| (true, rest));
        let mut digits = String::new();
        let (mut point, mut fraction) = (false, 0_i128);
        for character in base.chars() {
            match character {
                '0'..='9' => {
                    fraction += i128::from(point);
                    if !(digits.is_empty() && character == '0') {
                        digits.push(character);
                    }
                }
                '_' => {}
                '.' if !point => point = true,
                _ => return None,
            }
        }
        let significant = digits.trim_end_matches('0').len();
        let zeros = i128::try_from(digits.len() - significant).ok()?;
        digits.truncate(significant);
        if digits.is_empty() {
            return Some(Self {
                negative: false,
                digits,
                exponent: 0,
            });
        }
        Some(Self {
            negative,
            digits,
            exponent: exponent.checked_sub(fraction)?.checked_add(zeros)?,
        })
    }

    fn fits_scale(&self, scale: i16) -> bool {
        self.digits.is_empty() || self.exponent >= -i128::from(scale)
    }
}

/// The kind of number a value or column holds, as far as binding rules care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueClass {
    Integer,
    /// A single precision column, widened to `f64` on conversion.
    Single,
    Float,
    Date,
    DateTime,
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
    /// The raw integer of a `DAYDATE`; a datetime keeps only its day.
    DayDate,
    /// The raw integer of a `SECONDDATE`; a datetime keeps whole seconds.
    SecondDate,
    LongDate,
    /// The raw integer of a `SECONDTIME`, from the time part of a datetime.
    SecondTime,
    /// ISO text for a character parameter.
    TemporalText,
}

impl Target {
    /// `None` if values of this class must not be bound to a parameter of this type.
    pub(crate) const fn of(class: ValueClass, parameter: TypeId) -> Option<Self> {
        match (class, parameter) {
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
            (ValueClass::Date | ValueClass::DateTime, TypeId::DAYDATE) => Some(Self::DayDate),
            (ValueClass::Date | ValueClass::DateTime, TypeId::SECONDDATE) => Some(Self::SecondDate),
            (ValueClass::Date | ValueClass::DateTime, TypeId::LONGDATE) => Some(Self::LongDate),
            (ValueClass::DateTime, TypeId::SECONDTIME) => Some(Self::SecondTime),
            (
                ValueClass::Date | ValueClass::DateTime,
                TypeId::CHAR
                | TypeId::VARCHAR
                | TypeId::NCHAR
                | TypeId::NVARCHAR
                | TypeId::STRING
                | TypeId::NSTRING
                | TypeId::TEXT
                | TypeId::SHORTTEXT
                | TypeId::ALPHANUM
                | TypeId::CLOB
                | TypeId::NCLOB,
            ) => Some(Self::TemporalText),
            // The driver would take an integer as the internal tick count of the type.
            (
                ValueClass::Integer,
                TypeId::LONGDATE | TypeId::SECONDDATE | TypeId::DAYDATE | TypeId::SECONDTIME,
            )
            | (ValueClass::Date | ValueClass::DateTime, _) => None,
            (ValueClass::Other, TypeId::DOUBLE) => Some(Self::TextDouble),
            (ValueClass::Other, TypeId::REAL) => Some(Self::TextReal),
            _ => Some(Self::AsConverted),
        }
    }

    /// The value in the form the driver binds.
    pub(crate) fn apply(
        self,
        value: SqlValue,
        precision: Precision,
    ) -> Result<BoundValue, BindRefusal> {
        match (self, value) {
            (Self::Double | Self::Real, SqlValue::Int(v)) => {
                self.float(exact_double(i128::from(v))?)
            }
            // An unsigned Arrow value above BIGINT.
            (Self::Double | Self::Real, SqlValue::String(v)) => match v.parse::<i128>() {
                Ok(integer) => self.float(exact_double(integer)?),
                Err(_) => Ok(BoundValue::String(v)),
            },
            (Self::Real, SqlValue::Float(v)) => self.float(v),
            (Self::Decimal, SqlValue::Float(v)) => decimal_text(v, v.is_finite()),
            (Self::SingleDecimal, SqlValue::Float(v)) => decimal_text(single(v), v.is_finite()),
            (Self::SingleText, SqlValue::Float(v)) => Ok(BoundValue::String(single(v).to_string())),
            (Self::TextDouble, SqlValue::String(v)) => {
                in_range(TypeId::DOUBLE, &v)?;
                Ok(BoundValue::String(v))
            }
            (Self::TextReal, SqlValue::String(v)) => {
                in_range(TypeId::REAL, &v)?;
                Ok(BoundValue::String(v))
            }
            (Self::DayDate, SqlValue::Date(date)) => Ok(BoundValue::DayDate(daydate_raw(date))),
            (Self::DayDate, SqlValue::DateTime { date, time }) => {
                if precision == Precision::Refuse && time != DayTicks::MIDNIGHT {
                    return Err(BindRefusal::TimeOfDayInDate);
                }
                Ok(BoundValue::DayDate(daydate_raw(date)))
            }
            (Self::SecondDate, SqlValue::Date(date)) => Ok(BoundValue::SecondDate(seconddate_raw(
                date,
                DayTicks::MIDNIGHT,
            ))),
            (Self::SecondDate, SqlValue::DateTime { date, time }) => {
                if precision == Precision::Refuse && !time.is_whole_second() {
                    return Err(BindRefusal::FractionInSecondDate);
                }
                Ok(BoundValue::SecondDate(seconddate_raw(date, time)))
            }
            (Self::LongDate, SqlValue::Date(date)) => {
                Ok(BoundValue::LongDate(longdate_raw(date, DayTicks::MIDNIGHT)))
            }
            (Self::LongDate, SqlValue::DateTime { date, time, .. }) => {
                Ok(BoundValue::LongDate(longdate_raw(date, time)))
            }
            (Self::SecondTime, SqlValue::DateTime { time, .. }) => match precision {
                Precision::CutOff => Ok(BoundValue::SecondTime(secondtime_raw(time))),
                Precision::Refuse => Err(BindRefusal::DateInTime),
            },
            (Self::TemporalText, SqlValue::Date(date)) => iso_date(date).map(BoundValue::String),
            (Self::TemporalText, SqlValue::DateTime { date, time, .. }) => {
                iso_datetime(date, time).map(BoundValue::String)
            }
            (_, value) => value.into_bound(),
        }
    }

    fn float(self, double: f64) -> Result<BoundValue, BindRefusal> {
        if self == Self::Real {
            exact_real(double).map(BoundValue::Real)
        } else {
            Ok(BoundValue::Float(double))
        }
    }
}

/// The shortest text that reads back as the same float.
fn decimal_text(value: impl Display, finite: bool) -> Result<BoundValue, BindRefusal> {
    if finite {
        Ok(BoundValue::String(value.to_string()))
    } else {
        Err(BindRefusal::NonFiniteDecimal)
    }
}

fn in_range(parameter: TypeId, text: &str) -> Result<(), BindRefusal> {
    (!float_text_overflows(parameter, text)).ok_or(BindRefusal::FloatOutOfRange)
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
const fn exact_double(value: i128) -> Result<f64, BindRefusal> {
    let double = value as f64;
    if double as i128 == value {
        Ok(double)
    } else {
        Err(BindRefusal::InexactDouble)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the round trip detects any loss"
)]
fn exact_real(value: f64) -> Result<f32, BindRefusal> {
    let real = value as f32;
    if value.is_nan() || f64::from(real).to_bits() == value.to_bits() {
        Ok(real)
    } else {
        Err(BindRefusal::InexactReal)
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use hdbconnect_arrow::HanaDate;

    use super::*;

    /// Every variant of the driver's `TypeId`; `expected` is exhaustive, so a variant added
    /// upstream stops the build here until its rule is decided.
    const ALL_TYPE_IDS: [TypeId; 34] = [
        TypeId::TINYINT,
        TypeId::SMALLINT,
        TypeId::INT,
        TypeId::BIGINT,
        TypeId::DECIMAL,
        TypeId::REAL,
        TypeId::DOUBLE,
        TypeId::CHAR,
        TypeId::VARCHAR,
        TypeId::NCHAR,
        TypeId::NVARCHAR,
        TypeId::BINARY,
        TypeId::VARBINARY,
        TypeId::CLOB,
        TypeId::NCLOB,
        TypeId::BLOB,
        TypeId::BOOLEAN,
        TypeId::STRING,
        TypeId::NSTRING,
        TypeId::BLOCATOR,
        TypeId::BSTRING,
        TypeId::TEXT,
        TypeId::SHORTTEXT,
        TypeId::BINTEXT,
        TypeId::ALPHANUM,
        TypeId::LONGDATE,
        TypeId::SECONDDATE,
        TypeId::DAYDATE,
        TypeId::SECONDTIME,
        TypeId::GEOMETRY,
        TypeId::POINT,
        TypeId::FIXED8,
        TypeId::FIXED12,
        TypeId::FIXED16,
    ];

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Rule {
        DayDate,
        SecondDate,
        LongDate,
        SecondTime,
        Text,
        Refused,
    }

    const fn expected(parameter: TypeId, datetime: bool) -> Rule {
        match parameter {
            TypeId::SECONDTIME if datetime => Rule::SecondTime,
            TypeId::DAYDATE => Rule::DayDate,
            TypeId::SECONDDATE => Rule::SecondDate,
            TypeId::LONGDATE => Rule::LongDate,
            TypeId::CHAR
            | TypeId::VARCHAR
            | TypeId::NCHAR
            | TypeId::NVARCHAR
            | TypeId::STRING
            | TypeId::NSTRING
            | TypeId::TEXT
            | TypeId::SHORTTEXT
            | TypeId::ALPHANUM
            | TypeId::CLOB
            | TypeId::NCLOB => Rule::Text,
            TypeId::TINYINT
            | TypeId::SMALLINT
            | TypeId::INT
            | TypeId::BIGINT
            | TypeId::DECIMAL
            | TypeId::REAL
            | TypeId::DOUBLE
            | TypeId::BINARY
            | TypeId::VARBINARY
            | TypeId::BLOB
            | TypeId::BOOLEAN
            | TypeId::BLOCATOR
            | TypeId::BSTRING
            | TypeId::BINTEXT
            | TypeId::SECONDTIME
            | TypeId::GEOMETRY
            | TypeId::POINT
            | TypeId::FIXED8
            | TypeId::FIXED12
            | TypeId::FIXED16 => Rule::Refused,
        }
    }

    fn bind(value: &SqlValue, parameter: TypeId) -> Result<BoundValue, ValueClass> {
        Binding::of(value.class(), parameter.into())
            .map_err(|unbindable| unbindable.class)?
            .bind(value.clone(), Precision::CutOff)
            .map_err(|_| value.class())
    }

    #[test]
    fn the_matrix_covers_every_type_id_once() {
        let mut ids: Vec<i32> = ALL_TYPE_IDS.iter().map(|id| *id as i32).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 34);
    }

    #[test]
    fn a_datetime_that_would_be_cut_off_can_be_refused() {
        let datetime = |time| SqlValue::DateTime {
            date: HanaDate::MIN,
            time,
        };
        let refusal = |time, parameter: TypeId| {
            Binding::of(ValueClass::DateTime, parameter.into())
                .unwrap()
                .bind(datetime(time), Precision::Refuse)
                .err()
        };
        let midnight = DayTicks::MIDNIGHT;
        let whole = DayTicks::from_clock(1, 2, 3, 0).unwrap();
        let fraction = DayTicks::from_clock(1, 2, 3, 1).unwrap();
        assert_eq!(refusal(midnight, TypeId::DAYDATE), None);
        assert_eq!(refusal(whole, TypeId::SECONDDATE), None);
        assert_eq!(refusal(fraction, TypeId::LONGDATE), None);
        assert_eq!(refusal(fraction, TypeId::NVARCHAR), None);
        assert_eq!(
            refusal(whole, TypeId::DAYDATE),
            Some(BindRefusal::TimeOfDayInDate)
        );
        assert_eq!(
            refusal(fraction, TypeId::SECONDDATE),
            Some(BindRefusal::FractionInSecondDate)
        );
        assert_eq!(
            refusal(midnight, TypeId::SECONDTIME),
            Some(BindRefusal::DateInTime)
        );
    }

    #[test]
    fn a_decimal_that_would_be_cut_off_can_be_refused() {
        let bound = |parameter: ParameterType, text: &str, precision| {
            Binding::of(ValueClass::Other, parameter)
                .unwrap()
                .bind(SqlValue::String(text.to_owned()), precision)
        };
        let fixed = ParameterType {
            id: TypeId::FIXED8,
            scale: 2,
        };
        let floating = ParameterType::from(TypeId::DECIMAL);
        let long = "1234567890".repeat(4);
        for (parameter, text) in [
            (fixed, "2.999"),
            (fixed, "-0.125"),
            (fixed, "1e-5"),
            (floating, long.as_str()),
        ] {
            assert_matches!(bound(parameter, text, Precision::CutOff), Ok(_), "{text}");
            assert_matches!(
                bound(parameter, text, Precision::Refuse),
                Err(BindRefusal::InexactDecimal),
                "{text}"
            );
        }
        let zeros = format!("1.5{}", "0".repeat(80));
        for (parameter, text) in [
            (fixed, "2.50"),
            (fixed, "+12.34000"),
            (fixed, "-0.000"),
            (fixed, "1.5e1"),
            (fixed, zeros.as_str()),
            (floating, "123456789012.3456789"),
            (floating, zeros.as_str()),
        ] {
            assert_matches!(bound(parameter, text, Precision::Refuse), Ok(_), "{text}");
        }
    }

    #[test]
    fn dates_and_datetimes_meet_every_parameter_type() {
        // 1500-03-01 of the proleptic Gregorian calendar, which HANA labels 1500-02-20.
        let day = HanaDate::from_days(-171_605).unwrap();
        let time = DayTicks::from_clock(0, 0, 0, 123_456).unwrap();
        let date = SqlValue::Date(day);
        let datetime = SqlValue::DateTime { date: day, time };
        let (daydate, index) = (547_560, 547_559_i64);
        for parameter in ALL_TYPE_IDS {
            for value in [&date, &datetime] {
                let bound = bind(value, parameter);
                match expected(parameter, matches!(value, SqlValue::DateTime { .. })) {
                    Rule::DayDate => {
                        assert_matches!(bound, Ok(BoundValue::DayDate(raw)) if raw == daydate);
                    }
                    Rule::SecondDate => {
                        assert_matches!(
                            bound,
                            Ok(BoundValue::SecondDate(raw)) if raw == index * 86_400 + 1
                        );
                    }
                    Rule::LongDate => {
                        let ticks = if matches!(value, SqlValue::Date(_)) {
                            0
                        } else {
                            1_234_560
                        };
                        assert_matches!(
                            bound,
                            Ok(BoundValue::LongDate(raw)) if raw == index * 864_000_000_000 + ticks + 1
                        );
                    }
                    Rule::SecondTime => {
                        assert_matches!(bound, Ok(BoundValue::SecondTime(1)));
                    }
                    Rule::Text => {
                        let label = if matches!(value, SqlValue::Date(_)) {
                            "1500-03-01"
                        } else {
                            "1500-03-01T00:00:00.123456"
                        };
                        assert_matches!(bound, Ok(BoundValue::String(text)) if text == label);
                    }
                    Rule::Refused => assert!(bound.is_err(), "{parameter:?}"),
                }
            }
        }
    }
}
