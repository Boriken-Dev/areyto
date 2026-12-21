//! The query term `@<table>.<column> <op> <value>`: a column of a provider's own table, joined to the items whose rows
//! hold a matching value. `<table>` is the table's name in the database ([`RecordTable::table`]), so the term names
//! one table whatever the provider calls its record.
//!
//! [`RecordTable::table`]: crate::store::RecordTable::table

use coqui_db::Value as DbValue;
use coqui_db::records::{self, ColumnKind, Expr, Filter};

use crate::query::{Term, field, op};
use crate::store::layers::Owns;
use crate::store::own::{ITEM, OwnTable};
use crate::{Error, Result};

/// The table and column `facet` names, when it is a provider column's term.
fn named(facet: &str) -> Option<(&str, &str)> {
    facet.strip_prefix(field::RECORD)?.split_once('.')
}

/// The item ids `t` matches when its facet names a provider's column (`None` when it names anything else), `items`
/// being every item's id. Only a column of one value, text, a number or a bool, is compared.
pub(crate) fn term(owns: &Owns, t: &Term, items: records::Query) -> Result<Option<records::Query>> {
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
    let matching = |filter: Filter| {
        records::Query::table(&own.table)
            .columns(&[ITEM])
            .filter(filter)
    };
    // An item with no row, or none equal, has no value equal.
    let unequal = |equal: records::Query| items.clone().except(equal);
    let query = match (t.op.as_str(), kind) {
        (op::EXISTS, _) => matching(Filter::not_null(column)),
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
            let equal = matching(Filter::eq(column, yes));
            if t.op == op::NE {
                unequal(equal)
            } else {
                equal
            }
        }
        (op::EQ | op::NE, ColumnKind::Text) => {
            let equal = matching(Filter::eq(column, t.value.as_str()));
            if t.op == op::NE {
                unequal(equal)
            } else {
                equal
            }
        }
        (op::IN, ColumnKind::Text) => {
            matching(Filter::in_list(column, t.value.split(',').map(str::trim)))
        }
        (op::UNDER, ColumnKind::Text) => matching(
            Filter::eq(column, t.value.as_str())
                .or(Filter::prefix(column, &format!("{}/", t.value))),
        ),
        (op::EQ | op::NE, ColumnKind::Int | ColumnKind::Real) => {
            let equal = matching(equal_to(column, kind, number(&t.value)?));
            if t.op == op::NE {
                unequal(equal)
            } else {
                equal
            }
        }
        (op::LT | op::LE | op::GT | op::GE, ColumnKind::Int | ColumnKind::Real) => {
            matching(compared(column, &t.op, number(&t.value)?))
        }
        (op::IN, ColumnKind::Int | ColumnKind::Real) => {
            let numbers = t
                .value
                .split(',')
                .map(number)
                .collect::<Result<Vec<DbValue>>>()?;
            matching(Filter::in_list(
                column,
                numbers.into_iter().filter_map(|n| fitting(kind, n)),
            ))
        }
        (other, _) => {
            return Err(Error::Invalid(format!(
                "'{other}' does not apply to '{column}' of '{table}'"
            )));
        }
    };
    Ok(Some(query))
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

/// `value` as a number: a whole one when it reads as one, else a real one.
fn number(value: &str) -> Result<DbValue> {
    let value = value.trim();
    if let Ok(whole) = value.parse::<i64>() {
        return Ok(DbValue::Int(whole));
    }
    value
        .parse::<f64>()
        .map(DbValue::Real)
        .map_err(|_| Error::Invalid(format!("'{value}' is not a number")))
}

/// `number` as a value a column of `kind` may equal: none for a real number that no integer equals, on an integer
/// column.
fn fitting(kind: ColumnKind, number: DbValue) -> Option<DbValue> {
    match (kind, number) {
        (ColumnKind::Int, DbValue::Real(real)) => {
            // Every whole real below 2^63 in size is an i64 exactly.
            let whole = real.fract() == 0.0 && real.abs() < 9_223_372_036_854_775_808.0;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a whole number below 2^63 in size"
            )]
            whole.then_some(DbValue::Int(real as i64))
        }
        (_, number) => Some(number),
    }
}

/// The rows whose `column` equals `number`: none when no value of the column's kind does.
fn equal_to(column: &str, kind: ColumnKind, number: DbValue) -> Filter {
    match fitting(kind, number) {
        Some(value) => Filter::eq(column, value),
        None => Filter::in_list(column, Vec::<DbValue>::new()),
    }
}

/// The rows whose `column` compares with `number` by `op`, which is a comparison. A real number against an integer
/// column is compared by the database as a real one.
fn compared(column: &str, op: &str, number: DbValue) -> Filter {
    let (left, right) = (Expr::column(column), Expr::value(number));
    match op {
        op::LT => left.lt(right),
        op::LE => left.le(right),
        op::GT => left.gt(right),
        _ => left.ge(right),
    }
}
