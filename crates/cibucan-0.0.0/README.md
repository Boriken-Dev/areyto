# cibucan

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.89%2B-blue.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/cibucan/blob/main/LICENSE)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/cibucan/test.yml)](https://github.com/Boriken-Dev/cibucan/actions/workflows/test.yml)

Flows, not media. A [Guatiao](https://github.com/Boriken-Dev/guatiao) kind any engine implements as **steps** that
take flows of one form and give flows of another; a pure **planner** of the cheapest chain of steps from what there is
to what is wanted; and a **runner** that moves fixed-size **units** between them on threads, by reference, from
pools made once. The core never asks what a form means: any format a provider can name converts at the same speed.

## Features

- **Receivers** discover devices that fetch an address themselves and report playback state. The host chooses
  what to send, grants access to it, and owns the queue. The `testing` feature provides a clock-driven receiver.

- **Forms, descriptions and limits are open names.** A form (`acme.scan`, or `bytes` for a file's own bytes) is what a
  flow's units are; a description is a Guatiao map said once when a flow opens and again when it changes; a limit
  compares one described property with a value (`at_most`, `at_least`, `exactly`, `one_of`). The core compares names
  and applies limits, nothing else.
- **Units are fixed-size records**: up to four parts (a pointer or a handle, length, capacity, stride each), a place
  on the flow's axis, flags, and the owner they are given back to. Move-only, given back exactly once from any thread.
  Memory, a range of a file, or a device's surface whose readiness is asked without sleeping.
- **Batches cross a slot as one call**: a run is offered and pulled whole arrays of units; a caller may lend the
  memory it wants filled.
- **Pools**: a running flow allocates nothing.
- **The planner**: cheapest first, several inputs and outputs, edges that obey a wanted limit asked to hold it,
  neighbours of one step joined into one stage, leaving a device counted, programs only when the host allows them,
  and reasons when there is no way. Bounded.
- **The runner**: a thread per run, feed and drain; bounded queues for back-pressure, or drop-oldest for a live
  flow; waits on a condition a run's signal wakes, never a timer; every unit given back however it ends.
- `testing` (feature): a pass-through step, a queue to build test runs on, a mock device whose surfaces are ready
  late, feeds and drains that count, and the contract suite every step passes.

## Usage

```rust
use cibucan::model::{Described, Edge, Edges, Input, Limit, Output};
use cibucan::plan::{Request, Want, plan};

let step = Edges {
    step: "acme".into(),
    edges: vec![Edge {
        name: "scan".into(),
        takes: vec![Input::of("bytes")],
        gives: vec![Output::of("acme.scan").setting("pages", 3u64)],
        ..Edge::default()
    }],
    why: None,
};
let found = plan(&Request {
    have: vec![Described::new("bytes")],
    want: vec![Want::of("acme.scan").holding(Limit::at_least("pages", 1))],
    steps: vec![step],
    ..Request::default()
})
.expect("a way");
assert_eq!(found.stages[0].edges, ["scan"]);
```

A step implements [`Step`]: `edges()` says what it can do here now, `open(open, signal)` starts a run. A step in Rust
implements [`Flow`] over typed batches and hands it out with [`into_run`]; a caller drives a run through
[`RunHandle`], or a whole plan through [`Chain::of_plan`].

## License

MPL-2.0.
