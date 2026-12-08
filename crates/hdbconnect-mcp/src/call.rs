//! Turning the JSON arguments of `call_procedure` into a statement with bound values.

use hdbconnect_arrow::{DecimalParameter, float_text_overflows};
use hdbconnect_async::{HdbValue, ParameterDescriptor, TypeId};
use serde_json::{Map, Value};

use crate::types::{ParameterDirection, ProcedureParameter};
use crate::{Error, Result};

/// A `CALL` statement and the values of its input placeholders, in placeholder order.
#[derive(Debug, PartialEq, Eq)]
pub struct CallPlan {
    pub sql: String,
    pub inputs: Vec<(String, Value)>,
}

/// Quote a name for use in SQL text.
pub fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Plan a call that passes the supplied inputs and receives every output.
///
/// A key selects the parameter of exactly that name, otherwise the only parameter
/// that differs in case. `IN` parameters left out keep their default; every `INOUT`
/// parameter needs a value, which may be `null`.
pub fn plan_call(
    schema: &str,
    procedure: &str,
    parameters: &[ProcedureParameter],
    mut supplied: Map<String, Value>,
) -> Result<CallPlan> {
    let mut values: Vec<Option<Value>> = vec![None; parameters.len()];
    for (key, value) in std::mem::take(&mut supplied) {
        let index = find_input(parameters, &key)?;
        if values[index].replace(value).is_some() {
            return Err(Error::ProcedureAmbiguousParameter(key));
        }
    }

    let mut arguments = Vec::new();
    let mut inputs = Vec::new();
    for (parameter, value) in parameters.iter().zip(values) {
        let is_input = parameter.direction != ParameterDirection::Out;
        match value {
            Some(value) => inputs.push((parameter.name.clone(), value)),
            // Leaving it out would lose its output, binding NULL would replace its default.
            None if parameter.direction == ParameterDirection::InOut => {
                return Err(Error::ProcedureMissingInout(parameter.name.clone()));
            }
            None if is_input && parameter.has_default => continue,
            None if is_input => {
                return Err(Error::ProcedureMissingParameter(parameter.name.clone()));
            }
            None => {}
        }
        arguments.push(format!("{} => ?", quoted(&parameter.name)));
    }

    let sql = format!(
        "CALL {}.{}({})",
        quoted(schema),
        quoted(procedure),
        arguments.join(", ")
    );
    Ok(CallPlan { sql, inputs })
}

fn find_input(parameters: &[ProcedureParameter], key: &str) -> Result<usize> {
    let inputs = || {
        parameters
            .iter()
            .enumerate()
            .filter(|(_, p)| p.direction != ParameterDirection::Out)
    };
    if let Some((index, _)) = inputs().find(|(_, p)| p.name == key) {
        return Ok(index);
    }
    let folded = key.to_uppercase();
    let mut matches = inputs().filter(|(_, p)| p.name.to_uppercase() == folded);
    match (matches.next(), matches.next()) {
        (Some((index, _)), None) => Ok(index),
        (Some(_), Some(_)) => Err(Error::ProcedureAmbiguousParameter(key.to_string())),
        (None, _) => Err(Error::ProcedureUnknownParameter(key.to_string())),
    }
}

/// Convert a JSON scalar into the database type of its placeholder.
pub fn bind(
    name: &str,
    value: &Value,
    descriptor: &ParameterDescriptor,
) -> Result<HdbValue<'static>> {
    let invalid = |reason: String| Error::ProcedureInvalidValue {
        name: name.to_string(),
        reason,
    };
    let mut text = match value {
        Value::Null => return Ok(HdbValue::NULL),
        Value::Bool(flag) if descriptor.type_id() == TypeId::BOOLEAN => {
            return Ok(HdbValue::BOOLEAN(*flag));
        }
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(_) | Value::Object(_) => {
            return Err(invalid("arrays and objects cannot be bound".into()));
        }
    };
    if float_text_overflows(descriptor.type_id(), &text) {
        return Err(invalid(format!(
            "number is out of range for {}",
            descriptor.type_id()
        )));
    }
    if let Some(decimal) = DecimalParameter::new(descriptor.type_id(), descriptor.scale()) {
        let fit = decimal.check(&text).map_err(|e| invalid(e.to_string()))?;
        if let Some(replacement) = fit.replacement() {
            text = replacement;
        }
    }
    descriptor
        .parse_value(text)
        .map_err(|e| invalid(crate::DriverError::from(e).to_string()))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use serde_json::json;

    use super::*;

    fn parameter(name: &str, direction: ParameterDirection, default: bool) -> ProcedureParameter {
        ProcedureParameter {
            name: name.to_string(),
            position: 1,
            data_type: "INTEGER".to_string(),
            direction,
            length: None,
            precision: None,
            scale: None,
            has_default: default,
        }
    }

    fn parameters() -> Vec<ProcedureParameter> {
        vec![
            parameter("B_AMOUNT", ParameterDirection::In, false),
            parameter("A_ACCOUNT", ParameterDirection::InOut, false),
            parameter("NOTE", ParameterDirection::In, true),
            parameter("TOTAL", ParameterDirection::Out, false),
        ]
    }

    fn plan(arguments: Value) -> Result<CallPlan> {
        let Value::Object(map) = arguments else {
            unreachable!("tests pass objects")
        };
        plan_call("S", "P", &parameters(), map)
    }

    #[test]
    fn values_are_matched_by_name_and_never_written_into_sql() {
        let planned = plan(json!({"a_account": "x'; --", "B_AMOUNT": 5})).unwrap();
        assert_eq!(
            planned.sql,
            r#"CALL "S"."P"("B_AMOUNT" => ?, "A_ACCOUNT" => ?, "TOTAL" => ?)"#
        );
        assert_eq!(
            planned.inputs,
            [
                ("B_AMOUNT".to_string(), json!(5)),
                ("A_ACCOUNT".to_string(), json!("x'; --"))
            ]
        );
    }

    #[test]
    fn wrong_arguments_are_rejected() {
        assert_matches!(
            plan(json!({"B_AMOUNT": 1})),
            Err(Error::ProcedureMissingInout(name)) if name == "A_ACCOUNT"
        );
        assert_matches!(
            plan(json!({"B_AMOUNT": 1, "A_ACCOUNT": 2, "NOPE": 3})),
            Err(Error::ProcedureUnknownParameter(_))
        );
        assert_matches!(
            plan(json!({"TOTAL": 1})),
            Err(Error::ProcedureUnknownParameter(_))
        );
        assert_matches!(
            plan(json!({"B_AMOUNT": 1, "b_amount": 2, "A_ACCOUNT": 3})),
            Err(Error::ProcedureAmbiguousParameter(_))
        );
    }

    #[test]
    fn keys_matching_two_parameters_only_by_case_are_ambiguous() {
        let two = [
            parameter("Id", ParameterDirection::In, true),
            parameter("ID", ParameterDirection::In, true),
        ];
        assert_eq!(find_input(&two, "ID").unwrap(), 1);
        assert_matches!(
            find_input(&two, "id"),
            Err(Error::ProcedureAmbiguousParameter(_))
        );
    }

    #[test]
    fn in_parameters_without_a_default_are_required() {
        assert_matches!(
            plan(json!({"A_ACCOUNT": 1})),
            Err(Error::ProcedureMissingParameter(name)) if name == "B_AMOUNT"
        );
    }

    #[test]
    fn outputs_are_received_even_if_they_declare_a_default() {
        let declared = [parameter("TOTAL", ParameterDirection::Out, true)];
        let planned = plan_call("S", "P", &declared, Map::new()).unwrap();
        assert_eq!(planned.sql, r#"CALL "S"."P"("TOTAL" => ?)"#);
    }

    #[test]
    fn names_are_quoted() {
        assert_eq!(quoted(r#"a"b"#), r#""a""b""#);
    }

    #[test]
    fn every_inout_parameter_needs_a_value_which_may_be_null() {
        for has_default in [false, true] {
            let declared = [parameter("COUNTER", ParameterDirection::InOut, has_default)];
            let error = plan_call("S", "P", &declared, Map::new()).unwrap_err();
            let message = error.to_string();
            assert!(
                message.contains("COUNTER") && message.contains("null"),
                "{message}"
            );

            let supplied = Map::from_iter([("counter".to_string(), Value::Null)]);
            let planned = plan_call("S", "P", &declared, supplied).unwrap();
            assert_eq!(planned.inputs, vec![("COUNTER".to_string(), Value::Null)]);
        }
    }
}

#[cfg(test)]
mod properties {
    use proptest::prelude::*;

    use super::*;

    fn input(name: String) -> ProcedureParameter {
        ProcedureParameter {
            name,
            position: 1,
            data_type: "NVARCHAR".to_string(),
            direction: ParameterDirection::In,
            length: None,
            precision: None,
            scale: None,
            has_default: false,
        }
    }

    proptest! {
        #[test]
        fn values_never_reach_the_statement_text(name in any::<String>(), value in any::<String>()) {
            let parameters = [input(name.clone())];
            let supplied = Map::from_iter([(name.clone(), Value::String(value.clone()))]);
            let planned = plan_call("S", "P", &parameters, supplied).unwrap();
            prop_assert_eq!(planned.sql, format!("CALL \"S\".\"P\"({} => ?)", quoted(&name)));
            prop_assert_eq!(planned.inputs, vec![(name, Value::String(value))]);
        }
    }
}
