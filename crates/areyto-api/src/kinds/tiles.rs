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

    /// The tile at `z`/`x`/`y` with how long a copy of it stays good ([`Tile::fresh_s`]): what the server tells a
    /// browser to keep. By default [`Tiles::tile`], with nothing said of its time.
    #[guatiao(since = 1)]
    fn fresh_tile(&self, z: u8, x: u32, y: u32) -> Result<Tile, ProviderError> {
        Ok(Tile {
            image: self.tile(z, x, y)?,
            fresh_s: None,
        })
    }
}

/// A tile, and how long a copy of it stays good.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Tile {
    /// The tile.
    pub image: Image,
    /// For how many more seconds a copy may be shown without asking again: `Some(0)` to ask each time, `None` when
    /// the tile set does not say.
    pub fresh_s: Option<u64>,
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
    /// An address where the attribution is spelled out in full (a copyright page), linked from the map; empty when
    /// it has none.
    #[map(default)]
    pub copyright: String,
    /// Whether it answers without the network.
    #[map(default)]
    pub offline: bool,
}
