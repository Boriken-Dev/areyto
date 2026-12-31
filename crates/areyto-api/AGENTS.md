# `areyto-api` — API header

Header-file-style reference for the `areyto-api` crate: every public item with its signature, contract and gotchas, so
the crate can be used without reading its source. It ships inside the package and is self-contained. Development
documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

| Flag | Adds | Default |
| --- | --- | --- |
| `testing` | `areyto_api::testing`: a contract suite and a mock for each kind a provider implements, what a node lends an output, a test HTTP server, a test's own `Folder`, `read_all` | off |

MSRV: Rust 1.100. A default build depends on `guatiao` (feature `provider`) and `cibucan` (the flow kinds an output
speaks: its engines' steps and runs, its outlets and their listings) and nothing else.

Imports: the root re-exports `guatiao`, `cibucan` and every kind's trait (`ContentType`, `Metadata`, `Source`,
`Vocabulary`, `Enricher`, `Converter`, `Output`, `Geocoder`, `Tiles`, `PlayTarget`, and the object kinds
`ByteStream`, `ByteSink`, `SourceAccess`, `EnrichInput`, `PlaySession`, `PlayEvents`, `Lent`, `Making`), `Memory` and `KINDS`. Public modules: `kinds` (one module per kind,
with its models), `models`, `shape`, `facets`, `time`, `place`, `names`, `formats`, `needs`, `playback`, `error`,
`codecs`, `selector`, `testing`. A provider names Guatiao only through this crate: `crate = ::areyto_api::guatiao` in `#[provider(..)]`.

No `unsafe`: `#![forbid(unsafe_code)]`.

## How a kind behaves (`areyto_api::kinds`)

- A provider kind is a `Send + Sync` trait of `&self` methods; an object kind (`ByteStream`, `ByteSink`,
  `SourceAccess`, `EnrichInput`, `PlaySession`, `PlayEvents`, `Lent`, `Making`) is `Send`, of `&mut self` methods,
  owned by whoever holds it last. A Rust value becomes an object with `value.into_object()`, a method every object kind's trait has.
- A method with no body is **required**; one with a body is **optional**, and its body is what runs when a provider
  leaves the slot out. Optional slots answer `error::unsupported(..)` unless their entry below says otherwise.
- Calls are synchronous; the server makes them from blocking threads. Only `Enricher::enrich`, the reads of a stream
  and `SourceAccess::read` may block.
- Every slot answers `Result<_, ProviderError>`; build the error with `areyto_api::error`.
- `Object<dyn K>` handed in is the callee's to drop; `&mut dyn K` is lent for the call and never kept.

## Every kind, for other languages (`areyto_api::KINDS`)

```rust
pub const KINDS: &[guatiao::library::kind::Describe];
```

The eighteen kinds. `guatiao::library::kind::kind_document(KINDS)` writes the JSON description
committed as `include/areyto_api.kinds.json` (in the package), from which Guatiao's generators write each kind for
another language.

## `areyto_content_type` (`kinds::content_type`)

```rust
pub trait ContentType: Send + Sync {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError>;                          // required
    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError>;               // required
    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError>;                          // default: its item kind's name
    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError>;         // optional
    fn thumbnail(&self, stream: &mut dyn ByteStream, edge: u32) -> Result<Image, ProviderError>; // optional
    fn check_selector(&self, item_kind: String, selector: Selector) -> Result<Selector, ProviderError>; // optional
    fn select(&self, item_kind: String, input: Object<dyn ByteStream>, selector: Selector)
    -> Result<Object<dyn ByteStream>, ProviderError>;                                     // optional
    fn unit(&self, item_kind: String, stream: &mut dyn ByteStream, ask: UnitAsk)
    -> Result<Unit, ProviderError>;                                                       // optional
    fn page(&self, item: PageItem) -> Result<Page, ProviderError>;                        // optional, since 1
}
```

- `describe`: `ContentTypeInfo { id, title, icon: Option<IconRef>, item_kinds: Vec<ItemKindInfo>, facets:
  Vec<FacetDef>, terms: Vec<FacetTerms>, vocabularies: Vec<String>, formats: Vec<String>, name_hints: Vec<String>, records:
  Vec<RecordDecl>, unit_formats: Vec<String>, reader_version: Option<u32>, thumbnails: bool,
  thumbnail_formats: Vec<String> }` (the type's own tables,
  below; `unit_formats`, patterns allowed, are the item formats whose units `unit` answers). `thumbnails` (default
  false): whether it makes thumbnails of its items; a client lists `thumb` among an item's pictures only when it does,
  so a type that implements `thumbnail` sets it. `thumbnail_formats` (patterns allowed; none: all) narrows it to
  the item formats it can draw, so an item of another (a comic in RAR) lists no `thumb` that would answer 404. `reader_version` (`None` is 0):
  raise it with a change to `recognise` or `probe` that reads an entry differently, and the next scan reads again
  every entry the type covers (its name hints match, or its item is of the type), the declined and failed included.
  `FacetTerms { facet, terms: Vec<Term> }` names a facet's terms for a client to show (`Term.id` is the whole value,
  each level of a hierarchical facet a term of its own); a value it does not list is shown as it is.
  `ItemKindInfo { id, title, icon, card: Option<String> (names::card), parent: Option<String>, shape: Shape, list_columns: Vec<String>, detail:
  Vec<String>, selectors: Vec<SelectorDef> }`. Every item kind has a shape the core presents (`Shape::check` empty); a
  container's structure is `container`.
- `recognise` is pure and cheap: no I/O beyond the `Probe { name, key, size, mime, head: Option<Bytes>, siblings }`.
  `head` is at most the first 64 KiB, sent only when a `name_hints` pattern matched. It answers `Recognition {
  item_kind, confidence: u8 (0..=100; 0 is "not mine", `Recognition::not_mine()`), group: Option<GroupKey>, positions:
  Vec<Position>, parts: Vec<String>, shape: Option<Shape>, format: Option<String>, hints: Map }`. A recognised item kind is one
  `describe` names. `format` is the file's own MIME type, as its bytes say. `hints` are facet values its name says: a
  `title` there names the item before one read in the bytes; for any other facet what `probe` reads stands.
- `icon` reads the item as an `ItemRecord` map (`ItemRecord::from_map`).
- `probe` reads technical facts: `Probed { facts: Map, shape: Option<Shape>, times: Vec<TimeValue>, facets:
  Vec<FacetValue>, parts: Vec<Part>, own: Vec<OwnRows>, notices: Vec<Notice> }` (notices: what the bytes would not
  give, beside what was read, a file cut short; the core reports them under the entry's key; parts: entries of the catalog for separate works the file
  holds, a cue sheet's tracks or a capture's flows, never chapters, which are the shape's `toc`; `own`: rows of the
  type's declared tables). `facts` are the type's record fields, each a value of its layer. `thumbnail` answers an `Image`
  no larger than `edge` on its longer side; an item it cannot draw (no cover, a format it does not decode) is an
  error, which the server remembers until the entry changes.
- Parts a person makes: an item kind lists the slices its type can make of it, `SelectorDef { kind (names::selector),
  title, syntax, examples }`; the core offers a person only those kinds. `check_selector(item_kind, selector)` checks a
  declared kind's value and answers it in its plain form (`bad_value` naming what is wrong; the core's kinds through
  `selector::normalise`); the default answers `unsupported`. `select(item_kind, input, selector)` answers the slice's
  bytes in the item's own format, for a type that cuts its format (a capture's matching frames); `item_kind` is the
  whole's. The suite checks every example of every declared kind, and that a checked value checks again to itself.
- `unit(item_kind, stream, UnitAsk { index: u32, path: Option<String>, edge: Option<u32>, takes: Vec<String> })`
  answers one unit of the item, for a client that draws it: `Unit { format, bytes: Bytes, path: Option<String>, width,
  height }`. A picture (a page, a photograph) comes as its own bytes when no `edge` is asked and its format is one of
  `takes` (patterns allowed; empty takes any), else fitted to `edge` pixels on its longer side, never enlarged, in the
  first of `takes` the type writes. A reflowable section comes as its document, `path` naming the member it is; with
  `path` set, `index` is ignored and the member of that path is answered when the publication's own manifest lists
  it. `not_found` past the last unit or for a member not listed; `bad_value` for a path with `.`, `..`, a leading `/`,
  a backslash or an empty step; `refused` for a script or an edge out of range; `unsupported` for a format whose
  units the type does not draw, saying which. Declare the formats it answers in `unit_formats`: a client is offered
  units only for those.
- `page(PageItem { item: ItemRecord, own: Vec<OwnRows>, beside: Vec<String>, size: Option<u64> })` lays out an
  item's details: `Page { badges: Vec<String>, sections: Vec<PageSection { title, lines: Vec<PageLine { label, text }>
  }> }`. `own` are its rows of the type's tables, `beside` the names of the files that belong to it, `size` its file's
  bytes. Unsupported (the default) leaves the node to show the item kind's `detail` facets, with their units, as one
  section. The node says what it knows of the file (library, name, size, times) itself.
- **Every slot a kind was born with is in its table's hash, defaulted ones too**: changing one refuses every extension
  built before it at load. A kind grows by a slot marked `#[guatiao(since = N)]` with a default body, after the last
  one; extensions built before it keep loading and `has_slot(<Trait>Slot::Name)` says they lack it. A model field is in
  no hash: a model grows by an `Option` field (`reader_version` did).

## `areyto_metadata` (`kinds::metadata`)

```rust
pub trait Metadata: Send + Sync {
    fn describe(&self) -> Result<MetadataInfo, ProviderError>;                                           // required
    fn find(&self, item: ItemRef, at: &mut dyn SourceAccess) -> Result<Vec<Candidate>, ProviderError>;    // required
    fn read(&self, item: ItemRef, key: &str, at: &mut dyn SourceAccess) -> Result<Record, ProviderError>; // required
    fn write(&self, item: ItemRef, record: Record, at: &mut dyn SourceAccess) -> Result<Written, ProviderError>;
    fn artwork(&self, item: ItemRef, art: ArtRef, at: &mut dyn SourceAccess) -> Result<Image, ProviderError>;
    fn icon(&self, item: ItemRef, record: &Map) -> Result<IconRef, ProviderError>; // default: IconRef::default()
}
```

- `MetadataInfo { id, title, content_types: Vec<String> ("*" for any), location (names::location), facets, writes,
  artwork, sends_content, records: Vec<RecordDecl>, reader_version: Option<u32>, pace: Option<Pace>, notices:
  Vec<Notice> }` (`reader_version` raised with a change to `find` or `read`: the next scan reads again the entries of
  every item of a type it covers, and lookups search again); a record `read` answers carries its rows in
  `Record::own`. `Pace { per_second: u32 (4), at_once: u32 (2) }`: how fast lookups may ask a provider at location
  `online` or `remote` (those are asked by jobs off the scan, never during it). `notices`: what its terms ask to be
  shown wherever what it says is (an attribution). `Candidate { key, title, year: Option<i32>, confidence: u8, detail:
  Map, artwork: Vec<ArtRef> }` (`artwork`: pictures a person chooses by). `Written { keys, notices }`.
- A lookup's `ItemRef` carries `title`, `year`, `ids` (catalog → id the item's metadata already gives), `indexes`
  (axis → index as text), `parents: Vec<Ancestor { id, item_kind, title, ids, indexes }>` (nearest first) and, for a
  container, `members: Vec<EntryRef { source, key }>`; a container has no `source` or `key`, and `at` refuses it.
- **A metadata provider never opens a path**: it reads and writes through `at`, which the core lends for the call and
  which answers `refused` when the library does not allow writing.

## `areyto_source` (`kinds::source`)

```rust
pub trait Source: Send + Sync {
    fn describe(&self) -> Result<SourceInfo, ProviderError>;                                 // required
    fn list(&self, cursor: &str) -> Result<EntryPage, ProviderError>;                        // required
    fn open(&self, key: &str, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError>; // required
    fn stat(&self, key: &str) -> Result<Entry, ProviderError>;
    fn changes(&self, since: &str) -> Result<ChangePage, ProviderError>;
    fn xattr(&self, key: &str) -> Result<Map, ProviderError>;
    fn set_xattr(&self, key: &str, name: &str, value: &[u8]) -> Result<(), ProviderError>;
    fn write(&self, key: &str, bytes: &[u8]) -> Result<(), ProviderError>;
    fn locate(&self, key: &str, client: ClientInfo) -> Result<String, ProviderError>; // default: Ok("") (proxy)
    fn metadata(&self, key: &str) -> Result<Record, ProviderError>;
    fn create(&self, key: &str, size_hint: i64) -> Result<Object<dyn ByteSink>, ProviderError>;
    fn remove(&self, key: &str) -> Result<(), ProviderError>;
}
pub trait ByteStream: Send {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError>; // 0 is the end; blocks, never "not now"
    fn size(&mut self) -> Result<i64, ProviderError>;                  // -1 is unknown
    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError>;     // optional
}
impl Memory { pub fn new(bytes: Vec<u8>) -> Memory; } // a ByteStream over bytes in memory, seeking (past the end: the end)
pub trait ByteSink: Send {
    fn write(&mut self, src: &[u8]) -> Result<(), ProviderError>;
    fn finish(&mut self) -> Result<Entry, ProviderError>; // the stored entry
    fn abort(&mut self) -> Result<(), ProviderError>;     // nothing left behind
}
pub trait SourceAccess: Send {
    fn list_dir(&mut self, key: &str) -> Result<Vec<Entry>, ProviderError>;
    fn stat(&mut self, key: &str) -> Result<Entry, ProviderError>;
    fn read(&mut self, key: &str, offset: u64, dst: &mut [u8]) -> Result<i64, ProviderError>;
    fn write(&mut self, key: &str, bytes: &[u8]) -> Result<(), ProviderError>;
    fn xattr(&mut self, key: &str) -> Result<Map, ProviderError>;
    fn set_xattr(&mut self, key: &str, name: &str, value: &[u8]) -> Result<(), ProviderError>;
}
```

- `SourceInfo { scheme, capabilities: Vec<String> (names::capability) }`: **an offer is permission to call** — the core
  calls `xattr`, `set_xattr`, `write`, `create`, `remove`, `changes`, `locate`, `metadata` and `ByteStream::seek` only
  when its capability is listed.
- `list("")` starts a whole walk, paged: `EntryPage { entries, next: Option<String>, skipped: Vec<String> }` until `next` is
  absent; `skipped` names what it holds and cannot give as an entry, and the scan says so.
  `Entry { key, parent: Option<String>, name, dir, size: Option<u64>, modified: Option<Timestamp>, stamp, mime, live,
  hash }`; the core diffs by `(source, key, stamp)`, so `stamp` changes whenever the bytes do.
- `changes(since)` answers `ChangePage { changes: Vec<Change { kind (names::change), key, entry: Option<Entry> }>, next,
  more }`; without it the core rescans. `ClientInfo { address, same_host, schemes }`.

## `areyto_vocabulary` (`kinds::vocabulary`)

```rust
pub trait Vocabulary: Send + Sync {
    fn describe(&self) -> Result<Vec<VocabularyInfo>, ProviderError>;           // required
    fn terms(&self, id: &str, cursor: &str) -> Result<TermPage, ProviderError>; // required, paged as list
    fn lookup(&self, id: &str, text: &str) -> Result<Vec<Term>, ProviderError>; // optional; case-insensitive
}
```

`VocabularyInfo { id, title, hierarchical, open, size: Option<u64> }`; `Term { id, label, parent: Option<String>,
aliases }`; `TermPage { terms, next: Option<String> }`. Only a hierarchical vocabulary has parents.

## `areyto_enricher` (`kinds::enricher`)

```rust
pub trait Enricher: Send + Sync {
    fn describe(&self) -> Result<EnricherInfo, ProviderError>;                                     // required
    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError>; // required; blocks
}
pub trait EnrichInput: Send {
    fn record(&mut self) -> Result<Map, ProviderError>; // an ItemRecord
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError>;
    fn convert(&mut self, format: &str, options: Map) -> Result<Object<dyn ByteStream>, ProviderError>;
    fn progress(&mut self, done: f64) -> Result<bool, ProviderError>;             // false: cancelled, stop
}
```

- `EnricherInfo { id, title, applies_to: Vec<Applies>, produces: Vec<FacetDef>, requires: Vec<String>, input
  (names::input, or the format it asks of `convert`: `image/jpeg`, `text/plain`), compute: Vec<String> (names::compute), sends_content, model: Option<ModelInfo { name, version,
  licence }>, when (names::when), records: Vec<RecordDecl> }`. `Applies { content_types, item_kinds, structures, temporalities, formats,
  selectors }` matches a whole when every non-empty list names it, and a part only when `selectors` also names the
  kind of its slice (an enricher reads a part's slice itself; empty `selectors`: wholes only).
- `Job { id, item: ItemRef, device, options: Map, selector: Option<Selector> }`: `selector` is set when the item is a
  part, of a kind its `Applies::selectors` names; `input` serves the whole's bytes and the enricher reads only the
  slice. `Enrichment { facets, entities,
  relations, places, times, parts: Vec<Part>, sensitivity: Option<Sensitivity>, notices, own: Vec<OwnRows> }`; a part an enricher reports
  is kept until its next run stops reporting it. Every value is of a facet in `produces` and names
  `enricher:<id>` as its source (`names::source::of`).
- `convert(format, options)` gives the item in a format, made by the outputs of its content type as `/content` makes it.
  Options are named as `/content` names them (`limit.max_edge`, `track.sound`, `output`, `unit`, an output's own). Only
  an enricher whose `input` is a format is lent it. `not_found` (nothing gives that form of the item) and `busy` are
  passed on, not handled: the node settles the job by them. The bytes come as they are made, so a read may fail too.
- An enricher never decodes video and never opens a path: it reads through `input`.

## `areyto_converter` (`kinds::converter`)

```rust
pub trait Converter: Send + Sync {
    fn describe(&self) -> Result<ConverterInfo, ProviderError>; // required
    fn open(&self, edge: &str, input: Object<dyn ByteStream>, options: Map)
    -> Result<Object<dyn ByteStream>, ProviderError>;          // required
    fn predict(&self, edge: &str, input: &mut dyn ByteStream) -> Result<Map, ProviderError>; // optional
}
```

`ConverterInfo { id, title, edges: Vec<Edge> }`; `Edge { id, from (a format or a pattern: image/*), to, selector:
Option<String>, cost: Cost { cpu: f32, ratio: f32 (default 1.0), latency_ms: u32 }, lossless, streaming, seek
(names::seek, default none), removes: Vec<String>, compute, sends_content, options: Option<Value> (a schema) }`. `open`
is a pull: reading the output pulls the input. An unknown edge is refused.

## `areyto_output` (`kinds::output`): what an item is given in

The provider knows the medium: what can be made of an item, whether who asks plays it and within their limits, what
its pieces hold. The node knows who asks: rights and tickets, keeping pieces, counting and ending makings, and
back-pressure, which is only that it stops calling `next`. A provider opens no file or socket and keeps nothing between
calls: what it needs is lent (`Lent`).

```rust
pub trait Output: Send + Sync {
    fn describe(&self) -> Result<OutputInfo, ProviderError>;                                  // required
    fn offers(&self, item: OutputItem, ask: OutputAsk, lent: Object<dyn Lent>)
    -> Result<Offers, ProviderError>;                                                         // required
    fn open(&self, item: OutputItem, wanted: Wanted, lent: Object<dyn Lent>)
    -> Result<Object<dyn ByteStream>, ProviderError>;                                         // optional
    fn listing(&self, item: OutputItem, key: String, lent: Object<dyn Lent>)
    -> Result<Object<dyn cibucan::Listing>, ProviderError>;                                   // optional
    fn make(&self, item: OutputItem, key: String, rendition: String, first: u64, lent: Object<dyn Lent>,
            wake: Object<dyn cibucan::Signal>) -> Result<Object<dyn Making>, ProviderError>;  // optional
}
pub trait Lent: Send {          // object kind; the node's. A slot it will not serve answers refused or unsupported
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError>;         // the item's bytes
    fn beside(&mut self, name: &str) -> Result<Object<dyn ByteStream>, ProviderError>;        // a file that is its
    fn engines(&mut self) -> Result<Vec<Engine>, ProviderError>;         // Engine { id, edges }; busy while asked
    fn run(&mut self, engine: &str, open: cibucan::Open, wake: Object<dyn cibucan::Signal>)
    -> Result<Object<dyn cibucan::Run>, ProviderError>;
    fn outlets(&mut self) -> Result<Vec<cibucan::outlet::OutletInfo>, ProviderError>;
    fn recall(&mut self, name: &str) -> Result<Option<Bytes>, ProviderError>;                 // kept for these bytes
    fn remember(&mut self, name: &str, bytes: &[u8]) -> Result<(), ProviderError>;            // may be forgotten
}
pub trait Making: Send {        // object kind
    fn next(&mut self) -> Result<Next, ProviderError>;
    fn cancel(&mut self) -> Result<(), ProviderError>;                                        // next is then Ended
}
pub enum Next { Start { bytes: Bytes }, Piece { number: u64, bytes: Bytes }, Wait, Ended }    // tag "next"
```

- `OutputInfo { id, title, takes: Vec<String> (item formats, patterns), gives: Vec<String>, pieces: bool (needs an
  outlet), accompanies: bool, measures: Vec<Measure { id, title, unit: Option<String> }>, limits: Vec<String>,
  tracks: Vec<String>, selectors: Vec<String> (the kinds of slice it can give alone, `names::selector`), options:
  Option<Value> (a schema) }`.
- `accompanies` (false when not said): what the output offers goes with an item and is no way to play it (a text
  that goes beside it). A node lists its offers with the others (`/outputs`) and gives one when the output is named,
  and never puts one among the ways an item is played. Such an output judges no item as it is (`Offers::original`
  none). Its offers are answered whatever the ask takes, `played` saying whether that takes their format.
- `OutputItem { id, content_type, item_kind, format: Option<String>, shape: Shape, facets: Map, beside: Vec<String> }`.
- `OutputAsk { key: Option<String> (one offer's key alone), takes: Vec<OutputTake { format, piece_format: Option<String>, limits: Map }>, limits: Map, prefer: Option<String>
  (playback::prefer), tracks: Map, selector: Option<Selector> (the slice wanted alone), options: Map }`, every field defaulted, unknown keys refused: the JSON of a
  `PlaybackAsk` reads as one. Limits and tracks are open names the outputs declare. `ask.limits_for(&take)` is the
  take's limits over the ask's; `OutputAsk::taking(formats)` is the ask that takes those patterns with no limit. `ask.check(&[OutputInfo])` is `bad_value` (`unknown limit <name>`, `unknown track
  <name>`, `unknown slice <kind>`) for one none of them declares.
- `Offers { offers: Vec<Offer> (best first; the item as it is is not one), original: Option<Original { format: Option<String>, played,
  differs, measures }> (what the output judges of the item as it is), why: Vec<String> }`.
- `Offer { key, format, how (playback::how), played: bool, differs: Vec<String>, measures: Map, variants:
  Vec<Variant { name: Option<String>, measures }> (smallest first), seek: Option<String> (playback::seek), given
  (given::{WHOLE, UNITS, PIECES}), units: Option<u64> (given by unit), through: Option<String> (the outlet's id, in
  pieces), beside: Option<String> (a file given beside the item, not the item), varies: bool }`.
- A `key` is the same for the same item and ask, and satisfies `is_key` (1..=`KEY_LEN` of `[A-Za-z0-9._-]`, not
  beginning with `.`). The node keeps pieces under the item's bytes and the key. The key distinguishes offers whose pieces cannot stand in
  for each other. `listing` and `make` take no options, so an offer in pieces that one changes has it in its key, from
  `ask.options`; `open` is handed them.
- `open(Wanted { key, unit: Option<u64>, options })` gives a whole offer (no unit) or one unit of an offer given by
  unit; reading blocks until there are bytes, so a provider driving a run waits on its own signal.
- `listing` lists every piece of a whole item, made or not; its renditions' formats are ones the outlet `through`
  takes, so a provider judges codecs against the outlet too. A node with no outlet is offered nothing in pieces.
- `make` gives the pieces of `rendition` from `first` on: it may begin earlier for itself and gives none before.
  `Start` comes at most once, before any piece, and only for a format that has one. A making that would wait for
  something answers `Wait` and calls `wake` when it has more; a run it opens is given a signal that does. A piece
  and a rendition start can stand in for the corresponding piece or start from any other making of that offer
  unless it `varies`. Interchangeable pieces can have different bytes.

## `areyto_geocoder` and `areyto_tiles` (`kinds::geocoder`, `kinds::tiles`)

```rust
pub trait Geocoder: Send + Sync {
    fn describe(&self) -> Result<GeocoderInfo, ProviderError>;                        // required
    fn reverse(&self, points: Vec<Point>) -> Result<Vec<PlaceName>, ProviderError>;   // required; one per point, in order
    fn search(&self, text: &str) -> Result<Vec<PlaceHit>, ProviderError>;            // optional
}
pub trait Tiles: Send + Sync {
    fn describe(&self) -> Result<TilesInfo, ProviderError>;                 // required
    fn tile(&self, z: u8, x: u32, y: u32) -> Result<Image, ProviderError>; // required; XYZ scheme
    fn fresh_tile(&self, z: u8, x: u32, y: u32) -> Result<Tile, ProviderError>;  // since 1; default: tile, fresh_s None
}
```

`GeocoderInfo { id, title, offline, sends_coordinates, levels }`; `PlaceHit { name: PlaceName, point: Point, bbox:
Option<BBox> }`; `TilesInfo { id, title, format, min_zoom, max_zoom, attribution, copyright, offline }`; `copyright` (default empty) is an
address spelling the attribution out, which the map links. `Tile { image: Image, fresh_s: Option<u64> }`: `fresh_s`
is for how many more seconds a copy may be shown without asking again (`Some(0)`: ask each time; `None`: unsaid),
what the server's tile route tells a browser. A tile set over a service says what the service said; a set that
cannot answer a tile says `not_found` when it has none there, `bad_value` for coordinates outside its zooms, `busy` /
`busy_for` while the service asks it to wait, anything else when the service cannot be reached.

## `areyto_play_target` (`kinds::play_target`)

```rust
pub trait PlayTarget: Send + Sync {
    fn describe(&self) -> Result<TargetInfo, ProviderError>;                 // required
    fn destinations(&self) -> Result<Vec<Destination>, ProviderError>;       // required; empty: one implicit
    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError>; // required; item is an ItemRecord
    fn open(&self, request: PlayRequest, events: Object<dyn PlayEvents>)
    -> Result<Object<dyn PlaySession>, ProviderError>;                       // required
}
pub trait PlaySession: Send {
    fn state(&mut self) -> Result<SessionState, ProviderError>;
    fn command(&mut self, command: Command) -> Result<(), ProviderError>; // unsupported for a command its mode lacks
    fn attach(&mut self, target: u64) -> Result<bool, ProviderError>;    // default Ok(false)
    fn detach(&mut self) -> Result<bool, ProviderError>;                 // default Ok(true)
    fn refresh(&mut self) -> Result<(), ProviderError>;                  // default Ok(())
    fn render_page(&mut self, unit: u32, width: u32, height: u32, dst: &mut [u8]) -> Result<i64, ProviderError>;
    fn rows(&mut self, offset: u64, count: u32) -> Result<List, ProviderError>;
}
pub trait PlayEvents: Send {
    fn state_changed(&mut self, state: SessionState) -> Result<(), ProviderError>;
    fn progress(&mut self, done: u64, of: u64) -> Result<(), ProviderError>; // of = 0: unknown
    fn ended(&mut self) -> Result<(), ProviderError>;
    fn failed(&mut self, reason: &str) -> Result<(), ProviderError>;
}
```

- `TargetInfo { id, title, mode (names::mode), runs_in (names::runs_in), accepts: Vec<Accepts>, output: Option<String>
  (names::output; a render target says it), needs: Vec<String>, right (names::right), privileged, options:
  Option<Value>, platforms }`. `Accepts` is `Applies`.
- **`needs` is the one closed list** (`areyto_api::needs::ALL`: `display`, `audio`, `net.connect`, `net.listen`,
  `net.raw`, `fs.write`, `process.spawn`, `sends_content`; `needs::is_known`). A target naming any other need fails
  its contract suite and is not offered.
- `Destination { id, name, kind (names::destination), detail: Map }`. `Fit { ask: Option<OutputAsk>, reason: Option<String> }`.
  Its ask gives the destination’s formats and limits. An absent ask means it cannot play the item and carries a reason.
- `PlayRequest { item: ItemRef, destination, input: Input { url, expires_s }, format, selector: Option<Selector>, start:
  Option<Resume { ms, unit }>, remote: Option<RemotePlayback>, options: Map }`. The node selects the input and
  format before calling `open`. `RemotePlayback { id, artwork: Option<Input>, piece_format, paused, alternatives: Vec<Alternative>,
  live, duration_ms }`. Each `Alternative { input, format, piece_format }` is another playable choice.
- `SessionState { state (names::state), position_ms, position_unix_ms, duration_ms, unit, rate, reason, away, live,
  live_moves, behind_ms, seekable, volume, muted, can, tracks }`, `SessionState::new(state)`. The observation time is
  Unix milliseconds. `away`: the device stopped answering, the rest is what it said last. `seekable` is a cibucan range
  on the item's clock; of a `live` item, the part that can be gone back to. Volume is in thousandths. `can` names the available commands.
- `Command { name (names::command), value: Option<Value> }`, `Command::new(name)`. A remote `track` command takes
  `{kind, id?}`, where an absent id turns that kind off. `volume` takes 0 through 1000 and `mute` takes a boolean.

## Shared models (`areyto_api::models`)

- `ItemRef { id, source, key, content_type, item_kind, title, year, ids, indexes, parents, members }` (all but `id`
  optional; the last six are set for a lookup); `ItemRef::for_key(key)`.
- `ItemRecord { id, content_type, item_kind, format, shape, facts: Map, record: Record }`: the map `icon`, `fit` and
  `EnrichInput::record` carry. `facts` are the type's record fields (what its probe found) and `record` the item's
  metadata merged in its library's order, with the ids; `EnrichInput::record` fills both. `to_map() -> Result<Map,
  ValueError>`, `from_map(&Map) -> Result<ItemRecord, MapError>`.
- `Record { fields: Map (keyed by facet id), ids: Map, people: Vec<Person>, positions, times, places, parts: Vec<Part>
  (a cue sheet's tracks), artwork: Vec<ArtRef>, children: Vec<Map>, own: Vec<OwnRows> }`; `Person { name, role,
  character, ids }`. The catalog keeps each part once: a scalar field, or a list of scalars, as facet values of the
  layer in order; any other field whole; ids, people, positions, artwork and children a row each.
- A provider's own tables: `RecordDecl { name, title, schema: Value, key: Vec<String>, indexes: Vec<Vec<String>>,
  version: u32 (default 1) }`, `RecordDecl::of::<T: Schema>(name) -> Result<RecordDecl, ValueError>` with the builders
  `title(&str)`, `key(&[&str])`, `index(&[&str])`, `version(u32)`. `name` is ASCII letters, digits and `_`; the
  catalog keys each row by item and `key` (fields of text or integers; empty: one row an item) and refuses a field
  named `item`. A field annotated `x-facet` (`FACET_ANNOTATION`; `#[schema(annotate("x-facet", "<facet id>"))]`) is
  that facet's value of the item, not a column, and only in a table with no key. Raise `version` with each change: a
  field that may be absent or an index added keeps the rows; any other change empties the table, and the items whose
  rows went are scanned (a type's) or enriched (an enricher's) again. An older version than the catalog's writes into
  the newer table when its rows fit it, and is read-only otherwise. `OwnRows { record, rows: Vec<Value> }`,
  `OwnRows::of<T: ToValue>(record, &[T]) -> Result<OwnRows, ValueError>`, `read<T: FromValue>() -> Result<Vec<T>,
  MapError>`: a layer's rows of its table, replaced whole by its next write.
- `GroupKey { kind, key, title, index, within: Option<Outer { kind, key, title }> }` (`within`: the group it sits in,
  a season's series; its container is made first and holds this one's), `Image { mime, bytes: Bytes }`,
  `IconRef { symbol, art: Option<ArtRef>, svg }`
  (one set; none: the generic icon; `IconRef::symbol(name)`), `ArtRef { kind (names::art), key, url, provider, edge:
  Option<u32>, slice: Option<Selector>, from_ms: Option<u64> }` (`edge`: the longer side the picture is asked at, set by
  the core when it fetches one; `slice`: the slice of the item it is a picture of, as a chapter's selector says it;
  `from_ms`: of a picture a person set, the time of the item it is drawn from),
  `Notice { level (names::level), subject, text }` (`Notice::warning(subject, text)`).

## Shape (`areyto_api::shape`)

- `Shape { temporality, structure, sequence: Option<SequenceShape>, stream: Option<StreamShape>, live:
  Option<LiveShape>, toc: Vec<TocEntry> }`, `Shape::new(temporality, structure)`, `Shape::chapters() -> Vec<Chapter { title, selector }>`. Words: `temporality::{LIVE,
  RECORDED, STATIC, ALL}`, `structure::{SINGLE, SEQUENCE, STREAM, CONTAINER, ALL}`.
- `Shape::check() -> Vec<Notice>`: empty for a shape the core presents as written; a notice for an empty or unknown
  temporality or structure, a sequence or stream without its detail, and live detail on an item that is not live.
  `presented_temporality()` and `presented_structure()` answer the word the core presents: an unknown temporality as
  `static`, an unknown structure as `single`. **An unknown word is kept**, never refused.
- `SequenceShape { unit (shape::unit), count, layout (default fixed), direction (default ltr), spreads (default none),
  units: Vec<UnitFlags { index, double, cover, blank }>, start }`; `StreamShape { tracks: Vec<Track { kind
  (shape::track), format, codec, detail }>, clock (shape::clock), start_wall: Option<Timestamp>, duration_ms }`. The
  keys of a track's `detail` the core reads are `shape::detail`: `LANGUAGE`, `NAME`, `DEFAULT`, `WIDTH`, `HEIGHT`,
  `FRAME_RATE`, `INTERLACED`, `BIT_DEPTH`, `CHANNELS`, `SAMPLE_RATE`, `CODECS` (the codec as a `codecs` parameter
  names it, RFC 6381: `avc1.640028`, `hvc1.2.4.L153.B0`, `mp4a.40.2`, `ac-3`), `PROFILE`, `LEVEL`, `FORCED` (a
  subtitle shown whatever the person chose), `BIT_RATE` (bits a second), `HDR` (`HDR10`, `HLG`, `Dolby Vision`);
  `LiveShape { window_ms, latency_ms }`; `TocEntry { label, unit_index, selector: Option<Selector> }`.
- **A chapter is navigation inside one item, never an item of its own.** `toc` holds a book's, comic's, film's or
  audiobook's chapters: a page-based entry opens `unit_index` and runs to the next later unit an entry opens; a timed
  one carries its `time` slice in `selector` (`unit_index` 0). `Shape::chapters()` resolves each entry to its slice
  (`units` for pages, the last to the sequence's `count` when known), an empty label becoming `Chapter <n>` (from 1).
  A part is made of chapters only by a person (the server's `POST /api/v1/items/{ref}/parts`), whose selector is
  `selector::union` of theirs.
- `Position { set: SetRef { item: Option<ItemRef>, group: Option<GroupKey> }, axis (names::axis), index (decimal
  text), label, of }`.

## Playback (`areyto_api::playback`)

How a client and a node agree on how an item is played, for every kind of item; models only, no slot.

- The client asks `PlaybackAsk { takes: Vec<Take { format, limits: Limits }>, limits: Limits, prefer:
  Option<String> (prefer::{ORIGINAL, AUTOMATIC}; automatic when None), tracks: TrackChoice { picture, sound, text:
  Option<u32> } }`, every field defaulted and unknown keys refused (`deny_unknown_fields`). A take's `format` is a MIME
  type with its codecs (`video/mp4; codecs="avc1.640028,mp4a.40.2"`) or a pattern (`image/*`). `Limits { max_width,
  max_height, max_edge, max_channels: Option<u32>, max_rate_kbps: Option<u64>, max_frame_rate: Option<f64> }`, by the
  names in `limit::ALL`; `limits.over(&under)` takes each unset one from `under`; `is_empty()`. A track is chosen by its
  place among the item's tracks of that kind, from 0.
- The node answers `Playback { item: PlaybackItem { format (with the chosen tracks' codecs), structure, tracks, units,
  duration_ms }, choices: Vec<Choice>, why: Option<String> }`. `Choice { how (how::{ORIGINAL, CONTAINER, CONVERTED}),
  format, piece_format: Option<String> (of its pieces, when it is given in pieces), takes: bool, changes: Vec<String>, limits: Map (what it will be, by measure name), sizes: Vec<Size>, seek (seek::{RANGE, TIME,
  UNITS}), url, path }`, best first. `Size { name: Option<String> (none: the item's own), limits: Map }`: what a player moves
  between by itself, the smallest first; empty for a choice of one. The original is always one of them. With `seek: units`, `path` names unit 0 (`/units/0`) and unit `n` is
  the same path with `/units/n`.
- `Conversions { conversions: Vec<Conversion { from, to, limits, devices, node }> }`: what a node converts, from its
  converters' edges.

## Facets, time and place (`facets`, `time`, `place`)

- `FacetDef { id, title, value (names::value), multi, vocabulary, hierarchical, unit, applies_to, use_for, sensitive }`;
  shared ids in `facets::id`. `FacetValue { facet, value: Value, confidence: Option<u8>, source, node, anchor:
  Option<Anchor>, at: Option<Timestamp>, model }` (`node` and `at` the core fills).
- `Anchor { kind (names::anchor), unit, x, y, w, h, start_ms, end_ms, first, last, key, start, end }`. `Entity { id,
  type, label, properties, merged_from }` (the Rust field is `kind`, crossing as `type`). `Relation { from, to, kind,
  weight, facets, anchor }`. `Sensitivity { level (names::sensitivity), reasons, source }`.
- `Part { key, title, item_kind, selector: Selector { kind (names::selector), value }, positions, facets, times }`: an
  entry of the catalog inside an item (a track, a flow, a person's cut), which the core keeps as an item whose parent is the whole and
  whose bytes are the whole's sliced by `selector`. `key` is stable across runs of the provider reporting it.
- `selector` reads the core's kinds: `time` `START_MS-END_MS` or `START_MS-` (`time(value) -> TimeRange { start_ms,
  end_ms }`), `units` `FIRST-LAST` from zero, both included (`units(value) -> (u32, u32)`), `region` `X,Y,W,H` as
  fractions inside the picture (`region(value) -> Region`), each `bad_value` naming the value it refused;
  `union(&[Selector])` is the one slice spanning a run (`time`: earliest start to latest end, open when any is;
  `units`: lowest first to highest last; `bad_value` for none, mixed or other kinds);
  `normalise(&Selector)` writes one back plainly (`unsupported` for a type's kind: `flow`, `filter`).
  `Selector::{time, units, region}` build them; `Selector::start()` is where a time or units slice starts.
- `TimeValue { start: Timestamp, end, reason (names::time_reason), precision (default second), tz, source }`.
- `PlaceValue { geometry: Geometry, reason (names::place_reason), accuracy_m, name: Option<PlaceName>, via, entity }`;
  `Geometry { kind (names::geometry), point: Option<Point { lat, lon, alt }>, bbox: Option<BBox { west, south, east,
  north }>, polygon: Option<String>, track: Vec<TrackPoint { lat, lon, t }> }`, `Geometry::point(lat, lon)`;
  `PlaceName { country, region, locality, label }`.

## Names people read (`areyto_api::codecs`)

- One table for the whole node, so neither the core nor a client knows a codec: `shown(codec) -> Option<&str>`
  (`h264` → `H.264`, `hevc` → `HEVC`, `eac3` → `Dolby Digital Plus`, `subrip` → `SRT`; case ignored; `None` for one
  it does not know), `channels(n) -> String` (`Mono`, `Stereo`, `2.1`, `5.1`, `6.1`, `7.1`, else `n channels`),
  `resolution(width, height) -> Option<&str>` (`4K`, `1440p`, `1080p`, `720p`, `576p`, `480p`, by its width or its height,
  a letterboxed film counted by its width), `format(mime) -> Option<&str>` (`MKV`, `MP4`, `FLAC`, `EPUB`, `CBZ`,
  `JPEG`, ...) and `subtitle_file(extension) -> Option<&str>` (the codec a subtitle file beside a video is in, as a
  track names it: `srt` → `subrip`, `vtt` → `webvtt`, `sup` → `pgs`, `sub` and `idx` → `vobsub`). The server's item
  page (`media`) uses them.

## Spellings (`names`, `formats`, `needs`)

- `names` has one module per open word list: `location`, `card`, `axis`, `entity`, `relation`, `selector`, `value`,
  `use_for`, `source` (`ENRICHER`, `METADATA`, `TYPE`, `PERSON`, `SOURCE`: the layer prefixes, with
  `source::of(prefix, id)`), `input`, `when`, `compute`, `capability`, `change`, `seek`,
  `mode` (`mode::ALL`), `runs_in`, `output`, `destination`, `right`, `state`, `command`, `level`, `sensitivity`
  (`sensitivity::ALL`, least first), `anchor`, `geometry`, `place_reason`, `time_reason`, `precision`, `art`, `visibility` (`SHOWN`, `HIDDEN`,
  `TEMPORARY`, `ALL`: whether an item is in view for everyone; tidiness, not access).
- `formats` has MIME constants (`PCAP`, `PCAPNG`, `FLOWS_NDJSON`, `CBZ`, `CBR`, `EPUB`, `PDF`, `JPEG`, `PNG`, `SVG`,
  `MP4`, `MKV`, `TEXT_UTF8`, `MOCK`, `MOCK_UPPER`) and `matches(pattern, format) -> bool`: equal ignoring the type's
  case and any parameter the pattern does not name; `type/*` and `*` match a whole family.

## Contract suites and mocks (`areyto_api::testing`, feature `testing`)

- `suites::{content_type(&dyn ContentType, &[Probe]), source(&dyn Source), metadata(&dyn Metadata, &ItemRef, &mut dyn
  SourceAccess), vocabulary(&dyn Vocabulary), enricher(&dyn Enricher, &mut dyn EnrichInput), converter(&dyn Converter,
  format: &str, sample: &[u8]), geocoder(&dyn Geocoder), tiles(&dyn Tiles), play_target(&dyn PlayTarget, item: &Map),
  page(&dyn ContentType, &[PageItem]), output(&dyn Output, &[OutputProbe { item: OutputItem, ask: OutputAsk, lent:
  MockLent }])}`,
  each answering a `Report`: `is_ok()`, `failures() -> &[Failure { check, detail }]`, `assert_ok()` (panics listing
  every failure). A suite never panics on a provider's answer. `suites::source` writes only under the key
  `areyto-suite/`, and only through capabilities the source lists. `suites::EventLog` (Default, Clone sharing one log)
  is a `PlayEvents` recording `state <s>`, `progress <done>/<of>`, `ended`, `failed <reason>`: `events()`. A type that
  lays out no page passes `page`. `output` opens every offer and unit, makes every listed rendition from its first
  and from a middle piece, cancels a making, lends each nothing (an error, not a panic) and needs one offer over all
  its probes.
- `http::Server::start(Vec<Route>)`: an HTTP/1.1 server on loopback for a test, on a thread of its own: `200` with a
  route's body, `401` when its key is missing or wrong, `404` for any other path; `url()` (no trailing slash),
  `requests()` (the request lines). `Route::new(path_with_query, body)`, `.with_key(key)` (a bearer key).
- `mocks`: `MockContentType` (type `mock`, `*.mock`; item kinds `mockstill` single,
  `mockbook` sequence read `rtl`, cut by `units`, `mockclip` recorded stream, cut by `time`, `mockscene` a clip's part,
  `mockset` container; `check_selector` normalises a declared core kind; `unit` answers a one-pixel PNG for each line
  of a mock book and for a mock still, `unit_formats` the mock format; `probes()`, `item(kind) -> Map`);
  `MemorySource::with_files(..)` (pages of two; `write`, `create`, `remove`, `seek`; `access(writable) -> MemoryAccess`,
  `enrich_input(key) -> MemoryInput`, which serves bytes and no form of them: `convert` is `not_found`); `MockMetadata::{embedded(), sidecar()}` (a `#title` line; a `<key>.meta` file it
  also writes); `MockLent::new(bytes)` (`with_beside(name, bytes)`, `with_outlet(takes)` under `MOCK_OUTLET`,
  `with_step(id, Arc<dyn cibucan::Step>)`, `refusing()`, `lend() -> Object<dyn Lent>`, `kept()`; clones share it);
  `MockOutput` (`item(beside)`; a mock item's lines whole in capitals, by unit, and in pairs through an outlet; its
  beside files; limit `max_lines`); `MockVocabulary`; `MockEnricher` (labels from words; `secret` makes it secret); `MockConverter` (edges
  `upper` to `text/x-mock-upper`, `redact` removing `secret`); `MockGeocoder`; `MockTiles`; `MockTarget::new(mode)`.
- `read_all(&mut dyn ByteStream) -> Result<Vec<u8>, ProviderError>`.
- `Folder::new(name)`: an empty folder of the test's own under the temporary folder, read as its `Path`, gone when dropped.

## Errors

`areyto_api::error` builds a `ProviderError` by meaning: `unsupported` (the slot is not offered), `not_found`,
`bad_value`, `busy` (try later), `busy_for(seconds, msg)` (try after that long, as a service's `Retry-After` says),
`gone`, `refused` (a check or a setting), `off(msg)` (`refused`, its message starting `off: `: a provider whose
settings turn it off refuses to be built with it, and the server leaves it out without a notice and keeps the settings;
`OFF` is those first words),
`internal`; `is_unsupported(&error)`, `is_not_found(&error)`, `is_busy(&error)`, `is_off(&error)`,
`retry_after(&error) -> Option<u64>`.

## Gotchas

- **A kind's table is a contract.** Renaming a model type or changing a required slot changes the kind's
  `FLOOR_HASH`, and every extension built before refuses to load. Add a slot last, with a default body and
  `#[guatiao(since = N)]`, N one more than the kind's last generation; add a field as an `Option`.
- An `Option` field is omitted when `None`; both an absent key and `null` read back as `None`.
- Words are compared exactly: spell them with the constants, in lowercase.
