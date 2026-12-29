//! The names that may be written into SQL text.
//!
//! The Python package and the MCP server put procedure and schema names into statements, so
//! both decide with [`Identifier`] what is safe there.

use std::fmt;
use std::str::FromStr;

/// A name that may be written into SQL text, quoted or not.
///
/// 1 to [`Identifier::MAX_LENGTH`] ASCII letters, digits, `_`, `$` and `#`, not starting with a
/// digit. The case is kept as written; HANA folds an unquoted name to upper case.
///
/// # Examples
///
/// ```
/// use hdbconnect_arrow::Identifier;
///
/// let schema: Identifier = "SALES".parse()?;
/// assert_eq!(schema.as_str(), "SALES");
/// assert!("a\"; DROP".parse::<Identifier>().is_err());
/// # Ok::<(), hdbconnect_arrow::InvalidIdentifier>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Identifier(String);

impl Identifier {
    /// The longest name HANA accepts.
    pub const MAX_LENGTH: usize = 127;

    /// The name as written.
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }

    fn is_valid(name: &str) -> bool {
        name.len() <= Self::MAX_LENGTH
            && name
                .bytes()
                .next()
                .is_some_and(|first| !first.is_ascii_digit())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'#'))
    }
}

impl TryFrom<String> for Identifier {
    type Error = InvalidIdentifier;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if Self::is_valid(&name) {
            Ok(Self(name))
        } else {
            Err(InvalidIdentifier(name))
        }
    }
}

impl FromStr for Identifier {
    type Err = InvalidIdentifier;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::try_from(name.to_owned())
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

/// A name that is no [`Identifier`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidIdentifier(String);

impl fmt::Display for InvalidIdentifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "'{}' must be 1-{} characters (a-z, A-Z, 0-9, _, $, #) and not start with a digit",
            self.0,
            Identifier::MAX_LENGTH
        )
    }
}

impl std::error::Error for InvalidIdentifier {}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_refused_name_is_reported() {
        let error = "a b".parse::<Identifier>().unwrap_err();
        assert_eq!(
            error.to_string(),
            "'a b' must be 1-127 characters (a-z, A-Z, 0-9, _, $, #) and not start with a digit"
        );
    }

    proptest! {
        #[test]
        fn accepted_names_cannot_leave_their_quotes(name in any::<String>()) {
            if let Ok(identifier) = Identifier::try_from(name) {
                prop_assert!(!identifier.as_str().contains(['"', '\'', ';', ' ', '\n', '-', '.']));
            }
        }
    }
}
