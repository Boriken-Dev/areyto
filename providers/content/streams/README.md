# areyto-content-streams

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_content_streams/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Playback planning for areyto's video and audio providers. It compares selected tracks and
client limits with loaded engines, lists multiplexed MPEG transport stream renditions,
and makes their pieces as the node asks for them. Install the `cibucan-hls-plugin` library
alongside the conversion engine to get HLS playback.

Matroska and MP4 are begun in the middle by cibucan's slicer. Its `program` and `avi` modules read MPEG program
streams and AVI for their tracks, and begin them in the middle for the same making. Its `matroska` module gives the
intact parts of a Matroska file that is cut short or damaged as one the slicer and the demuxer read.

Its `cues` module reads a film's subtitle tracks, and the subtitle files beside it, 30 seconds at a time, as what
shows on the screen. Its `stills` module gives one picture of a film, or of a stretch of it: the first that is not
blank.
