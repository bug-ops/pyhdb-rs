//! Configuration management
//!
//! Supports configuration loading with precedence: CLI > env > file > defaults

mod builder;
mod dml;
mod env;
mod file;
mod procedure;
mod runtime;

use std::path::Path;

pub use builder::{Config, ConfigBuilder, TelemetryConfig, TransportConfig, TransportMode};
pub use dml::{AllowedOperations, DmlConfig, DmlOperation};
pub use procedure::ProcedureConfig;
pub use runtime::{ReloadResult, ReloadTrigger, RuntimeConfig, RuntimeConfigHolder};

use crate::Result;

/// Load the configuration file and apply the environment on top of it.
///
/// Command line arguments rank above both: apply them to the returned builder.
/// Without an explicit `path` the standard locations are searched.
pub fn load_config(path: Option<&Path>) -> Result<ConfigBuilder> {
    let found = path.map_or_else(file::find_config_file, |p| Some(p.to_path_buf()));

    let mut builder = ConfigBuilder::new();
    if let Some(path) = found {
        tracing::info!("Loading configuration from {}", path.display());
        builder = file::load_from_file(&path, builder)?;
    }

    env::load_from_env(builder)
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
        writeln!(file, r#"url = "hdbsql://user:pass@localhost:30015""#).unwrap();
        writeln!(file, r#"pool_size = 5"#).unwrap();

        let result = load_config(Some(&config_path));
        assert!(result.is_ok());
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
