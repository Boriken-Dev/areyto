//! Where an item is from. An item has several places, each with its reason; the map view reads them.

use guatiao::{FromValue, Schema, Timestamp, ToValue};

/// One place of an item.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct PlaceValue {
    /// Where.
    pub geometry: Geometry,
    /// [`names::place_reason`](crate::names::place_reason).
    pub reason: String,
    /// How far off it may be, in metres.
    pub accuracy_m: Option<f64>,
    /// Its name, from a geocoder or the writer.
    pub name: Option<PlaceName>,
    /// How it was found: `exif`, `geoip:<database>@<edition>`, `person:<id>`.
    pub via: String,
    /// The entity it belongs to: a capture's host.
    pub entity: Option<String>,
}

/// A point, an area or a track. Which field is set follows [`kind`](Geometry::kind):
/// [`names::geometry`](crate::names::geometry).
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Geometry {
    /// [`names::geometry`](crate::names::geometry).
    pub kind: String,
    /// A point's position.
    pub point: Option<Point>,
    /// A region as a box.
    pub bbox: Option<BBox>,
    /// A region as a GeoJSON polygon geometry, as text.
    pub polygon: Option<String>,
    /// A track's points, in time order.
    #[map(default)]
    pub track: Vec<TrackPoint>,
}

impl Geometry {
    /// A point.
    pub fn point(lat: f64, lon: f64) -> Geometry {
        Geometry {
            kind: crate::names::geometry::POINT.to_string(),
            point: Some(Point {
                lat,
                lon,
                alt: None,
            }),
            ..Geometry::default()
        }
    }
}

/// A position on the Earth, WGS 84.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Point {
    /// Latitude, degrees.
    pub lat: f64,
    /// Longitude, degrees.
    pub lon: f64,
    /// Altitude above the ellipsoid, metres.
    pub alt: Option<f64>,
}

/// A point of a track.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
pub struct TrackPoint {
    /// Latitude, degrees.
    pub lat: f64,
    /// Longitude, degrees.
    pub lon: f64,
    /// When it was there.
    pub t: Timestamp,
}

/// A box on the Earth, degrees.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct BBox {
    /// Westmost longitude.
    pub west: f64,
    /// Southmost latitude.
    pub south: f64,
    /// Eastmost longitude.
    pub east: f64,
    /// Northmost latitude.
    pub north: f64,
}

/// A place's name.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct PlaceName {
    /// ISO 3166-1 alpha-2.
    pub country: Option<String>,
    /// A state, province or region.
    pub region: Option<String>,
    /// A city or town.
    pub locality: Option<String>,
    /// The whole name as shown.
    pub label: Option<String>,
}
