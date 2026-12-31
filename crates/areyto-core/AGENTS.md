# `areyto-core` — API header

Header-file-style reference for the `areyto-core` crate: every public item with its signature, contract and gotchas,
so the crate can be used without reading its source. It ships inside the package and is self-contained. Development
documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No features: every database coqui-db supports is built, and the catalog's location says which one holds it. MSRV: Rust
1.100. Depends on `areyto-api`, `coqui-db` (pinned by commit, with `records` and `databases`), `coqui-access-kit` (its `db`:
the people's tables), `sha2` 0.10, and `unicode-normalization` and `unicode-properties` 0.1 (the text fold). The core writes no SQL and names no database.

Imports: the root re-exports `Item`, `PartOf`, `DbStore`, `People`, `Store`, `EntryRow`, `EventRow`, `QueryResult`, `FacetCount`,
`LayerWrite`, `RecordTable`, `Declared`, and defines
`Error`, `Result` and `Settings`. Public modules: `access`, `art`, `collections`, `entities`, `facets`, `forms`, `geocode`, `hash`, `icon`, `jobs`,
`library`, `lookup`, `merge`, `model`, `nodes`, `pair`, `parts`, `places`, `play`, `playback`, `playlists`, `profile`, `query` (with `query::text`), `records`, `registry`,
`scan`, `state`, `store` (with `store::db`, `store::EVENTS_CHANNEL` (`"areyto_events"`), and coqui-db's
`Location`, `Listener`, `Notification` and `Event` as `Heard`), `times`, `views`, `visibility`, `wire`. The core names no content type, nor a facet only a type
declares: a test fails if its source quotes one. It takes providers as the kinds' traits, never through a loader, and never opens a path.

No `unsafe`: `#![forbid(unsafe_code)]`.

## Store (`areyto_core::Store`, `store::db::DbStore`)

```rust
pub trait Store: Send {
    fn put_item(&mut self, item: &Item) -> Result<()>;   // keeps the stored visibility
    fn item(&self, id: &str) -> Result<Option<Item>>;     // in view or not
    fn set_visibility(&mut self, items: &[String], visibility: &Visibility) -> Result<()>; // one write; NotFound: none set
    fn temporary_ended(&self, now: Timestamp) -> Result<Vec<Item>>;
    fn seen(&self, within: &Query, ids: &[String]) -> Result<Vec<String>>; // those of `ids` `within` answers, in order
    fn declare_facets(&mut self, type_id: &str, defs: &[FacetDef]) -> Result<Vec<Notice>>;
    fn facet_def(&self, id: &str) -> Result<Option<FacetDef>>;
    fn write_layer(&mut self, item: &str, source: &str, layer: &Enrichment) -> Result<()>;
    fn put_parts(&mut self, parent: &str, layer: &str, parts: &[(Item, Enrichment)]) -> Result<Vec<String>>;
    fn parts(&self, item: &str) -> Result<Vec<Item>>;
    fn members(&self, item: &str) -> Result<Vec<Item>>;   // whose parent it is: a container's items, a whole's parts
    fn remove_item(&mut self, id: &str) -> Result<()>;
    fn remove_items(&mut self, ids: &[String]) -> Result<()>;   // each as remove_item, one transaction; absent: passed
    fn empty_groups(&self, library: &str) -> Result<Vec<String>>;   // containers a scan made that hold no item
    fn reject(&mut self, item: &str, facet: &str, value: &str, source: &str) -> Result<()>;
    fn values(&self, item: &str) -> Result<Vec<FacetValue>>;
    fn query(&self, query: &Query) -> Result<QueryResult>;
    fn query_sorted(&self, query: &Query, sort: &str, counts: bool) -> Result<QueryResult>;   // query::sort; another:
                                                             // Invalid; without `counts` they come empty, unread
    fn items(&self, ids: &[String]) -> Result<Vec<Item>>;                       // those there, in `ids`' order
    fn values_of(&self, ids: &[String]) -> Result<BTreeMap<String, Vec<FacetValue>>>;   // one read for a page
    fn clusters(&self, query: &Query, zoom: u8) -> Result<Vec<Cluster>>;
    fn lines(&self, query: &Query) -> Result<Vec<Line>>;
    fn places(&self, item: &str) -> Result<Vec<PlaceValue>>;
    fn histogram(&self, query: &Query, unit: &str, reason: Option<&str>) -> Result<Vec<Bucket>>;
    fn graph(&self, query: &Query) -> Result<Graph>;
    fn put_collection(&mut self, collection: &Collection) -> Result<()>;
    fn collection(&self, id: &str) -> Result<Option<Collection>>;
    fn set_members(&mut self, id: &str, items: &[String]) -> Result<()>;
    fn collection_items(&self, id: &str, within: &Query) -> Result<Vec<String>>;
    fn entries(&self, source: &str) -> Result<Vec<EntryRow>>;
    fn entry(&self, source: &str, key: &str) -> Result<Option<EntryRow>>;                 // gone or not
    fn entries_in(&self, source: &str, folder: &str) -> Result<Vec<EntryRow>>;   // directly in it, not gone; "": the top
    fn put_entry(&mut self, entry: &EntryRow) -> Result<()>;
    fn remove_entries(&mut self, source: &str) -> Result<usize>;   // all of the source's; how many
    fn write_record(&mut self, item: &str, layer: &str, write: &LayerWrite) -> Result<(Vec<String>, Vec<Notice>)>;
    fn record(&self, item: &str, layer: &str) -> Result<Option<Record>>;
    fn records(&self, item: &str) -> Result<Vec<(String, Record)>>;          // by layer
    fn layer_fields(&self, item: &str) -> Result<Vec<(String, String, Value)>>; // (layer, field, value)
    fn declare_records(&mut self, layer: &str, decls: &[RecordDecl]) -> Result<Declared>;
    fn record_tables(&self) -> Result<Vec<RecordTable>>;                   // by name
    fn drop_records(&mut self, layer: &str, record: &str) -> Result<bool>;  // whether there was one
    fn put_link(&mut self, link: &MetaLink) -> Result<()>;
    fn links(&self, item: &str) -> Result<Vec<MetaLink>>;
    fn set_stale(&mut self, item: &str, source: &str, stale: bool) -> Result<()>;
    fn stale(&self, item: &str) -> Result<Vec<String>>;
    fn put_job(&mut self, job: &Job) -> Result<i64>;
    fn put_jobs(&mut self, jobs: &[Job]) -> Result<()>;                             // each as put_job, in one write
    fn jobs(&self, state: Option<&str>) -> Result<Vec<Job>>;
    fn first_jobs(&self, state: &str, most: usize) -> Result<Vec<Job>>;              // the first of them, in that order
    fn job(&self, id: i64) -> Result<Option<Job>>;
    fn job_count(&self, state: &str) -> Result<u64>;                             // none read
    fn job_needs(&self, state: &str, idle: bool) -> Result<Vec<Needs>>;          // each once, by the queue's index
    fn jobs_needing(&self, state: &str, needs: &Needs, idle: bool) -> Result<Vec<Job>>;   // that lane, queue order
    fn duplicates(&self, within: &Query) -> Result<Vec<Vec<String>>>;
    fn put_playlist(&mut self, playlist: &Playlist) -> Result<()>;
    fn playlist(&self, id: &str) -> Result<Option<Playlist>>;
    fn put_user_state(&mut self, state: &UserState) -> Result<()>;
    fn set_hidden(&mut self, person: &str, item: &str, hidden: bool) -> Result<UserState>; // that alone, one write
    fn set_place(&mut self, person: &str, item: &str, place: Place, at: Timestamp,
                 target: Option<&str>) -> Result<UserState>;            // the same, and the log of plays
    fn plays(&self, person: &str, offset: usize, limit: usize) -> Result<(usize, Vec<Play>)>; // newest heard first
    fn remove_play(&mut self, person: &str, id: i64) -> Result<bool>;   // false when theirs has no such one
    fn remove_plays(&mut self, person: &str) -> Result<()>;
    fn readers(&self, source: &str) -> Result<Readers>;                 // what its entries were read with
    fn raise_readers(&mut self, source: &str, readers: &Readers) -> Result<()>;
    fn prune_plays(&mut self, now: Timestamp) -> Result<u64>;           // past `keep_plays_days`; all at 0
    fn user_state(&self, person: &str, item: &str) -> Result<Option<UserState>>;
    fn user_states(&self, person: &str, ids: &[String]) -> Result<BTreeMap<String, UserState>>;   // one read
    fn put_audit(&mut self, line: &AuditLine) -> Result<()>;            // appended; outlives its item
    fn audit(&self, item: Option<&str>) -> Result<Vec<AuditLine>>;       // oldest first; all, or one item's
    fn put_setting(&mut self, family: &str, id: &str, value: &Value) -> Result<()>;   // replaces
    fn setting(&self, family: &str, id: &str) -> Result<Option<Value>>;
    fn settings(&self, family: &str) -> Result<Vec<(String, Value)>>;  // by id
    fn add_setting(&mut self, family: &str, id: &str, value: &Value) -> Result<bool>; // only when absent; whether it was
    fn remove_setting(&mut self, family: &str, id: &str) -> Result<bool>; // whether there was one
    fn put_node(&mut self, node: &Node) -> Result<()>;                   // `seen` set to now; last record wins
    fn nodes(&self) -> Result<Vec<Node>>;                                // by id
    fn claim(&mut self, node: &Node, lease: Duration, limit: usize, idle: bool) -> Result<Vec<Job>>;
    fn renew(&mut self, id: i64, node: &str, lease: Duration) -> Result<bool>;   // false: another holds it, or not running
    fn finish(&mut self, job: &Job, node: &str) -> Result<bool>;                 // false: nothing written
}
```

- `write_layer` replaces everything `source` (`enricher:<id>`, `metadata:<id>`, `person:<id>`) said about `item`: its
  facet values, relations, times and places, with `source` written as each value's source. Entities are shared across
  items and replaced by id. Parts and sensitivity in the `Enrichment` are not stored here (`parts::write` stores parts). A facet value must be text,
  a number or a bool (`Error::Invalid` otherwise); a place needs a point, a box or a track. It is `write_record` with
  no record: the layer's record and its own rows go.
- `write_record` replaces everything `layer` said about `item` in one transaction, or nothing when any of it fails:
  `LayerWrite { record: Option<Record>, layer: Enrichment, parts: Option<Vec<(Item, Enrichment)>> }` (`Default`).
  Each value is kept once: the record's scalar fields (and a list's scalar elements, by `position`) as facet values
  of the layer, any other field a `layer_fields` row; ids (`external_ids`, an id that is not text keeping its value),
  people, positions, artwork and children a row each by `position`; the record's own rows and the layer's
  (`Enrichment::own`) in the provider's tables, each `x-facet` field a facet value naming its table in `own`. Rows for
  a table not declared, or kept read-only, are a notice and not written. Times, places and parts are the layer's
  (`record.times`, `places` and `parts` are not read: put them in `layer` and `parts`, the parts from
  `parts::prepare`); answers the parts new or changed, as `put_parts` does, and the notices.
- `record` reads a layer's record back from those rows: fields in the order written, its times, places and parts as
  stored (each time's `source` the layer, each part rebuilt from its item), its own rows with each `x-facet` field in
  the schema's place. `None` for a layer that wrote no record. `records` answers every layer's, by layer;
  `layer_fields` every field each layer wrote, in order.
- `declare_records` makes `layer`'s tables as declared (`RecordTable { name: "areyto:<layer>/<record>", layer, record,
  table, title, schema, key, indexes, declared, version, generation, shape, dropped }`, kept in `record_tables`; the
  database table `r_<layer>_<record>` in lowercase, a digest added past 63 bytes): a declaration whose table is the
  same is kept; one adding only fields that may be absent or indexes adds them (coqui-db version + 1); any other
  change makes the table again in generation + 1, its rows and their facet values dropped. The items to recompute
  are in `Declared { notices, rebuilt }`: for a table new to the catalog, those the layer holds a record of or
  finished a job for, and every item of a `type:` layer's content type or linked (`linked` state) to a `metadata:`
  layer's provider, so a catalog an older build wrote, with no record of a type's layer, fills in too; for columns
  added, those with rows (an index alone recomputes nothing); for a table made
  again, those whose rows went. For a `type:` or `metadata:` layer their entries' stamps are cleared so the next
  scan reads them again. A declaration older (`version` lower) than the table recomputes nothing, writes into it when
  its fields fit, and is read-only otherwise (a notice). A table of a provider not loaded is kept, read and cleared
  with its items.
- `drop_records` deletes a table's rows and its facet values at once and marks it `dropped`; the table and its
  registry row go when the catalog is next opened.
- `reject` records that a person says a value is wrong: `values` and every query hide it, whoever wrote it, through
  later reruns. `values` answers what stands, ordered by facet, value, source.
- `declare_facets` files each `FacetDef` under its id unless a type before it declared that id with another `value`;
  then it is filed as `<type>.<id>` and a `Notice` (warning) says so. The same meaning is shared without a notice.
- `QueryResult { ids: Vec<String> (in id order), counts: Vec<FacetCount { facet, value, count }> (`ToValue`),
  views: Vec<String> }`; counts are over the standing values of the result's items.
- `clusters` counts the items with a place in each cell of a grid of `2^zoom` cells a side, an item once per cell
  however many of its places are there (`Cluster { x, y, count, lat, lon }`, `ToValue`, `x` from the antimeridian, `y` from the
  south pole, `lat` and `lon` the mean of the places); `zoom` above `Settings::max_zoom` is `Error::Invalid`.
- `lines` is the flow map: `places::lines` over the query's items' `host`, `source` and `destination` places and
  their `talked_to` relations (`Line { from, to, from_point, to_point, bytes, items }`, `ToValue`). Places from
  items outside the query place nothing.
- `places` answers every layer's places of one item, in the order written.
- `histogram` counts each item once per bucket its times touch (a span counts in every bucket it covers);
  `Bucket { label, count }` (`ToValue`), labels `2026`, `2026-12` or `2026-12-05` in UTC; more buckets than
  `Settings::max_buckets` is `Error::Invalid`.
- `graph` answers `Graph { nodes: Vec<Entity>, edges: Vec<Relation> }` (`ToValue`): every relation the items report, and each
  entity they name once, by id.
- `collection_items` answers a smart collection's query, or a manual one's members (in their order when
  `ordered`, else by id), only those `within` answers too; an unknown id is `Error::NotFound`; `set_members` on a smart collection is
  `Error::Invalid`.
- `EntryRow { source, key, stamp, item: Option<String>, gone: Option<i64> }` (`ToValue`, `FromValue`, `Schema`): a
  source's entry as the last scan saw it; `item` is absent when nothing recognised it, `gone` (Unix seconds) when it
  was no longer listed.
- `put_link` keeps one `MetaLink` per item and provider. `write_layer` and `write_record` clear the layer's stale mark.
- `put_parts` replaces the parts `layer` reported of `parent` in one transaction: each `(Item, Enrichment)` is stored
  with its values as `layer`'s, a part `layer` no longer reports is removed, and the ids of parts new to the store are
  answered, with those whose selector changed. `parts(item)` answers an item's parts by first position (decimal index),
  then `Selector::start`, then a numeric key by number, then key; `members(item)` every item whose parent it is, in
  that order: a container has members and no parts.
  `remove_item` removes an item, its parts, and every row about it (values, texts, relations, times, places, records
  and the rows of every provider's table, its provider loaded or not,
  links, stale marks, jobs, collection memberships, personal state).
- Settings are a server's records (libraries, sources' settings, profiles): one `Value` per family and id, kept
  as one column; the core reads none of them.
- `put_job` inserts a job whose `id` is 0 and answers its id, else writes it under its id (never given to a later new
  job); an id is never given twice, a removed job's included. A job put `queued` or `waiting` is stored `waiting`
  while a task it `requires` has a job of its item `queued`, `running` or `waiting`, else `queued`, whatever order the
  two were queued in; in the same write the item's jobs that require its task wait for it, or are queued once nothing
  they require is one of those (however it ended: done, failed, blocked, stale). `job_needs` answers the distinct
  needs of the jobs in a state (by the queue's index, one step per need) and `jobs_needing` the jobs in a state of
  exactly those needs (its devices a set). `jobs` orders by priority (highest first), then id. `duplicates` groups the items `within` answers with the same `hash`, ids
  sorted, groups sorted (a group of one is none).
- `claim`: up to `limit` jobs, highest priority then oldest, that are `queued`, or `running` with a claim that
  lapsed or none (left by a process that stopped), in one claim: those whose `needs` `node` meets, whose `not_before`
  has passed (the database's clock) and, idle-priority ones, only when `idle`, become `running`, held by `node.id`
  until now plus `lease`, `attempts` + 1 (a lapsed run counts, so its re-claim shows 2). A `waiting` job is never
  claimed. A lapsed claim stays `running` until a node that may take it claims it. The claim reads the lanes present
  (each distinct `Needs::lane`, by the queue's index), keeps those `node` meets, and takes rows of those lanes by
  the index `(state, lane, priority desc, id)`, stopping at `limit`: its cost follows the rows it takes and the lanes,
  not the queue. Each claim, renewal and finish is one write transaction (coqui-db's write), and
  every writer of the jobs table (a claim, `put_job`, `renew`, `finish`) takes the table's counter before it reads,
  so connections to one catalog never claim a job twice, and a job queued as waiting while the one it requires ends
  is seen by whichever of the two writes second. Times (`lease_until`, `not_before`, a node's `seen`)
  are the database's clock, kept to the millisecond. `renew` extends `node`'s claim, a lapsed one that nobody took
  included; `false` once another node holds it or it is no longer `running`. `finish` writes the job as given while
  `node` holds it running (a lapsed claim nobody took included: renewed, then written under it in one transaction),
  its claim ended: an ended job keeps its `node`, one given back as `queued` is let go (no `node`) and releases
  nothing; the jobs of its item that wait for nothing more are queued in the same write.
- Waits on a lock are coqui-db's defaults (30 s for a busy file, 15 s for a lock), opening included. The records are
  version 15 (`store::CATALOG_VERSION`) under `areyto-catalog`. A catalog of version 14 is brought up as it opens, in one transaction that keeps
  every row but its leases, which are let go (the `scan_readers` settings become the `readers` table's rows in a second
  write, which the next opening finishes if one was cut off); `DbStore::upgraded() -> Option<Duration>` says how long that opening took
  (`None` when nothing was brought up). Version 14 is the oldest this build opens: an older catalog, or one holding the
  catalog's tables with no version recorded, is refused as it opens (`Error::Invalid`, naming the catalog's version and
  saying to open one of version 4 to 13 once with an areyto build of main at commit 103d36ae, then with this one) and
  left as it was. A newer build's catalog is `Error::Database` (`SchemaNewer`).
- Layout: `items`, `entities`, `relations`, `places`, `facet_values`, `times`, `links`, `user_state`, `stale`,
  `members`, `leases`, `nodes`, `playlists`, `settings`, `facet_defs`, `access_records`, `access_revisions`, `entries`,
  `readers`, `plays`,
  `audit`, `collections`, `jobs` and `events` are coqui-db records (their version under `areyto-catalog` in `coqui_db_schema`): each model's fields are typed
  columns, a nested field (a list, a struct, a map, a setting's or a person's record's open value) one column in the
  wire encoding, beside a `coqui_db_revision` column. An item's `shape`, `part_of` (with its `selector`) and `source`
  are a column per field (`shape_temporality`, `part_of_layer`, `source_key`, ...); a relation is
  `relations(id, item, source, relation_<field>...)` and a place `places(id, item, source, min_lat, max_lat, min_lon,
  max_lon, place_<field>...)`, `id` a number the database assigns in the order written, with an index on
  `(item, source)` and a bounds index of the box; a facet value is `facet_values(id, item, text, num, rejected,
  value_<field>..., position, own, words)` (`text` and `num` what the query compares, `rejected` a person's rejection,
  `value_source` the layer or the person, `words` a text value's words, empty for a number or a rejection), indexed
  by `(item, value_source)`, `(value_facet, num)`, the rejections by `(item, value_facet, text)`, a hash index of
  `text` and a text index of `words`, each declared on the table and kept by coqui-db with every write; a time is `times(id, item, time_<field>...)`, indexed by `(item, time_source)`
  and `time_start`. A job is `jobs(id, item, task, device, state, priority, attempts, model_version, reason,
  lane, requires, node, lease_until, not_before)`, `id` its own field and the key the database assigns
  (never given twice, moved past an id given); `lease_until` and `not_before` instants (seconds and nanoseconds),
  `lane` what it needs as `Needs::lane` writes it (never null; empty for nothing); indexed by `(state, lane, priority desc, id)`, the
  queue a claim walks, and `item`. Items are indexed by `hash` and by `parent`. The audit is keyed by an `id` outside the line, the
  largest kept plus one. `events(id, audience, event, at)` keeps each event as the value it was sent as, `id` its own field and the key the database assigns, indexed by `at`. A record is `record_layers(item, layer)`, `layer_fields(item, layer,
  position, field, list, value)`, `external_ids(item, layer, position, catalog, id, value)` (indexed by `(catalog,
  id)`), `people`, `layer_positions`, `artwork` and `layer_children`, each keyed by `(item, layer, position)`, and
  facet values with `position` and `own`; a provider's table is a coqui-db record schema of its own (version 1 and up
  under its name), keyed by `item` and its key. A facet definition's declaring type (`type_id`) is not kept. A whole number kept as a column holds at most `i64::MAX`: a person's
  `position_ms` past it is refused (`Error::Database`), while a nested one (an anchor's, a shape's) keeps any `u64`.
  An instant reads back exactly, from 0000-01-01 to 9999-12-31, the years a `Timestamp` holds: one kept as a column
  (a time's `start` and `end`, a value's `at`, a person's `last_played`, an audit line's `at`) is coqui-db's
  `TimeSpec`, the column `<name>` of whole Unix seconds (floored, so before 1970 too) and `<name>_nsec` of the
  nanoseconds after them, compared, ordered and indexed as the pair; one nested (a track point's, a stream's
  `start_wall`) is kept whole. A reader outside the store compares `(<name>, <name>_nsec)` as a row.
- Events, for the processes sharing a catalog (inherent on `DbStore`): `put_event<T: Walk + ?Sized>(audience: &str,
  event: &T) -> Result<i64>` keeps a row (`EventRow { id, audience, event: Value, at }`, `Debug, Clone, PartialEq,
  ToValue, FromValue, Schema`, `at` the database's clock in ms) and answers its id from the database (never reused,
  after a prune or an upgrade of a catalog whose events were emptied; later events get larger ids, though they may
  commit out of order); where `listens()` it announces the id on `EVENTS_CHANNEL` in the same transaction, once, at
  commit. `event(id)`, `events_after(after, limit)` (oldest first), `last_event()` (0 when none),
  `prune_events(kept: Duration) -> Result<u64>` (rows older than `kept`). `listens() -> bool` is coqui-db's: whether
  the database announces to listeners, so several processes may share the catalog. `listen(channels) ->
  Result<Listener>` is coqui-db's: `Unsupported` where `listens()` is false; a channel is the whole database's, so
  other schemas' ids are heard too. `add_setting` inserts only when absent: of connections adding one at once, exactly one wins.
- People's records, for a server's keys, accounts and grants: coqui-access-kit's two tables (`coqui_access_kit::db`,
  `access_records` and `access_revisions` under their default names), declared in the catalog's own schema so every
  connection makes and steps them; the core never reads them.

  ```rust
  impl DbStore { pub fn into_people(self) -> People; }
  pub struct People;   // Send + Sync; Debug names the tables
  impl People { pub fn tables(&self) -> &coqui_access_kit::db::AccessTables; }
  ```

  `into_people` gives this connection's pool over to the kit's tables, so a scan or a drawing on the catalog's other
  connections never holds a sign-in up. Keep the `People` for as long as any table taken from it is used: a test's
  schema it holds outlives the connection. Kinds, columns, revisions and `remove_account` are the kit's.
- `DbStore::open(location: Location, settings) -> Result<DbStore>` opens the catalog in the database `location` names
  (`coqui_db::Location`, re-exported as `store::Location`: `Location::file(path)`, `Location::memory()`, or
  `Location::parse(text)` for any other it can name); `DbStore::open_with_password(location, password:
  Option<&str>, settings)` logs in with `password` when the location names none; `DbStore::in_memory(settings)` is
  `open(Location::memory(), ...)`; `listens() -> bool`; `check(&self) -> Result<()>` checks every table, column and index
  against what this build declares, which an open of a catalog already at its version does not, and changes nothing. A location whose database cannot be reached is
  `Error::Database`. Text columns order by byte on every database.
- `TEXT` finds the text values whose words hold the term's words in a row, in order, alike on both databases. Words
  are runs of Unicode letters and digits after a fold of both the value and the term (canonical decomposition, its
  non-spacing marks dropped, then `str::to_lowercase`), so accents and case are ignored: `pelicula` finds `película`,
  `istanbul` `İstanbul`, a decomposed accent a composed one. No stemming, no prefix match. A path, an address or a
  number with a point is its words, so `/music/a.mp3` is found by itself and by `mp3`, `AC/DC` by `dc`, `3.14` by
  `14`; quotes and words such as `or` are only characters. A term with no letter or digit finds nothing; a number
  value is not searched as text.
  `UNDER` compares bytes on both: the value itself, or text starting with it and `/`.

## Items and settings (`model`, root)

```rust
pub struct Item { pub id: String, pub content_type: String, pub item_kind: String, pub shape: Shape,
                  pub title: Option<String>, pub library: Option<String>, pub parent: Option<String>,
                  pub source: Option<SourceRef>, pub format: Option<String>, pub hash: Option<String>,
                  pub icon: Option<IconRef>, pub positions: Vec<Position>, pub part_of: Option<PartOf>,
                  pub art: Vec<String>, pub visibility: Visibility, pub out_of_view: Option<String> }
pub struct Visibility { pub word: String, pub by: Option<String>, pub at: Option<Timestamp>, pub until: Option<Timestamp> }
// Visibility::default(): `shown`, set by no one
pub struct SourceRef { pub source: String, pub key: String, pub stamp: String }
pub struct PartOf { pub layer: String, pub key: String, pub selector: Selector }
impl Item {
    pub fn new(id: &str, content_type: &str, item_kind: &str, shape: Shape) -> Item;
    pub fn reference(&self) -> ItemRef;     // as a provider's slot names it
    pub fn record(&self) -> ItemRecord;     // as `icon`, `fit` and `EnrichInput::record` read it
}
pub struct Settings { pub max_zoom: u8, pub max_buckets: u32, pub keep_plays_days: u32 }  // defaults Settings::MAX_ZOOM (20), MAX_BUCKETS (10 000), PLAYS_DAYS (365); no zoom past DEEPEST (30)
```

`Item`, `SourceRef`, `PartOf` and `Settings` derive `ToValue`, `FromValue` and `Schema`, `Settings`' defaults in the
schema. A scanned item's id is `<library>:<source>:<key>`; a container's is `<library>:group:<type>:<kind>:<key>`. A
container has no `source`. A part's id is `<whole>#<layer>#<key>` (`parts::id`); its `parent` is the whole, its
`source` and `format` the whole's, and `part_of` says which layer made it and which slice it is. `art` (default empty)
holds the roles (`names::art`) of the pictures its metadata names, each once, set by `pair` (`art::refresh`).
`visibility` (default `shown`, set by no one) is the word (`names::visibility`, an open list) someone set with `set_visibility`, who
(`person:<id>`) and when, and for `temporary` when it ends; `put_item` keeps the stored one, so a rescan, a full
rescan, pairing again or a changed file leave it. `out_of_view` is the store's: the word that keeps the item out of
view, its own when not `shown`, else the nearest container's or whole's above it at any depth; none when in view.
The same holds per person for `UserState::hidden`, kept as `veils` (person, item) for the item and all below it.

## Parts (`parts`)

```rust
pub fn id(parent: &str, layer: &str, key: &str) -> String;
pub fn item(providers: &Providers, parent: &Item, layer: &str, part: &Part) -> (Item, Enrichment);
pub fn prepare(store: &dyn Store, providers: &Providers, parent: &str, layer: &str, parts: &[Part])
    -> Result<(Option<PartItems>, Vec<Notice>)>;   // PartItems = Vec<(Item, Enrichment)>, for LayerWrite::parts
pub fn write(store: &mut dyn Store, providers: &Providers, parent: &str, layer: &str, parts: &[Part])
    -> Result<Written>;
pub struct Written { pub new: Vec<String>, pub notices: Vec<Notice> }
pub fn check(providers: &Providers, whole: &Item, selector: Selector) -> Result<Selector>;
pub fn create(store: &mut dyn Store, providers: &Providers, person: &str, parent: &str, title: &str,
    selector: Selector) -> Result<Item>;
pub fn create_of(store: &mut dyn Store, providers: &Providers, person: &str, parent: &str, title: &str,
    selector: Selector, item_kind: Option<&str>) -> Result<Item>;
pub fn edit(store: &mut dyn Store, providers: &Providers, person: &str, id: &str, title: Option<&str>,
    selector: Option<Selector>) -> Result<Item>;
pub fn delete(store: &mut dyn Store, person: &str, id: &str) -> Result<()>;
```

- A provider's parts (`Probed::parts` as `type:<id>`, `Record::parts` as `metadata:<id>`, `Enrichment::parts` as
  `enricher:<id>`) are written by `write` after their layer: the part's shape is its item kind's (the whole's when
  the type does not describe that kind), its facets and times its own values under the same layer. Each selector is
  checked as a person's (`check`) and stored plain; a refused part is a notice in `Written::notices`, not an error.
  A part whose kind and slice another layer of the whole already reports is left to that layer (an embedded cue
  sheet and one beside the file give one set of tracks). Parts reported of a part are not kept (a notice); parts of
  an item no longer in the store are an empty `Written`, or `NotFound` when there are some. `Written::new` lists the
  parts new to the store or whose slice changed. A probe that fails writes neither the type's layer nor its parts.
- `check`: a selector kind the whole's item kind does not declare is `Error::Invalid` naming the kind and the
  declared ones; then the type's `check_selector` answers its plain form (`bad_value` or `unsupported` is
  `Error::Invalid`, anything else `Error::Provider`).
- `create` makes a part of the whole's item kind, keyed `1`, `2`, … in `person`'s layer (`person:<id>`; any other
  layer is `Error::Invalid`); a part of a part is `Error::Invalid`. `create_of` makes it of `item_kind` instead when the whole's type describes that kind (else `Error::Invalid`). A part is an entry of the catalog: a chapter is not one, it is navigation on the item's shape (`Shape::toc`), and a rescan whose probe stops reporting a type's parts removes them while a person's stay. Queue its enrichers with `queue_new`. `edit` and `delete` change only parts `person` made: another's, or a provider's, is
  `Error::Invalid`; a provider's part changes when the provider runs again.

## Queries (`query`, `query::text`)

```rust
pub struct Query { pub all: Vec<Term>, pub any: Vec<Term>, pub not: Vec<Term>,     // each defaults to empty
                   pub person: Option<String> }                                      // `person:<id>` who looks
impl Query {
    pub fn seen_by(person: Option<&str>) -> Query;   // every item that person has in view
    pub fn everything() -> Query;                    // `visibility:any`: every item, out of view or not
    pub fn names_visibility(&self) -> bool;
    pub fn and(&self, other: &Query) -> Result<Query>; // both hold; `any` on both sides is Error::Invalid
}
pub fn in_view(word: &str) -> bool;                  // `shown` only
pub fn members(store: &dyn Store, item: &str, within: &Query) -> Result<Vec<Item>>; // Store::members `within` answers
pub struct Term { pub facet: String, pub op: String, pub value: String }
impl Term { pub fn new(facet: &str, op: &str, value: &str) -> Term; }
pub fn text::parse(source: &str) -> Result<Query>;
```

- All of `all` hold, one of `any` (when it has any), none of `not`; `Query::default()` is every item. Both derive
  `ToValue`, `FromValue` and `Schema`, so a query crosses as JSON.
- `op`: `EQ` `=`, `NE` `!=` (has no value equal), `LT` `<`, `LE` `<=`, `GT` `>`, `GE` `>=` (numbers), `IN` (comma
  list), `UNDER` (the value or below it in a `/` hierarchy), `WITHIN` (`west,south,east,north` degrees: the place lies
  wholly inside), `DURING` (`2026`, `2026-12`, `2026-12-05`, or `FROM..TO`: overlaps), `TEXT` (words in a row, as below),
  `EXISTS`. An unknown operator is `Error::Invalid`.
- `field`: `TYPE` `type`, `KIND` `kind`, `TEMPORALITY`, `STRUCTURE` (the item's own); `ANY_TEXT` `*` (with `TEXT`);
  `ANY_TIME` `time` and `ANY_PLACE` `place`; `PARENT` `parent`, the item it is in (`-parent:exists` is the top of the catalog); `LIBRARY` `library`, the library
  holding it; `PART` `part`, the layer that made a part (`part exists` matches every
  part, in `not` every whole). Any other facet with `DURING` is a time's reason, with `WITHIN` a place's.
- `field::RECORD` `@`: `@<table>.<column>` is a provider table's column (`RecordTable::table`, `r_<layer>_<record>`),
  matching the items whose rows hold a value that compares: a text column with `EQ`, `NE`, `IN`, `UNDER`; a number
  with `EQ`, `NE`, `IN` and the comparisons; a bool with `EQ`, `NE` (`true` or `false`); any with `EXISTS`. `NE`
  is every item but those with an equal row. A table not kept (or dropped), a column it has not got, `item`, a list
  or map column, a column kept as a facet's value (query the facet), another operator or a value of the wrong kind
  is `Error::Invalid` naming it. Each term reads the table's `item` column where the column compares, inside the query's one statement; a real
  number compared with an integer column compares as a real one, and one no integer equals equals none.
- In view: every query, its counts, views, clusters, lines, histogram and graph, answers only items in view (no
  `out_of_view`, and none `person` hid) unless a term names `field::VISIBILITY` `visibility`: `visibility:hidden`,
  `visibility:temporary` (any other word likewise: those out of view by it), `visibility:shown` (in view),
  `visibility:any` (`query::visibility::ANY`, all) and `visibility:mine` (`MINE`, what `person` hid), with `EQ`,
  `NE`, `IN`; another operator is `Error::Invalid`. This is the one place that decides: a route gathers through a
  `Query`, and what does not (`item`, `members`, `parts`, `entries`, jobs, scans, pairing, pictures) sees every
  item. It is tidiness, not access: an item asked for by id answers as it is.
- The person's own state: `field::STATE` `state` with `EQ`, `NE`, `IN` and a word of `query::state` (`going`: a
  position or a unit past the start; `played`; `favourite`; `rated`) matches the items `person`'s state says so of,
  inside the query's one statement; with no `person` it matches none; another word or operator is `Error::Invalid`.
  `Store::query_sorted` with `query::sort::PLAYED` answers the matching items `person` played latest first, then the
  rest by id (`sort::ID`, what `query` does): what a person is going on with is `state:going` sorted so, however far
  down the catalog it is.
- `field::PLAYED_WITHIN` `played-within:<N>d` (`EQ`, `NE`) matches the items `person`'s log of plays has heard of in the
  last N days, so a play they removed or one past its time is not matched; with no `person` it matches none.
- Text form: `facet:value`, `facet:op:value` (`under`, `within`, `during`, `in`, `text`, `exists`), `facet>=value`
  and the other comparisons, `-term` for `not`, a bare word for `* text word`, double quotes around spaces. An
  unterminated quote or a term with no facet is `Error::Invalid`.

## Providers, libraries and profiles (`registry`, `library`, `profile`)

```rust
pub struct Providers { pub content_types: Vec<Registered<dyn ContentType, ContentTypeInfo>>,
                       pub metadata: Vec<Registered<dyn Metadata, MetadataInfo>>,
                       pub enrichers: Vec<Registered<dyn Enricher, EnricherInfo>>,
                       pub sources: Vec<(String, RegisteredSource)>,
                       pub geocoder: Option<Registered<dyn Geocoder, GeocoderInfo>>,
                       pub targets: Vec<Registered<dyn PlayTarget, TargetInfo>>,
                       pub converters: Vec<Registered<dyn Converter, ConverterInfo>>,
                       pub said: BTreeMap<String, Vec<SourceValue>> }   // Default: empty
pub struct Registered<T: ?Sized, I> { pub provider: Arc<T>, pub info: I, pub priority: i32 }
impl Providers {
    pub fn add_content_type(&mut self, p: Arc<dyn ContentType>, priority: i32) -> Result<Vec<Notice>>;
    pub fn add_metadata(&mut self, p: Arc<dyn Metadata>) -> Result<()>;
    pub fn add_enricher(&mut self, p: Arc<dyn Enricher>) -> Result<()>;
    pub fn add_source(&mut self, id: &str, p: Arc<dyn Source>) -> Result<()>;
    pub fn add_geocoder(&mut self, p: Arc<dyn Geocoder>) -> Result<()>;   // replaces the one before
    pub fn add_target(&mut self, p: Arc<dyn PlayTarget>) -> Result<()>;   // Invalid: id taken, a need not in `needs`
    pub fn add_converter(&mut self, p: Arc<dyn Converter>) -> Result<()>; // Invalid: id taken
    // content_type(id), metadata_provider(id), enricher(id), source(id), target(id) -> Option<&Registered<..>>
    pub fn said(&self, id: &str) -> &[SourceValue];   // what the source says of all it holds; empty: nothing
    pub fn knows_facet(&self, facet: &str) -> bool;       // a shared id (`facets::id`), or one a loaded provider fills
}
pub struct Library { pub id: String, pub name: String, pub sources: Vec<String>, pub content_types: Vec<String>,
                     pub metadata: MetadataProfile, pub settings: LibrarySettings }
impl Library { pub fn new(id: &str, sources: &[&str]) -> Library; pub fn enables(&self, id: &str) -> bool; }
pub struct LibrarySettings { pub write_metadata: bool /* false */,
                             pub scan_every_s: u64 /* a day; 0: never; LEAST_SCAN_EVERY_S, 300, or more */ }
pub struct MetadataProfile { pub name: String, pub order: Vec<String>, pub auto_accept: u8 /* 80 */ }
pub struct ComputeProfile { pub name: String, pub devices: Vec<DeviceLimit>, pub idle_hours: Vec<u8>,
                            pub sends_content: bool }
pub struct DeviceLimit { pub device: String, pub concurrency: u32 }   // default: cpu, 1
// library::
pub struct SourceValue { pub facet: String, pub value: String }   // deny_unknown_fields
pub fn layer(source: &str) -> String;                                // `source:<id>`
pub fn check(providers: &Providers, values: &[SourceValue]) -> Result<()>;
pub fn say(store: &mut dyn Store, providers: &Providers, source: &str) -> Result<Said>;   // Said { items, containers }
pub enum Gone<'a> { Library, Sources(&'a [String]), Missing }
pub fn missing(store: &dyn Store, library: &Library) -> Result<Vec<Missing>>;   // Missing { id, title, source, key, gone }
pub fn forget(store: &mut dyn Store, providers: &Providers, library: &Library, gone: Gone<'_>, shared: &[String])
    -> Result<Forgotten>;                                            // Forgotten { items, entries, cleared }
```

- `add_*` calls `describe` once and keeps the answer; a description that fails is `Error::Provider`, a taken type or
  source id `Error::Invalid`. `add_content_type` answers a notice per item kind whose shape the core does not present
  as written.
- `Library::content_types` empty enables every registered type. Every profile and setting derives `ToValue`,
  `FromValue` and `Schema` with its defaults, so its form comes from its schema.
- `MetadataProfile::order` is locations (`names::location`) or provider ids, preferred first; empty, as by default,
  for `MetadataProfile::ORDER` (`sidecar`, `xattr`, `embedded`, `remote`, `online`), so a location a later build adds
  is asked in it; `rank(provider, location) -> Option<usize>`; a provider it names neither way is not
  asked.
- A source says what all it holds with `Providers::said` (the server fills it from each source's setting). Every item
  a scan reads from it is written those values in the layer `library::layer(source)` (`source:<id>`), a rerun
  replacing only them and a person's rejection outlasting them. A container (no `source`, not a part) carries the
  values every item below it at any depth carries from its source, in the layer of the first of those sources by id,
  and none when they disagree. A scan fills the containers above what it read only when a source of the library
  says something. `say` gives the items `entries(source)` names (parts excepted) the values `said` holds now and fills
  the containers above them, reading no file and writing only what differs. `check` refuses an empty value or a facet
  `knows_facet` does not know (`Error::Invalid`, naming it). The `library` module quotes no facet a type declares.
- `forget` takes `gone` out of `library`: its items read from a file (`Gone::Sources`: from those sources) are
  removed `remove_items` 200 at a time, with their parts and all `remove_item` takes; with `Gone::Library` everything
  else the library holds goes next (containers, what a person made). Then each source gone: its entries are removed,
  or, when `shared` names it (another library does), those that led to an item removed are cleared (no item, an
  empty stamp) so that library's next scan reads them as its own. With `Gone::Sources` the containers left empty go
  (`empty_groups`) and those above what went are filled again. `Gone::Missing` takes the items `missing` names (their
  own entry marked gone by a scan; no parts) and the containers left empty, and clears their entries instead of removing
  them: a file that comes back later is a new item, while one that comes back before keeps its item. Sources and files
  are never touched; the library's setting is the caller's to change, last, so a call cut off half-way is made again and
  finds only what is left.
  A job claimed on a removed item finds its claim gone (`renew` false) and its answer is dropped.
- `ComputeProfile::default()` is local only: `cpu` at concurrency 1, idle hours 1 to 5, `sends_content` false.
  `device_for(&compute) -> Option<&DeviceLimit>` matches a device's word before any `:` (`npu:0` serves `npu`);
  `is_idle(hour)`.

## Scanning (`scan`)

`scan(store: &mut dyn Store, providers: &Providers, library: &Library) -> Result<ScanReport>`, which is
`scan_with(store, providers, library, &ScanOptions::default())`; `ScanOptions { full: bool }` (`#[map(default)]`,
unknown keys refused); `ScanReport { new, changed, kept: Vec<String>, unchanged, gone, unrecognised: usize, containers:
Vec<String>, notices: Vec<Notice> }`.

- Each source is walked whole and diffed with `entries` by key and stamp. An unchanged entry is skipped: no type is
  asked again, recognised or not. An entry no longer listed is marked gone; its item stays. So is one with an item that
  no enabled type recognises any more; being gone, it is read again at every scan. A source that lists no file though it
  had some is left as it was, with a warning: a disk not mounted looks so. A `full` scan takes it at its word. What a
  source says it `skipped` is a warning with the first names.
- An unchanged entry is read again, as a changed one (its item in `changed`, or in `new` when it now has one), when
  the scan is `full`, or when a reader covering it moved: a type or metadata provider declaring a `reader_version`
  above the one the source's entries were last read with. A type covers the entries its `name_hints` match (all,
  with none) and those whose item is of its type, so the entries it declined or failed on are read again; a metadata
  provider covers the entries whose item is of a type it covers. Only the library's enabled types and the metadata
  providers its profile ranks are readers. Each moved reader is an `info` notice on a source that had entries.
- Readers are recorded per source after it was listed whole, in the `readers` table: `Store::readers(source)` answers
  `scan::Readers { layers: Vec<ReaderSeen { layer, version: u32 }> }` (`Readers::version(layer)`, 0 when absent) and
  `raise_readers` raises each version to the highest a scan declared and never lowers one, so a node declaring an older
  reader (a mixed fleet) reads nothing again. `None` is version 0: a provider declaring none is no reader.
  `remove_entries(source)` removes them with the source's entries.
- Recognising: every enabled type whose `name_hints` match the name (`glob`: `*`, `?`, case ignored) is asked, and a
  type with none always is; `head` holds the first 64 KiB (`access::HEAD`) when a hint matched, and `siblings` the
  names of the other entries in the same folder (the part of the key before its last `/`). Highest confidence
  wins, then higher priority, then the type id; an equal confidence is a notice naming both. Nothing: unrecognised.
- The item kind's shape, refined by the recognition's and then by `probe`'s (`refine(&Shape, Option<&Shape>)`:
  nested detail merges, lists are replaced). A `group` makes its container the first time (its title the group's).
  `probe`'s facets and times are the layer `type:<id>`, its parts that layer's parts; an unsupported `probe` is
  skipped. A probe's `notices` are the report's, each under the entry's key. `ScanReport::new` also holds the parts of every new or changed item, for their enrichers.
- An item's `title` is its name's (`Recognition::hints`), else the one its type read in the bytes, else the file name
  less its extension; a paired record's or a person's then stands over it. Its `format` is `Recognition::format`, else
  the source's `mime`, else the type's only format; a type of several leaves it unset. The other hints are values of
  the type's layer, each only where the probe gave the facet none.
- Then `pair::pair`, then the icon (`icon::resolve`: the preferred linked metadata provider, the type, the kind). A
  provider's failure is a notice and the scan goes on; a store failure or an unregistered source ends it.

## Pairing (`pair`, `merge`)

```rust
pub fn pair(store: &mut dyn Store, providers: &Providers, library: &Library, item: &Item) -> Result<Vec<Notice>>;
pub fn merged(store: &dyn Store, providers: &Providers, library: &Library, item: &str) -> Result<Merged>;
pub fn ordered(store: &dyn Store, providers: &Providers, library: &Library, item: &str) -> Result<Vec<(String, Record)>>;
pub fn edit(store: &mut dyn Store, providers: &Providers, library: &Library, item: &str, field: &str, value: Value,
            person: &str) -> Result<Vec<Notice>>;
pub struct MetaLink { pub item, pub provider, pub key: String, pub confidence: u8, pub chosen_by: String,
                      pub locked: bool, pub state: String, pub version: Option<u32>,
                      pub candidates: Vec<Candidate> }   // Default; not Eq
// link_state::{LINKED, PENDING, DECLINED, SEARCH}; pair::AUTO
pub fn deferred(info: &MetadataInfo) -> bool;   // location `online` or `remote`: asked by lookups, not by `pair`
pub struct Merged { pub fields: Map, pub sources: Vec<(String, String)> }  // source_of(field) -> Option<&str>
pub fn merge::merge(layers: &[(String, Record)]) -> Result<Merged>;      // later wins; merge::MIXED
```

- `pair` asks each provider the profile ranks that covers the item's type (`content_types` names it or `*`) and is
  not `deferred` to `find`,
  through a read-only `access::Access`. The best candidate at or above `auto_accept` is linked and read: its record
  is written as layer `metadata:<id>` by `write_record`, with its times, places (named by `geocode::name_layer`) and
  parts; a person's `edit` writes its layer alike. One below waits as `pending`. A locked link is used as chosen. Then the item's `title` is the merged one,
  and its `art` the roles its layers name (`art::refresh`).
- `merged` layers the records with the least preferred first and a person's (`person:<id>`) last, through Guatiao's
  `MergeMode::Substitute`; `sources` names the layer of each top-level field.
- `edit` sets a person's field: the top layer, kept through rescans. With `write_metadata` it writes the merged record
  through every ranked provider that `writes`, once each, on a writable `Access`; a refusal is a notice.

## Lookups (`lookup`)

```rust
pub const MEMBERS: usize = 8;          // members' entries sent for a container
pub const CANDIDATES: usize = 10;      // candidates kept on a pending link
pub const BUSY_WAIT: Duration = 60 s;  pub const LONGEST_WAIT: Duration = 1 day;
pub const RETRIES: [Duration; 4] = [1 min, 10 min, 1 h, 6 h];
pub fn task(provider: &str) -> String;                       // "metadata:<provider>"
pub enum Plan { Search, Read, Nothing }
pub fn plan(link: Option<&MetaLink>, version: u32) -> Plan;
pub fn queue_unasked(store: &mut dyn Store, providers: &Providers, library: &Library, items: &[String], priority: i32)
    -> Result<usize>;   // items a scan left alone (ScanReport::kept), for a provider set up since: only those never asked about
pub fn queue(store: &mut dyn Store, providers: &Providers, library: &Library, items: &[String], priority: i32)
    -> Result<usize>;
pub fn reference(store: &dyn Store, providers: &Providers, library: &Library, item: &Item) -> Result<ItemRef>;
pub struct Nowhere;                                          // a SourceAccess refusing everything
pub struct Pacer;   impl Pacer { pub fn new(&Pace) -> Pacer; pub fn wait(&self); pub fn hold(&self, Duration); }
pub struct LookupReport { pub linked: usize, pub pending: usize, pub waiting: usize, pub failed: usize }
pub struct Lookups { pub node: String, pub lease: Duration, pub attempts: u32 }   // Default: LOCAL, LEASE, 6
impl Lookups { pub fn run(&self, store: &mut dyn Store, providers: &Providers, libraries: &[Library])
    -> Result<LookupReport>; }
pub fn matches(store: &dyn Store, providers: &Providers, item: &str) -> Result<Vec<MetaLink>>;
pub enum Choice { Candidate(String), None, Again }
pub fn choose(store: &mut dyn Store, providers: &Providers, library: &Library, item: &str, provider: &str,
              choice: &Choice, person: &str) -> Result<MetaLink>;
pub fn notices(providers: &Providers) -> Vec<(String, Notice)>;
pub fn is_lookup(job: &Job) -> bool;
```

- `plan`: no link, a `search` link, or an unlocked one found by an older `reader_version` → `Search`; a `linked`
  one → `Read` by its key; anything else (pending, declined) → `Nothing`.
- `queue`: for each item (a part is skipped) and the containers above it, containers first, one job per `deferred`
  provider the library ranks for its type, `needs.service` the provider's id, unless one is queued or running. A
  `Read` is queued only for the items given, a container only when it has something to do.
- `reference`: the `ItemRef` a lookup sends: the item's title and year (merged), ids, indexes by axis, its
  containers nearest first with theirs, and for a container up to `MEMBERS` members' entries.
- `run`: for each deferred provider, claims as a node with `services: [id]`, up to `2 × at_once` at a time, run
  `at_once` together, each request after `pacer.wait()`. A search's best candidate at or above `auto_accept` (with a
  key) is `linked`, read and written as layer `metadata:<id>`, then the title is set again (`retitle`) and `art`
  refreshed; a linked container queues its members that found nothing, one that was being looked up meanwhile included.
  Below it is `pending` with up to
  `CANDIDATES` candidates; nothing written. A busy error (`error::retry_after`, or `is_busy`) holds the pacer and
  requeues the job `not_before` now + the wait (at most `LONGEST_WAIT`); another error requeues after `RETRIES`,
  and after `attempts` the job is `failed`. Claims are renewed while a job runs; a lapsed claim runs again.
- `choose`: `Candidate(key)` must be one of the link's candidates (`Error::Invalid` otherwise): linked, locked, read
  by a job at `priority::PERSON`. `None`: `declined`, locked, the layer cleared, title and art redone. `Again`:
  `search`, unlocked, queued. `chosen_by` is the person.

## Pictures (`art`)

```rust
pub struct Named { pub provider: String, pub art: ArtRef }
pub fn roles(store: &dyn Store, providers: &Providers, library: &Library, item: &str) -> Result<Vec<String>>;
pub fn named(store: &dyn Store, providers: &Providers, library: &Library, item: &str, role: &str)
    -> Result<Option<Named>>;
pub fn refresh(store: &mut dyn Store, providers: &Providers, library: &Library, item: &str) -> Result<()>;
pub fn sliced(store: &dyn Store, providers: &Providers, library: &Library, item: &str) -> Result<Vec<Named>>;
pub fn set_from(store: &dyn Store, item: &str, slice: &Selector) -> Result<Option<u64>>;
pub fn set_slice_picture(store: &mut dyn Store, providers: &Providers, item: &str, slice: &Selector,
                         from_ms: Option<u64>, person: &str) -> Result<()>;
pub fn picture(providers: &Providers, item: &Item, named: &Named) -> Result<Image, ProviderError>;
pub fn thumbnails(providers: &Providers, item: &Item) -> bool;
pub fn thumbnail(providers: &Providers, item: &Item, edge: u32) -> Result<Image, ProviderError>;
```

- `roles`: the `kind` of every `ArtRef` in the item's layers as `pair::ordered` gives them, the most preferred layer
  first, each once; an art with an empty kind, or in a layer that is not a metadata provider's and names no
  `provider`, is left out. `named`: the first such art of `role`, with the provider that fetches it (its own
  `provider`, else the layer's). `refresh` writes the stored item's `art` when it changed.
- An `ArtRef` with a `slice` is a picture of that slice alone: `roles` and `named` leave it out, `sliced` answers the
  thumbnails metadata names of slices. `set_slice_picture` keeps a person's picture of a slice, a time of the item to
  draw it from, in their layer's `artwork` (one per slice whoever set it; `None` takes it back); `set_from` reads it.
- `picture`: the provider's `artwork` with the item's source lent read-only; for an item with no source (a
  container) and a `deferred` provider, a `lookup::Nowhere` that refuses every read; `not_found` when the provider is
  not loaded or the item has no source otherwise. `named.art.edge` is passed as given.
- `thumbnails`: the item's type says `thumbnails`, and it has a source and is not a part. `thumbnail`: the type's
  `thumbnail` of the item's bytes, opened from offset 0; `not_found` when its type or source is not loaded.

## Icons (`icon`)

`IconChain { person: Option<IconRef>, picture: Option<ArtRef>, metadata: Option<(&dyn Metadata, ItemRef, Map)>,
content_type: Option<(&dyn ContentType, Map)>, kind: Option<IconRef> }` (Default: all absent); `resolve(&IconChain)
-> IconRef`: the first step that names an icon, else `IconRef::symbol(icon::FILE)`. A provider that fails or answers
the generic `IconRef::default()` passes to the next step.

## Jobs (`jobs`, `hash`)

```rust
pub struct Job { pub id: i64, pub item: String, pub task: String, pub device: Option<String>, pub state: String,
                 pub priority: i32, pub attempts: u32, pub model_version: Option<String>, pub reason: Option<String>,
                 pub needs: Needs, pub requires: Vec<String>, pub node: Option<String>, pub lease_until: Option<i64>,
                 pub not_before: Option<i64> }   // ms since the epoch: not claimed before then
pub const LEASE: Duration = 60 s;   pub const LOCAL: &str = "local";
pub struct Scheduler { pub profile: ComputeProfile, pub node: Node, pub lease: Duration,
                       pub forms: Arc<dyn Forms> }                  // Default: new(default)
impl Scheduler {
    pub fn new(profile: ComputeProfile) -> Scheduler;            // node LOCAL, lease LEASE, forms NoForms
    pub fn claiming_node(&self, providers: &Providers) -> Node;  // devices (the profile's if none), every source
    pub fn queue_new(&self, store: &mut dyn Store, providers: &Providers, items: &[String]) -> Result<usize>;
    pub fn refresh_models(&self, store: &mut dyn Store, providers: &Providers) -> Result<usize>;
    pub fn run(&self, store: &mut dyn Store, providers: &Providers, idle: bool) -> Result<RunReport>;
    // A node with no catalog runs claimed work; the catalog's side writes what it answered.
    pub fn device_for_work(&self, providers: &Providers, work: &Work) -> Result<String, String>;
    pub fn execute_work(&self, providers: &Providers, work: &Work, source: Arc<dyn Source>) -> Outcome;
    pub fn accept(&self, store: &mut dyn Store, providers: &Providers, node: &str, id: i64, outcome: Outcome)
        -> Result<Option<(&'static str, Vec<String>)>>;   // None: node does not hold it; else (state, new part ids)
}
pub fn form_asked<'a>(providers: &'a Providers, task: &str) -> Option<&'a str>;   // its enricher's input, a format
pub fn reconsider(store: &mut dyn Store, providers: &Providers) -> Result<usize>;  // blocked jobs queued again
pub fn describe(store: &dyn Store, providers: &Providers, job: &Job) -> Result<Work>;   // NotFound when gone
pub fn requeue(store: &mut dyn Store, providers: &Providers, task: &str, items: &[String]) -> Result<usize>;
pub struct Work { pub job: Job, pub item: ItemRef, pub record: Map, pub selector: Option<Selector>,
                  pub source: String, pub key: String, pub bytes: String /* the item whose bytes are the entry */ }
pub enum Outcome { Enriched(Box<Enrichment>, Option<String>), Hashed(String), Failed(String),
                   Blocked(String), Later(String, Duration) }   // why; and how long to leave it
pub struct RunReport { pub done: usize, pub failed: usize, pub blocked: usize }
pub fn applies(applies: &[Applies], item: &Item) -> bool;
pub fn hash::of_stream(stream: &mut dyn ByteStream) -> Result<String, ProviderError>;     // "sha256:<hex>", every byte
pub fn hash::fingerprint(stream: &mut dyn ByteStream) -> Result<String, ProviderError>;  // "sample256:<hex>"
pub const hash::{SHA256 = "sha256:", SAMPLED = "sample256:", SAMPLE: u64 = 1 MiB};
```

- `task` is `jobs::HASH` or `enricher:<id>`. `state::{QUEUED, WAITING, RUNNING, DONE, FAILED, STALE, BLOCKED}`
  (`waiting`: a task of its item it `requires` is queued, running or waiting; the store moves a job between `queued`
  and `waiting`);
  `priority::{PERSON (20), INGEST (10), IDLE (0)}`.
- `queue_new` queues, for each item with bytes, the hash and every `ingest` enricher whose `applies_to` covers it,
  skipping a job already queued or waiting (its count includes the waiting ones); a part gets no hash (its bytes are its whole's). `applies`: an empty list covers every
  whole; an entry covers an item when each of its non-empty lists names it (formats by `formats::matches`), and a
  part only when its `selectors` names the part's kind of slice.
- A queued job's `needs`: `devices` the enricher's `compute` (the hash: `cpu`), `source` the item's source; its
  `requires` the tasks (`enricher:<id>`) of the enrichers its enricher requires.
- `refresh_models` asks each enricher's `describe` anew; each done job with another model version becomes `stale`,
  its layer is marked stale, and a rerun is queued at `IDLE`.
- `run` claims through the store as `claiming_node`, so schedulers on several connections share one queue and
  never run a job twice; it claims at most four times its devices' total concurrency at once, and again after each
  batch until nothing it can run is left. Claims are renewed every
  third of `lease` while jobs run, and an answer is written only while the claim is still held (a lapsed one is
  another node's). A queued or waiting job needing a device neither this node nor any recorded node has is
  `blocked`, read by need (`job_needs`), not job by job; waiting jobs whose `requires` form a cycle for one item fail
  ("its enrichers require each other"), found among the waiting jobs alone; a job waiting on one only another node
  can run stays waiting.
- `run` runs queued jobs, idle ones only when `idle`. An enricher that `sends_content` under a profile that forbids
  it, or with no device in the profile, is `blocked` with a `reason`. Jobs run in waves (an enricher after the jobs
  of those it `requires`, for the same item), each device on as many threads as its concurrency; the store is
  written from the calling thread. Results become the layer `enricher:<id>`, its places named first by
  `geocode::name_layer`, its parts written by `parts::write`; the hash fills `Item::hash` with `hash::fingerprint`, which reads at most
  three 1 MiB samples of a seekable stream (all of a smaller one, or one that cannot seek). The jobs queued for new
  parts run before `run` returns; the result of a job whose item went meanwhile (a part its whole's rerun dropped)
  is dropped, and the parts' notices are the job's `reason`. A job on a part carries the part's selector in `enricher::Job::selector`, and its
  input serves the whole's bytes.

- A job whose enricher reads a format (`form_asked`) is lent `forms` for its item; `execute_work`, on a node with no
  catalog, hands them a `Subject` holding the item's id alone. When the enricher fails after a form was not had, the job
  is not `failed`: a `not_found` form leaves it `blocked` with why, a busy one `queued` again, not claimed before the
  wait it said (a minute when it said none), whether the refusal came when the form was asked or while it was read.
- `reconsider` queues again each `blocked` job that is the latest of its task on its item and whose enricher is loaded,
  its reason and node cleared; one that still cannot run is blocked again. A server calls it when its providers are
  built.
- `describe`'s `record` is `records::item_record` of the item (the default library's order). `requeue` marks
  `task`'s done jobs on `items` stale and queues each again at `IDLE`, as `refresh_models` does.

## Records (`records`)

```rust
pub fn register(store: &mut dyn Store, providers: &Providers) -> Result<Vec<Notice>>;
pub fn item_record(store: &dyn Store, providers: &Providers, library: &Library, item: &Item) -> Result<ItemRecord>;
```

- `register` declares every registered provider's tables (`describe().records`) under its layer (`type:<id>`,
  `metadata:<id>`, `enricher:<id>`) and queues an enricher's done jobs again, at `IDLE`, on the items `Declared`
  says to recompute (a new table, columns added, a table made again); the store has already cleared a type's or
  metadata provider's entries for the next scan. A server calls it whenever its providers are loaded.
- `item_record` is an item as a slot sees it: `Item::record()`, `facts` the fields of its type's layer, `record` its
  metadata merged in `library`'s order (`pair::ordered`) with each id from the most preferred layer having it.

## Nodes and leases (`nodes`)

```rust
pub struct Node { pub id: String, pub devices: Vec<DeviceLimit>, pub sources: Vec<String>,
                  pub interfaces: Vec<Interface>, pub networks: Vec<String>, pub converters: Vec<String>,
                  pub seen: Option<i64>,                        // ms since the epoch
                  pub services: Vec<String> }                   // the lookup providers it claims for
pub struct Interface { pub name: String, pub networks: Vec<String> }
pub struct Needs { pub devices: Vec<String>, pub source: Option<String>, pub interface: Option<String>,
                   pub network: Option<String>, pub converter: Option<String>,
                   pub service: Option<String> }   // empty asks nothing
impl Needs {
    pub fn lane(&self) -> String;                      // one text per needs; "" for none
    pub fn from_lane(lane: &str) -> Option<Needs>;     // None: a text `lane` does not write
}
impl Node { pub fn meets(&self, needs: &Needs) -> bool; }
pub fn nodes::device_is(device: &str, wanted: &str) -> bool;   // `gpu:1` is `gpu` and `gpu:1`
pub fn nodes::now_ms() -> i64;
pub const nodes::LEADER: &str = "leader";
impl DbStore {
    pub fn leases<T>(&self, work: impl FnMut(&Leases, &mut RecordTx<'_>) -> coqui_db::Result<T>) -> Result<T>;
}
```

`meets`: any one of `needs.devices` (by `device_is`), the named source, interface and converter among the node's,
the network among its networks or its interfaces', and the service among its `services`; a node with `services`
meets only needs naming one of them, so an enricher worker (none) never claims a lookup and a lookup runner never
claims anything else. `lane` writes each part asked as `name=value`, in the order of their names (`converter`,
`devices`, `interface`, `network`, `service`, `source`), joined by `;`, the devices sorted and each once, joined by
`,`, and `%`, `;`, `,` and `=` in a value as `%25`, `%3B`, `%2C` and `%3D`: jobs asking the same are one lane however
their lists were ordered, and `from_lane` reads it back (the devices sorted).

Leases are coqui-db's records leases (`store::{Leases, RecordTx, Lease}`, its `acquire`, `renew`, `current`,
`release` and `fence`), run in one write by `DbStore::leases`, on the database's clock: a name, its holder, its end
and a term that rises with each new holder. The `leader` lease names the node that runs once-only work.

## Access (`access`)

`Access::new(Arc<dyn Source>, SourceInfo, writable)` is a `SourceAccess` over a source: `stat` falls back to a walk
when the source does not offer it, `write` and `set_xattr` are refused unless `writable` and offered, `xattr` only
when offered. `Input::new(Arc<dyn Source>, key, record: Map)` is an `EnrichInput` serving the entry's bytes and record;
`with_forms(Arc<dyn Forms>, Subject)` has `convert` answer what `forms` make of the subject, and without it `convert` is
`unsupported`. `walk(&dyn Source) -> Result<Vec<Entry>, ProviderError>` lists
every page; `read_up_to(&mut dyn ByteStream, limit)`.

## Forms (`forms`)

```rust
pub struct Subject { pub item: Item, pub whole: Option<Item>, pub siblings: Vec<String>, pub values: Vec<FacetValue>,
                     pub facts: Map }                                        // Default
impl Subject { pub fn read(store: &dyn Store, item: &Item) -> Result<Subject>; }
pub fn siblings(store: &dyn Store, item: &Item) -> Result<Vec<String>>;    // names beside its file; none for a part
pub trait Forms: Send + Sync + Debug {
    fn form(&self, of: &Subject, format: &str, options: &Map) -> Result<Object<dyn ByteStream>, ProviderError>;
}
pub struct NoForms;                                                          // every form is `not_found`
```

An item in another format, for a job. The core names no format: whoever fills `Forms` (a server, with its outputs)
reads no catalog, only the `Subject` read before the job runs (`facts` the fields of its type's layer). `options` are
named as an output's ask names them (`limit.max_edge`). The stream is read as it is made. `not_found` says nothing
gives that form of the item, `busy` (`error::retry_after`) that it cannot be made now; anything else is a failure.

## Playing (`play`)

```rust
pub const EXPORT_TO_SOURCE: &str = "core.export";       // the audit's target for `export`
pub struct PlayProfile { pub name: String, pub needs: Vec<String>, pub privileged: Vec<String>, pub hidden: Vec<String> }
impl PlayProfile { pub fn default_needs() -> Vec<String>; pub fn allows(&self, info: &TargetInfo) -> bool; }
pub struct Offer { pub target: String, pub title: String, pub mode: String, pub destination: Destination, pub fit: Fit,
                   pub needs: Vec<String>, pub notice: Option<String> }
pub struct AuditLine { pub at: Timestamp, pub person: String, pub item: String, pub target: String, pub mode: String,
                       pub destination: String }
pub struct Opening { pub person: String, pub rights: Vec<String>, pub profile: PlayProfile, pub target: String,
                     pub destination: String, pub input: Input, pub format: String, pub remote: Option<RemotePlayback>,
                     pub start: Option<Resume>, pub options: Map }   // Default
pub fn accepts(accepts: &[Applies], item: &Item) -> bool;
pub fn offers(store: &dyn Store, providers: &Providers, item: &Item, rights: &[String], profile: &PlayProfile)
    -> Result<Vec<Offer>>;
pub fn fit(store: &dyn Store, providers: &Providers, item: &Item, opening: &Opening) -> Result<Fit>;
pub fn prepare_open(store: &mut dyn Store, providers: &Providers, item: &Item, opening: Opening) -> Result<Prepared>;
impl Prepared { pub fn open(self, events: Object<dyn PlayEvents>) -> Result<Object<dyn PlaySession>>; }
pub fn open(store: &mut dyn Store, providers: &Providers, item: &Item, opening: Opening,
            events: Object<dyn PlayEvents>) -> Result<Object<dyn PlaySession>>;
pub fn bytes(store: &dyn Store, providers: &Providers, item: &Item) -> Result<Object<dyn ByteStream>>;
pub fn unit(providers: &Providers, item: &Item, stream: Object<dyn ByteStream>, ask: UnitAsk) -> Result<Unit>;
pub fn export(store: &mut dyn Store, providers: &Providers, item: &Item, person: &str, rights: &[String],
              source: &str, key: &str) -> Result<Entry>;
```

- The gate (`offers` and `open` alike): `accepts` covers the item (empty lists match anything; formats by
  `formats::matches`; a part is judged as its own record, the whole's format), the person holds the target's `right`,
  and the profile `allows` it: not hidden, every need in `needs` (the default leaves out `net.raw` and
  `sends_content`), a privileged target named in `privileged`. A target's `fit` sees the item as an enricher's job
  does: `records::item_record` in the default library's order (its type's facts and its merged record).
- `offers` gives one offer per fitting destination. An empty destination list is one implicit destination with id
  `""`. An offer carries the destination's ask, which the caller can use to select the input and explain the result.
- `fit` checks the gate and returns the destination's ask or refusal. `prepare_open` checks the gate and audits a
  non-render opening before returning it. Call `Prepared::open` after releasing any catalog lock. `play::open` runs
  both steps. An unknown target is `NotFound`, a gate or fit refusal is `Invalid`, and a provider error is `Provider`.
  The request carries the selected input's format and a part's selector, when applicable.
- `bytes`: a whole's bytes from its source; a part's through its whole's type's `select` (`Invalid` when the type
  cuts no slices; `NotFound` when the whole, source or type is gone).
- `unit`: one unit or member of the item through `bytes` and its type's `unit`: `NotFound` when the type is gone or
  answers `not_found`; `Invalid` for its `unsupported`, `bad_value` or `refused` (the reason kept); `Provider` else.
- `export`: `Invalid` without the `export` right; writes `bytes` into a new `create` of `key` in `source`, audited
  (target `EXPORT_TO_SOURCE`, destination `<source>:<key>`); a failed copy aborts the sink.

## Playback

The playback planner gives the original and a type's existing unit choices. It compares
the client's requested formats and returns each choice with its serving method. Output
providers choose stream tracks and describe what they can make.


## Playlists and personal state (`playlists`, `state`)

`Playlist { id, owner: Option<String>, name, entries: Vec<PlaylistEntry { item, start_ms: Option<u64>, end_ms:
Option<u64> }> }`: entries in play order. `UserState { person, item, position_ms: Option<u64>, unit: Option<u32>,
played: u32, last_played: Option<Timestamp>, favourite: bool, rating: Option<u8>, hidden: bool }`; `hidden` takes
the item and all below it out of that person's view. `Place::{At { position_ms, unit }, Finished}` is what
`set_place` keeps: `Finished` counts `played` up by one and clears the place, either sets `last_played` to `at`.
`set_hidden` and `set_place` change their own fields only, and writers at once lose nothing of each other's
(`put_user_state` replaces the row).

`Play { id, person, item, began, heard, position_ms: Option<u64>, unit: Option<u32>, finished: bool,
target: Option<String> }` is one sitting of a person with an item, `target` the play target's id (none for their own
player). `set_place` writes it in the transaction that keeps the place: the sitting goes on when it was heard of no
more than `state::SITTING` (30 min) before and on the same target, else another begins. `put_user_state` and
`set_hidden` log nothing. An item removed takes its rows with it. `playlists::entries(store, id, within) -> Result<Vec<PlaylistEntry>>` answers a
playlist's entries whose items `within` answers.

## Visibility (`visibility`)

```rust
pub fn asked(word: &str, until: Option<Timestamp>, by: &str, at: Timestamp) -> Result<Visibility>;
pub fn set(store: &mut dyn Store, items: &[String], visibility: &Visibility) -> Result<()>; // all or none
pub struct Swept { pub forgotten: Vec<String>, pub hidden: Vec<String> }
pub fn sweep(store: &mut dyn Store, now: Timestamp) -> Result<Swept>;
pub fn now() -> Result<Timestamp>;
```

- `asked` refuses a word outside `names::visibility::ALL` and an `until` with any word but `temporary`
  (`Error::Invalid`); `set` with an unknown item is `Error::NotFound` and sets none.
- `sweep` takes each `temporary` item whose `until` has passed: one with no file of its own (no `source`, or a part)
  that holds no other item is removed; any other is `hidden`, by the same person, from now. No file is ever touched.
  A server runs it while it holds the leader lease.

## Collections and views (`collections`, `views`)

`Collection { id, name, query: Option<Query>, ordered }`, `Collection::smart(id, name, query)`,
`Collection::manual(id, name, ordered)`. `views::{LIST, CARD, MAP, TIMELINE, GRAPH}`, `views::applicable(places,
times, relations) -> Vec<String>`: list and card always.

## Helpers (`facets`, `places`, `times`)

`facets::indexed(&Value) -> Result<(String, Option<f64>)>`, `facets::filed_as(type_id, &FacetDef, Option<&FacetDef>)
-> (String, Option<Notice>)`, `facets::under_pattern(&str) -> String`, escaping `%`, `_` and itself with `facets::UNDER_ESCAPE` (`!`). `places::Bounds { west, south, east, north }`
with `Bounds::of(&Geometry)` and `Bounds::parse(&str)`; `places::cell(zoom) -> (f64, f64)`;
`places::center(&Geometry) -> Option<Point>`; `places::Line { from, to, from_point, to_point, bytes: u64, items: u64 }`
and `places::lines(&[PlaceValue], &[(String, Relation)]) -> Vec<Line>`: the first place naming an entity places it;
a `talked_to` relation whose two ends are placed adds its `weight` (bytes) to the pair `from`, `to`; one line per
pair, most bytes first, ties by `from` then `to`; `items` counts the items that carried it. `times::unit::{YEAR,
MONTH, DAY}`, `times::span(&str) -> Result<(i64, i64)>` (`[from, to)` Unix seconds), `times::histogram(&[(String,
i64, i64)], unit, max_buckets) -> Result<Vec<Bucket>>`.

## Reverse geocoding (`geocode`)

```rust
pub fn name_places(geocoder: &dyn Geocoder, places: &mut [PlaceValue]) -> Result<usize>;   // how many it named
pub fn name_layer(providers: &Providers, layer: &mut Enrichment);
```

- `name_places` asks once for every place without a name, by the middle of its box (`places::center`); an empty
  `PlaceName` answered leaves the place unnamed, a place with a name keeps it. `Error::Provider` when the geocoder
  fails or answers a different number of names.
- `name_layer` uses `Providers::geocoder` only when its `sends_coordinates` is false: one that sends coordinates away
  is asked only when a person asks. A failure becomes a warning notice on the layer, which is written all the same.

## The wire encoding (`wire`)

```rust
pub fn encode<T: Walk + ?Sized>(model: &T) -> Result<Vec<u8>>;   // Guatiao's wire encoding, no tree built
pub fn decode<T: FromWalk>(bytes: &[u8]) -> Result<T>;           // Error::Value for bytes T does not read
```

What the store keeps a model kept whole as, and a record's nested field (each through `to_value` first, the same
bytes), and what the server answers a client asking for `application/vnd.guatiao.wire`. `#[derive(ToValue)]`
implements `Walk`, `#[derive(FromValue)]` `FromWalk`; `Value` is both.

## Errors

`Error::{Database(coqui_db::Error), Value(String), Invalid(String), NotFound(String), Provider(String)}`, `Display`
and `core::error::Error`; `Result<T>` is `Result<T, Error>`.

## Gotchas

- A `Store` is `Send`, not `Sync`: one connection, one caller at a time. Its calls block; async code calls them
  through `spawn_blocking`.
- The tests run every suite on a database in memory, or on the server `AREYTO_TEST_POSTGRES_URL` names (a
  schema of each test's own); `tests/backends.rs` holds what differs and skips its server cases without it.
- `NE` matches items with no value for the facet as well.
- Times and buckets are UTC; a time zone in a `TimeValue` is kept but not applied.
- An item's id is built from its library, source and key: moving an entry to another key makes another item.
- An item whose file is gone stays: only `forget`, for its library, its source or what is `Missing`, removes it.
  Derived parts are not done yet.
