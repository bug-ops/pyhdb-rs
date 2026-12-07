//! Names received from tool calls, validated while they are deserialized.
//!
//! [`Identifier`] and [`QualifiedName`] may be written into SQL text, [`CatalogName`] is
//! only ever bound as a query parameter.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Error;

/// HANA limits identifiers to 127 characters.
const MAX_LENGTH: usize = 127;

/// An identifier that is safe to quote into SQL text.
///
/// ASCII letters, digits, `_`, `$` and `#`, not starting with a digit.
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::Identifier;
///
/// assert!(Identifier::try_from("ORDERS".to_string()).is_ok());
/// assert!(Identifier::try_from("a\"; DROP".to_string()).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct Identifier(String);

impl Identifier {
    /// The identifier as written by the caller.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Identifier {
    type Error = Error;

    fn try_from(name: String) -> Result<Self, Error> {
        let valid = name.len() <= MAX_LENGTH
            && name
                .chars()
                .next()
                .is_some_and(|first| !first.is_ascii_digit())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '#'));
        if valid {
            Ok(Self(name))
        } else {
            Err(Error::InvalidName(format!(
                "'{name}' must be 1-127 characters (a-z, A-Z, 0-9, _, $, #) and not start with a \
                 digit"
            )))
        }
    }
}

impl From<Identifier> for String {
    fn from(identifier: Identifier) -> Self {
        identifier.0
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A procedure name, optionally qualified by its schema (`SCHEMA.PROCEDURE`).
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::QualifiedName;
///
/// let name = QualifiedName::try_from("APP.MOVE".to_string())?;
/// assert_eq!(name.name().as_str(), "MOVE");
/// assert!(QualifiedName::try_from("a.b.c".to_string()).is_err());
/// # Ok::<(), hdbconnect_mcp::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct QualifiedName {
    schema: Option<Identifier>,
    name: Identifier,
}

impl QualifiedName {
    /// The schema part, if the name was qualified.
    #[must_use]
    pub const fn schema(&self) -> Option<&Identifier> {
        self.schema.as_ref()
    }

    /// The object part.
    #[must_use]
    pub const fn name(&self) -> &Identifier {
        &self.name
    }
}

impl TryFrom<String> for QualifiedName {
    type Error = Error;

    fn try_from(qualified: String) -> Result<Self, Error> {
        let (schema, name) = match qualified.split_once('.') {
            Some((schema, name)) => (Some(schema.to_string()), name.to_string()),
            None => (None, qualified),
        };
        Ok(Self {
            schema: schema.map(Identifier::try_from).transpose()?,
            name: Identifier::try_from(name)?,
        })
    }
}

impl From<QualifiedName> for String {
    fn from(qualified: QualifiedName) -> Self {
        qualified.to_string()
    }
}

impl fmt::Display for QualifiedName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(schema) = &self.schema {
            write!(f, "{schema}.")?;
        }
        self.name.fmt(f)
    }
}

/// A catalog object name or pattern that is only bound as a query parameter.
///
/// Any character is allowed, so that names such as calculation views
/// (`sales.models/CV_REVENUE`) can be used. A name in double quotes is matched exactly.
///
/// # Examples
///
/// ```
/// use hdbconnect_mcp::CatalogName;
///
/// assert!(CatalogName::try_from("sales.models/CV".to_string()).is_ok());
/// assert!(CatalogName::try_from(String::new()).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct CatalogName(String);

impl CatalogName {
    /// The name as written by the caller.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The spellings to look up, the preferred one first.
    ///
    /// Unquoted names fold to upper case like in SQL, but an exact match wins.
    pub(crate) fn spellings(&self) -> [String; 2] {
        let quoted = self
            .0
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'));
        quoted.map_or_else(
            || [self.0.clone(), self.0.to_uppercase()],
            |exact| [exact.to_string(), exact.to_string()],
        )
    }
}

impl TryFrom<String> for CatalogName {
    type Error = Error;

    fn try_from(name: String) -> Result<Self, Error> {
        // Quotes around a name are not part of it.
        let length = name.chars().count();
        if name.is_empty() || length > MAX_LENGTH + 2 || name.contains('\0') {
            return Err(Error::InvalidName(format!(
                "a name must be 1-{MAX_LENGTH} characters without NUL"
            )));
        }
        Ok(Self(name))
    }
}

impl From<CatalogName> for String {
    fn from(name: CatalogName) -> Self {
        name.0
    }
}

impl From<Identifier> for CatalogName {
    fn from(identifier: Identifier) -> Self {
        Self(identifier.0)
    }
}

impl fmt::Display for CatalogName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identifier(name: &str) -> bool {
        Identifier::try_from(name.to_string()).is_ok()
    }

    #[test]
    fn identifier_rules() {
        for valid in ["USERS", "my_table", "$system", "#temp", "_SYS_BIC"] {
            assert!(identifier(valid), "{valid}");
        }
        let long = "a".repeat(128);
        for invalid in [
            "",
            "1table",
            "a-b",
            "a.b",
            "a b",
            "a;b",
            "a'b",
            "a\"b",
            long.as_str(),
        ] {
            assert!(!identifier(invalid), "{invalid}");
        }
    }

    #[test]
    fn names_are_bounded_in_length() {
        assert!(identifier(&"a".repeat(127)));
        assert!(!identifier(&"a".repeat(128)));
        let catalog = |length| CatalogName::try_from("a".repeat(length)).is_ok();
        assert!(catalog(129), "127 characters in quotes");
        let name = CatalogName::try_from("a/b".to_string()).unwrap();
        assert_eq!(name.as_str(), "a/b");
        assert!(!catalog(130));
    }

    #[test]
    fn qualified_name_has_at_most_two_parts() {
        let name = QualifiedName::try_from("APP.P".to_string()).unwrap();
        assert_eq!(name.schema().map(Identifier::as_str), Some("APP"));
        assert_eq!(name.to_string(), "APP.P");
        for invalid in ["", "a.b.c", ".p", "s.", "my;proc"] {
            assert!(QualifiedName::try_from(invalid.to_string()).is_err());
        }
    }

    #[test]
    fn invalid_names_fail_deserialization() {
        assert!(serde_json::from_str::<Identifier>("\"x'--\"").is_err());
        assert!(serde_json::from_str::<CatalogName>("\"\"").is_err());
    }

    #[test]
    fn unquoted_names_fold_and_quoted_names_do_not() {
        let spellings = |name: &str| CatalogName::try_from(name.to_string()).unwrap().spellings();
        assert_eq!(spellings("orders"), ["orders", "ORDERS"]);
        assert_eq!(spellings("\"orders\""), ["orders", "orders"]);
    }
}

#[cfg(test)]
mod properties {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn accepted_identifiers_cannot_leave_their_quotes(name in any::<String>()) {
            if let Ok(identifier) = Identifier::try_from(name) {
                prop_assert!(!identifier.as_str().contains(['"', '\'', ';', ' ', '\n', '-', '/']));
            }
        }
    }
}
