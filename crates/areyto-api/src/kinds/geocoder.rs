//! `areyto_geocoder`: coordinates to place names and back.
//!
//! An address to a point (GeoIP) is not a geocoder; it is an enricher.

use guatiao::library::ProviderError;
use guatiao::{FromValue, Schema, ToValue};

use crate::place::{BBox, PlaceName, Point};

/// Names places.
#[guatiao::kind(name = "areyto_geocoder")]
pub trait Geocoder: Send + Sync {
    /// Whether it works offline and what it sends.
    fn describe(&self) -> Result<GeocoderInfo, ProviderError>;

    /// The name of each point, in order; an empty name where it has none.
    fn reverse(&self, points: Vec<Point>) -> Result<Vec<PlaceName>, ProviderError>;

    /// Places whose name matches `text`.
    fn search(&self, text: &str) -> Result<Vec<PlaceHit>, ProviderError> {
        let _ = text;
        Err(crate::error::unsupported("search"))
    }
}

/// A geocoder, described.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct GeocoderInfo {
    /// Its id.
    pub id: String,
    /// What to show.
    pub title: String,
    /// Whether it answers without the network.
    #[map(default)]
    pub offline: bool,
    /// Whether it sends coordinates off this node.
    #[map(default)]
    pub sends_coordinates: bool,
    /// The levels it names: `country`, `region`, `locality`.
    #[map(default)]
    pub levels: Vec<String>,
}

/// A place a search found.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct PlaceHit {
    /// Its name.
    pub name: PlaceName,
    /// Where it is.
    pub point: Point,
    /// Its extent.
    pub bbox: Option<BBox>,
}
