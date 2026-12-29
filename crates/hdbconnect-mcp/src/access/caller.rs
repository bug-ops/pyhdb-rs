//! An admitted caller and what it may do.

use std::sync::Arc;

use rmcp::model::JsonObject;
use serde_json::Value;

use crate::cache::CacheScope;
use crate::identifier::{CatalogName, Identifier};
use crate::security::QueryGuard;
use crate::sql::Script;
use crate::{Error, Result};

/// What a caller may do; each level includes the ones before it.
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::AccessLevel;
///
/// assert!(AccessLevel::Read < AccessLevel::Execute);
/// assert!(AccessLevel::Execute < AccessLevel::Write);
/// ```
///
/// The variants are closed: matching them exhaustively is intended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AccessLevel {
    /// Catalog lookups and read-only queries.
    Read,
    /// Stored procedures.
    Execute,
    /// Statements that write.
    Write,
}

/// Whether callers are told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessMode {
    /// Whoever reaches the transport may use every enabled tool.
    Open,
    /// Every call needs a [`Caller`].
    PerCaller,
}

/// The only schema a tenant-bound caller reads, spelled as the database spells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantSchema(Identifier);

impl TenantSchema {
    #[cfg(any(all(feature = "auth", feature = "http"), test))]
    pub(super) const fn new(schema: Identifier) -> Self {
        Self(schema)
    }

    /// The schema name.
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// A caller whose token was verified and admitted.
///
/// It has no `Debug`, so that the subject does not reach the log by accident.
#[derive(Clone)]
pub struct Caller {
    subject: Arc<str>,
    access: AccessLevel,
    tenant: Option<TenantSchema>,
}

impl Caller {
    #[cfg(any(all(feature = "auth", feature = "http"), test))]
    pub(super) const fn new(
        subject: Arc<str>,
        access: AccessLevel,
        tenant: Option<TenantSchema>,
    ) -> Self {
        Self {
            subject,
            access,
            tenant,
        }
    }

    /// The subject of the token.
    #[cfg(feature = "http")]
    pub const fn subject(&self) -> &Arc<str> {
        &self.subject
    }

    #[cfg(all(test, feature = "auth", feature = "http"))]
    pub const fn access(&self) -> AccessLevel {
        self.access
    }

    /// The schema the caller is bound to.
    pub const fn tenant(&self) -> Option<&TenantSchema> {
        self.tenant.as_ref()
    }

    /// The cache entries this caller shares: those of the same subject and rights.
    pub fn cache_scope(&self) -> CacheScope {
        CacheScope::Caller {
            subject: self.subject.to_string(),
            access: self.access,
            tenant: self.tenant.as_ref().map(|tenant| tenant.0.clone()),
        }
    }

    /// Whether this caller may call `tool` with `arguments`.
    pub fn authorize(&self, tool: Tool, arguments: Option<&JsonObject>) -> Result<()> {
        // A statement of the caller can name any schema, so tenants get none.
        let (needed, open_to_tenants) = match tool {
            Tool::Ping
            | Tool::ListSchemas
            | Tool::ListTables
            | Tool::DescribeTable
            | Tool::ListProcedures
            | Tool::DescribeProcedure => (AccessLevel::Read, true),
            Tool::ExecuteSql if reads_only(arguments) => (AccessLevel::Read, false),
            Tool::ExecuteSql | Tool::ExecuteDml => (AccessLevel::Write, false),
            Tool::CallProcedure => (AccessLevel::Execute, true),
        };
        if self.access < needed {
            return Err(Error::AccessDenied(
                "the roles of the token do not allow it",
            ));
        }
        if self.tenant.is_some() && !open_to_tenants {
            return Err(Error::AccessDenied(
                "statements are not available to a caller bound to a tenant schema",
            ));
        }
        Ok(())
    }
}

fn reads_only(arguments: Option<&JsonObject>) -> bool {
    arguments
        .and_then(|arguments| arguments.get("sql"))
        .and_then(Value::as_str)
        .is_some_and(|sql| {
            Script::parse(sql)
                .and_then(|script| script.require_read_only())
                .is_ok()
        })
}

/// The tools, as permissions are granted for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Ping,
    ListSchemas,
    ListTables,
    DescribeTable,
    ExecuteSql,
    ExecuteDml,
    ListProcedures,
    DescribeProcedure,
    CallProcedure,
}

impl Tool {
    const ALL: [Self; 9] = [
        Self::Ping,
        Self::ListSchemas,
        Self::ListTables,
        Self::DescribeTable,
        Self::ExecuteSql,
        Self::ExecuteDml,
        Self::ListProcedures,
        Self::DescribeProcedure,
        Self::CallProcedure,
    ];

    /// What clients call the tool.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ping => "ping",
            Self::ListSchemas => "list_schemas",
            Self::ListTables => "list_tables",
            Self::DescribeTable => "describe_table",
            Self::ExecuteSql => "execute_sql",
            Self::ExecuteDml => "execute_dml",
            Self::ListProcedures => "list_procedures",
            Self::DescribeProcedure => "describe_procedure",
            Self::CallProcedure => "call_procedure",
        }
    }

    /// The tool that clients call `name`.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tool| tool.name() == name)
    }
}

/// The schemas a call may reach: those the server filter allows, and for a tenant-bound
/// caller only its own.
#[derive(Debug, Clone, Copy)]
pub struct SchemaScope<'a> {
    /// The rules of the server.
    pub server: &'a QueryGuard,
    /// The schema of the caller.
    pub tenant: Option<&'a TenantSchema>,
}

impl SchemaScope<'_> {
    /// Check the name a caller asks for, before any database work is done for it.
    pub fn validate_requested(&self, name: &CatalogName) -> Result<()> {
        let spellings = name.spellings();
        self.server.validate_schema(&spellings[0])?;
        match self.tenant {
            Some(tenant) if !spellings.iter().any(|s| s == tenant.as_str()) => {
                Err(Error::SchemaAccessDenied(name.to_string()))
            }
            _ => Ok(()),
        }
    }

    /// Check `schema`, which has to be spelled as the database spells it.
    pub fn validate(&self, schema: &str) -> Result<()> {
        self.server.validate_schema(schema)?;
        match self.tenant {
            Some(tenant) if tenant.as_str() != schema => {
                Err(Error::SchemaAccessDenied(schema.to_string()))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::security::SchemaFilter;

    fn caller(access: AccessLevel, tenant: Option<&str>) -> Caller {
        let tenant = tenant
            .map(|schema| TenantSchema::new(Identifier::try_from(schema.to_string()).unwrap()));
        Caller::new("alice".into(), access, tenant)
    }

    fn allowed(caller: &Caller, sql: &str) -> Vec<Tool> {
        let arguments = json!({ "sql": sql });
        Tool::ALL
            .into_iter()
            .filter(|&tool| caller.authorize(tool, arguments.as_object()).is_ok())
            .collect()
    }

    #[test]
    fn each_level_adds_tools() {
        let read = allowed(&caller(AccessLevel::Read, None), "SELECT 1 FROM DUMMY");
        assert_eq!(read.len(), 7, "{read:?}");
        assert!(!read.contains(&Tool::ExecuteDml) && !read.contains(&Tool::CallProcedure));

        let execute = allowed(&caller(AccessLevel::Execute, None), "DELETE FROM T");
        assert!(execute.contains(&Tool::CallProcedure));
        assert!(!execute.contains(&Tool::ExecuteDml) && !execute.contains(&Tool::ExecuteSql));

        let write = allowed(&caller(AccessLevel::Write, None), "DELETE FROM T");
        assert_eq!(write, Tool::ALL);
    }

    #[test]
    fn a_tenant_gets_no_statements() {
        let tools = allowed(
            &caller(AccessLevel::Write, Some("APP")),
            "SELECT 1 FROM DUMMY",
        );
        assert!(!tools.contains(&Tool::ExecuteSql) && !tools.contains(&Tool::ExecuteDml));
        assert_eq!(tools.len(), 7, "{tools:?}");
    }

    #[test]
    fn a_tenant_reaches_its_schema_as_spelled_only() {
        let filter = SchemaFilter::from_config("whitelist", &["APP".to_string()]).unwrap();
        let guard = QueryGuard::new(Duration::from_secs(1), filter, None);
        let tenant = TenantSchema::new(Identifier::try_from("APP".to_string()).unwrap());
        let scope = SchemaScope {
            server: &guard,
            tenant: Some(&tenant),
        };
        assert!(scope.validate("APP").is_ok());
        for other in ["app", "SYS"] {
            assert!(scope.validate(other).is_err(), "{other}");
        }
    }
}
