//! `areyto_tiles`: map tiles for the map view, served to the app through the server.

use guatiao::library::ProviderError;
use guatiao::{FromValue, Schema, ToValue};

use crate::models::Image;

/// Map tiles, in the XYZ scheme.
#[guatiao::kind(name = "areyto_tiles")]
pub trait Tiles: Send + Sync {
    /// Its format, zooms and attribution.
    fn describe(&self) -> Result<TilesInfo, ProviderError>;

    /// The tile at zoom `z`, column `x`, row `y`; its `mime` says raster or vector.
    fn tile(&self, z: u8, x: u32, y: u32) -> Result<Image, ProviderError>;
}

/// A tile set, described.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct TilesInfo {
    /// Its id.
    pub id: String,
    /// What to show.
    pub title: String,
    /// The format of its tiles: `image/png`, `application/vnd.mapbox-vector-tile`.
    pub format: String,
    /// The lowest zoom it has.
    #[map(default)]
    pub min_zoom: u8,
    /// The highest zoom it has.
    pub max_zoom: u8,
    /// The attribution the map must show.
    pub attribution: String,
    /// Whether it answers without the network.
    #[map(default)]
    pub offline: bool,
}
