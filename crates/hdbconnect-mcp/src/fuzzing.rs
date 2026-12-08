//! Entry points of the fuzz targets; not part of the public API.

use serde_json::{Map, Value};

use crate::call::plan_call;
use crate::sql::Script;
use crate::transport::numbers::{Decimal, is_exact, scan};
use crate::types::{ParameterDirection, ProcedureParameter};
use crate::{CatalogName, QualifiedName};

/// Run every SQL guard on `sql`.
pub fn sql_guards(sql: &str) {
    let Ok(script) = Script::parse(sql) else {
        return;
    };
    let _read_only = script.require_read_only();
    if let Ok(operation) = script.dml_operation() {
        let _where = script.require_where_clause(operation);
    }
}

/// Validate `text` as every kind of name and as the arguments of a procedure call.
pub fn tool_arguments(text: &str) {
    let _qualified = QualifiedName::try_from(text.to_string());
    let _catalog = CatalogName::try_from(text.to_string());
    let Ok(arguments) = serde_json::from_str::<Map<String, Value>>(text) else {
        return;
    };
    let parameters = [ProcedureParameter {
        name: "ID".to_string(),
        position: 1,
        data_type: "INTEGER".to_string(),
        direction: ParameterDirection::In,
        length: None,
        precision: None,
        scale: None,
        has_default: true,
    }];
    let _plan = plan_call("S", "P", &parameters, arguments);
}

/// Check that the number screening sees every number the JSON parser does.
///
/// # Panics
///
/// If the scan rejects a document that parses, or misses one of its numbers.
pub fn json_numbers(input: &[u8]) {
    let mut tokens = Vec::new();
    let scanned = scan(input, |token| {
        tokens.push(Decimal::parse(token));
        is_exact(token)
    });
    let Ok(value) = serde_json::from_slice::<Value>(input) else {
        return;
    };
    let Ok(scanned) = scanned else {
        panic!("the scan rejects a document that parses");
    };
    if scanned.inexact.is_some() {
        return;
    }
    let mut pending = vec![&value];
    while let Some(value) = pending.pop() {
        match value {
            Value::Number(number) => {
                assert!(tokens.contains(&Decimal::parse(&number.to_string())));
            }
            Value::Array(items) => pending.extend(items),
            Value::Object(members) => pending.extend(members.values()),
            Value::Null | Value::Bool(_) | Value::String(_) => {}
        }
    }
}
