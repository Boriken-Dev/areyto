//! Map tiles from a PMTiles v3 archive on this machine: one file holding a whole tile pyramid,
//! read by the `pmtiles` crate's synchronous reader, so the map works without the network.
//!
//! [`PmTiles`] is the tile set. Its settings name the archive; its format, zooms, title and
//! attribution come from the archive's header and metadata, unless the settings name them.

#![forbid(unsafe_code)]

extern crate alloc;

use alloc::sync::Arc;
use core::fmt;
use std::fs::File;
use std::path::{Path, PathBuf};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, FromValue, Provider, Schema, ToValue};
use areyto_api::kinds::tiles::{Tile, Tiles, TilesInfo};
use areyto_api::models::Image;
use pmtiles::{NoCache, PmTilesReader, TileCoord};

/// The tile set's id.
pub const ID: &str = "pmtiles";

/// How long a browser may keep a tile without asking again, in seconds: a day, since the archive may be replaced by a
/// newer one under the same name.
pub const FRESH_S: u64 = 24 * 60 * 60;

/// How a PMTiles tile set is set up.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct PmTilesConfig {
    /// The archive's path.
    pub path: PathBuf,
    /// What to show; absent, takes the archive's `name`, else its file name.
    pub title: Option<String>,
    /// The attribution the map shows; absent, takes the archive's `attribution`.
    pub attribution: Option<String>,
}

/// One PMTiles archive, as a tile set.
#[derive(Clone, Provider)]
#[provider(Tiles, crate = ::areyto_api::guatiao, id = "areyto_tiles_pmtiles", name = "PMTiles map", config = PmTilesConfig)]
pub struct PmTiles {
    reader: Arc<PmTilesReader<File, NoCache>>,
    info: TilesInfo,
}

impl fmt::Debug for PmTiles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PmTiles")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl TryFrom<PmTilesConfig> for PmTiles {
    type Error = ProviderError;

    fn try_from(config: PmTilesConfig) -> Result<PmTiles, ProviderError> {
        PmTiles::open(
            &config.path,
            config.title.as_deref(),
            config.attribution.as_deref(),
        )
    }
}

/// The text of `key` in the archive's metadata, a JSON object.
fn metadata_text(metadata: &str, key: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(metadata).ok()?;
    let text = json.get(key)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn pm_error(e: pmtiles::PmtError) -> ProviderError {
    match e {
        pmtiles::PmtError::Reading(e) => areyto_kit::from_io(&e),
        other => error::bad_value(&format!("not a readable PMTiles v3 archive: {other}")),
    }
}

impl PmTiles {
    /// The archive at `path`; a `title` or `attribution` not given is taken from its metadata.
    pub fn open(
        path: impl AsRef<Path>,
        title: Option<&str>,
        attribution: Option<&str>,
    ) -> Result<PmTiles, ProviderError> {
        let path = path.as_ref();
        let file = File::open(path).map_err(|e| areyto_kit::from_io(&e))?;
        let reader = PmTilesReader::try_from_source(file).map_err(pm_error)?;
        let header = reader.get_header();
        let metadata = reader.get_metadata().unwrap_or_default();
        let pick = |given: Option<&str>, key: &str| {
            given.map_or_else(
                || metadata_text(&metadata, key),
                |g| Some(g.trim().to_string()),
            )
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let info = TilesInfo {
            id: ID.to_string(),
            title: pick(title, "name").unwrap_or(stem),
            format: header.tile_type.content_type().to_string(),
            min_zoom: header.min_zoom,
            max_zoom: header.max_zoom,
            attribution: pick(attribution, "attribution").unwrap_or_default(),
            copyright: String::new(),
            offline: true,
        };
        Ok(PmTiles {
            reader: Arc::new(reader),
            info,
        })
    }
}

impl Tiles for PmTiles {
    fn describe(&self) -> Result<TilesInfo, ProviderError> {
        Ok(self.info.clone())
    }

    fn tile(&self, z: u8, x: u32, y: u32) -> Result<Image, ProviderError> {
        let coord = TileCoord::new(z, x, y).map_err(|_| {
            error::bad_value(&format!("no tile {z}/{x}/{y}: past the edge of its zoom"))
        })?;
        let bytes = self
            .reader
            .get_tile_decompressed(coord)
            .map_err(pm_error)?
            .ok_or_else(|| error::not_found(&format!("the archive has no tile {z}/{x}/{y}")))?;
        Ok(Image {
            mime: self.info.format.clone(),
            bytes: Bytes::from(bytes.to_vec()),
        })
    }

    fn fresh_tile(&self, z: u8, x: u32, y: u32) -> Result<Tile, ProviderError> {
        Ok(Tile {
            image: self.tile(z, x, y)?,
            fresh_s: Some(FRESH_S),
        })
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
