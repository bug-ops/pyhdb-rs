//! Entry points of the fuzz targets; not part of the public API.

use serde_json::{Map, Value};

use crate::call::plan_call;
use crate::sql::Script;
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
