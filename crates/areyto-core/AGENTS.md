# `areyto-core` — API header

Header-file-style reference for the `areyto-core` crate: every public item with its signature, contract and gotchas,
so the crate can be used without reading its source. It ships inside the package and is self-contained. Development
documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api` and `rusqlite` 0.41 (SQLite bundled: built from
source, FTS5 and R*Tree compiled in).

Imports: the root re-exports `Item`, `SqliteStore`, `Store`, `QueryResult`, `FacetCount`, and defines `Error`,
`Result` and `Settings`. Public modules: `collections`, `entities`, `facets`, `model`, `places`, `query` (with
`query::text`), `store` (with `store::sqlite`), `times`, `views`. The core names no content type: a test fails if its
source quotes one.

No `unsafe`: `#![forbid(unsafe_code)]`.

## Store (`areyto_core::Store`, `store::sqlite::SqliteStore`)

```rust
pub trait Store: Send {
    fn put_item(&mut self, item: &Item) -> Result<()>;
    fn item(&self, id: &str) -> Result<Option<Item>>;
    fn declare_facets(&mut self, type_id: &str, defs: &[FacetDef]) -> Result<Vec<Notice>>;
    fn facet_def(&self, id: &str) -> Result<Option<FacetDef>>;
    fn write_layer(&mut self, item: &str, source: &str, layer: &Enrichment) -> Result<()>;
    fn reject(&mut self, item: &str, facet: &str, value: &str, source: &str) -> Result<()>;
    fn values(&self, item: &str) -> Result<Vec<FacetValue>>;
    fn query(&self, query: &Query) -> Result<QueryResult>;
    fn clusters(&self, query: &Query, zoom: u8) -> Result<Vec<Cluster>>;
    fn histogram(&self, query: &Query, unit: &str, reason: Option<&str>) -> Result<Vec<Bucket>>;
    fn graph(&self, query: &Query) -> Result<Graph>;
    fn put_collection(&mut self, collection: &Collection) -> Result<()>;
    fn collection(&self, id: &str) -> Result<Option<Collection>>;
    fn set_members(&mut self, id: &str, items: &[String]) -> Result<()>;
    fn collection_items(&self, id: &str) -> Result<Vec<String>>;
}
```

- `write_layer` replaces everything `source` (`enricher:<id>`, `metadata:<id>`, `person:<id>`) said about `item`: its
  facet values, relations, times and places, with `source` written as each value's source. Entities are shared across
  items and replaced by id. Parts and sensitivity in the `Enrichment` are not stored here. A facet value must be text,
  a number or a bool (`Error::Invalid` otherwise); a place needs a point, a box or a track.
- `reject` records that a person says a value is wrong: `values` and every query hide it, whoever wrote it, through
  later reruns. `values` answers what stands, ordered by facet, value, source.
- `declare_facets` files each `FacetDef` under its id unless a type before it declared that id with another `value`;
  then it is filed as `<type>.<id>` and a `Notice` (warning) says so. The same meaning is shared without a notice.
- `QueryResult { ids: Vec<String> (in id order), counts: Vec<FacetCount { facet, value, count }>, views:
  Vec<String> }`; counts are over the standing values of the result's items.
- `clusters` counts each place once on a grid of `2^zoom` cells a side (`Cluster { x, y, count, lat, lon }`, `x`
  from the antimeridian, `y` from the south pole); `zoom` above `Settings::max_zoom` is `Error::Invalid`.
- `histogram` counts each item once per bucket its times touch (a span counts in every bucket it covers);
  `Bucket { label, count }`, labels `2026`, `2026-12` or `2026-12-05` in UTC; more buckets than
  `Settings::max_buckets` is `Error::Invalid`.
- `graph` answers `Graph { nodes: Vec<Entity>, edges: Vec<Relation> }`: every relation the items report, and each
  entity they name once, by id.
- `collection_items` answers a smart collection's query, or a manual one's members (in their order when
  `ordered`, else by id); an unknown id is `Error::NotFound`; `set_members` on a smart collection is
  `Error::Invalid`.
- `SqliteStore::open(path: &Path, settings: Settings) -> Result<SqliteStore>` (the file is created if missing),
  `SqliteStore::in_memory(settings)`, `compile_options() -> Result<Vec<String>>`.

## Items and settings (`model`, root)

```rust
pub struct Item { pub id: String, pub content_type: String, pub item_kind: String, pub shape: Shape,
                  pub title: Option<String> }
impl Item { pub fn new(id: &str, content_type: &str, item_kind: &str, shape: Shape) -> Item; }
pub struct Settings { pub max_zoom: u8, pub max_buckets: u32 }  // defaults Settings::MAX_ZOOM (20), MAX_BUCKETS (10 000)
```

`Settings` derives `ToValue`, `FromValue` and `Schema`, its defaults in the schema.

## Queries (`query`, `query::text`)

```rust
pub struct Query { pub all: Vec<Term>, pub any: Vec<Term>, pub not: Vec<Term> }   // each defaults to empty
pub struct Term { pub facet: String, pub op: String, pub value: String }
impl Term { pub fn new(facet: &str, op: &str, value: &str) -> Term; }
pub fn text::parse(source: &str) -> Result<Query>;
```

- All of `all` hold, one of `any` (when it has any), none of `not`; `Query::default()` is every item. Both derive
  `ToValue`, `FromValue` and `Schema`, so a query crosses as JSON.
- `op`: `EQ` `=`, `NE` `!=` (has no value equal), `LT` `<`, `LE` `<=`, `GT` `>`, `GE` `>=` (numbers), `IN` (comma
  list), `UNDER` (the value or below it in a `/` hierarchy), `WITHIN` (`west,south,east,north` degrees: the place lies
  wholly inside), `DURING` (`2026`, `2026-12`, `2026-12-05`, or `FROM..TO`: overlaps), `TEXT` (words, full-text),
  `EXISTS`. An unknown operator is `Error::Invalid`.
- `field`: `TYPE` `type`, `KIND` `kind`, `TEMPORALITY`, `STRUCTURE` (the item's own); `ANY_TEXT` `*` (with `TEXT`);
  `ANY_TIME` `time` and `ANY_PLACE` `place`. Any other facet with `DURING` is a time's reason, with `WITHIN` a place's.
- Text form: `facet:value`, `facet:op:value` (`under`, `within`, `during`, `in`, `text`, `exists`), `facet>=value`
  and the other comparisons, `-term` for `not`, a bare word for `* text word`, double quotes around spaces. An
  unterminated quote or a term with no facet is `Error::Invalid`.

## Collections and views (`collections`, `views`)

`Collection { id, name, query: Option<Query>, ordered }`, `Collection::smart(id, name, query)`,
`Collection::manual(id, name, ordered)`. `views::{LIST, CARD, MAP, TIMELINE, GRAPH}`, `views::applicable(places,
times, relations) -> Vec<String>`: list and card always.

## Helpers (`facets`, `places`, `times`)

`facets::indexed(&Value) -> Result<(String, Option<f64>)>`, `facets::filed_as(type_id, &FacetDef, Option<&FacetDef>)
-> (String, Option<Notice>)`, `facets::under_pattern(&str) -> String`. `places::Bounds { west, south, east, north }`
with `Bounds::of(&Geometry)` and `Bounds::parse(&str)`; `places::cell(zoom) -> (f64, f64)`. `times::unit::{YEAR,
MONTH, DAY}`, `times::span(&str) -> Result<(i64, i64)>` (`[from, to)` Unix seconds), `times::histogram(&[(String,
i64, i64)], unit, max_buckets) -> Result<Vec<Bucket>>`.

## Errors

`Error::{Database(rusqlite::Error), Value(String), Invalid(String), NotFound(String)}`, `Display` and
`core::error::Error`; `Result<T>` is `Result<T, Error>`.

## Gotchas

- A `Store` is `Send`, not `Sync`: one connection, one caller at a time.
- `NE` matches items with no value for the facet as well.
- Times and buckets are UTC; a time zone in a `TimeValue` is kept but not applied.
