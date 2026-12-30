# cibucan — API header

The core: flows, not media. A Guatiao kind any engine implements as steps over open forms, fixed-size units passed by
reference from pools, a pure planner of the cheapest chain, and one runner on threads among the ways to drive a run.
It names no medium, no way of encoding one, no file type and no engine (`tests/flows.rs` holds a list of such words).
`unsafe` is in `src/raw.rs` alone. Feature `testing`: a pass-through step, a test queue, a mock device, counting
feeds and drains, the contract suite.

## Kinds

```rust
// kind "cibucan_converter"
pub trait Step: Send + Sync {
    fn edges(&self) -> Result<Edges, ProviderError>;                                  // what it can do here, now
    fn open(&self, open: Open, signal: Object<dyn Signal>) -> Result<Object<dyn Run>, ProviderError>;
    fn open_to(&self, open: Open, signal: Object<dyn Signal>, target: Object<dyn Target>)
        -> Result<Object<dyn Run>, ProviderError> { unsupported }                     // units shown on `target`
    fn notices(&self) -> Result<Vec<Notice>, ProviderError> { Ok(vec![]) }
    fn options(&self) -> Result<Value, ProviderError> { Ok(Value::null()) }           // its options' schema
}
// object kind "cibucan_run": every slot answers at once, none waits
pub trait Run: Send {
    fn poll(&mut self) -> Result<u32, ProviderError>;                                 // readiness bits
    fn offer(&mut self, input: u32, units: &mut [u8]) -> Result<u64, ProviderError>;  // takes from the front
    fn pull(&mut self, output: u32, units: &mut [u8]) -> Result<u64, ProviderError>;  // fills empty and lent slots
    fn end(&mut self, input: u32) -> Result<(), ProviderError>;
    fn outputs(&mut self) -> Result<u32, ProviderError>;                              // grows for a repeating output
    fn describe(&mut self, output: u32) -> Result<Map, ProviderError>;
    fn progress(&mut self) -> Result<Progress, ProviderError>;
    fn cancel(&mut self) -> Result<(), ProviderError>;
    fn described(&mut self, input: u32, description: &Map) -> Result<(), ProviderError> { unsupported }
    fn hold(&mut self, output: u32, limit: Limit) -> Result<(), ProviderError> { unsupported }
    fn ask(&mut self, output: u32, name: &str, value: &Value) -> Result<(), ProviderError> { unsupported }
    fn asking(&mut self) -> Result<Vec<Ask>, ProviderError> { Ok(vec![]) }
}
// object kind "cibucan_signal"
pub trait Signal: Send + Sync { fn wake(&self); }                                     // any thread, never waits
// object kind "cibucan_target": a surface of the application's, held by reference for a run
pub trait Target: Send + Sync { fn kind(&self) -> String; fn handle(&self) -> u64; }
pub mod readiness { OUTPUT = 1, ROOM = 2, ENDED = 4, CHANGED = 8, ASKS = 16 }
pub mod moved { ENDED = 1 << 32, CHANGED = 1 << 33, FULL = 1 << 34, ASKS = 1 << 35, count(answer) -> u32 }
pub const PREFIX: &str = "cibucan"; pub const BYTES: &str = "bytes"; pub const KINDS: &[Describe];
```

`offer` and `pull` answer the count of units moved in the low 32 bits and `moved` bits above. A unit slot is the bytes
of an array of `RawUnit`s; a slot whose owner is null is empty. Calling those two slots with bytes that are not real
units forges units (the kind's documented hazard): from Rust, `RunHandle` is the safe way in.

**The kind is the contract.** `Run` never waits, so a host drives a run however it likes: on its own thread through
`RunHandle`, from an event loop, or through `Chain`, which is one executor among others. An engine never relies on a
thread per stage, nor on which thread calls it next; it wakes its caller through the `Signal` it was given, never with
a timer. `testing::suite` checks every rule below on any step in one call.

- **A change of description** of an input comes through `described` before the first unit it holds for. A run that
  cannot go on answers unsupported; `Chain` then ends with `Ended::Changed { stage, input, description }`, and the
  host plans anew. A run's own output change is said by `CHANGED` and read with `describe`. Units made before a
  change stay valid until given back, also after the run ended.
- **Alone**: a flow's description says `property::ALONE = true` when each unit stands alone (`stands_alone(&Map)`);
  absent means it does not. Live, only such a flow loses its oldest unit to a full queue; any other makes its
  producer wait.
- **Requests to a run**: `hold` changes a limit while it runs, for an output's `Obeys` with `changes`; `ask` is a
  request by an open name (media's are in `cibucan-media`). Unknown or unchangeable: unsupported. The core names
  one: `request::GIVE_HELD`, give every unit held now as if the input ended, without ending; the run takes input
  again once it gave them, and may need a unit flagged `BEGINS` first: it skips to one and flags the next `GAP`.
- **A lent slot** (`LENT`) in `pull` has the caller's memory: a run whose unit has as many parts, each within its
  `capacity` at its `stride`, may write there and clear the flag; any other gives it back and puts its own unit in the
  slot. `Batch::put` and `put_at` do that, and `is_filled` is false for one, so a run that never writes into lent
  memory need not know of it.
- **Requests from a run**: it says `ASKS` (readiness and `moved`) and wakes its signal; `asking` gives each `Ask
  { input, name, value }` once. What drives it hands the request to what feeds that input; one that answers
  unsupported hands it on; at the head the feed gets it.
- **Showing**: a unit whose surface kind shows rather than reads is given back with `Unit::present`, which renders it
  on the `Target` its run was opened with (`open_to`); its owner's `present` gives it back, `release` is never called.
- **A device of the application's**: a `Target` may also name the device a run makes its surfaces on. A step that takes
  none, or none of that kind, answers unsupported.

## Outlets (`outlet`)

An item handed out in pieces that are each asked for by name. An outlet translates names; the host lists, makes and sends
the pieces.

```rust
#[guatiao::kind(name = "cibucan_outlet")]
pub trait Outlet: Send + Sync {
    fn describe(&self) -> Result<OutletInfo, ProviderError>;
    fn answer(&self, listing: Object<dyn Listing>, asked: Asked) -> Result<Answer, ProviderError>;
}

#[guatiao::kind(object, name = "cibucan_listing")]      // the host's, lent for one answer
pub trait Listing: Send {
    fn item(&mut self) -> Result<Item, ProviderError>;
    fn pieces(&mut self, rendition: &str) -> Result<Pieces, ProviderError>;
}

pub enum Answer {                                       // as a map: tag `answer`
    Text { format, body, keep_ms },                     // a list the outlet wrote; keep_ms 0: ask each time
    Start { rendition },                                // what every piece of the rendition needs first
    Piece { rendition, piece, part: Option<u32> },      // the host sends it, making it first if it must
    Later { rendition, piece, part: Option<u32> },      // ask the same again once that is made or can no longer be
    Missing,
}
```

- An outlet keeps nothing between two calls: any copy of it, on any machine, answers the same for the same listing.
- Busy, refused and failed are the host's to say. An item the outlet cannot hand out is unsupported.
- `OutletInfo { id, title, format, also, entry, takes, live, whole, options }`; `Asked { name, query, options }`.
- `Item { renditions, live, length_ms, query, now_unix_ms, clock }`; `Rendition { id, format, facts: Map, tracks:
  Vec<Track>, beside, query }`; `Track { kind, facts: Map }`. The names of facts and kinds of tracks belong to whoever
  defines the format; a host passes them on unread. A host should always list a rendition's `tracks`: with none, an
  outlet goes by the format's type alone and takes it for one kind, with no error.
- `Pieces { pieces, making: Option<Making>, ended, even_ms, part_ms, zero_unix_ms, jumps: Option<u64>,
  longest_ms, aim_ms, ahead_ms: Option<Vec<u64>> }` (`jumps`: how many pieces that began the clock again are listed
  no more; `longest_ms`: the longest a piece has been or will be; `aim_ms`: how long the host means one to be;
  `ahead_ms`: how long each piece after the one being made will be, the next first, only beside a
  `Making::length_ms`); `Piece { number, start_ms, length_ms, jumped, parts }`; `Making { number, start_ms, parts,
  full, length_ms }` (`length_ms`: how long it will be, where the host knows); `Part { length_ms, begins }`.
- An item that is whole lists every piece, made or not. Renditions need not be cut at the same places.
- A client can read a piece with nothing before it but the rendition's start, unless its first part says it does not
  begin. It still begins where a client that starts there cannot read a few units shown before its first whole one,
  and drops them.

## Receivers (`receivers`)

- `Receivers::{describe -> ReceiversInfo, found -> Found, watch(Object<dyn FoundEvents>) -> Object<dyn FoundWatch>,
  add(&str) -> Receiver, open(id, Object<dyn RemoteEvents>) -> Object<dyn Remote>}`. The first `found` starts discovery
  and returns immediately. A watch receives whole snapshots until it is released or dropped. The host remembers any
  addresses it wants to add again and controls who can add them.
- `Shape`, `Phase`, `Action`, `FindCause` and `FailureCause` are open: each ends in `Other(String)`, which keeps a
  word this side does not declare and writes it back. A provider with no word for one writes `other`.
- `Remote::{load(Media), next(Media), command(Command), state -> RemoteState, leave(stop)}`. Opening observes the
  device. Loading replaces its item. Queuing is optional. Leaving with `stop = false` or dropping leaves it playing.
  `RemoteEvents::{changed, away, back, gone}` reports state, retrying, resumption, and the end of observation.
- `Receiver::takes` lists media types, piece types and encodings by track kind. Limits are as the format or converter
  names them. `not_sure` marks an estimate. `busy_with` is device data whose audience the host chooses.
- `Media::range` is on `model::axis::TIME`, from the item's own beginning, with an exclusive end. On an item still
  being made, the clock is that of the list handed to the device. There is at most one start: `range.start` above 0,
  `start_unix_ms` or `start_behind_ms` (the last two only of a live item); beside one of those, `range` gives the end.
  `Media::validate` says so.
- `Media::paused` asks to load and stand paused at the start. A device may play all the same: `phase` says which it
  did, and is `paused` only once the device says so. A provider never mutes a device to stand for it.
- `Media::id` is the host's own name for the item. `Playing::id` says it again while it is that item, through
  another controller's pause or seek; it is none once somebody else's item plays, or where not known. It may be what
  a device says, so a host checks it against what it loaded before trusting it with anything.
- `RemoteState::live_moves` says whether the beginning of `live_range` moves on with its end; a recording still
  being made keeps its beginning. None where not known.
  `RemoteState` reports positions when known. `at_unix_ms` dates `at_ms`. For live hand-over, use `shown_unix_ms`
  where known, then `behind_ms`. `speed` and volume are in thousandths. `can` lists available commands.
- Fetch addresses can hold credentials. The request models hide them from `Debug`. `RemoteState::media` carries no
  addresses. Only a failure whose `why` is `Format` asks the host to try another format.
- With `testing`, `testing::receivers::MockReceivers::new(Receiver, now_unix_ms)` makes one device. `advance(ms)`
  moves its clock (and a `live(range, moves)` window), `refuse(format)` rejects future loads, `by_others(state)` simulates another controller,
  `busy_with(what)` says the device is in use, and `away`, `back` and `vanish` drive availability. `testing::receivers::suite(provider, id, media, wait)` checks
  open, load, leave without stopping, leave with stop, a paused load then play, and the item's id until a second
  session loads another, through the object kinds.

## Models (setup only, never per unit)

- `Described { form, description: Map }`, `new(form)`, `with(property, value)`, `property(name)`.
- `Range { axis, start: u64, end: Option<u64> }` (which part of an item, `end` excluded), `axis::{TIME, UNITS, BYTES}`.
- `Limit { property, compare, value }`: `at_most`, `at_least`, `exactly`, `one_of`; `holds(&Map)` (a property the
  description lacks does not hold), `holds_for(&Value)`, `apply(&mut Map)`. `compare::{AT_MOST, AT_LEAST, EXACTLY,
  ONE_OF, ALL}`. Numbers compare by value, text by bytes.
- `Edge { name, takes: Vec<Input>, gives: Vec<Output>, needs: Vec<Need>, cost: Cost, lossy, seek, streams, joins }`.
- `Input { forms, accepts: Vec<Limit>, on: Vec<String> }` (`of`, `accepting`, `takes`); `Output { form, sets: Map,
  keeps: Option<u32>, obeys: Vec<Obeys>, on: Option<String>, repeats, shares }` (`of`, `setting`, `keeping`,
  `obeying`, `obeying_changes`, `sharing`);
  `Obeys { property, compare: Vec<String>, changes }` (`changes`: it may be held anew while the run runs).
- `Ask { input, name, value }` (`new(input, name)`): a request of a run's, to what feeds `input`.
- `property::ALONE`: a flow's property, true when each of its units stands alone; `stands_alone(&Map)`.
- `request::GIVE_HELD = "give_held"`: a request any run may know.
- `Need { kind, name, amount, met = true }`, `need::{PROGRAM, LIBRARY, DEVICE, MEMORY, DISK}`;
  `Cost { per_unit, setup, latency_ms }`, `total()`; `seek::{NONE, BY_INPUT, BY_POSITION}`.
- `Edges { step, edges, why }`; `Open { edges: Vec<String>, inputs: Vec<Described>, holds: Vec<Vec<Limit>>, from,
  options }`; `Progress { taken, given, position, end }`; `Notice { component, version, license, text }`.
- `model::bytes::{TYPE, LENGTH}`: the properties of the core's own form, `bytes`.

## Units (`unit`)

- `RawUnit` (`repr(C)`, 256 bytes = four 64-byte cache lines, valid for any bit pattern): `parts: [Part; 4]` (0),
  `start: i64` (160), `length: u64`, `order: i64` (176), `flags` (184), `part_count`, `buffer`, `surface` (192),
  `fence_kind`, `fence`, `detail: *const u8` (208), `detail_len`, `owner: *const OwnerTable` (224), `ctx`, `token`,
  `reserved2`. `Part { ptr, offset, len, capacity, stride }`. `OwnerTable { size, release, ready, share, present }`
  (40 bytes; `present` is read only from a table of 40 bytes or more).
- `order`: the position a unit is handled by when it travels in another order than it is placed; equal to `start`
  otherwise. `start` wins for where it sits, is cut and placed; `order` for the order units are handed on in.
- `detail`: bytes laid out as the flow's description names (a fixed `repr(C)` layout the form's owner declares), held
  by the unit's owner, null when none. The core never reads it.
- `Unit`: move-only, released on drop. `start`, `length`, `order`, `flags`, `set_place` (sets `order` to `start`),
  `set_order`, `set_flags` (keeps `WRITABLE` and `LENT`), `mark_filled`, `parts`, `buffer`, `bytes(at)`,
  `bytes_mut(at)` (writable memory only), `detail`, `detail_mut` (writable only), `set_len`, `set_stride`, `ready()`
  (1, 0, negative; never sleeps), `share(&mut self) -> Option<Unit>` (another read-only unit on the same buffers,
  each given back by itself; this one stops being writable), `copy()` (memory only; allocates), `present(self) ->
  Result<(), Unit>` (shown and given back; handed back when its owner shows nothing), `into_raw`; `unsafe owned_by`,
  `unsafe from_raw`.
- `Owner` (Rust owners: `release`, `ready`, `share`, `present`); `counted(unit, &Arc<AtomicI64>)` wraps a unit and
  counts it out until given back or shown, its owner's answers handed through (what a receiver that does not know a
  surface's kind may do); `Pool::{new, with_return, with_detail, take, out, count, size,
  share}` (a pool's units share: the buffer goes back with the last); `unit_of_vec(Vec<u8>)` (shares);
  `unit_of_handle(&Arc<O>, buffer, &[Part], surface, token)` (shares when `O` does).
- `Slots::{new, put, take, compact, filled, is_empty, is_full, capacity, as_bytes_mut}`; `Batch::{of, take, put,
  put_at, take_lent, is_filled, capacity}`, `unsafe Batch::from_bytes`.
- `flags::{BEGINS, GAP, LAST, WRITABLE, LENT, CHANGED}` (`CHANGED`: the first unit after its flow's description
  changed), `buffer::{MEMORY, FILE, SURFACE}`, `MAX_PARTS = 4`.

## Flows in Rust (`flow`)

`trait Flow` (`poll`, `offer(&mut Batch)`, `pull(&mut Batch)`, `end`, `outputs`, `describe`, `progress`, `cancel`,
and by default unsupported `described`, `hold`, `ask`, and an empty `asking`); `into_run(flow) -> Object<dyn Run>`;
`RunHandle::{new, poll, offer(&mut Slots), pull(&mut Slots), end, outputs, describe, progress, cancel, described,
hold, ask, asking}` answering `Moved { count, ended, changed, full, asks }`; `signal(fn)`, `no_signal()`.

## Planner (`plan`)

`plan(&Request) -> Result<Plan, NoWay>`. `Request { have, want: Vec<Want>, steps: Vec<Edges>, allow, leaving = 1.0,
most }`, `Want { form, limits, on }` (`of`, `holding`). `Plan { stages, outputs: Vec<Source>, cost }`, `Stage { step,
edges, joined, inputs: Vec<Source>, holds, gives }`, `Source { stage: Option<u32>, at }`, `NoWay { reasons }`,
`MOST = 4096`. Pure; an edge needing a program only when `allow` names `program`; an unmet need never. `Plan::tees:
Vec<Tee { source, takers, copies }>`: a flow taken by several; `copies` unless its edge's output `shares` (a flow
there is is planned as copied); a flow on a surface that does not share is never fed to several (no way).

## Runner (`run`)

`Chain::{new(Options), feed, described_feed(feed, Map), stage(run, inputs, waker), drain(source, drain, output),
drain_rest(stage, drain), of_plan(plan, have, steps, feeds, options), start}`; `Running::{cancel, wait -> Ended,
drops -> Drops, hold(stage, output, limit), ask(stage, output, name, value)}` (drop cancels; `hold` and `ask` wait for
the stage's answer); `Ended::{Finished, Cancelled, Failed { stage, error, again }, Changed { stage, input,
description }, ReaderGone}`; `Options { depth = 8, batch = 8, live }`; `Drops::{links -> Vec<Dropped { from, to:
Taker, count }>, total}`, `Taker::{Stage { stage, input }, Drain(output)}`.
A run or a feed that fails ends the chain at once, but for a clock that went back (`error::is_clock_went_back`):
then what that stage had made goes on, the feeds end as at the end of their input, every stage after it finishes,
and the chain ends `Failed` once the drains have it all. A stage that fails meanwhile ends its own outputs, the rest
goes on, and the first failure stays the answer; a cancel or a reader gone ends it at once.
A stage that ends before its input does lets go of what feeds it: stages and feeds whose every taker is over end too.
A description travels in its queue in its place between units, never dropped; two in a row become the last. One
source given to several (stages or drains) is a tee: each taker has its own queue of `depth`, its own unit (shared, or
copied when the owner cannot share: memory only, else the chain fails) and every description.
`trait Feed { feed(&mut Slots, &Waker) -> Result<bool>; changed() -> Option<Map>; asked(name, &Value) }`, `trait
Drain { take(output, Unit) -> Result<(), Gone>; described(output, &Map); end }`; `Waker::{new, wake, generation, wait,
signal}`.

`testing` (feature): `suite(&dyn Step, &Open, &dyn Fn() -> Vec<Unit>)`, the rules every step keeps, for any engine;
`within(seconds, body)`, a test's body failing with words rather than hanging; `Folder::new(name)`, a folder of a
test's own in the temporary folder, removed when dropped, passed or not (declare it before what runs from it); `PassStep` (a change after n units,
alone, asking `MARK`; `TURN` changes while it runs), `HoldStep` (holds until its input ends or it is asked
`GIVE_HELD`), `Queue`, `PoolFeed`, `CountingDrain`, `MockDevice` (late, shared and shown surfaces).

## Errors

`error::{unsupported, not_found, bad_value, busy, gone, internal, is_unsupported, is_busy, may_help_again}`: a
`ProviderError` is a status and words. The words are for people; a host reads the status.

`error::{CLOCK_WENT_BACK, clock_went_back, is_clock_went_back}`: a conversion stopped because the input's clock went
back where the output keeps it. The status is `CLOCK_WENT_BACK` (`0x4342_0001`, 1128398849), cibucan's own number in
Guatiao's open status space, so a host in another language compares the status with it. `may_help_again` is `false`
for it: the same input again stops there again.

## Choices made for a second language

- A batch is bytes over an array of fixed records, not a list of values: a C or Dart caller fills an array it owns and
  makes one call; nothing is converted per unit.
- An answer's count and flags share one `u64`, so `offer` and `pull` need no out-structure across the boundary.
- A run never waits: a caller in any language waits on its own primitive, woken by the `Signal` it handed in.
- Owner tables carry `size`, so an older owner is read only as far as it declared (`share` is read only from a
  table of 32 bytes or more).
- `share` writes into a record the caller owns and answers a status, rather than answering a record: no returned
  struct by value crosses, which every second language calls the same way.
- `order` is a field of its own, not a flag saying `start` is the order, so a reader never branches on it.
- `hold` and `ask` are two slots, not one taking a union: each takes exactly its arguments, a `Limit` model or a name
  and a value, so a C caller builds no tagged record and a reader of the table sees what each means.
- Giving what is held is a request by name through `ask` (`GIVE_HELD`), not a slot of its own: it carries nothing a
  slot would type, and a run that does not know it answers unsupported like any request, so older runs stay valid.
- A change of description is a slot of its own (`described`) rather than a unit with a flag and a map beside it: the
  units stay fixed records, and a caller of another language makes one call with one map.
- Showing is an entry of the owner table (`present`), not a slot of `Run`: whoever holds a unit, in any language and
  without knowing its kind, shows it with the table it already has. The application's surface is an object kind
  (`Target`) given to `open_to`, held by reference for the run, rather than a number in `Open`'s options that the
  run could outlive.

## Gotchas

- **The contract is settled**: `RawUnit`, `Part`, `OwnerTable` and the slots of `Step`, `Run`, `Signal` and `Target` keep
  their layout, order and meaning. A kind grows by a slot last, with a default body and `#[guatiao(since = N)]`; a model by
  an optional field; the owner's table by a field at its end, read only when `size` reaches it.
- `Batch::from_bytes` trusts that filled slots are units: the kind's contract between both sides. A Rust caller
  passing bytes it did not get from `Slots` to a run's raw slot breaks that contract.
- A `Unit` dropped is given back: to hand one to another language, `into_raw` it.
- A request from a run is said by a bit and read with `asking`, never by a call into the host: a run never calls out
  but through its `Signal`.
- Regenerate `include/cibucan.kinds.json` with `CIBUCAN_WRITE_KINDS=1 cargo test -p cibucan --features testing --test
  flows`; the kinds' hashes are pinned in the same test. So is each model whole, in `tests/models.json`, since a changed
  optional field reaches a built step unseen: `CIBUCAN_WRITE_MODELS=1` writes it anew for a change that is meant.
- `src/raw.rs` is checked under Miri: `cargo +nightly miri test -p cibucan --lib --features testing` (and
  `-p cibucan-text --lib`, which runs a chain through the kind's table on the runner's threads). A block of memory a
  unit points into is held as a raw pointer from `Box::into_raw`, never as a `Box`: moving a `Box` would invalidate
  the unit's pointer.
- `Unit::from_raw` must not use `bool::then_some`: its argument is built first, and an empty record built as a `Unit`
  would be released when dropped.
