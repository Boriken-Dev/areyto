# areyto

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.89%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/README.md)

areyto is a **generic media library server and app whose core knows no media type**. Video, music, pictures,
books and anything else are extensions: each one says how to recognise its files, read and write their
metadata, show them and cast them, and the core indexes, pairs, collects and presents what the extensions
describe. Libraries can live on this machine or behind remote sources that the server reaches and proxies
for its clients.

**Status: planned.** There is no code yet; this repository holds the starting layout.

## Features

Planned:

- **Media types as extensions**: video, music, pictures and books first, each a provider of
  [Guatiao](https://github.com/Boriken-Dev/guatiao) kinds, written in Rust or any language Guatiao loads.
- **Metadata from anywhere, paired to the media**: embedded tags, sidecar files such as `.nfo`, extended
  attributes and online sources, read and written through one contract, merged with the source of every field kept.
- **A library to browse**: list and card views, collections and playlists, an icon for every object.
- **A player or viewer per media type**, chosen by what the device can open.
- **Casting** to Chromecast, AirPlay and other receivers, each an extension.
- **Remote sources**: another server's library, or any service, listed as a source; the server proxies the
  bytes, so a client talks to one server only.

## Installation

Nothing to install yet.

## Quick start

None yet.

## API overview

Planned layout:

| Path | Purpose |
| --- | --- |
| `crates/areyto-api/` | the kinds an extension implements and the values that cross them |
| `crates/areyto-core/` | the library index, pairing, collections, playlists and icon resolution |
| `crates/areyto-server/` | the `areyto` server: loads extensions, serves the API and proxies media |
| `providers/<kind>/<name>/` | one extension each, as an ordinary library, and its loadable `plugin/` |
| `clients/app/` | the Flutter app |

## Development

Nothing to build yet.

### Releasing

This project follows [Semantic Versioning](https://semver.org/) and keeps a
[`CHANGELOG.md`](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md). There is no release workflow yet.
