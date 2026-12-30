# `areyto-target-replay` — API header

Header-file-style reference: every public item with its signature, contract and gotchas, so the crate can be used
without reading its source. It ships inside the package and is self-contained. Development documentation lives with
the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api` and `areyto-kit` (features `capture`, `fetch`). No
`unsafe`. `plugin/` beside it is the `cdylib` areyto loads (`providers!(areyto_target_replay::Replay)`); `helper/` is the
program `areyto-replay`, which alone sends frames.

## The target (`Replay`)

```rust
#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_target_replay`, kind PlayTarget
pub struct Replay { /* private */ }
impl TryFrom<ReplayConfig> for Replay;   // its settings; BAD_VALUE for a blank interface name
impl Default for Replay;            // helper from AREYTO_REPLAY_HELPER or beside current_exe; isolated from AREYTO_REPLAY_ISOLATED
impl Replay {
    pub fn new(helper: impl Into<PathBuf>, isolated: Vec<String>) -> Replay;
    pub fn with_interfaces(self, file: impl Into<PathBuf>) -> Replay;   // default /proc/net/dev
}
pub const ID: &str = "replay";
pub const HELPER: &str = "areyto-replay";
pub const HELPER_ENV: &str = "AREYTO_REPLAY_HELPER";
pub const ISOLATED_ENV: &str = "AREYTO_REPLAY_ISOLATED";   // comma-separated interface names
pub mod profile { pub const ISOLATED: &str = "isolated"; pub const ANY: &str = "any"; }
pub struct ReplayConfig { pub isolated: Option<Vec<String>> }   // absent, ISOLATED_ENV's; the helper is no setting

#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Options { pub timing: Option<String>, pub profile: Option<String> }
```

- `describe`: mode `replay`, runs in `helper`, accepts the formats pcap and pcapng, needs `net.raw` and
  `process.spawn`, right `play.replay`, `privileged`, options `Options`, platform `linux`.
- `destinations`: one per interface in the interface list (`/proc/net/dev` layout: a `name:` line each; the
  header lines have no colon), sorted, kind `interface`, `detail.isolated` true for those the operator named. A list that cannot
  be read is `unsupported`, so the core offers nothing.
- `fit`: direct for pcap and pcapng at an interface that exists; another format needs pcap; an unknown interface does
  not fit, with the reason.
- `open`: reads `Options` (`bad_value` when they do not read), parses the timing (default `original`); an unknown
  interface is `not_found`; under the profile `isolated` (the default) an interface not marked isolated is
  `refused`; another profile than `isolated` or `any` is `bad_value`. Then starts the helper
  (`--interface NAME --timing T`; `internal` when it cannot start), reads the input URL and writes each frame to the
  helper on a thread. The session goes `starting` → `playing` → `ended`, or `failed` with the reason (the input,
  the capture, or the helper's own message); events: `progress(sent, sent)` then `ended` or `failed`.
- `ReplaySession::command`: `cancel` kills the helper and ends the session; anything else is `unsupported`.

## Timing (`Timing`, `Pacer`)

```rust
pub enum Timing { Original, Multiplier(f64), Pps(f64), Top }   // Copy, PartialEq, Display as parse reads it
impl Timing { pub fn parse(text: &str) -> Result<Timing, ProviderError>; }   // original | top | multiplier=N | pps=N
pub struct Pacer;   // Clone
impl Pacer {
    pub fn new(timing: Timing) -> Pacer;
    pub fn due(&mut self, at: u64, now: Instant) -> Option<Instant>;   // at: ns; None: too far off to wait for
}
```

- `multiplier` is 0.001 to 1000, `pps` 0.001 to 10 000 000; outside, or not a number, is `bad_value`.
- The first frame is due at the `now` it was asked with; a frame recorded before the first is due with it; `Pps`
  ignores the recorded times; `Top` is always due `now`.

## The pipe (`wire`)

```rust
pub const MAX_FRAME: usize = areyto_kit::capture::BUFFER;   // 256 KiB
pub fn nanos(seconds: i64, nanos: u32) -> u64;              // before the epoch: 0
pub fn write(out: &mut impl Write, at: u64, data: &[u8]) -> io::Result<()>;
pub fn read(input: &mut impl Read, data: &mut Vec<u8>) -> io::Result<Option<u64>>;
```

- A frame is its time (`u64` ns since the Unix epoch, little-endian), its length (`u32`, little-endian), its bytes.
- `write`: a frame past `MAX_FRAME` is `InvalidInput`. `read`: `None` at a clean end; an end inside a frame is
  `UnexpectedEof`; a stated length past `MAX_FRAME` is `InvalidData` before anything is allocated.

## Gotchas

- Interfaces come from `/proc/net/dev`, which follows the reader's network namespace; `/sys/class/net` shows the
  namespace `/sys` was mounted in.
- The helper is the only process that needs `CAP_NET_RAW`; the target refuses before starting it, so a refused replay
  never reaches it.
- Loops, rewrites (MAC, IP, port) and a UDP-endpoint destination are not here yet.

The target’s `Fit::ask` lists the supported capture formats at a present interface. The node supplies the selected input and its format.
