//! The contract, pinned.
//!
//! An extension built against this crate keeps working with a newer core only while two things hold, and neither is
//! checked by the compiler:
//!
//! - the **tables**: each kind's name and the hash Guatiao takes over the name and the argument and return types, as
//!   written, of every slot the kind was born with, defaulted ones included; and a hash of its own for each later
//!   generation (`#[guatiao(since = N)]`), which an extension may lack;
//! - the **required keys** of each model: a field that is neither an `Option` nor defaulted.
//!
//! These tests record both. A failure here is not a test to update in passing: it means every extension already
//! built stops loading (a table) or starts failing at its first call (a key).

use areyto_api::facets::{
    Anchor, Entity, FacetDef, FacetValue, Part, Relation, Selector, Sensitivity,
};
use areyto_api::guatiao::library::Kind;
use areyto_api::guatiao::{Map, Schema, Value};
use areyto_api::kinds::content_type::{
    ContentTypeInfo, ItemKindInfo, Page, PageItem, PageLine, PageSection, Probe, Probed,
    Recognition, SelectorDef,
};
use areyto_api::kinds::converter::{ConverterInfo, Cost, Edge};
use areyto_api::kinds::enricher::{
    Applies, EnricherInfo, Enrichment, FrameInfo, FrameList, FrameSpec, Job, ModelInfo,
};
use areyto_api::kinds::geocoder::{GeocoderInfo, PlaceHit};
use areyto_api::kinds::metadata::{Candidate, MetadataInfo, Written};
use areyto_api::kinds::output::{
    Engine, Measure, Offer, Offers, Original, OutputAsk, OutputInfo, OutputItem, OutputTake,
    Variant, Wanted,
};
use areyto_api::kinds::play_target::{
    Accepts, Command, Destination, Fit, Input, PlayRequest, Resume, SessionState, TargetInfo,
};
use areyto_api::kinds::source::{Change, ChangePage, ClientInfo, Entry, EntryPage, SourceInfo};
use areyto_api::kinds::tiles::TilesInfo;
use areyto_api::kinds::vocabulary::{Term, TermPage, VocabularyInfo};
use areyto_api::models::{
    ArtRef, GroupKey, IconRef, Image, ItemRecord, ItemRef, Notice, OwnRows, Person, Record,
    RecordDecl,
};
use areyto_api::place::{BBox, Geometry, PlaceName, PlaceValue, Point, TrackPoint};
use areyto_api::shape::{
    LiveShape, Position, SequenceShape, SetRef, Shape, StreamShape, TocEntry, Track, UnitFlags,
};
use areyto_api::time::TimeValue;
use areyto_api::{
    ByteSink, ByteStream, ContentType, Converter, EnrichInput, Enricher, Geocoder, Lent, Making,
    Metadata, Output, PlayEvents, PlaySession, PlayTarget, Source, SourceAccess, Tiles, Vocabulary,
};

fn table<K: ?Sized + Kind>() -> (&'static str, bool, u32) {
    (K::NAME, K::OBJECT, K::FLOOR_HASH)
}

fn later<K: ?Sized + Kind>() -> Vec<u32> {
    K::GENERATIONS.iter().map(|(_, hash)| *hash).collect()
}

#[test]
fn every_kind_has_the_table_built_extensions_were_built_against() {
    let tables = [
        table::<dyn ContentType>(),
        table::<dyn Metadata>(),
        table::<dyn Source>(),
        table::<dyn Vocabulary>(),
        table::<dyn Enricher>(),
        table::<dyn Converter>(),
        table::<dyn Geocoder>(),
        table::<dyn Tiles>(),
        table::<dyn PlayTarget>(),
        table::<dyn ByteStream>(),
        table::<dyn ByteSink>(),
        table::<dyn SourceAccess>(),
        table::<dyn EnrichInput>(),
        table::<dyn PlaySession>(),
        table::<dyn PlayEvents>(),
        table::<dyn Output>(),
        table::<dyn Lent>(),
        table::<dyn Making>(),
    ];
    assert_eq!(
        tables, PINNED,
        "a slot a kind was born with was changed or removed, one was added without `since`, or a type one of them \
         names was renamed: every extension built before this change is now refused at load."
    );
}

#[test]
fn a_kind_that_grew_keeps_the_hash_of_each_generation() {
    assert_eq!(
        later::<dyn ContentType>(),
        [CONTENT_TYPE_1],
        "`page`'s generation changed: every extension offering it is now refused at load."
    );
    assert_eq!(
        later::<dyn Tiles>(),
        [TILES_1],
        "`fresh_tile`'s generation changed: every extension offering it is now refused at load."
    );
}

const PINNED: [(&str, bool, u32); 18] = [
    ("areyto_content_type", false, 4142436114),
    ("areyto_metadata", false, 2567925309),
    ("areyto_source", false, 3956919109),
    ("areyto_vocabulary", false, 1364776248),
    ("areyto_enricher", false, 1215794248),
    ("areyto_converter", false, 1868510406),
    ("areyto_geocoder", false, 1457290361),
    ("areyto_tiles", false, 3013265714),
    ("areyto_play_target", false, 2747242944),
    ("areyto_byte_stream", true, 1424643115),
    ("areyto_byte_sink", true, 1250168288),
    ("areyto_source_access", true, 134104446),
    ("areyto_enrich_input", true, 1225599749),
    ("areyto_play_session", true, 1154007613),
    ("areyto_play_events", true, 3512574994),
    ("areyto_output", false, 3320105455),
    ("areyto_lent", true, 647889474),
    ("areyto_making", true, 1791978589),
];

/// `areyto_content_type`'s generation 1: `page`.
const CONTENT_TYPE_1: u32 = 705183261;

/// `areyto_tiles`' generation 1: `fresh_tile`.
const TILES_1: u32 = 965994961;

/// The keys a model's schema requires, sorted.
fn required<T: Schema>() -> Vec<String> {
    let schema = T::schema().expect("a model has a schema");
    let map: &Map = (&schema).try_into().expect("a model's schema is a map");
    let mut keys: Vec<String> = match map.get("required") {
        None => Vec::new(),
        Some(list) => {
            let list: &[Value] = list.try_into().expect("required is a list");
            list.iter()
                .map(|key| {
                    <&str>::try_from(key)
                        .expect("a required key is text")
                        .to_string()
                })
                .collect()
        }
    };
    keys.sort();
    keys
}

macro_rules! required_keys {
    ($($model:ty => [$($key:literal),* $(,)?]),* $(,)?) => {{
        let mut found = Vec::new();
        let mut pinned = Vec::new();
        $(
            found.push((stringify!($model), required::<$model>()));
            let mut keys: Vec<String> = vec![$($key.to_string()),*];
            keys.sort();
            pinned.push((stringify!($model), keys));
        )*
        (found, pinned)
    }};
}

#[test]
fn every_model_requires_the_keys_built_extensions_send() {
    let (found, pinned) = required_keys! {
        // shared models
        ItemRef => ["id"],
        ItemRecord => ["id", "content_type", "item_kind"],
        GroupKey => ["kind", "key", "title"],
        Image => ["mime", "bytes"],
        IconRef => [],
        ArtRef => ["kind", "key"],
        Notice => ["level", "text"],
        Person => ["name"],
        Record => [],
        RecordDecl => ["name", "schema"],
        OwnRows => ["record"],
        // shape
        Shape => ["temporality", "structure"],
        SequenceShape => ["unit"],
        UnitFlags => ["index"],
        StreamShape => ["clock"],
        Track => ["kind"],
        LiveShape => [],
        TocEntry => ["label"],
        Position => ["set", "axis", "index"],
        SetRef => [],
        // facets
        FacetDef => ["id", "title", "value"],
        FacetValue => ["facet", "value", "source"],
        Anchor => ["kind"],
        Entity => ["id", "type", "label"],
        Relation => ["from", "to", "kind"],
        Sensitivity => ["level", "source"],
        Part => ["key", "title", "item_kind", "selector"],
        Selector => ["kind", "value"],
        // time and place
        TimeValue => ["start", "reason", "source"],
        PlaceValue => ["geometry", "reason", "via"],
        Geometry => ["kind"],
        Point => ["lat", "lon"],
        TrackPoint => ["lat", "lon", "t"],
        BBox => ["west", "south", "east", "north"],
        PlaceName => [],
        // content types
        ContentTypeInfo => ["id", "title", "item_kinds"],
        ItemKindInfo => ["id", "title", "shape"],
        Probe => ["name", "key"],
        Recognition => ["item_kind", "confidence"],
        Probed => [],
        SelectorDef => ["kind", "title"],
        PageItem => ["item"],
        Page => [],
        PageSection => ["title", "lines"],
        PageLine => ["label", "text"],
        // metadata
        MetadataInfo => ["id", "title", "location"],
        Candidate => ["key", "title", "confidence"],
        Written => [],
        // sources
        SourceInfo => ["scheme"],
        Entry => ["key", "name", "stamp"],
        EntryPage => ["entries"],
        ChangePage => ["changes", "next"],
        Change => ["kind", "key"],
        ClientInfo => [],
        // vocabularies
        VocabularyInfo => ["id", "title"],
        Term => ["id", "label"],
        TermPage => ["terms"],
        // enrichers
        EnricherInfo => ["id", "title", "input", "when"],
        Applies => [],
        ModelInfo => ["name", "version"],
        Job => ["id", "item", "device"],
        Enrichment => [],
        FrameSpec => ["edge"],
        FrameList => ["frames"],
        FrameInfo => ["index", "width", "height"],
        // converters
        ConverterInfo => ["id", "title", "edges"],
        Edge => ["id", "from", "to", "cost"],
        Cost => [],
        // outputs
        OutputInfo => ["id", "title", "takes", "gives"],
        Measure => ["id", "title"],
        OutputItem => ["id", "content_type", "item_kind"],
        OutputTake => ["format"],
        OutputAsk => [],
        Offers => [],
        Original => ["played"],
        Offer => ["key", "format", "how", "given"],
        Variant => [],
        Wanted => ["key"],
        Engine => ["id", "edges"],
        // geocoders and tiles
        GeocoderInfo => ["id", "title"],
        PlaceHit => ["name", "point"],
        TilesInfo => ["id", "title", "format", "max_zoom", "attribution"],
        // play targets
        TargetInfo => ["id", "title", "mode", "runs_in", "right"],
        Accepts => [],
        Destination => ["id", "name", "kind"],
        Fit => ["direct"],
        PlayRequest => ["item", "destination", "input", "format"],
        Input => ["url"],
        Resume => [],
        SessionState => ["state"],
        Command => ["name"],
    };
    assert_eq!(
        found, pinned,
        "a model's required keys changed: an extension that leaves a newly required key out now fails at its first \
         call, and one that sends a key no longer required is still read. Add an `Option` field instead."
    );
}
