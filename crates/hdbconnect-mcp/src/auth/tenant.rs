//! Tenant resolution and schema mapping

use serde_json::Value;

use super::claims::JwtClaims;
use super::config::{SchemaMappingStrategy, TenantConfig};
use super::error::{AuthError, Result};
use crate::security::SchemaFilter;

/// Tenant resolver
#[derive(Debug, Clone)]
pub struct TenantResolver {
    config: TenantConfig,
}

impl TenantResolver {
    /// A resolver applying `config`.
    #[must_use]
    pub const fn new(config: TenantConfig) -> Self {
        Self { config }
    }

    /// The schema of the tenant named by the claim [`TenantConfig::tenant_claim`].
    ///
    /// Returns `None` only if multi-tenancy is off. A token without the claim gets
    /// [`TenantConfig::default_schema`].
    ///
    /// # Errors
    ///
    /// Returns [`AuthError::MissingTenantClaim`] if the claim is missing and there is no default
    /// schema, or if the claim is not a non-empty string, and [`AuthError::UnknownTenant`] if the
    /// lookup table does not list the tenant.
    pub fn resolve(&self, claims: &JwtClaims) -> Result<Option<String>> {
        if !self.config.enabled {
            return Ok(None);
        }

        let schema = match self.tenant_id(claims)? {
            Some(tenant_id) => self.map_to_schema(tenant_id)?,
            None => self
                .config
                .default_schema
                .clone()
                .ok_or(AuthError::MissingTenantClaim)?,
        };

        Ok(Some(schema))
    }

    /// The tenant the token names, or `None` if it has no tenant claim.
    pub(super) fn tenant_id<'a>(&self, claims: &'a JwtClaims) -> Result<Option<&'a str>> {
        match claims.claim(&self.config.tenant_claim) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(tenant_id)) if !tenant_id.is_empty() => Ok(Some(tenant_id)),
            Some(_) => Err(AuthError::MissingTenantClaim),
        }
    }

    fn map_to_schema(&self, tenant_id: &str) -> Result<String> {
        Ok(match &self.config.schema_mapping {
            SchemaMappingStrategy::Direct => tenant_id.to_uppercase(),
            SchemaMappingStrategy::Prefix(prefix) => format!("{prefix}_{tenant_id}").to_uppercase(),
            SchemaMappingStrategy::Suffix(suffix) => format!("{tenant_id}_{suffix}").to_uppercase(),
            SchemaMappingStrategy::Lookup(map) => map
                .get(tenant_id)
                .cloned()
                .ok_or(AuthError::UnknownTenant)?,
        })
    }
}

/// The schema filter for one caller.
///
/// A tenant reaches its own schema and only if `server_filter` allows it as well, so the result
/// may allow nothing. Admins and callers without a tenant schema get `server_filter`.
#[must_use]
pub fn effective_schema_filter(
    server_filter: &SchemaFilter,
    tenant_schema: Option<&str>,
    is_admin: bool,
) -> SchemaFilter {
    match tenant_schema {
        Some(schema) if !is_admin => SchemaFilter::Whitelist(
            server_filter
                .is_allowed(schema)
                .then(|| schema.to_uppercase())
                .into_iter()
                .collect(),
        ),
        _ => server_filter.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::collections::HashMap;

    use super::*;

    #[expect(
        clippy::option_if_let_else,
        reason = "two multi-line fixtures read better as branches"
    )]
    fn create_claims(tenant_id: Option<&str>) -> JwtClaims {
        let json = if let Some(tid) = tenant_id {
            format!(
                r#"{{
                    "sub": "user123",
                    "iss": "https://auth.example.com",
                    "exp": 1700000000,
                    "tenant_id": "{tid}"
                }}"#
            )
        } else {
            r#"{
                "sub": "user123",
                "iss": "https://auth.example.com",
                "exp": 1700000000
            }"#
            .to_string()
        };
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn test_resolve_disabled() {
        let resolver = TenantResolver::new(TenantConfig {
            enabled: false,
            ..Default::default()
        });
        let claims = create_claims(Some("tenant1"));
        let result = resolver.resolve(&claims).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_resolve_direct_mapping() {
        let resolver = TenantResolver::new(TenantConfig {
            enabled: true,
            schema_mapping: SchemaMappingStrategy::Direct,
            ..Default::default()
        });
        let claims = create_claims(Some("tenant1"));
        let result = resolver.resolve(&claims).unwrap();
        assert_eq!(result, Some("TENANT1".to_string()));
    }

    #[test]
    fn test_resolve_prefix_mapping() {
        let resolver = TenantResolver::new(TenantConfig {
            enabled: true,
            schema_mapping: SchemaMappingStrategy::Prefix("APP".to_string()),
            ..Default::default()
        });
        let claims = create_claims(Some("tenant1"));
        let result = resolver.resolve(&claims).unwrap();
        assert_eq!(result, Some("APP_TENANT1".to_string()));
    }

    #[test]
    fn test_resolve_suffix_mapping() {
        let resolver = TenantResolver::new(TenantConfig {
            enabled: true,
            schema_mapping: SchemaMappingStrategy::Suffix("DATA".to_string()),
            ..Default::default()
        });
        let claims = create_claims(Some("tenant1"));
        let result = resolver.resolve(&claims).unwrap();
        assert_eq!(result, Some("TENANT1_DATA".to_string()));
    }

    #[test]
    fn test_resolve_lookup_mapping() {
        let mut map = HashMap::new();
        map.insert("tenant1".to_string(), "CUSTOM_SCHEMA".to_string());

        let resolver = TenantResolver::new(TenantConfig {
            enabled: true,
            schema_mapping: SchemaMappingStrategy::Lookup(map),
            ..Default::default()
        });
        let claims = create_claims(Some("tenant1"));
        let result = resolver.resolve(&claims).unwrap();
        assert_eq!(result, Some("CUSTOM_SCHEMA".to_string()));
    }

    #[test]
    fn lookup_refuses_an_unlisted_tenant() {
        let resolver = TenantResolver::new(TenantConfig {
            enabled: true,
            schema_mapping: SchemaMappingStrategy::Lookup(HashMap::new()),
            ..Default::default()
        });
        let claims = create_claims(Some("unknown_tenant"));
        assert_matches!(resolver.resolve(&claims), Err(AuthError::UnknownTenant));
    }

    #[test]
    fn test_resolve_missing_claim_with_default() {
        let resolver = TenantResolver::new(TenantConfig {
            enabled: true,
            default_schema: Some("DEFAULT".to_string()),
            ..Default::default()
        });
        let claims = create_claims(None);
        let result = resolver.resolve(&claims).unwrap();
        assert_eq!(result, Some("DEFAULT".to_string()));
    }

    #[test]
    fn test_resolve_missing_claim_without_default() {
        let resolver = TenantResolver::new(TenantConfig {
            enabled: true,
            ..Default::default()
        });
        let claims = create_claims(None);
        let result = resolver.resolve(&claims);
        assert_matches!(result, Err(AuthError::MissingTenantClaim));
    }

    fn claims_from(extra: &Value) -> JwtClaims {
        let mut claims = serde_json::json!({"sub": "u", "iss": "i", "exp": 1});
        claims
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        // From text, as a token payload is read.
        serde_json::from_str(&claims.to_string()).unwrap()
    }

    #[test]
    fn the_configured_claim_names_the_tenant() {
        for (claim, token) in [
            ("org", serde_json::json!({"org": "a", "tenant_id": "b"})),
            ("email", serde_json::json!({"email": "a"})),
            ("sub", serde_json::json!({"sub": "a"})),
        ] {
            let claims = claims_from(&token);
            let resolver = TenantResolver::new(TenantConfig {
                enabled: true,
                tenant_claim: claim.to_string(),
                ..Default::default()
            });
            assert_eq!(resolver.resolve(&claims).unwrap(), Some("A".to_string()));
        }
    }

    #[test]
    fn an_unusable_claim_does_not_fall_back_to_the_default() {
        let resolver = TenantResolver::new(TenantConfig {
            enabled: true,
            tenant_claim: "org".to_string(),
            default_schema: Some("DEFAULT".to_string()),
            ..Default::default()
        });

        for org in [
            serde_json::json!(""),
            serde_json::json!(7),
            serde_json::json!(["a"]),
        ] {
            let claims = claims_from(&serde_json::json!({"org": org}));
            assert_matches!(
                resolver.resolve(&claims),
                Err(AuthError::MissingTenantClaim)
            );
        }
        let claims = claims_from(&serde_json::json!({"org": null}));
        assert_eq!(
            resolver.resolve(&claims).unwrap(),
            Some("DEFAULT".to_string())
        );
    }

    #[test]
    fn the_default_schema_is_not_mapped() {
        let resolver = TenantResolver::new(TenantConfig {
            enabled: true,
            schema_mapping: SchemaMappingStrategy::Lookup(HashMap::new()),
            default_schema: Some("SHARED".to_string()),
            ..Default::default()
        });

        let claims = claims_from(&serde_json::json!({}));
        assert_eq!(
            resolver.resolve(&claims).unwrap(),
            Some("SHARED".to_string())
        );
    }

    #[test]
    fn the_server_filter_still_applies_to_a_tenant() {
        let names = |schema: &str| std::iter::once(schema.to_string()).collect();

        for server_filter in [
            SchemaFilter::Blacklist(names("TENANT1")),
            SchemaFilter::Whitelist(names("OTHER")),
        ] {
            let filter = effective_schema_filter(&server_filter, Some("tenant1"), false);
            assert!(!filter.is_allowed("TENANT1"));
            assert!(!filter.is_allowed("OTHER"));
        }

        let server_filter = SchemaFilter::Blacklist(names("SYS"));
        let filter = effective_schema_filter(&server_filter, Some("tenant1"), false);
        assert!(filter.is_allowed("TENANT1"));
        assert!(!filter.is_allowed("OTHER"));
    }

    #[test]
    fn test_effective_schema_filter_admin_bypass() {
        let server_filter = SchemaFilter::AllowAll;
        let result = effective_schema_filter(&server_filter, Some("TENANT1"), true);
        assert_matches!(result, SchemaFilter::AllowAll);
    }

    #[test]
    fn test_effective_schema_filter_tenant_isolation() {
        let server_filter = SchemaFilter::AllowAll;
        let result = effective_schema_filter(&server_filter, Some("TENANT1"), false);

        match result {
            SchemaFilter::Whitelist(schemas) => {
                assert!(schemas.contains("TENANT1"));
                assert_eq!(schemas.len(), 1);
            }
            _ => panic!("Expected Whitelist filter"),
        }
    }

    #[test]
    fn test_effective_schema_filter_no_tenant() {
        let server_filter = SchemaFilter::AllowAll;
        let result = effective_schema_filter(&server_filter, None, false);
        assert_matches!(result, SchemaFilter::AllowAll);
    }
}
