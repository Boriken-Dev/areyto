//! Places: the box each geometry is indexed by, `within` boxes, and the map's clusters.

use areyto_api::place::Geometry;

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
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    /// The cell's column, from the antimeridian eastwards.
    pub x: u32,
    /// The cell's row, from the south pole northwards.
    pub y: u32,
    /// How many places.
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
