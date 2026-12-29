//! Configuration management
//!
//! Supports configuration loading with precedence: CLI > env > file > defaults

mod auth;
mod builder;
mod dml;
mod env;
mod file;
mod http;
mod procedure;

use std::path::{Path, PathBuf};

#[cfg(all(feature = "auth", feature = "http"))]
pub(crate) use auth::AuthSettings;
pub(crate) use builder::Redacted;
pub use builder::{
    Config, ConfigBuilder, LogFilter, TelemetryConfig, TransportConfig, TransportMode,
};
#[cfg(feature = "telemetry")]
pub(crate) use builder::{RedactedEndpoint, redacted_endpoint};
pub use dml::{AllowedOperations, DmlConfig, DmlOperation};
pub use http::{CorsOrigin, HttpConfig};
pub use procedure::ProcedureConfig;

use crate::Result;

/// A configuration read from the file and the environment.
#[derive(Debug)]
#[non_exhaustive]
pub struct LoadedConfig {
    /// Builder holding the file and environment layers.
    pub builder: ConfigBuilder,
    /// The configuration file that was read, for the caller to report once it logs.
    pub file: Option<PathBuf>,
}

/// Load the configuration file and apply the environment on top of it.
///
/// Command line arguments rank above both: apply them to the returned builder.
/// Without an explicit `path` the standard locations are searched.
///
/// # Errors
///
/// [`crate::Error::Config`] if the file cannot be read or parsed, holds an unknown key or a
/// key that its location may not set, if a working-directory file would be loaded in place of
/// one with an `[auth]` table, or if an environment variable is invalid.
pub fn load_config(path: Option<&Path>) -> Result<LoadedConfig> {
    let found = match path {
        Some(path) => Some((path.to_path_buf(), file::FileTrust::Operator)),
        None => file::find_config_file()?,
    };

    let builder = match &found {
        Some((path, trust)) => file::load_from_file(path, *trust, ConfigBuilder::new())?,
        None => ConfigBuilder::new(),
    };

    Ok(LoadedConfig {
        builder: env::load_from_env(builder)?,
        file: found.map(|(path, _)| path),
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn test_load_config_no_file() {
        let result = load_config(None);
        assert!(result.is_ok());
    }

    #[test]
    fn test_load_config_from_path_valid() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");

        let mut file = std::fs::File::create(&config_path).unwrap();
        writeln!(file, "[connection]").unwrap();
        writeln!(file, r#"url = "hdbsql://user:pass@localhost:30015""#).unwrap();
        writeln!(file, r"pool_size = 5").unwrap();

        let loaded = load_config(Some(&config_path)).unwrap();
        assert_eq!(loaded.file.as_deref(), Some(config_path.as_path()));
    }

    #[test]
    fn test_load_config_from_path_not_found() {
        let path = Path::new("/nonexistent/config.toml");
        let result = load_config(Some(path));
        assert!(result.is_err());
    }

    #[test]
    fn test_load_config_from_path_invalid_toml() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");

        let mut file = std::fs::File::create(&config_path).unwrap();
        writeln!(file, "not valid toml [[[").unwrap();

        let result = load_config(Some(&config_path));
        assert!(result.is_err());
    }
}
