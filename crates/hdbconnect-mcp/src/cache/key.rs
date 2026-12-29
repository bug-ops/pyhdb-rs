//! Cache keys: whose data an entry holds and what was asked for.

use std::fmt;

use crate::access::AccessLevel;
use crate::identifier::Identifier;

/// Cache key namespace for tool categorization
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CacheNamespace {
    /// Schema list cache
    SchemaList,
    /// Table metadata
    TableSchema,
    /// Table list cache
    TableList,
    /// Procedure metadata
    ProcedureSchema,
    /// Procedure list cache
    ProcedureList,
    /// Query results
    QueryResult,
    /// Custom namespace for extensions
    Custom,
}

impl CacheNamespace {
    /// Name of the namespace in logs and metric labels.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::SchemaList => "schema_list",
            Self::TableSchema => "tbl_schema",
            Self::TableList => "tbl_list",
            Self::ProcedureSchema => "proc_schema",
            Self::ProcedureList => "proc_list",
            Self::QueryResult => "query",
            Self::Custom => "custom",
        }
    }
}

/// Whose data an entry holds. Keys of different scopes never match.
#[derive(Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CacheScope {
    /// Callers that are not told apart.
    Shared,
    /// One authenticated user.
    User(String),
    /// One authenticated caller, under the rights it is served with.
    Caller {
        /// Subject of the token.
        subject: String,
        /// What the caller may do.
        access: AccessLevel,
        /// The only schema the caller may read, if it is bound to a tenant.
        tenant: Option<Identifier>,
    },
}

impl fmt::Debug for CacheScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Shared => "Shared",
            Self::User(_) => "User(..)",
            Self::Caller { .. } => "Caller { .. }",
        })
    }
}

/// What was asked for, compared verbatim.
#[derive(Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CacheEntry {
    /// The list of schemas.
    SchemaList,
    /// The tables of a schema.
    TableList {
        /// Schema as requested by the caller.
        schema: Option<String>,
    },
    /// The columns of a table.
    TableSchema {
        /// Schema as requested by the caller.
        schema: Option<String>,
        /// Table name.
        table: String,
    },
    /// The procedures of a schema.
    ProcedureList {
        /// Schema as requested by the caller.
        schema: Option<String>,
        /// Name filter.
        pattern: Option<String>,
    },
    /// The parameters of a procedure.
    ProcedureSchema {
        /// Schema as requested by the caller.
        schema: Option<String>,
        /// Procedure name.
        procedure: String,
    },
    /// The rows of a statement.
    Query {
        /// The whole statement text, so that two statements cannot share an entry.
        sql: String,
        /// Row limit the result was read with.
        limit: Option<u32>,
    },
    /// Anything an application embedding the server wants to cache.
    Custom {
        /// Name of the entry.
        identifier: String,
        /// Variant of the entry.
        variant: Option<String>,
    },
}

impl CacheEntry {
    const fn namespace(&self) -> CacheNamespace {
        match self {
            Self::SchemaList => CacheNamespace::SchemaList,
            Self::TableList { .. } => CacheNamespace::TableList,
            Self::TableSchema { .. } => CacheNamespace::TableSchema,
            Self::ProcedureList { .. } => CacheNamespace::ProcedureList,
            Self::ProcedureSchema { .. } => CacheNamespace::ProcedureSchema,
            Self::Query { .. } => CacheNamespace::QueryResult,
            Self::Custom { .. } => CacheNamespace::Custom,
        }
    }
}

impl fmt::Debug for CacheEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.namespace())
    }
}

/// Structured cache key: equal keys mean equal scope and equal request.
///
/// A backend that stores keys outside the process encodes [`scope`](Self::scope) and
/// [`entry`](Self::entry). Neither [`Display`](fmt::Display) nor [`Debug`](fmt::Debug)
/// shows them, because they hold user names and statement text.
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::cache::{CacheEntry, CacheKey, CacheScope};
///
/// let entry = CacheEntry::Query {
///     sql: "SELECT * FROM PAYROLL".to_owned(),
///     limit: Some(10),
/// };
/// let key = CacheKey::new(CacheScope::User("alice".to_owned()), entry);
/// assert_eq!(key.to_string(), "query");
/// assert!(!format!("{key:?}").contains("PAYROLL"));
/// ```
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    scope: CacheScope,
    entry: CacheEntry,
}

impl CacheKey {
    /// Key of `entry` as seen by `scope`.
    #[must_use]
    pub const fn new(scope: CacheScope, entry: CacheEntry) -> Self {
        Self { scope, entry }
    }

    /// Whose data the key stands for.
    #[must_use]
    pub const fn scope(&self) -> &CacheScope {
        &self.scope
    }

    /// What was asked for.
    #[must_use]
    pub const fn entry(&self) -> &CacheEntry {
        &self.entry
    }

    /// Get the namespace of this key
    #[must_use]
    pub const fn namespace(&self) -> CacheNamespace {
        self.entry.namespace()
    }

    /// Bytes of text the key keeps in memory.
    #[cfg(feature = "cache")]
    pub(super) fn text_len(&self) -> usize {
        let len = |text: &Option<String>| text.as_ref().map_or(0, String::len);
        let scope = match &self.scope {
            CacheScope::Shared => 0,
            CacheScope::User(user) => user.len(),
            CacheScope::Caller {
                subject, tenant, ..
            } => subject.len() + tenant.as_ref().map_or(0, |t| t.as_str().len()),
        };
        let entry = match &self.entry {
            CacheEntry::SchemaList => 0,
            CacheEntry::TableList { schema } => len(schema),
            CacheEntry::TableSchema { schema, table } => len(schema) + table.len(),
            CacheEntry::ProcedureList { schema, pattern } => len(schema) + len(pattern),
            CacheEntry::ProcedureSchema { schema, procedure } => len(schema) + procedure.len(),
            CacheEntry::Query { sql, .. } => sql.len(),
            CacheEntry::Custom {
                identifier,
                variant,
            } => identifier.len() + len(variant),
        };
        scope + entry
    }
}

impl fmt::Debug for CacheKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CacheKey")
            .field("namespace", &self.namespace())
            .finish_non_exhaustive()
    }
}

impl fmt::Display for CacheKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.namespace().as_str())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn table(name: &str) -> CacheKey {
        let entry = CacheEntry::TableSchema {
            schema: Some("test".to_owned()),
            table: name.to_owned(),
        };
        CacheKey::new(CacheScope::Shared, entry)
    }

    fn query(sql: &str, limit: Option<u32>, user: &str) -> CacheKey {
        let entry = CacheEntry::Query {
            sql: sql.to_owned(),
            limit,
        };
        CacheKey::new(CacheScope::User(user.to_owned()), entry)
    }

    #[test]
    fn callers_share_entries_only_with_equal_rights() {
        let tenant = |name: &str| Identifier::try_from(name.to_owned()).ok();
        let key = |subject: &str, access, tenant: Option<Identifier>| {
            let scope = CacheScope::Caller {
                subject: subject.to_owned(),
                access,
                tenant,
            };
            CacheKey::new(scope, CacheEntry::SchemaList)
        };
        let read = key("a", AccessLevel::Read, tenant("A"));
        assert_eq!(read, key("a", AccessLevel::Read, tenant("A")));
        for other in [
            key("b", AccessLevel::Read, tenant("A")),
            key("a", AccessLevel::Write, tenant("A")),
            key("a", AccessLevel::Read, tenant("B")),
            key("a", AccessLevel::Read, None),
        ] {
            assert_ne!(read, other);
        }
    }

    #[test]
    fn keys_match_only_for_equal_scope_statement_and_limit() {
        let key = query("SELECT 1", Some(1), "a");
        assert_eq!(key, query("SELECT 1", Some(1), "a"));
        for other in [
            query("SELECT 2", Some(1), "a"),
            query("select 1", Some(1), "a"),
            query("SELECT 1", None, "a"),
            query("SELECT 1", Some(1), "b"),
        ] {
            assert_ne!(key, other);
        }
    }

    #[test]
    fn keys_of_different_entries_never_match() {
        let schema = Some("test".to_owned());
        let procedure = CacheEntry::ProcedureSchema {
            schema,
            procedure: "users".to_owned(),
        };
        assert_ne!(table("users"), CacheKey::new(CacheScope::Shared, procedure));
        assert_ne!(table("users"), table("USERS"));
    }

    #[test]
    fn neither_display_nor_debug_shows_the_statement_or_the_user() {
        let key = query("SELECT secret FROM t", None, "alice");
        for text in [key.to_string(), format!("{key:?}")] {
            assert!(
                !text.contains("secret") && !text.contains("alice"),
                "{text}"
            );
        }
    }

    #[test]
    fn test_namespace_as_str() {
        assert_eq!(CacheNamespace::SchemaList.as_str(), "schema_list");
        assert_eq!(CacheNamespace::TableSchema.as_str(), "tbl_schema");
        assert_eq!(CacheNamespace::TableList.as_str(), "tbl_list");
        assert_eq!(CacheNamespace::ProcedureSchema.as_str(), "proc_schema");
        assert_eq!(CacheNamespace::ProcedureList.as_str(), "proc_list");
        assert_eq!(CacheNamespace::QueryResult.as_str(), "query");
        assert_eq!(CacheNamespace::Custom.as_str(), "custom");
    }
}
