#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

extern crate alloc;

pub use cibucan;
pub use guatiao;

pub mod codecs;
pub mod error;
pub mod facets;
pub mod formats;
pub mod kinds;
mod memory;
pub mod models;
pub mod names;
pub mod needs;
pub mod place;
pub mod playback;
pub mod selector;
pub mod shape;
pub mod time;

#[cfg(feature = "testing")]
#[cfg_attr(docsrs, doc(cfg(feature = "testing")))]
pub mod testing;

pub use kinds::content_type::ContentType;
pub use kinds::converter::Converter;
pub use kinds::enricher::{EnrichInput, Enricher};
pub use kinds::geocoder::Geocoder;
pub use kinds::metadata::Metadata;
pub use kinds::output::{Lent, Making, Output};
pub use kinds::play_target::{PlayEvents, PlaySession, PlayTarget};
pub use kinds::source::{ByteSink, ByteStream, Source, SourceAccess};
pub use kinds::tiles::Tiles;
pub use kinds::vocabulary::Vocabulary;
pub use memory::Memory;

/// Every kind, for `guatiao::library::kind::kind_document`: the description other languages' kinds are generated
/// from (`include/areyto_api.kinds.json`).
pub const KINDS: &[guatiao::library::kind::Describe] = &[
    <dyn ContentType as guatiao::library::Kind>::describe,
    <dyn Metadata as guatiao::library::Kind>::describe,
    <dyn Source as guatiao::library::Kind>::describe,
    <dyn Vocabulary as guatiao::library::Kind>::describe,
    <dyn Enricher as guatiao::library::Kind>::describe,
    <dyn Converter as guatiao::library::Kind>::describe,
    <dyn Geocoder as guatiao::library::Kind>::describe,
    <dyn Tiles as guatiao::library::Kind>::describe,
    <dyn PlayTarget as guatiao::library::Kind>::describe,
    <dyn ByteStream as guatiao::library::Kind>::describe,
    <dyn ByteSink as guatiao::library::Kind>::describe,
    <dyn SourceAccess as guatiao::library::Kind>::describe,
    <dyn EnrichInput as guatiao::library::Kind>::describe,
    <dyn PlaySession as guatiao::library::Kind>::describe,
    <dyn PlayEvents as guatiao::library::Kind>::describe,
    <dyn Output as guatiao::library::Kind>::describe,
    <dyn Lent as guatiao::library::Kind>::describe,
    <dyn Making as guatiao::library::Kind>::describe,
];
