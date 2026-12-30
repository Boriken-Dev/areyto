# The conversions, with FFmpeg

The server's own tests run its conversions with an engine that hands on what test films hold, so they run on any
machine. Here the same server converts real films with the FFmpeg engine, loaded as a plugin, and what it answers is
decoded again: every picture once, the sound in step at every join.

It is a project of its own, outside the workspace, because it needs FFmpeg's development files (the shared libraries,
headers and `pkg-config` files of 7 or 8) and libclang to build. Where they are not in the system's own places, name
them, and have the libraries where programs find them:

```sh
export FFMPEG_DIR=/opt/ffmpeg LD_LIBRARY_PATH=/opt/ffmpeg/lib
cargo test --manifest-path testing/ffmpeg/Cargo.toml
```

The subtitle tracks of films made the same way, inside them and beside them, are read a stretch at a time and held
against the times of the films' pictures, with the engine in a worker program this package builds.

How long the first segment takes, how much processor time a minute of film costs and what a stretch of subtitles reads
is printed by tests asked for by name, in a release build:

```sh
cargo test --release --manifest-path testing/ffmpeg/Cargo.toml -- --ignored --nocapture measure
```

A film of several sizes is played in a real browser, over a link slowed and let go again, by a test asked for by name
too. It starts Chrome without a window, in a profile of its own, with the hls.js the app comes with (fetch the app's
packages first, `flutter pub get` in `clients/app`):

```sh
export AREYTO_TEST_BROWSER=/usr/bin/google-chrome
cargo test --manifest-path testing/ffmpeg/Cargo.toml -- --ignored --nocapture browser
```
