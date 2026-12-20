//! The query term `@<table>.<column> <op> <value>`: a column of a provider's own table, joined to the items whose rows
//! hold a matching value. `<table>` is the table's name in the database ([`RecordTable::table`]), so the term names
//! one table whatever the provider calls its record.
//!
//! [`RecordTable::table`]: crate::store::RecordTable::table

use coqui_db::records::ColumnKind;
use coqui_db::{Dialect, Value as Sql};

use crate::facets::{UNDER_ESCAPE, under_pattern};
use crate::query::{Term, field, op};
use crate::store::layers::Owns;
use crate::store::own::{ITEM, OwnTable};
use crate::{Error, Result};

/// An identifier as both databases read it, whatever it holds.
fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The table and column `facet` names, when it is a provider column's term.
fn named(facet: &str) -> Option<(&str, &str)> {
    facet.strip_prefix(field::RECORD)?.split_once('.')
}

/// The `SELECT` of item ids `t` matches when its facet names a provider's column (`None` when it names anything
/// else), its parameters pushed onto `params`. Only a column of one value, text, a number or a bool, is compared.
pub(crate) fn term(
    dialect: Dialect,
    owns: &Owns,
    t: &Term,
    params: &mut Vec<Sql>,
) -> Result<Option<String>> {
    if !t.facet.starts_with(field::RECORD) {
        return Ok(None);
    }
    let (table, column) = named(&t.facet).ok_or_else(|| {
        Error::Invalid(format!(
            "'{}' is not {}<table>.<column>",
            t.facet,
            field::RECORD
        ))
    })?;
    let own = owns
        .values()
        .find(|own| own.row.table == table)
        .ok_or_else(|| Error::Invalid(format!("no provider table is called '{table}'")))?;
    let kind = column_kind(own, column)?;
    let from = quote(&own.row.table);
    let col = quote(column);
    let matching = |condition: &str| format!("SELECT {ITEM} FROM {from} WHERE {condition}");
    let sql = match (t.op.as_str(), kind) {
        (op::EXISTS, _) => matching(&format!("{col} IS NOT NULL")),
        (op::EQ | op::NE, ColumnKind::Bool) => {
            let yes = match t.value.trim() {
                "true" => true,
                "false" => false,
                other => {
                    return Err(Error::Invalid(format!(
                        "'{column}' of '{table}' is true or false, not '{other}'"
                    )));
                }
            };
            let literal = match (dialect, yes) {
                (Dialect::Postgres, true) => "TRUE",
                (Dialect::Postgres, false) => "FALSE",
                (_, true) => "1",
                (_, false) => "0",
            };
            let equal = matching(&format!("{col} = {literal}"));
            if t.op == op::NE {
                format!("SELECT id FROM items EXCEPT {equal}")
            } else {
                equal
            }
        }
        (op::EQ | op::NE, ColumnKind::Text) => {
            params.push(Sql::Text(t.value.clone()));
            let equal = matching(&format!("{col} = ?"));
            if t.op == op::NE {
                format!("SELECT id FROM items EXCEPT {equal}")
            } else {
                equal
            }
        }
        (op::IN, ColumnKind::Text) => {
            let values: Vec<&str> = t.value.split(',').map(str::trim).collect();
            params.extend(values.iter().map(|v| Sql::Text((*v).to_string())));
            matching(&format!(
                "{col} IN ({})",
                vec!["?"; values.len()].join(", ")
            ))
        }
        (op::UNDER, ColumnKind::Text) => {
            params.extend([
                Sql::Text(t.value.clone()),
                Sql::Text(under_pattern(&t.value)),
            ]);
            matching(&format!(
                "({col} = ? OR {col} LIKE ? ESCAPE '{UNDER_ESCAPE}')"
            ))
        }
        (
            op::EQ | op::NE | op::LT | op::LE | op::GT | op::GE,
            ColumnKind::Int | ColumnKind::Real,
        ) => {
            params.push(number(&t.value, kind)?);
            let compared = matching(&format!(
                "{col} {} ?",
                if t.op == op::NE { op::EQ } else { &t.op }
            ));
            if t.op == op::NE {
                format!("SELECT id FROM items EXCEPT {compared}")
            } else {
                compared
            }
        }
        (op::IN, ColumnKind::Int | ColumnKind::Real) => {
            let values = t
                .value
                .split(',')
                .map(|v| number(v, kind))
                .collect::<Result<Vec<Sql>>>()?;
            let marks = vec!["?"; values.len()].join(", ");
            params.extend(values);
            matching(&format!("{col} IN ({marks})"))
        }
        (other, _) => {
            return Err(Error::Invalid(format!(
                "'{other}' does not apply to '{column}' of '{table}'"
            )));
        }
    };
    Ok(Some(sql))
}

/// The kind of `column` in `own`, when the term may compare it.
fn column_kind(own: &OwnTable, column: &str) -> Result<ColumnKind> {
    let table = &own.row.table;
    if let Some(facet) = own.facets.iter().find(|f| f.field == column) {
        return Err(Error::Invalid(format!(
            "'{column}' of '{table}' is kept as the facet '{}': query the facet",
            facet.facet
        )));
    }
    let found = own
        .table
        .columns()
        .iter()
        .find(|c| c.name() == column && c.name() != ITEM)
        .ok_or_else(|| Error::Invalid(format!("'{table}' has no column '{column}'")))?;
    match found.kind() {
        kind @ (ColumnKind::Text | ColumnKind::Int | ColumnKind::Real | ColumnKind::Bool) => {
            Ok(kind)
        }
        _ => Err(Error::Invalid(format!(
            "'{column}' of '{table}' is not text, a number or a bool, so a query does not compare it"
        ))),
    }
}

/// `value` as the parameter a number column of `kind` compares with.
fn number(value: &str, kind: ColumnKind) -> Result<Sql> {
    let value = value.trim();
    if kind == ColumnKind::Int
        && let Ok(whole) = value.parse::<i64>()
    {
        return Ok(Sql::Int(whole));
    }
    value
        .parse::<f64>()
        .map(Sql::Real)
        .map_err(|_| Error::Invalid(format!("'{value}' is not a number")))
}
