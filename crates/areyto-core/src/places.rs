//! Places: the box each geometry is indexed by, `within` boxes, the map's clusters, and its lines between hosts.

use alloc::collections::{BTreeMap, BTreeSet};

use areyto_api::facets::Relation;
use areyto_api::guatiao::ToValue;
use areyto_api::place::{Geometry, PlaceValue, Point};

use crate::{Error, Result};

/// A box in degrees, as the index holds a geometry: a point is a box of no size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    /// Westmost longitude.
    pub west: f64,
    /// Southmost latitude.
    pub south: f64,
    /// Eastmost longitude.
    pub east: f64,
    /// Northmost latitude.
    pub north: f64,
}

impl Bounds {
    /// The box of a geometry: its point, its box, or the box around its track.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] for a geometry with none of them (a polygon is indexed by the box written beside it).
    pub fn of(geometry: &Geometry) -> Result<Bounds> {
        if let Some(p) = &geometry.point {
            return Ok(Bounds {
                west: p.lon,
                south: p.lat,
                east: p.lon,
                north: p.lat,
            });
        }
        if let Some(b) = &geometry.bbox {
            return Ok(Bounds {
                west: b.west,
                south: b.south,
                east: b.east,
                north: b.north,
            });
        }
        let mut points = geometry.track.iter();
        let first = points.next().ok_or_else(|| {
            Error::Invalid(format!("a '{}' geometry with no position", geometry.kind))
        })?;
        let start = Bounds {
            west: first.lon,
            south: first.lat,
            east: first.lon,
            north: first.lat,
        };
        Ok(points.fold(start, |b, p| Bounds {
            west: b.west.min(p.lon),
            south: b.south.min(p.lat),
            east: b.east.max(p.lon),
            north: b.north.max(p.lat),
        }))
    }

    /// The box `west,south,east,north` names.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] for anything but four numbers with west <= east and south <= north.
    pub fn parse(text: &str) -> Result<Bounds> {
        let invalid = || Error::Invalid(format!("'{text}' is not a box west,south,east,north"));
        let numbers: Vec<f64> = text
            .split(',')
            .map(|n| n.trim().parse::<f64>().map_err(|_| invalid()))
            .collect::<Result<_>>()?;
        let [west, south, east, north] = numbers[..] else {
            return Err(invalid());
        };
        if west > east || south > north {
            return Err(invalid());
        }
        Ok(Bounds {
            west,
            south,
            east,
            north,
        })
    }
}

/// A cell of the map's grid at one zoom, with the places in it.
#[derive(Debug, Clone, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Cluster {
    /// The cell's column, from the antimeridian eastwards.
    pub x: u32,
    /// The cell's row, from the south pole northwards.
    pub y: u32,
    /// How many items have a place in it: an item with several there counts once.
    pub count: u64,
    /// Their mean latitude.
    pub lat: f64,
    /// Their mean longitude.
    pub lon: f64,
}

/// The size of a cell at `zoom`, in degrees of longitude and latitude: the globe is `2^zoom` cells a side.
pub fn cell(zoom: u8) -> (f64, f64) {
    let side = f64::from(1u32 << zoom.min(31));
    (360.0 / side, 180.0 / side)
}

/// The middle of a geometry's box: its point, the centre of its box, or the centre of its track's.
pub fn center(geometry: &Geometry) -> Option<Point> {
    let b = Bounds::of(geometry).ok()?;
    Some(Point {
        lat: (b.south + b.north) / 2.0,
        lon: (b.west + b.east) / 2.0,
        alt: None,
    })
}

/// Traffic on the map: from one host to another, both placed, over the items of a query.
#[derive(Debug, Clone, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Line {
    /// The host traffic came from: its entity id.
    pub from: String,
    /// The host it went to.
    pub to: String,
    /// Where `from` is.
    pub from_point: Point,
    /// Where `to` is.
    pub to_point: Point,
    /// The bytes from `from` to `to` over every item.
    pub bytes: u64,
    /// How many items carried them.
    pub items: u64,
}

/// The lines `talked_to` relations draw between hosts that have places: `places` are the items' host, `source` and
/// `destination` places, the first naming an entity placing it; `relations` are `(item, relation)`, weighted by bytes.
/// One line per pair, most bytes first, ties by `from` then `to`.
pub fn lines(places: &[PlaceValue], relations: &[(String, Relation)]) -> Vec<Line> {
    let mut at: BTreeMap<&str, Point> = BTreeMap::new();
    for place in places {
        if let (Some(entity), Some(point)) = (place.entity.as_deref(), center(&place.geometry)) {
            at.entry(entity).or_insert(point);
        }
    }
    let mut pairs: BTreeMap<(&str, &str), (f64, BTreeSet<&str>)> = BTreeMap::new();
    for (item, relation) in relations {
        if at.contains_key(relation.from.as_str()) && at.contains_key(relation.to.as_str()) {
            let pair = pairs
                .entry((relation.from.as_str(), relation.to.as_str()))
                .or_default();
            pair.0 += relation.weight.unwrap_or(0.0).max(0.0);
            pair.1.insert(item.as_str());
        }
    }
    let mut out: Vec<Line> = pairs
        .into_iter()
        .map(|((from, to), (bytes, items))| Line {
            from: from.to_string(),
            to: to.to_string(),
            from_point: at[from].clone(),
            to_point: at[to].clone(),
            bytes: bytes.round() as u64,
            items: items.len() as u64,
        })
        .collect();
    out.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| (&a.from, &a.to).cmp(&(&b.from, &b.to)))
    });
    out
}
