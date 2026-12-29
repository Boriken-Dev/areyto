# areyto

![areyto](brand/banner.svg)

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

areyto is **a catalog of content of any kind, with a server and an app around it, whose core knows no content
type**. Photos, books, comics, films and packet captures are extensions: each says what its items are and how they
are shaped, and the core indexes, classifies, presents, converts and plays whatever they describe. Documentation:
<https://boriken-dev.github.io/areyto/>.

**Status: being built.** The extension contract, the core, the first extensions and the `areyto` server exist; there
is no app or release yet.

## Features

Planned:

- **Any content type as an extension**, each a provider of [Guatiao](https://github.com/Boriken-Dev/guatiao) kinds,
  written in Rust or any language Guatiao loads. The first are photos, books and comics, video, games, and packet captures.
- **One shape for presenting anything**: live, recorded or static; a single item, a sequence of pages, a stream on a
  clock, or a container of parts. The app's player and views follow the shape, not the type.
- **Classification each type chooses**: genre for films, protocol for captures, writer and story arc for comics,
  stored, filtered and counted by the core without knowing what they mean; labels and other facets added by enricher
  extensions as jobs.
- **Map, timeline and graph** of anything with a place, a time or relations.
- **Metadata from anywhere, paired to its item**: embedded, sidecar files such as `.nfo` and `ComicInfo.xml`,
  extended attributes, online sources, with the source of every value kept.
- **Play targets**: drawn in the app, cast to a receiver, a capture replayed onto a network interface or streamed to
  Wireshark, exported to a source.
- **Conversion as chains of converters**, for any format, not only video.
- **Sources of any kind**, from a local disk to an object store or another server, proxied for clients.
- **A mesh of nodes**, showing each other's catalogs and backing up into a hub.

## Installation

Nothing to install yet: build from source (see Development).

## Quick start

```sh
cargo build --workspace                       # the server, and each extension's library beside it
target/debug/areyto key admin --group admin   # prints a bearer key, once
target/debug/areyto serve                     # prints `listening on http://127.0.0.1:8650`
curl -H "Authorization: Bearer <key>" http://127.0.0.1:8650/api/v1/plugins
```

`examples/config/areyto.cfg` shows the launch configuration; the server's README lists its routes.

## API overview

Planned layout:

| Path | Purpose |
| --- | --- |
| `crates/areyto-api/` | the kinds an extension implements and the values that cross them |
| `crates/areyto-core/` | the index, facets and query, scanning, pairing, jobs, conversion chains, the play broker |
| `crates/areyto-server/` | the `areyto` server: loads extensions, serves the API, streams and proxies |
| `providers/<group>/<name>/` | one extension each, as an ordinary library, its loadable `plugin/`, and a program it ships (`helper/`, `extcap/`) |
| `clients/app/` | the Flutter app |

For films or sound in HLS pieces, load the content provider library, a conversion engine and
the `cibucan-hls-plugin` library on the node. Set the device and available sizes through the
output provider's settings, as shown in the example configuration.

## Development

The toolchain and the docs tooling are pinned in `tools/sdk.lock`; `tools/build.py` installs them without touching
the system:

```sh
python3 tools/build.py sdk install --prefix ~/.areyto-sdk --groups core,docs
. ~/.areyto-sdk/env.sh
python3 tools/build.py sdk check
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
NO_MKDOCS_2_WARNING=1 mkdocs build --strict
```

The server's tests convert with a stand-in engine, so they need nothing else. The same rules with FFmpeg's engine are a
package outside the workspace, `testing/ffmpeg`, which needs FFmpeg's development files and says how to give them:

```sh
cargo test --manifest-path testing/ffmpeg/Cargo.toml
```

The app (`clients/app`) builds with the Flutter the lock's `app` group names, from that folder:

```sh
export FLUTTER_WINDOWING=true
flutter pub get
flutter analyze --fatal-infos
flutter test
dart format --output=none --set-exit-if-changed .
```

### Releasing

This project follows [Semantic Versioning](https://semver.org/) and keeps a
[`CHANGELOG.md`](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md). There is no release workflow yet.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE). Contributions:
[`CONTRIBUTING.md`](https://github.com/Boriken-Dev/areyto/blob/main/CONTRIBUTING.md).
