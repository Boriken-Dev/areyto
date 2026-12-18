# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- The repository: README, changelog, ignore rules and line-ending rules.
- `tools/sdk.lock`, the only source for the toolchain (Rust 1.100.0 with clippy and rustfmt) and the docs tooling
  (Python 3.14.7, MkDocs 1.6.1, Material 9.7.7, pymdown-extensions 12.3); `tools/build.py` installs them under a prefix
  of your choosing (`python3 tools/build.py sdk install --prefix DIR`) and `sdk check` holds `Cargo.toml` and the
  workflows to it.
- The documentation site (`mkdocs.yml`, `docs/`), built strictly, at <https://boriken-dev.github.io/areyto/>.
- Workflows: `test.yml` (on demand; Linux x86_64 and arm64, macOS, Windows) and `docs.yml` (the only one that deploys
  the site).

### Changed

- The README describes areyto as a catalog of content of any kind rather than a media library; captures, books and
  comics are among its first content types.
