//! Options of the TypeScript layer, checked and turned into the settings of the shared crate.

use std::num::{NonZeroU32, NonZeroUsize};
use std::time::Duration;

use hdbconnect_arrow::{
    ArrowTypeOptions, BatchConfig, DecimalRounding, FloatingDecimalType, TimestampUnit,
};
use hdbconnect_session::HanaError;
use hdbconnect_session::connect_spec::ConnectSpecBuilder;
use hdbconnect_session::pool::{DEFAULT_CONNECTION_TIMEOUT, DEFAULT_MAX_SIZE};
use hdbconnect_session::stream::ReaderConfig;
use hdbconnect_session::tls::{TlsMode, TrustSource, parse_pem};
use napi_derive::napi;

const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_BATCH_SIZE: usize = 65536;
/// `Number.MAX_SAFE_INTEGER`, the largest integer a JavaScript number holds exactly.
pub const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
const MAX_U32: u64 = u32::MAX as u64;
const MAX_SCALE: u64 = 38;

/// What the server certificate is verified against.
#[napi(discriminant = "mode", discriminant_case = "camelCase")]
#[derive(Debug)]
pub enum TlsInput {
    /// The bundled root certificates.
    SystemRoots,
    /// Certificates given as PEM text.
    Certificates { pem: String },
    /// Certificate files of a directory.
    Directory { path: String },
    /// No verification.
    Insecure,
}

/// The settings of `connect`.
#[napi(object, object_to_js = false)]
#[derive(Debug)]
pub struct ConnectInput {
    /// Connection URL with credentials.
    pub url: String,
    /// Replaces what the URL says about TLS.
    pub tls: Option<TlsInput>,
    /// Rows per fetch from the server.
    pub fetch_size: Option<f64>,
    /// Time limit of one server answer; 0 means none.
    pub read_timeout_ms: Option<f64>,
    /// Time limit of the connection attempt.
    pub connect_timeout_ms: Option<f64>,
}

/// The settings of `createPool`.
#[napi(object, object_to_js = false)]
#[derive(Debug)]
pub struct PoolInput {
    /// Connection URL with credentials.
    pub url: String,
    /// Replaces what the URL says about TLS.
    pub tls: Option<TlsInput>,
    /// Rows per fetch from the server.
    pub fetch_size: Option<f64>,
    /// Time limit of one server answer; 0 means none.
    pub read_timeout_ms: Option<f64>,
    /// Largest number of lent and idle connections.
    pub max_size: Option<f64>,
    /// Time limit of one acquisition.
    pub acquire_timeout_ms: Option<f64>,
}

/// Treatment of digits beyond the scale of a column.
#[napi(string_enum = "camelCase")]
#[derive(Debug)]
pub enum RoundingInput {
    /// Refuse a value with more digits.
    Exact,
    /// Round to the nearest, ties to even.
    HalfEven,
}

/// Unit of the timestamp columns.
#[napi(string_enum = "camelCase")]
#[derive(Debug)]
pub enum TimestampUnitInput {
    /// Arrow timestamps in nanoseconds.
    Nanosecond,
    /// Arrow timestamps in microseconds.
    Microsecond,
}

/// The options of one query.
#[napi(object, object_to_js = false)]
#[derive(Debug, Default)]
pub struct QueryInput {
    /// Largest number of rows per chunk.
    pub batch_size: Option<f64>,
    /// A larger LOB fails the read.
    pub max_lob_bytes: Option<f64>,
    /// Scale of the columns whose `DECIMAL` has no fixed one.
    pub floating_decimal_scale: Option<f64>,
    /// What happens to digits beyond the scale.
    pub decimal_rounding: Option<RoundingInput>,
    /// Unit of the timestamp columns.
    pub timestamp_unit: Option<TimestampUnitInput>,
}

/// What `connect` needs.
#[derive(Debug)]
pub struct ConnectSettings {
    /// How to open the session.
    pub builder: ConnectSpecBuilder,
    /// Time limit of the connection attempt.
    pub timeout: Duration,
}

/// What `createPool` needs.
#[derive(Debug)]
pub struct PoolSettings {
    /// How to open each session.
    pub builder: ConnectSpecBuilder,
    /// Largest number of lent and idle connections.
    pub max_size: NonZeroUsize,
    /// Time limit of one acquisition.
    pub acquire_timeout: Duration,
}

impl TryFrom<ConnectInput> for ConnectSettings {
    type Error = HanaError;

    fn try_from(input: ConnectInput) -> Result<Self, HanaError> {
        let timeout = timeout("connectTimeoutMs", input.connect_timeout_ms)?;
        Ok(Self {
            builder: builder(
                &input.url,
                input.tls,
                input.fetch_size,
                input.read_timeout_ms,
            )?,
            timeout: timeout.unwrap_or(DEFAULT_CONNECT_TIMEOUT),
        })
    }
}

impl TryFrom<PoolInput> for PoolSettings {
    type Error = HanaError;

    fn try_from(input: PoolInput) -> Result<Self, HanaError> {
        let max_size = input
            .max_size
            .map(|value| positive_u32("maxSize", value))
            .transpose()?
            .map(|value| NonZeroUsize::try_from(value).map_err(|e| internal(&e)))
            .transpose()?;
        let acquire_timeout = timeout("acquireTimeoutMs", input.acquire_timeout_ms)?;
        Ok(Self {
            builder: builder(
                &input.url,
                input.tls,
                input.fetch_size,
                input.read_timeout_ms,
            )?,
            max_size: max_size.unwrap_or(DEFAULT_MAX_SIZE),
            acquire_timeout: acquire_timeout.unwrap_or(DEFAULT_CONNECTION_TIMEOUT),
        })
    }
}

/// The Arrow conversion settings of one query.
pub fn reader_config(input: Option<QueryInput>) -> Result<ReaderConfig, HanaError> {
    let input = input.unwrap_or_default();
    let batch_size = input
        .batch_size
        .map(|value| size("batchSize", value))
        .transpose()?;
    let max_lob_bytes = input
        .max_lob_bytes
        .map(|value| size("maxLobBytes", value))
        .transpose()?;
    let floating = input
        .floating_decimal_scale
        .map(floating_decimal)
        .transpose()?
        .unwrap_or_default();
    let batch = BatchConfig::try_with_batch_size(batch_size.unwrap_or(DEFAULT_BATCH_SIZE))
        .ok_or_else(|| HanaError::programming("batchSize must be positive"))?;
    Ok(ReaderConfig {
        types: ArrowTypeOptions::default()
            .with_floating(floating)
            .with_timestamp_unit(match input.timestamp_unit {
                Some(TimestampUnitInput::Microsecond) => TimestampUnit::Microsecond,
                Some(TimestampUnitInput::Nanosecond) | None => TimestampUnit::Nanosecond,
            }),
        batch: batch
            .max_lob_bytes(max_lob_bytes)
            .decimal_rounding(match input.decimal_rounding {
                Some(RoundingInput::HalfEven) => DecimalRounding::HalfEven,
                Some(RoundingInput::Exact) | None => DecimalRounding::Exact,
            }),
    })
}

fn builder(
    url: &str,
    tls: Option<TlsInput>,
    fetch_size: Option<f64>,
    read_timeout_ms: Option<f64>,
) -> Result<ConnectSpecBuilder, HanaError> {
    let mut builder = ConnectSpecBuilder::from_url(url)?;
    if let Some(tls) = tls {
        builder.tls = Some(tls_mode(tls)?);
    }
    if let Some(value) = fetch_size {
        builder
            .config
            .set_fetch_size(positive_u32("fetchSize", value)?.get());
    }
    if let Some(value) = read_timeout_ms {
        let millis = integer("readTimeoutMs", value, 0, MAX_U32)?;
        builder
            .config
            .set_read_timeout((millis > 0).then(|| Duration::from_millis(millis)));
    }
    Ok(builder)
}

fn tls_mode(input: TlsInput) -> Result<TlsMode, HanaError> {
    let source = match input {
        TlsInput::Insecure => return Ok(TlsMode::Insecure),
        TlsInput::SystemRoots => TrustSource::SystemRoots,
        TlsInput::Certificates { pem } => TrustSource::Pem(parse_pem(pem.as_bytes(), "tls.pem")?),
        TlsInput::Directory { path } => TrustSource::Directory(path.into()),
    };
    Ok(TlsMode::Verify(vec![source]))
}

/// `value` as an integer from `min` to `max`, which is at most `MAX_SAFE_INTEGER`.
fn integer(name: &str, value: f64, min: u64, max: u64) -> Result<u64, HanaError> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "the bounds are at most 2^53 - 1, which f64 holds exactly"
    )]
    let in_range = value.fract() == 0.0 && value >= min as f64 && value <= max as f64;
    if !in_range {
        return Err(HanaError::programming(format!(
            "{name} must be an integer from {min} to {max}"
        )));
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked above to be an integer in an unsigned range"
    )]
    let integer = value as u64;
    Ok(integer)
}

fn positive_u32(name: &str, value: f64) -> Result<NonZeroU32, HanaError> {
    let value = integer(name, value, 1, MAX_U32)?;
    u32::try_from(value)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or_else(|| internal(&name))
}

fn timeout(name: &str, value: Option<f64>) -> Result<Option<Duration>, HanaError> {
    value
        .map(|value| integer(name, value, 1, MAX_U32).map(Duration::from_millis))
        .transpose()
}

fn size(name: &str, value: f64) -> Result<usize, HanaError> {
    let value = integer(name, value, 1, MAX_SAFE_INTEGER)?;
    Ok(usize::try_from(value).unwrap_or(usize::MAX))
}

fn floating_decimal(scale: f64) -> Result<FloatingDecimalType, HanaError> {
    let scale = integer("floatingDecimalScale", scale, 0, MAX_SCALE)?;
    let scale = i8::try_from(scale).map_err(|e| internal(&e))?;
    FloatingDecimalType::decimal128(scale).map_err(|e| HanaError::programming(e.to_string()))
}

fn internal(cause: &dyn std::fmt::Display) -> HanaError {
    HanaError::internal(format!("unreachable option value: {cause}"))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use hdbconnect_session::ErrorKind;

    use super::*;

    const URL: &str = "hdbsql://user:secret@host:30015";

    fn connect_input() -> ConnectInput {
        ConnectInput {
            url: URL.to_string(),
            tls: None,
            fetch_size: None,
            read_timeout_ms: None,
            connect_timeout_ms: None,
        }
    }

    #[test]
    fn integers_are_checked_against_their_range() {
        assert_eq!(integer("n", 1.0, 1, 5).unwrap(), 1);
        assert_eq!(integer("n", -0.0, 0, 5).unwrap(), 0);
        for value in [0.0, 6.0, 1.5, -1.0, f64::NAN, f64::INFINITY] {
            let error = integer("n", value, 1, 5).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Programming, "{value}");
            assert_eq!(error.into_message(), "n must be an integer from 1 to 5");
        }
    }

    #[test]
    fn the_connect_timeout_defaults_and_is_positive() {
        let settings = ConnectSettings::try_from(connect_input()).unwrap();
        assert_eq!(settings.timeout, DEFAULT_CONNECT_TIMEOUT);
        let input = ConnectInput {
            connect_timeout_ms: Some(0.0),
            ..connect_input()
        };
        assert!(ConnectSettings::try_from(input).is_err());
    }

    #[test]
    fn a_tls_option_replaces_what_the_url_says() {
        let input = ConnectInput {
            tls: Some(TlsInput::Insecure),
            ..connect_input()
        };
        let settings = ConnectSettings::try_from(input).unwrap();
        assert_matches!(settings.builder.tls, Some(TlsMode::Insecure));
    }

    #[test]
    fn query_options_default_to_exact_nanoseconds_and_no_decimal_scale() {
        let config = reader_config(None).unwrap();
        assert_eq!(config.types, ArrowTypeOptions::default());
        let input = QueryInput {
            floating_decimal_scale: Some(39.0),
            ..QueryInput::default()
        };
        assert!(reader_config(Some(input)).is_err());
    }
}
