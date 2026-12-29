//! The validated JWT settings, and who they admit.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use serde_json::{Map, Value};
use url::Url;

use super::caller::{AccessLevel, Caller, TenantSchema};
use crate::auth::{Issuer, SignaturePolicy};
use crate::config::AuthSettings;
use crate::identifier::Identifier;
use crate::security::SchemaFilter;
use crate::{ConfigError, Result};

const MAX_CLOCK_SKEW_SECS: u64 = 300;
const DEFAULT_CLOCK_SKEW_SECS: u64 = 60;

/// The claims of a verified token.
pub type Claims = Map<String, Value>;

/// The audience that tokens have to name; never empty.
#[derive(Debug, Clone)]
pub struct Audience(String);

impl Audience {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The role that grants each level; at least one level has one.
#[derive(Debug, Clone)]
pub struct RoleMap {
    read: Option<String>,
    execute: Option<String>,
    write: Option<String>,
}

impl RoleMap {
    fn new(read: Option<String>, execute: Option<String>, write: Option<String>) -> Option<Self> {
        (read.is_some() || execute.is_some() || write.is_some()).then_some(Self {
            read,
            execute,
            write,
        })
    }

    /// The highest level any of `roles` grants.
    fn highest(&self, roles: &[&str]) -> Option<AccessLevel> {
        [
            (AccessLevel::Write, &self.write),
            (AccessLevel::Execute, &self.execute),
            (AccessLevel::Read, &self.read),
        ]
        .into_iter()
        .find(|(_, role)| role.as_deref().is_some_and(|role| roles.contains(&role)))
        .map(|(access, _)| access)
    }
}

/// How the tenant claim names a schema.
#[derive(Debug, Clone)]
enum SchemaNames {
    Affixed { prefix: String, suffix: String },
    Lookup(HashMap<String, TenantSchema>),
}

#[derive(Debug, Clone)]
struct Tenants {
    claim: String,
    schemas: SchemaNames,
}

impl Tenants {
    fn schema(&self, claims: &Claims) -> Option<TenantSchema> {
        let tenant = claims.get(&self.claim)?.as_str()?;
        match &self.schemas {
            SchemaNames::Lookup(table) => table.get(tenant).cloned(),
            SchemaNames::Affixed { prefix, suffix } => {
                // Folding the case would let two tenants share a schema.
                let plain = !tenant.is_empty()
                    && tenant
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
                plain
                    .then(|| Identifier::try_from(format!("{prefix}{tenant}{suffix}")).ok())?
                    .map(TenantSchema::new)
            }
        }
    }
}

/// How the server verifies tokens and what they permit, built only from complete settings.
#[derive(Clone)]
pub struct JwtAccess {
    pub(super) issuer: Issuer,
    pub(super) audience: Audience,
    pub(super) jwks_uri: Option<Url>,
    pub(super) clock_skew: Duration,
    pub(super) signature_policy: SignaturePolicy,
    roles_claim: String,
    roles: RoleMap,
    tenants: Option<Tenants>,
}

/// Without the URLs, which can carry credentials.
impl fmt::Debug for JwtAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JwtAccess")
            .field("audience", &self.audience)
            .field("signature_policy", &self.signature_policy)
            .finish_non_exhaustive()
    }
}

/// Rejected settings. Values are not echoed, as a URL can carry credentials.
fn rejected(cause: impl Into<String>) -> crate::Error {
    ConfigError::unusable("Invalid JWT settings ([auth], MCP_AUTH_*)", cause.into()).into()
}

fn given(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

fn required(value: Option<String>, key: &str) -> Result<String> {
    given(value).ok_or_else(|| rejected(format!("{key} is missing")))
}

impl JwtAccess {
    /// Check that `settings` are complete and consistent with the server `filter`.
    pub fn new(settings: AuthSettings, filter: &SchemaFilter) -> Result<Self> {
        let issuer = required(settings.issuer, "issuer")?
            .parse()
            .map_err(|_| rejected("issuer is not a URL"))?;
        let audience = Audience(required(settings.audience, "audience")?);
        let jwks_uri = given(settings.jwks_uri)
            .map(|uri| Url::parse(&uri))
            .transpose()
            .map_err(|_| rejected("jwks_uri is not a URL"))?;
        let skew = settings.clock_skew_secs.unwrap_or(DEFAULT_CLOCK_SKEW_SECS);
        if skew > MAX_CLOCK_SKEW_SECS {
            return Err(rejected(format!(
                "clock_skew_secs may be {MAX_CLOCK_SKEW_SECS} at most"
            )));
        }
        let signature_policy = match given(settings.signature_policy).as_deref() {
            None | Some("any-supported") => SignaturePolicy::AnySupported,
            Some("quantum-resistant-only") => SignaturePolicy::QuantumResistantOnly,
            Some(_) => {
                return Err(rejected(
                    "signature_policy is any-supported or quantum-resistant-only",
                ));
            }
        };
        let roles_claim = required(settings.roles_claim, "roles_claim")?;
        let roles = RoleMap::new(
            given(settings.read_role),
            given(settings.execute_role),
            given(settings.write_role),
        )
        .ok_or_else(|| rejected("read_role, execute_role or write_role is missing"))?;
        let tenants = tenants(
            given(settings.tenant_claim),
            given(settings.tenant_schema_prefix),
            given(settings.tenant_schema_suffix),
            settings.tenants,
            filter,
        )?;
        Ok(Self {
            issuer,
            audience,
            jwks_uri,
            clock_skew: Duration::from_secs(skew),
            signature_policy,
            roles_claim,
            roles,
            tenants,
        })
    }

    /// The caller described by verified `claims`, or `None` if it may not use the server.
    pub(super) fn admit(&self, claims: &Claims, filter: &SchemaFilter) -> Option<Caller> {
        let subject = claims.get("sub")?.as_str()?;
        // ASSUMPTION: a single string names a single role.
        let roles: Vec<&str> = match claims.get(&self.roles_claim)? {
            Value::String(role) => vec![role],
            Value::Array(roles) => roles.iter().filter_map(Value::as_str).collect(),
            _ => return None,
        };
        let access = self.roles.highest(&roles)?;
        let tenant = match &self.tenants {
            None => None,
            Some(tenants) => Some(
                tenants
                    .schema(claims)
                    .filter(|schema| filter.is_allowed(schema.as_str()))?,
            ),
        };
        Some(Caller::new(subject.into(), access, tenant))
    }
}

fn tenants(
    claim: Option<String>,
    prefix: Option<String>,
    suffix: Option<String>,
    lookup: Option<HashMap<String, String>>,
    filter: &SchemaFilter,
) -> Result<Option<Tenants>> {
    let affixed = prefix.is_some() || suffix.is_some();
    let Some(claim) = claim else {
        if affixed || lookup.is_some() {
            return Err(rejected("tenant_claim is missing"));
        }
        return Ok(None);
    };
    let schemas = match lookup {
        Some(_) if affixed => {
            return Err(rejected(
                "[auth.tenants] excludes tenant_schema_prefix and tenant_schema_suffix",
            ));
        }
        Some(table) => SchemaNames::Lookup(
            table
                .into_iter()
                .map(|(tenant, schema)| {
                    let schema = Identifier::try_from(schema)
                        .map_err(|_| rejected("[auth.tenants] holds an invalid schema name"))?;
                    Ok((tenant, TenantSchema::new(schema)))
                })
                .collect::<Result<_>>()?,
        ),
        // Without any of these the claim alone would pick the schema, `SYS` included.
        None if !affixed && !matches!(filter, SchemaFilter::Whitelist(_)) => {
            return Err(rejected(
                "tenant_claim needs tenant_schema_prefix, tenant_schema_suffix, [auth.tenants] \
                 or a schema whitelist",
            ));
        }
        None => SchemaNames::Affixed {
            prefix: prefix.unwrap_or_default(),
            suffix: suffix.unwrap_or_default(),
        },
    };
    Ok(Some(Tenants { claim, schemas }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn settings() -> AuthSettings {
        AuthSettings {
            issuer: Some("https://idp.test".into()),
            audience: Some("mcp".into()),
            roles_claim: Some("roles".into()),
            read_role: Some("reader".into()),
            write_role: Some("writer".into()),
            ..AuthSettings::default()
        }
    }

    fn with_tenants() -> AuthSettings {
        AuthSettings {
            tenant_claim: Some("tenant".into()),
            tenant_schema_prefix: Some("A_".into()),
            ..settings()
        }
    }

    fn admit(settings: AuthSettings, claims: &Value) -> Option<Caller> {
        let filter = SchemaFilter::AllowAll;
        JwtAccess::new(settings, &filter)
            .unwrap()
            .admit(claims.as_object().unwrap(), &filter)
    }

    #[test]
    fn incomplete_or_contradictory_settings_are_refused() {
        type Break = fn(&mut AuthSettings);
        let cases: [(&str, Break); 10] = [
            ("issuer", |s| s.issuer = Some("  ".into())),
            ("audience", |s| s.audience = None),
            ("roles_claim", |s| s.roles_claim = None),
            ("read_role", |s| {
                s.read_role = None;
                s.write_role = None;
            }),
            ("clock_skew_secs", |s| s.clock_skew_secs = Some(301)),
            ("signature_policy", |s| {
                s.signature_policy = Some("none".into());
            }),
            ("jwks_uri", |s| s.jwks_uri = Some("not a url".into())),
            ("tenant_claim", |s| {
                s.tenant_schema_suffix = Some("X".into());
            }),
            ("tenant_claim", |s| s.tenants = Some(HashMap::new())),
            ("tenant_claim needs", |s| s.tenant_claim = Some("t".into())),
        ];
        for (named, break_it) in cases {
            let mut settings = settings();
            break_it(&mut settings);
            let error = JwtAccess::new(settings, &SchemaFilter::AllowAll).unwrap_err();
            assert!(error.to_string().contains(named), "{named}: {error}");
        }

        let mut both = with_tenants();
        both.tenants = Some(HashMap::new());
        assert!(JwtAccess::new(both, &SchemaFilter::AllowAll).is_err());
    }

    #[test]
    fn the_highest_matching_role_counts() {
        let access = |roles: Value| {
            admit(settings(), &json!({"sub": "a", "roles": roles})).map(|c| c.access())
        };
        assert_eq!(
            access(json!(["reader", "writer"])),
            Some(AccessLevel::Write)
        );
        assert_eq!(access(json!("reader")), Some(AccessLevel::Read));
        for none in [json!([]), json!(["Reader"]), json!(1), json!(null)] {
            assert_eq!(access(none.clone()), None, "{none}");
        }
    }

    #[test]
    fn the_tenant_claim_is_not_folded_or_completed() {
        let schema = |tenant: Value| {
            let claims = json!({"sub": "a", "roles": ["reader"], "tenant": tenant});
            admit(with_tenants(), &claims)
                .and_then(|caller| caller.tenant().map(|t| t.as_str().to_string()))
        };
        assert_eq!(schema(json!("ACME_1")).as_deref(), Some("A_ACME_1"));
        for refused in [
            json!("acme"),
            json!(""),
            json!("A.B"),
            json!(7),
            json!(null),
        ] {
            assert_eq!(schema(refused.clone()), None, "{refused}");
        }
        assert!(admit(with_tenants(), &json!({"sub": "a", "roles": ["reader"]})).is_none());
    }

    #[test]
    fn a_tenant_schema_the_server_filter_denies_is_refused() {
        let filter = SchemaFilter::from_config("whitelist", &["ACME".to_string()]).unwrap();
        let settings = AuthSettings {
            tenant_claim: Some("tenant".into()),
            ..settings()
        };
        let access = JwtAccess::new(settings, &filter).unwrap();
        let admitted = |tenant: &str| {
            let claims = json!({"sub": "a", "roles": ["reader"], "tenant": tenant});
            access.admit(claims.as_object().unwrap(), &filter).is_some()
        };
        assert!(admitted("ACME") && !admitted("SYS"));
    }
}
