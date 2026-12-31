# `areyto-target-export` — API header

Header-file-style reference: every public item with its signature, contract and gotchas, so the crate can be used
without reading its source. It ships inside the package and is self-contained. Development documentation lives with
the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api` and `areyto-kit` (feature `fetch`). No `unsafe`.
`plugin/` beside it is the `cdylib` areyto loads (`providers!(areyto_target_export::Export)`).

```rust
#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_target_export`, kind PlayTarget
pub struct Export { /* private */ }
impl Default for Export;            // the folder AREYTO_EXPORT_DIR names
pub struct ExportConfig { pub folder: Option<PathBuf> }   // its settings (`config =`)
impl TryFrom<ExportConfig> for Export;   // `folder`, else Default's
impl Export { pub fn new(folder: Option<PathBuf>) -> Export; }
pub const ID: &str = "export";
pub const FOLDER_ENV: &str = "AREYTO_EXPORT_DIR";
pub const FOLDER: &str = "folder";   // its one destination
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Options { pub name: Option<String> }
```

- `describe`: mode `export`, runs in `server`, accepts any item, needs `fs.write`, right `export`, not privileged.
- `destinations`: `[folder]`, kind `source`, `detail.folder` its path. No folder, or one that is not a folder, is
  `unsupported`.
- `fit`: direct for any item at `folder`; another destination does not fit.
- `open`: `name` is letters, digits, `.`, `-`, `_` and spaces, at most 200, not starting with `.` (`bad_value`
  otherwise); absent, the item's id with every other character `_`. A name already in the folder is `refused`.
  A thread reads the input URL into a new file (never over one): `ended` with `progress(bytes, bytes)`, or
  `failed` with the reason and no file left behind.
- `ExportSession::command`: `cancel` stops it and removes what was written; others are `unsupported`.

The target’s `Fit::ask` lists arbitrary bytes at the configured export destination. The node supplies the selected input and its format.
