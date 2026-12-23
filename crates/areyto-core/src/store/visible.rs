//! What keeps items out of view, worked out as items, visibilities and people's states are written, and how a query
//! leaves them out.
//!
//! An item's `out_of_view` is the word of its own visibility when that is not `shown`, else its parent's
//! `out_of_view`; the veils of an item are the people who hid it and the veils of its parent. Each is worked out from
//! the item's own and its parent's, so a change goes down the tree only as far as it changes something.

use alloc::collections::BTreeSet;

use coqui_db::Value as DbValue;
use coqui_db::records::{self, Filter, RecordTx};

use crate::model::Item;
use crate::query::{self, Term, field, op, visibility};
use crate::store::tables::{Tables, Veil, column};
use crate::{Error, Result};

/// What keeps `item` out of view through its own visibility.
fn own_word(item: &Item) -> Option<String> {
    let word = &item.visibility.word;
    (!query::in_view(word)).then(|| word.clone())
}

/// The people whose veils hold `item`.
fn veiled(tx: &mut RecordTx<'_>, t: &Tables, item: &str) -> Result<BTreeSet<String>> {
    let rows: Vec<(String,)> = tx.select(
        &records::Query::table(&t.veils)
            .columns(&["person"])
            .filter(Filter::eq("item", item)),
    )?;
    Ok(rows.into_iter().map(|(p,)| p).collect())
}

/// The people who hid `item` themselves.
fn hid(tx: &mut RecordTx<'_>, t: &Tables, item: &str) -> Result<BTreeSet<String>> {
    let rows: Vec<(String,)> = tx.select(
        &records::Query::table(&t.user_state)
            .columns(&["person"])
            .filter(Filter::eq("item", item).and(Filter::eq("hidden", true))),
    )?;
    Ok(rows.into_iter().map(|(p,)| p).collect())
}

/// Works out again what keeps `id` out of view, for everyone and for each person, from its own and its parent's; then
/// for each item under it whose parent's changed.
pub(crate) fn refresh_in(tx: &mut RecordTx<'_>, t: &Tables, id: &str) -> Result<()> {
    let mut queue = vec![id.to_string()];
    // A parent named in a loop is gone through once.
    let mut done = BTreeSet::new();
    while let Some(id) = queue.pop() {
        if !done.insert(id.clone()) {
            continue;
        }
        let Some(stored) = tx.get(&t.items, &[DbValue::from(id.as_str())])? else {
            continue;
        };
        let mut item = stored.row;
        let parent = match &item.parent {
            Some(parent) => tx
                .get(&t.items, &[DbValue::from(parent.as_str())])?
                .map(|s| s.row),
            None => None,
        };
        let mut changed = false;
        let out = own_word(&item).or_else(|| parent.as_ref().and_then(|p| p.out_of_view.clone()));
        if item.out_of_view != out {
            item.out_of_view = out;
            tx.put(&t.items, &item)?;
            changed = true;
        }
        let mut now = hid(tx, t, &id)?;
        if let Some(parent) = &parent {
            now.extend(veiled(tx, t, &parent.id)?);
        }
        let before = veiled(tx, t, &id)?;
        for person in before.difference(&now) {
            tx.delete(
                &t.veils,
                &[DbValue::from(person.as_str()), DbValue::from(id.as_str())],
            )?;
            changed = true;
        }
        for person in now.difference(&before) {
            tx.put(
                &t.veils,
                &Veil {
                    person: person.clone(),
                    item: id.clone(),
                },
            )?;
            changed = true;
        }
        if changed {
            let under: Vec<(String,)> = tx.select(
                &records::Query::table(&t.items)
                    .columns(&["id"])
                    .filter(Filter::eq("parent", id.as_str())),
            )?;
            queue.extend(under.into_iter().map(|(child,)| child));
        }
    }
    Ok(())
}

/// Writes `item` over the row of its id: a new item takes the visibility given; a kept one keeps its own, and what
/// keeps it out of view is worked out again when it is new or moved under another parent.
pub(crate) fn put_item_in(tx: &mut RecordTx<'_>, t: &Tables, item: &Item) -> Result<()> {
    let stored = tx
        .get(&t.items, &[DbValue::from(item.id.as_str())])?
        .map(|s| s.row);
    let mut row = item.clone();
    let moved = match &stored {
        Some(kept) => {
            row.visibility.clone_from(&kept.visibility);
            row.out_of_view.clone_from(&kept.out_of_view);
            kept.parent != item.parent
        }
        None => {
            row.out_of_view = None;
            true
        }
    };
    tx.put(&t.items, &row)?;
    // A member put before its item was worked out without it, as the item in view and hiding nothing: only what the
    // item changes of that reaches it.
    if moved {
        refresh_in(tx, t, &row.id)?;
    }
    Ok(())
}

/// After `id` is removed: forgets its veils, and works out again what is under it without it.
pub(crate) fn removed_in(tx: &mut RecordTx<'_>, t: &Tables, id: &str) -> Result<()> {
    tx.delete_where(&t.veils, &Filter::eq("item", id))?;
    let under: Vec<(String,)> = tx.select(
        &records::Query::table(&t.items)
            .columns(&["id"])
            .filter(Filter::eq("parent", id)),
    )?;
    for (child,) in under {
        refresh_in(tx, t, &child)?;
    }
    Ok(())
}

/// The states kept hidden.
fn hidden_states(t: &Tables) -> records::Query {
    records::Query::table(&t.user_state).filter(Filter::eq("hidden", true))
}

/// Whether states are kept hidden and no veil is: a catalog a build before version 12 kept, whose states' hiding
/// nothing read.
pub(crate) fn behind(tx: &mut RecordTx<'_>, t: &Tables) -> Result<bool> {
    Ok(!tx.exists(&records::Query::table(&t.veils))? && tx.exists(&hidden_states(t))?)
}

/// Works out the veils of every state kept hidden, when the catalog is [`behind`]. Whether it was.
pub(crate) fn catch_up_in(tx: &mut RecordTx<'_>, t: &Tables) -> Result<bool> {
    if !behind(tx, t)? {
        return Ok(false);
    }
    let items: Vec<(String,)> = tx.select(&hidden_states(t).columns(&["item"]).distinct())?;
    for (item,) in items {
        refresh_in(tx, t, &item)?;
    }
    Ok(true)
}

/// The items `person` hid, or that are under one they hid.
fn veils_of(t: &Tables, person: &str) -> records::Query {
    records::Query::table(&t.veils)
        .columns(&["item"])
        .filter(Filter::eq("person", person))
}

/// The ids of what is out of view of `person`, or of everyone: what something keeps out of view, and what the
/// person's veils hold.
pub(crate) fn out_of_view(t: &Tables, person: Option<&str>) -> records::Query {
    let everyone = records::Query::table(&t.items)
        .columns(&["id"])
        .filter(Filter::not_null(column::OUT_OF_VIEW));
    match person {
        Some(person) => everyone.union(veils_of(t, person)),
        None => everyone,
    }
}

/// What is in view of `person`, or of everyone: nothing keeps it out of view, and the person's veils do not hold it.
pub(crate) fn in_view(t: &Tables, person: Option<&str>) -> Filter {
    let everyone = Filter::is_null(column::OUT_OF_VIEW);
    match person {
        Some(person) => everyone.and(Filter::in_query("id", veils_of(t, person)).not()),
        None => everyone,
    }
}

/// No item.
fn none() -> Filter {
    Filter::in_list("id", Vec::<DbValue>::new())
}

/// The items one word of a [`field::VISIBILITY`] term answers ([`query::visibility`]).
fn word(t: &Tables, person: Option<&str>, word: &str) -> Filter {
    match word {
        w if query::in_view(w) => in_view(t, person),
        visibility::ANY => Filter::all(),
        visibility::MINE => match person {
            Some(person) => Filter::in_query("id", veils_of(t, person)),
            None => none(),
        },
        other => Filter::eq(column::OUT_OF_VIEW, other),
    }
}

/// A term on [`field::VISIBILITY`], as a filter of the items: `=`, `!=` or `in` a list of words.
pub(crate) fn term(t: &Tables, person: Option<&str>, term: &Term) -> Result<Filter> {
    let value = term.value.trim();
    match term.op.as_str() {
        op::EQ => Ok(word(t, person, value)),
        op::NE => Ok(word(t, person, value).not()),
        op::IN => Ok(value
            .split(',')
            .map(|w| word(t, person, w.trim()))
            .reduce(Filter::or)
            .unwrap_or_else(none)),
        other => Err(Error::Invalid(format!(
            "'{other}' does not apply to '{}'",
            field::VISIBILITY
        ))),
    }
}
