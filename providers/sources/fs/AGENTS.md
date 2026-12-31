# `areyto-source-fs` — API header

Header-file-style reference for the `areyto-source-fs` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit`, and on Unix `xattr` 1.7. No `unsafe`.
`plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_source_fs::Fs)`.

## The source (`Fs`, `FsConfig`)

```rust
pub const SCHEME: &str = "file";
pub const PAGE: u32 = 500;
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct FsConfig { pub root: PathBuf, pub page: u32 /* default PAGE */ }
#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_source_fs`, kind Source, config FsConfig
pub struct Fs;
impl TryFrom<FsConfig> for Fs { type Error = ProviderError; }   // page 0 is taken as 1; a root refused names `root`
impl Fs {
    pub fn new(root: impl AsRef<Path>) -> Result<Fs, ProviderError>;   // root must be an existing folder
    pub fn root(&self) -> &Path;
}
pub fn check(key: &str) -> Result<(), ProviderError>;                  // bad_value for a key that could leave the root
pub fn path_of(root: &Path, key: &str) -> Result<PathBuf, ProviderError>;
```

- `describe`: scheme `file`; capabilities `seek`, `write`, `create`, `remove`, and on Unix `xattr`. Not `changes`
  (the core rescans), `locate` or `metadata`.
- `list(cursor)`: keys in the order of their components (byte order of names), a folder before its contents, at most
  `page` per page; `next` is the page's last key, absent on the last page. The cursor must pass `check`. Entries for
  folders have `dir` and no size. Names that are not UTF-8 are told in `skipped`; symbolic links, macOS's
  `._<name>` files (by their first bytes, not the name alone) and hidden `.<name>.<n>.part` files of
  writes in progress are skipped.
- `Entry`: `parent` is the folder's key (absent at the root), `modified` the modification time, `stamp`
  `<size>-<mtime ns>` for a file and `d-<mtime ns>` for a folder.
- `open(key, offset)`: the file from `offset`; its stream reads, knows its size and seeks. A folder is `bad_value`.
- `stat(key)`: the entry; a symbolic link is `not_found`.
- `xattr(key)`: every attribute whose name is UTF-8, name to bytes. `set_xattr(key, name, value)` sets one. Off Unix
  both are `unsupported`.
- `write(key, bytes)` and `create(key, size_hint)`: missing folders are made; bytes go to `.<name>.<pid>-<n>.part`
  beside the target, synced and renamed over it on `finish`, which answers the stored entry. `abort` removes the part
  file; so does dropping the sink unfinished. A second `finish`, or a `write` after either, is `gone`; `abort` after
  either does nothing.
- `remove(key)`: a file, or an empty folder.
- Errors keep their meaning through `areyto_kit::from_io`: a missing key is `not_found`, permission is `refused`.

## Gotchas

- `stamp` uses the modification time: a tool that rewrites a file and restores its time and size hides the change.
- A walk while files are added may list a new file in a later page or not at all; the next walk sees it.
