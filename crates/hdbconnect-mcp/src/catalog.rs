//! Reading the HANA system views. Every name is bound as a query parameter.

use hdbconnect_async::{HdbValue, Row};
use serde::de::DeserializeOwned;

use crate::constants::SQL_TRUE;
use crate::helpers::take_rows;
use crate::identifier::CatalogName;
use crate::pool::SessionLease;
use crate::security::QueryGuard;
use crate::types::{
    ColumnInfo, ParameterDirection, ProcedureInfo, ProcedureParameter, RelationKind, TableInfo,
    TableSchema,
};
use crate::{Error, Result};

const SCHEMAS: &str = "SELECT SCHEMA_NAME FROM SYS.SCHEMAS ORDER BY SCHEMA_NAME";

const MATCHING_SCHEMAS: &str =
    "SELECT SCHEMA_NAME FROM SYS.SCHEMAS WHERE SCHEMA_NAME IN (?, ?) ORDER BY SCHEMA_NAME";

const CURRENT_SCHEMA: &str = "SELECT CURRENT_SCHEMA FROM DUMMY";

const RELATIONS: &str = "SELECT TABLE_NAME AS NAME, 'TABLE' AS KIND, TABLE_TYPE FROM SYS.TABLES \
     WHERE SCHEMA_NAME = ? UNION ALL SELECT VIEW_NAME, 'VIEW', VIEW_TYPE FROM SYS.VIEWS \
     WHERE SCHEMA_NAME = ? ORDER BY 1";

const COLUMNS: &str = "SELECT SCHEMA_NAME, TABLE_NAME, COLUMN_NAME, DATA_TYPE_NAME, IS_NULLABLE, \
     POSITION FROM SYS.TABLE_COLUMNS WHERE SCHEMA_NAME IN (?, ?) AND TABLE_NAME IN (?, ?) \
     UNION ALL SELECT SCHEMA_NAME, VIEW_NAME, COLUMN_NAME, DATA_TYPE_NAME, IS_NULLABLE, POSITION \
     FROM SYS.VIEW_COLUMNS WHERE SCHEMA_NAME IN (?, ?) AND VIEW_NAME IN (?, ?) ORDER BY 6";

const PROCEDURES: &str = "SELECT PROCEDURE_NAME, SCHEMA_NAME, PROCEDURE_TYPE, IS_READ_ONLY \
     FROM SYS.PROCEDURES WHERE SCHEMA_NAME = ? ORDER BY PROCEDURE_NAME";

const PROCEDURES_LIKE: &str = "SELECT PROCEDURE_NAME, SCHEMA_NAME, PROCEDURE_TYPE, IS_READ_ONLY \
     FROM SYS.PROCEDURES WHERE SCHEMA_NAME = ? AND PROCEDURE_NAME LIKE ? ORDER BY PROCEDURE_NAME";

const MATCHING_PROCEDURES: &str = "SELECT PROCEDURE_NAME FROM SYS.PROCEDURES \
     WHERE SCHEMA_NAME = ? AND PROCEDURE_NAME IN (?, ?)";

const PROCEDURE_SYNONYMS: &str = "SELECT SCHEMA_NAME, SYNONYM_NAME, OBJECT_SCHEMA, OBJECT_NAME \
     FROM SYS.SYNONYMS WHERE SCHEMA_NAME IN (?, ?) AND SYNONYM_NAME IN (?, ?) \
     AND OBJECT_TYPE = 'PROCEDURE'";

/// Owner of the synonyms that every schema sees.
const PUBLIC: &str = "PUBLIC";

const PROCEDURE_PARAMETERS: &str = "SELECT PARAMETER_NAME, POSITION, DATA_TYPE_NAME, \
     PARAMETER_TYPE, LENGTH, PRECISION, SCALE, HAS_DEFAULT_VALUE FROM SYS.PROCEDURE_PARAMETERS \
     WHERE SCHEMA_NAME = ? AND PROCEDURE_NAME = ? ORDER BY POSITION";

/// Catalog queries over one session.
pub struct Catalog<'a> {
    pub conn: &'a SessionLease,
    pub guard: &'a QueryGuard,
}

impl Catalog<'_> {
    async fn rows(&self, sql: &str, params: Vec<String>, max: usize) -> Result<Vec<Row>> {
        self.conn.limit_fetch(max).await;
        let request = async {
            let result_set = if params.is_empty() {
                self.conn.query(sql).await?
            } else {
                let mut statement = self.conn.prepare(sql).await?;
                let values = params.into_iter().map(HdbValue::STRING).collect();
                statement.execute_row(values).await?.into_result_set()?
            };
            take_rows(result_set, max).await
        };
        self.conn.run(self.guard.execute(request)).await
    }

    async fn typed<T: DeserializeOwned>(
        &self,
        sql: &str,
        params: Vec<String>,
        max: usize,
    ) -> Result<Vec<T>> {
        self.rows(sql, params, max)
            .await?
            .into_iter()
            .map(|row| row.try_into().map_err(Error::from))
            .collect()
    }

    /// The schema a call refers to: the requested one, spelled as it exists, or the
    /// session's current schema. Fails if the schema filter denies it.
    pub async fn schema(&self, requested: Option<&CatalogName>) -> Result<String> {
        let schema = if let Some(name) = requested {
            self.existing_schema(name).await?
        } else {
            self.current_schema().await?
        };
        self.guard.validate_schema(&schema)?;
        Ok(schema)
    }

    async fn existing_schema(&self, name: &CatalogName) -> Result<String> {
        let [exact, folded] = name.spellings();
        if exact == folded {
            return Ok(exact);
        }
        let params = vec![exact.clone(), folded.clone()];
        let found: Vec<String> = self.typed(MATCHING_SCHEMAS, params, usize::MAX).await?;
        Ok(if found.contains(&exact) {
            exact
        } else {
            folded
        })
    }

    pub async fn current_schema(&self) -> Result<String> {
        self.typed(CURRENT_SCHEMA, Vec::new(), 1)
            .await?
            .pop()
            .ok_or(Error::NoCurrentSchema)
    }

    /// At most `max` schemas of the database, unfiltered.
    pub async fn schemas(&self, max: usize) -> Result<Vec<String>> {
        self.typed(SCHEMAS, Vec::new(), max).await
    }

    pub async fn relations(&self, schema: &str, max: usize) -> Result<Vec<TableInfo>> {
        let params = vec![schema.to_string(), schema.to_string()];
        // The driver cannot deserialize into an enum.
        let rows: Vec<(String, String, String)> = self.typed(RELATIONS, params, max).await?;
        Ok(rows.into_iter().map(table_info).collect())
    }

    /// Columns of the table or view `name`, preferring the spelling that was written.
    pub async fn relation(
        &self,
        requested_schema: Option<&CatalogName>,
        name: &CatalogName,
    ) -> Result<TableSchema> {
        let schemas = if let Some(schema) = requested_schema {
            schema.spellings()
        } else {
            let current = self.current_schema().await?;
            [current.clone(), current]
        };
        let names = name.spellings();
        let key = [&schemas[..], &names[..]].concat();
        let params = [key.clone(), key].concat();
        let rows: Vec<ColumnRow> = self.typed(COLUMNS, params, usize::MAX).await?;

        let (schema, table) =
            best_match(&rows, &schemas, &names).ok_or_else(|| Error::RelationNotFound {
                schema: schemas[0].clone(),
                name: name.to_string(),
            })?;
        self.guard.validate_schema(&schema)?;

        let columns = columns_of(rows, &schema, &table);
        Ok(TableSchema {
            table_name: table,
            columns,
        })
    }

    /// Schema and name of the procedure a caller means, following synonyms.
    ///
    /// Without a requested schema the current one is searched, then public synonyms.
    pub async fn procedure(
        &self,
        requested_schema: Option<&CatalogName>,
        name: &CatalogName,
    ) -> Result<(String, String)> {
        let schema = self.schema(requested_schema).await?;
        let names = name.spellings();
        let key = vec![schema.clone(), names[0].clone(), names[1].clone()];
        let found: Vec<String> = self.typed(MATCHING_PROCEDURES, key, usize::MAX).await?;
        if let Some(name) = names.iter().find(|name| found.contains(name)) {
            return Ok((schema, name.clone()));
        }

        let fallback = if requested_schema.is_some() {
            schema.as_str()
        } else {
            PUBLIC
        };
        let owners = [schema.as_str(), fallback];
        let params = owners
            .iter()
            .map(ToString::to_string)
            .chain(names.iter().cloned())
            .collect();
        let synonyms: Vec<SynonymRow> = self.typed(PROCEDURE_SYNONYMS, params, usize::MAX).await?;
        let (target_schema, target) =
            synonym_target(&synonyms, owners, &names).ok_or_else(|| Error::ProcedureNotFound {
                schema,
                name: name.to_string(),
            })?;
        self.guard.validate_schema(&target_schema)?;
        Ok((target_schema, target))
    }

    pub async fn procedures(
        &self,
        schema: &str,
        pattern: Option<&CatalogName>,
        max: usize,
    ) -> Result<Vec<ProcedureInfo>> {
        let rows: Vec<ProcedureRow> = if let Some(pattern) = pattern {
            let [exact, folded] = pattern.spellings();
            let like = |pattern: String| {
                let params = vec![schema.to_string(), pattern];
                self.typed::<ProcedureRow>(PROCEDURES_LIKE, params, max)
            };
            let rows = like(exact.clone()).await?;
            if rows.is_empty() && exact != folded {
                like(folded).await?
            } else {
                rows
            }
        } else {
            let params = vec![schema.to_string()];
            self.typed(PROCEDURES, params, max).await?
        };
        Ok(rows.into_iter().map(procedure_info).collect())
    }

    pub async fn procedure_parameters(
        &self,
        schema: &str,
        procedure: &str,
    ) -> Result<Vec<ProcedureParameter>> {
        let params = vec![schema.to_string(), procedure.to_string()];
        let rows: Vec<ParameterRow> = self.typed(PROCEDURE_PARAMETERS, params, usize::MAX).await?;
        rows.into_iter().map(procedure_parameter).collect()
    }
}

/// Schema, relation, column, data type, nullability and position.
type ColumnRow = (String, String, String, String, String, i32);

/// Owner and name of a synonym, then schema and name of what it stands for.
type SynonymRow = (String, String, String, String);

/// Name, schema, type and whether it is read-only.
type ProcedureRow = (String, String, String, String);

/// Name, position, data type, direction, length, precision, scale and default.
type ParameterRow = (
    String,
    u32,
    String,
    String,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    String,
);

fn table_info((name, kind, table_type): (String, String, String)) -> TableInfo {
    TableInfo {
        name,
        kind: if kind == "VIEW" {
            RelationKind::View
        } else {
            RelationKind::Table
        },
        table_type,
    }
}

fn columns_of(rows: Vec<ColumnRow>, schema: &str, table: &str) -> Vec<ColumnInfo> {
    rows.into_iter()
        .filter(|row| row.0 == schema && row.1 == table)
        .map(|(_, _, name, data_type, nullable, _)| ColumnInfo {
            name,
            data_type,
            nullable: nullable == SQL_TRUE,
        })
        .collect()
}

fn procedure_info((name, schema, procedure_type, read_only): ProcedureRow) -> ProcedureInfo {
    ProcedureInfo {
        name,
        schema,
        procedure_type,
        is_read_only: read_only == SQL_TRUE,
    }
}

fn procedure_parameter(row: ParameterRow) -> Result<ProcedureParameter> {
    let (name, position, data_type, direction, length, precision, scale, default) = row;
    let positive =
        |value: Option<i64>| value.and_then(|v| u32::try_from(v).ok()).filter(|v| *v > 0);
    let direction = ParameterDirection::from_hana_str(&direction)
        .ok_or(Error::UnknownParameterDirection(direction))?;
    Ok(ProcedureParameter {
        name,
        position,
        data_type,
        direction,
        length: positive(length),
        precision: positive(precision),
        scale: positive(scale),
        has_default: default == SQL_TRUE,
    })
}

/// What the synonym of the first matching owner, then spelling, stands for.
fn synonym_target(
    synonyms: &[SynonymRow],
    owners: [&str; 2],
    names: &[String; 2],
) -> Option<(String, String)> {
    owners
        .iter()
        .flat_map(|owner| names.iter().map(move |name| (*owner, name)))
        .find_map(|(owner, name)| synonyms.iter().find(|s| s.0 == owner && s.1 == *name))
        .map(|s| (s.2.clone(), s.3.clone()))
}

/// The relation among `rows` that matches the spellings most exactly.
fn best_match(
    rows: &[ColumnRow],
    schemas: &[String; 2],
    names: &[String; 2],
) -> Option<(String, String)> {
    schemas
        .iter()
        .flat_map(|schema| names.iter().map(move |name| (schema, name)))
        .find(|(schema, name)| rows.iter().any(|r| r.0 == **schema && r.1 == **name))
        .map(|(schema, name)| (schema.clone(), name.clone()))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

    fn row(schema: &str, name: &str) -> ColumnRow {
        let owned = str::to_string;
        (
            owned(schema),
            owned(name),
            owned("ID"),
            owned("INTEGER"),
            owned("TRUE"),
            1,
        )
    }

    #[test]
    fn catalog_rows_are_mapped() {
        let owned = str::to_string;
        let kind = |kind: &str| table_info((owned("A"), owned(kind), owned("ROW"))).kind;
        assert_matches!(kind("VIEW"), RelationKind::View);
        assert_matches!(kind("TABLE"), RelationKind::Table);

        let rows = vec![row("S", "T"), row("S", "OTHER"), row("X", "T")];
        let columns = columns_of(rows, "S", "T");
        assert_eq!(columns.len(), 1);
        assert!(columns[0].nullable);

        let procedure = |flag: &str| {
            procedure_info((owned("P"), owned("S"), owned("SQL"), owned(flag))).is_read_only
        };
        assert!(procedure("TRUE"));
        assert!(!procedure("FALSE"));

        let parameter = procedure_parameter((
            owned("P"),
            1,
            owned("DECIMAL"),
            owned("IN"),
            Some(0),
            Some(10),
            None,
            owned("TRUE"),
        ))
        .unwrap();
        assert_eq!(
            (parameter.length, parameter.precision, parameter.scale),
            (None, Some(10), None)
        );
        assert!(parameter.has_default);
    }

    #[test]
    fn columns_need_both_the_schema_and_the_table_to_match() {
        for other in [row("X", "T"), row("S", "OTHER")] {
            assert!(columns_of(vec![other], "S", "T").is_empty());
        }
    }

    #[test]
    fn synonyms_are_selected_by_owner_then_spelling() {
        let synonym = |owner: &str, name: &str, target: &str| {
            let owned = str::to_string;
            (owned(owner), owned(name), owned("T"), owned(target))
        };
        let synonyms = [
            synonym("PUBLIC", "p", "PUBLIC_WRITTEN"),
            synonym("APP", "OTHER", "UNRELATED"),
            synonym("OTHER", "p", "FOREIGN"),
            synonym("APP", "P", "OWN_FOLDED"),
        ];
        let names = ["p".to_string(), "P".to_string()];
        let target = |owners| synonym_target(&synonyms, owners, &names).map(|found| found.1);
        assert_eq!(target(["APP", "PUBLIC"]).as_deref(), Some("OWN_FOLDED"));
        assert_eq!(
            target(["NONE", "PUBLIC"]).as_deref(),
            Some("PUBLIC_WRITTEN")
        );
        assert_eq!(target(["NONE", "NONE"]), None);
    }

    #[test]
    fn written_spelling_wins_over_folded_one() {
        let spellings = |s: &str| [s.to_string(), s.to_uppercase()];
        let rows = [row("APP", "ORDERS"), row("APP", "orders")];
        let found = |name| best_match(&rows, &spellings("app"), &spellings(name));
        assert_eq!(found("orders"), Some(("APP".into(), "orders".into())));
        assert_eq!(found("Orders"), Some(("APP".into(), "ORDERS".into())));
        assert_eq!(found("missing"), None);
    }
}
