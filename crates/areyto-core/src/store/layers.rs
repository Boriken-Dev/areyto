//! A layer's record and own rows in their tables: each scalar field a facet value of the layer at its place, every
//! other field, id, person, position, artwork and child a row of its own, and each own row in its provider's table
//! with its facet fields among the layer's facet values. Nothing is kept twice: reading a record puts it back
//! together from those homes.

use alloc::collections::BTreeMap;

use areyto_api::facets::{FacetValue, Part};
use areyto_api::guatiao::{List, Map, Value};
use areyto_api::models::{Notice, OwnRows, Record};
use coqui_db::Value as DbValue;
use coqui_db::records::{Filter, Order, RecordTx};

use crate::Result;
use crate::facets::indexed;
use crate::model::Item;
use crate::store::own::{OwnTable, place};
use crate::store::tables::{
    ArtRow, ChildRow, FieldRow, IdRow, PersonRow, PositionRow, RecordLayer, Tables, column,
};

/// The providers' own tables this store has attached, by record schema name.
pub(crate) type Owns = BTreeMap<String, OwnTable>;

/// A facet value to write, with its place in a record or an own row.
#[derive(Debug, Clone)]
pub(crate) struct Placed {
    /// The value; its source is the layer's.
    pub value: FacetValue,
    /// Its place in a record's field or an own row's: 0 for one value, the element's index for a list.
    pub position: Option<i64>,
    /// The own table whose row holds it.
    pub own: Option<String>,
}

impl Placed {
    /// A value stated on its own.
    pub(crate) fn stated(value: &FacetValue) -> Placed {
        Placed {
            value: value.clone(),
            position: None,
            own: None,
        }
    }

    fn at(facet: &str, value: &Value, position: i64, own: Option<&str>) -> Placed {
        Placed {
            value: FacetValue {
                facet: facet.to_string(),
                value: value.clone(),
                ..FacetValue::default()
            },
            position: Some(position),
            own: own.map(str::to_string),
        }
    }
}

/// The rows of `item` and `layer`.
fn of(item: &str, layer: &str) -> Filter {
    Filter::eq("item", item).and(Filter::eq("layer", layer))
}

fn scalar(value: &Value) -> bool {
    indexed(value).is_ok()
}

/// The layer's own tables.
pub(crate) fn owns_of<'o>(owns: &'o Owns, layer: &str) -> impl Iterator<Item = &'o OwnTable> {
    let layer = layer.to_string();
    owns.values().filter(move |o| o.row.layer == layer)
}

/// Removes `layer`'s record of `item` from every table that keeps one, its facet values aside.
pub(crate) fn clear_record_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    item: &str,
    layer: &str,
) -> Result<()> {
    let rows = of(item, layer);
    tx.delete_where(&t.record_layers, &rows)?;
    tx.delete_where(&t.layer_fields, &rows)?;
    tx.delete_where(&t.external_ids, &rows)?;
    tx.delete_where(&t.people, &rows)?;
    tx.delete_where(&t.layer_positions, &rows)?;
    tx.delete_where(&t.artwork, &rows)?;
    tx.delete_where(&t.layer_children, &rows)?;
    Ok(())
}

/// Removes every record of `item`, and its rows in every own table this store has attached, whoever's.
pub(crate) fn clear_item_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    owns: &Owns,
    item: &str,
) -> Result<()> {
    let rows = Filter::eq("item", item);
    tx.delete_where(&t.record_layers, &rows)?;
    tx.delete_where(&t.layer_fields, &rows)?;
    tx.delete_where(&t.external_ids, &rows)?;
    tx.delete_where(&t.people, &rows)?;
    tx.delete_where(&t.layer_positions, &rows)?;
    tx.delete_where(&t.artwork, &rows)?;
    tx.delete_where(&t.layer_children, &rows)?;
    for own in owns.values() {
        tx.delete_where(&own.table, &rows)?;
    }
    Ok(())
}

/// Writes `record` as `layer`'s of `item`, its tables cleared first; answers its fields' facet values. Its times,
/// places, parts and own rows are not written here.
pub(crate) fn put_record_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    item: &str,
    layer: &str,
    record: &Record,
) -> Result<Vec<Placed>> {
    clear_record_in(tx, t, item, layer)?;
    tx.put(
        &t.record_layers,
        &RecordLayer {
            item: item.to_string(),
            layer: layer.to_string(),
        },
    )?;
    let mut values = Vec::new();
    for (i, entry) in record.fields.iter().enumerate() {
        let field = entry.key();
        let value = entry.value();
        let list = <&List>::try_from(value).ok();
        let (list_flag, kept) = match list {
            Some(list) if !list.is_empty() && list.iter().all(scalar) => {
                for (n, element) in list.iter().enumerate() {
                    values.push(Placed::at(field, element, place(n), None));
                }
                (true, None)
            }
            None if scalar(value) => {
                values.push(Placed::at(field, value, 0, None));
                (false, None)
            }
            _ => (false, Some(value.clone())),
        };
        tx.put(
            &t.layer_fields,
            &FieldRow {
                item: item.to_string(),
                layer: layer.to_string(),
                position: place(i),
                field: field.to_string(),
                list: list_flag,
                value: kept,
            },
        )?;
    }
    for (i, entry) in record.ids.iter().enumerate() {
        let value = entry.value();
        let (id, kept) = match <&str>::try_from(value) {
            Ok(text) => (text.to_string(), None),
            Err(_) => (
                indexed(value).map_or_else(|_| value.to_string(), |(text, _)| text),
                Some(value.clone()),
            ),
        };
        tx.put(
            &t.external_ids,
            &IdRow {
                item: item.to_string(),
                layer: layer.to_string(),
                position: place(i),
                catalog: entry.key().to_string(),
                id,
                value: kept,
            },
        )?;
    }
    for (i, person) in record.people.iter().enumerate() {
        tx.put(
            &t.people,
            &PersonRow {
                item: item.to_string(),
                layer: layer.to_string(),
                position: place(i),
                person: person.clone(),
            },
        )?;
    }
    for (i, at) in record.positions.iter().enumerate() {
        tx.put(
            &t.layer_positions,
            &PositionRow {
                item: item.to_string(),
                layer: layer.to_string(),
                position: place(i),
                at: at.clone(),
            },
        )?;
    }
    for (i, art) in record.artwork.iter().enumerate() {
        tx.put(
            &t.artwork,
            &ArtRow {
                item: item.to_string(),
                layer: layer.to_string(),
                position: place(i),
                art: art.clone(),
            },
        )?;
    }
    for (i, child) in record.children.iter().enumerate() {
        tx.put(
            &t.layer_children,
            &ChildRow {
                item: item.to_string(),
                layer: layer.to_string(),
                position: place(i),
                child: child.clone(),
            },
        )?;
    }
    Ok(values)
}

/// Writes `rows` into `layer`'s own tables for `item`, each table's rows replaced; answers their facet fields' values
/// and a notice for each table the layer has not declared or may not write.
pub(crate) fn put_own_in(
    tx: &mut RecordTx<'_>,
    owns: &Owns,
    item: &str,
    layer: &str,
    rows: &[&OwnRows],
) -> Result<(Vec<Placed>, Vec<Notice>, bool)> {
    let mut values = Vec::new();
    let mut notices = Vec::new();
    let mut wrote = false;
    for own in owns_of(owns, layer) {
        if own.read_only.is_none() {
            tx.delete_where(&own.table, &Filter::eq("item", item))?;
        }
    }
    for set in rows {
        let Some(own) = owns_of(owns, layer).find(|o| o.row.record == set.record) else {
            notices.push(Notice::warning(
                item,
                format!(
                    "'{layer}' wrote rows of '{}', a table it has not declared: they are not kept",
                    set.record
                ),
            ));
            continue;
        };
        if let Some(why) = &own.read_only {
            notices.push(Notice::warning(
                item,
                format!(
                    "'{layer}' table '{}' is kept read-only here ({why}): its rows are not written",
                    set.record
                ),
            ));
            continue;
        }
        for row in &set.rows {
            let Ok(map) = <&Map>::try_from(row) else {
                notices.push(Notice::warning(
                    item,
                    format!(
                        "a row of '{}' is not a map of its fields: it is not kept",
                        own.row.name
                    ),
                ));
                continue;
            };
            let (kept, facets) = own.take_facets(map);
            let mut refused = false;
            for (facet, value, _) in &facets {
                if !scalar(value) {
                    notices.push(Notice::warning(
                        item,
                        format!(
                            "'{}' field for facet '{facet}' holds {value}, not text, a number or a bool: the row is \
                             not kept",
                            own.row.name
                        ),
                    ));
                    refused = true;
                }
            }
            if refused {
                continue;
            }
            let key = own.key_of(item, &kept)?;
            tx.put_at(&own.table, &key, &Value::from(kept))?;
            wrote = true;
            values.extend(
                facets
                    .iter()
                    .map(|(facet, value, at)| Placed::at(facet, value, *at, Some(&own.row.record))),
            );
        }
    }
    Ok((values, notices, wrote))
}

/// Marks that `layer` holds a record of `item` (an empty one, or only own rows).
pub(crate) fn mark_in(tx: &mut RecordTx<'_>, t: &Tables, item: &str, layer: &str) -> Result<()> {
    tx.put(
        &t.record_layers,
        &RecordLayer {
            item: item.to_string(),
            layer: layer.to_string(),
        },
    )?;
    Ok(())
}

/// The layers holding a record of `item`, in order.
pub(crate) fn layers_in(tx: &mut RecordTx<'_>, t: &Tables, item: &str) -> Result<Vec<String>> {
    Ok(tx
        .find(
            &t.record_layers,
            &Filter::eq("item", item),
            &Order::asc("layer"),
            usize::MAX,
        )?
        .into_iter()
        .map(|stored| stored.row.layer)
        .collect())
}

/// `layer`'s record of `item`, put back together; `None` when it holds none.
pub(crate) fn record_in(
    tx: &mut RecordTx<'_>,
    t: &Tables,
    owns: &Owns,
    item: &str,
    layer: &str,
) -> Result<Option<Record>> {
    let key = [DbValue::from(item), DbValue::from(layer)];
    if tx.get(&t.record_layers, &key)?.is_none() {
        return Ok(None);
    }
    let rows = of(item, layer);
    let by_place = Order::asc("position");
    // The layer's facet values that are a record's or an own row's: by facet, in place order.
    let values: Vec<(FacetValue, i64, Option<String>)> = tx
        .find(
            &t.facet_values,
            &Filter::eq("item", item)
                .and(Filter::eq(column::VALUE_SOURCE, layer))
                .and(Filter::eq("rejected", false)),
            &Order::by_key(),
            usize::MAX,
        )?
        .into_iter()
        .filter_map(|stored| {
            let row = stored.row;
            row.position.map(|at| (row.value, at, row.own))
        })
        .collect();
    let mut record = Record::default();
    for field in tx.find(&t.layer_fields, &rows, &by_place, usize::MAX)? {
        let field = field.row;
        if let Some(value) = field.value {
            record.fields.set(&field.field, value);
            continue;
        }
        let mut mine: Vec<&(FacetValue, i64, Option<String>)> = values
            .iter()
            .filter(|(v, _, own)| own.is_none() && v.facet == field.field)
            .collect();
        mine.sort_by_key(|(_, at, _)| *at);
        if field.list {
            let list: List = mine.iter().map(|(v, _, _)| v.value.clone()).collect();
            record.fields.set(&field.field, Value::from(list));
        } else if let Some((v, _, _)) = mine.first() {
            record.fields.set(&field.field, v.value.clone());
        }
    }
    for id in tx.find(&t.external_ids, &rows, &by_place, usize::MAX)? {
        let id = id.row;
        record
            .ids
            .set(&id.catalog, id.value.unwrap_or_else(|| Value::from(id.id)));
    }
    record.people = tx
        .find(&t.people, &rows, &by_place, usize::MAX)?
        .into_iter()
        .map(|s| s.row.person)
        .collect();
    record.positions = tx
        .find(&t.layer_positions, &rows, &by_place, usize::MAX)?
        .into_iter()
        .map(|s| s.row.at)
        .collect();
    record.artwork = tx
        .find(&t.artwork, &rows, &by_place, usize::MAX)?
        .into_iter()
        .map(|s| s.row.art)
        .collect();
    record.children = tx
        .find(&t.layer_children, &rows, &by_place, usize::MAX)?
        .into_iter()
        .map(|s| s.row.child)
        .collect();
    record.times = tx
        .find(
            &t.times,
            &Filter::eq("item", item).and(Filter::eq(column::TIME_SOURCE, layer)),
            &Order::by_key(),
            usize::MAX,
        )?
        .into_iter()
        .map(|s| s.row.time)
        .collect();
    record.places = tx
        .find(
            &t.places,
            &Filter::eq("item", item).and(Filter::eq("source", layer)),
            &Order::by_key(),
            usize::MAX,
        )?
        .into_iter()
        .map(|s| s.row.place)
        .collect();
    record.parts = parts_in(tx, t, item, layer)?;
    for own in owns_of(owns, layer) {
        let mine: Vec<(String, Value, i64)> = values
            .iter()
            .filter(|(_, _, o)| o.as_deref() == Some(own.row.record.as_str()))
            .map(|(v, at, _)| (v.facet.clone(), v.value.clone(), *at))
            .collect();
        let mut rows = Vec::new();
        for stored in tx.find(
            &own.table,
            &Filter::eq("item", item),
            &Order::by_key(),
            usize::MAX,
        )? {
            let row = <&Map>::try_from(&stored.row)
                .map(|m| own.put_facets(m, &mine))
                .unwrap_or_default();
            rows.push(Value::from(row));
        }
        if !rows.is_empty() {
            record.own.push(OwnRows {
                record: own.row.record.clone(),
                rows,
            });
        }
    }
    Ok(Some(record))
}

/// The parts `layer` made of `item`, as the layer reported them: key, title, kind, slice, positions, and the values
/// and times it wrote of each, in the order the store keeps parts.
fn parts_in(tx: &mut RecordTx<'_>, t: &Tables, item: &str, layer: &str) -> Result<Vec<Part>> {
    let mut items: Vec<Item> = tx
        .find(
            &t.items,
            &Filter::eq("parent", item).and(Filter::eq(column::PART_LAYER, layer)),
            &Order::by_key(),
            usize::MAX,
        )?
        .into_iter()
        .map(|s| s.row)
        .collect();
    crate::store::db::part_order(&mut items);
    let mut parts = Vec::new();
    for part in items {
        let Some(of) = part.part_of.clone() else {
            continue;
        };
        let facets = tx
            .find(
                &t.facet_values,
                &Filter::eq("item", part.id.as_str())
                    .and(Filter::eq(column::VALUE_SOURCE, layer))
                    .and(Filter::eq("rejected", false)),
                &Order::by_key(),
                usize::MAX,
            )?
            .into_iter()
            .map(|s| s.row.value)
            .collect();
        let times = tx
            .find(
                &t.times,
                &Filter::eq("item", part.id.as_str()).and(Filter::eq(column::TIME_SOURCE, layer)),
                &Order::by_key(),
                usize::MAX,
            )?
            .into_iter()
            .map(|s| s.row.time)
            .collect();
        parts.push(Part {
            key: of.key,
            title: part.title.unwrap_or_default(),
            item_kind: part.item_kind,
            selector: of.selector,
            positions: part.positions,
            facets,
            times,
        });
    }
    Ok(parts)
}
