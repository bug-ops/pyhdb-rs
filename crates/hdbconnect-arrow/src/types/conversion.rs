//! Names of HANA driver values for error messages.

use hdbconnect_async::HdbValue;

/// Names the variant of a driver value, so that errors never carry row data.
pub(crate) const fn value_kind(value: &HdbValue<'_>) -> &'static str {
    match value {
        HdbValue::NULL => "NULL",
        HdbValue::TINYINT(_) => "TINYINT",
        HdbValue::SMALLINT(_) => "SMALLINT",
        HdbValue::INT(_) => "INT",
        HdbValue::BIGINT(_) => "BIGINT",
        HdbValue::DECIMAL(_) => "DECIMAL",
        HdbValue::REAL(_) => "REAL",
        HdbValue::DOUBLE(_) => "DOUBLE",
        HdbValue::BINARY(_) => "BINARY",
        HdbValue::BOOLEAN(_) => "BOOLEAN",
        HdbValue::STRING(_) => "STRING",
        HdbValue::DBSTRING(_) => "DBSTRING",
        HdbValue::STR(_) => "STR",
        HdbValue::LONGDATE(_) => "LONGDATE",
        HdbValue::SECONDDATE(_) => "SECONDDATE",
        HdbValue::DAYDATE(_) => "DAYDATE",
        HdbValue::SECONDTIME(_) => "SECONDTIME",
        HdbValue::GEOMETRY(_) => "GEOMETRY",
        HdbValue::POINT(_) => "POINT",
        HdbValue::ARRAY(_) => "ARRAY",
        // The LOB variants depend on the driver features enabled in the build.
        _ => "LOB",
    }
}

#[cfg(test)]
mod tests {
    use hdbconnect_async::HdbValue;

    use super::*;

    #[test]
    fn test_value_kind_names_the_variant_without_the_value() {
        assert_eq!(
            value_kind(&HdbValue::STRING("secret".to_string())),
            "STRING"
        );
        assert_eq!(value_kind(&HdbValue::INT(12345)), "INT");
        assert_eq!(value_kind(&HdbValue::NULL), "NULL");
    }
}
