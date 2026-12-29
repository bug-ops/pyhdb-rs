//! The `[auth]` and `MCP_AUTH_*` settings as they are given; `ConfigBuilder::build` judges them.

use std::collections::HashMap;
use std::fmt;

use serde::Deserialize;

use crate::{ConfigError, Result};

/// A variable with this prefix asks for JWT authentication, whatever its value.
pub(super) const ENV_PREFIX: &str = "MCP_AUTH_";

/// Settings of JWT authentication, not yet checked.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthSettings {
    pub issuer: Option<String>,
    pub audience: Option<String>,
    pub jwks_uri: Option<String>,
    pub clock_skew_secs: Option<u64>,
    pub signature_policy: Option<String>,
    pub tenant_claim: Option<String>,
    pub tenant_schema_prefix: Option<String>,
    pub tenant_schema_suffix: Option<String>,
    pub roles_claim: Option<String>,
    pub read_role: Option<String>,
    pub execute_role: Option<String>,
    pub write_role: Option<String>,
    /// Tenant to schema; only a file can hold a table.
    pub tenants: Option<HashMap<String, String>>,
}

/// Without the values, as a URL can carry credentials.
impl fmt::Debug for AuthSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthSettings").finish_non_exhaustive()
    }
}

impl AuthSettings {
    /// Take over every setting that `file` holds.
    pub(super) fn merge(&mut self, file: Self) {
        let Self {
            issuer,
            audience,
            jwks_uri,
            clock_skew_secs,
            signature_policy,
            tenant_claim,
            tenant_schema_prefix,
            tenant_schema_suffix,
            roles_claim,
            read_role,
            execute_role,
            write_role,
            tenants,
        } = file;
        self.issuer = issuer.or_else(|| self.issuer.take());
        self.audience = audience.or_else(|| self.audience.take());
        self.jwks_uri = jwks_uri.or_else(|| self.jwks_uri.take());
        self.clock_skew_secs = clock_skew_secs.or(self.clock_skew_secs);
        self.signature_policy = signature_policy.or_else(|| self.signature_policy.take());
        self.tenant_claim = tenant_claim.or_else(|| self.tenant_claim.take());
        self.tenant_schema_prefix =
            tenant_schema_prefix.or_else(|| self.tenant_schema_prefix.take());
        self.tenant_schema_suffix =
            tenant_schema_suffix.or_else(|| self.tenant_schema_suffix.take());
        self.roles_claim = roles_claim.or_else(|| self.roles_claim.take());
        self.read_role = read_role.or_else(|| self.read_role.take());
        self.execute_role = execute_role.or_else(|| self.execute_role.take());
        self.write_role = write_role.or_else(|| self.write_role.take());
        self.tenants = tenants.or_else(|| self.tenants.take());
    }

    /// Set the key that the variable `MCP_AUTH_<key>` names; a blank value sets nothing.
    pub(super) fn set_variable(&mut self, key: &str, value: String) -> Result<()> {
        let slot = match key {
            "ISSUER" => &mut self.issuer,
            "AUDIENCE" => &mut self.audience,
            "JWKS_URI" => &mut self.jwks_uri,
            "SIGNATURE_POLICY" => &mut self.signature_policy,
            "TENANT_CLAIM" => &mut self.tenant_claim,
            "TENANT_SCHEMA_PREFIX" => &mut self.tenant_schema_prefix,
            "TENANT_SCHEMA_SUFFIX" => &mut self.tenant_schema_suffix,
            "ROLES_CLAIM" => &mut self.roles_claim,
            "READ_ROLE" => &mut self.read_role,
            "EXECUTE_ROLE" => &mut self.execute_role,
            "WRITE_ROLE" => &mut self.write_role,
            "CLOCK_SKEW_SECS" => {
                if !value.trim().is_empty() {
                    let secs = value.parse().map_err(|_| {
                        ConfigError::unusable(
                            format!("Invalid {ENV_PREFIX}{key}"),
                            "expected a number of seconds",
                        )
                    })?;
                    self.clock_skew_secs = Some(secs);
                }
                return Ok(());
            }
            _ => {
                return Err(ConfigError::unusable(
                    format!("Unknown variable {ENV_PREFIX}{key}"),
                    "see the README for the settings of JWT authentication",
                )
                .into());
            }
        };
        if !value.trim().is_empty() {
            *slot = Some(value);
        }
        Ok(())
    }
}
