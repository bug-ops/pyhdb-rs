//! DB-API column metadata shared by the sync and async cursors.

/// Column description from result set metadata.
#[derive(Debug, Clone)]
pub struct ColumnDescription {
    /// Column name.
    pub name: String,
    /// HANA type code.
    pub type_code: i16,
    /// Display size (optional).
    pub display_size: Option<usize>,
    /// Internal size (optional).
    pub internal_size: Option<usize>,
    /// Precision (for decimals).
    pub precision: Option<i16>,
    /// Scale (for decimals).
    pub scale: Option<i16>,
    /// Whether nullable.
    pub nullable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_column_description_creation() {
        let desc = ColumnDescription {
            name: "test_col".to_string(),
            type_code: 1,
            display_size: Some(10),
            internal_size: Some(8),
            precision: Some(10),
            scale: Some(2),
            nullable: true,
        };

        assert_eq!(desc.name, "test_col");
        assert_eq!(desc.type_code, 1);
        assert_eq!(desc.display_size, Some(10));
        assert_eq!(desc.internal_size, Some(8));
        assert_eq!(desc.precision, Some(10));
        assert_eq!(desc.scale, Some(2));
        assert!(desc.nullable);
    }

    #[test]
    fn test_column_description_clone() {
        let desc = ColumnDescription {
            name: "col".to_string(),
            type_code: 5,
            display_size: None,
            internal_size: None,
            precision: None,
            scale: None,
            nullable: false,
        };

        let cloned = desc.clone();
        assert_eq!(cloned.name, desc.name);
        assert_eq!(cloned.type_code, desc.type_code);
        assert_eq!(cloned.nullable, desc.nullable);
    }
}
