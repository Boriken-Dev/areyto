# A made-up medium: weaving drafts

A medium nobody has, written as an areyto extension like any provider:

- its content type: drafts, their picks as units, the facets ends, picks, shafts and sett, and the sections of a
  draft's page;
- a converter that draws a draft's whole cloth, with an option;
- an output that gives a draft as its chart whole, a pick at a time, or two picks to a piece.

`plugin/` is the library areyto loads.

The server's tests load it and nothing else of it, to show how far a library alone takes a new medium
(`crates/areyto-server/tests/made_up_medium.rs`). What cannot be done yet is a test there marked ignored, with what
is missing as its reason:

```sh
cargo test -p areyto-testing-loom
cargo test -p areyto-server --test made_up_medium
cargo test -p areyto-server --test made_up_medium -- --ignored
```

It is not a provider of the node: nothing outside the tests ships it.
