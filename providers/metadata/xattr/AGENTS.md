# `areyto-metadata-xattr` — API header

Header-file-style reference for the `areyto-metadata-xattr` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api` only. No `unsafe`. `plugin/` beside it is the `cdylib`
areyto loads: `areyto_api::guatiao::providers!(areyto_metadata_xattr::Xattr)`.

## The provider (`Xattr`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_metadata_xattr`, kind Metadata
pub struct Xattr;
pub const ID: &str = "xattr";
pub const PREFIX: &str = "user.areyto.";
pub const MAX_VALUE: usize = 64 * 1024;
```

- `describe`: id `xattr`, content types `*`, location `xattr`, facets `title`, `summary`, `labels`, `writes`. No
  table of its own: each attribute it reads is a facet value named by the attribute, and a creator a person.
- `find(item, at)`: reads `at.xattr(item.key)`; no attribute it knows → no candidate; otherwise one candidate keyed by
  the item's own key, titled by its `title`, confidence 100. An item without a key is `bad_value`.
- `read(item, key, at)`: the record. `user.areyto.<facet>` sets `fields[<facet>]` as text; `user.xdg.comment` and
  `user.dublincore.description` set `summary`, `user.dublincore.title` sets `title`, and `user.xdg.tags` and
  `user.dublincore.subject` set `labels` (split at `,`, `;` and new lines), each only when `user.areyto.*` did not;
  `user.dublincore.creator` adds a person with role `creator`. Values that are not UTF-8, empty after trimming, or
  longer than `MAX_VALUE` are skipped. A `key` other than the item's own is `bad_value`.
- `write(item, record, at)`: each field that is one text, integer, number or true-or-false value is set as
  `user.areyto.<facet>` with its text form; any other field is skipped with a warning notice naming it. Answers the
  item's key. People, times and places are not written.
- Errors from `at` pass through: `unsupported` for a source without attributes, `refused` when the library does not
  let it write.

## Gotchas

- Everything read is text: `user.areyto.year` reads back as `"2010"`, not a number; the core's facet definitions say
  what a value is.
- Copying a file with a tool that drops extended attributes drops this metadata with it.
