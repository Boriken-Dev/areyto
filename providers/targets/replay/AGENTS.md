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
pub enum Profile { Isolated, Any }   // Copy, Default (Isolated); a choice, "isolated" | "any"
pub struct ReplayConfig { pub isolated: Option<Vec<String>> }   // absent, ISOLATED_ENV's; the helper is no setting

#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Options { pub timing: Timing /* as its text */, pub profile: Profile }   // both by default when absent
```

- `describe`: mode `replay`, runs in `helper`, accepts the formats pcap and pcapng, needs `net.raw` and
  `process.spawn`, right `play.replay`, `privileged`, options `Options`, platform `linux`.
- `destinations`: one per interface in the interface list (`/proc/net/dev` layout: a `name:` line each; the
  header lines have no colon), sorted, kind `interface`, `detail.isolated` true for those the operator named. A list that cannot
  be read is `unsupported`, so the core offers nothing.
- `fit`: direct for pcap and pcapng at an interface that exists; another format needs pcap; an unknown interface does
  not fit, with the reason.
- `open`: reads `Options` (`bad_value` when they do not read, an unknown timing or profile included); the timing is
  `areyto_kit::capture::pace::Timing`, `original` by default. An unknown interface is `not_found`; under the profile `isolated` (the default) an interface not marked isolated is
  `refused`. Then starts the helper
  (`--interface NAME --timing T`; `internal` when it cannot start), reads the input URL and writes each frame to the
  helper on a thread. The session goes `starting` → `playing` → `ended`, or `failed` with the reason (the input,
  the capture, or the helper's own message); events: `progress(sent, sent)` then `ended` or `failed`.
- `ReplaySession::command`: `cancel` kills the helper, also once it holds every frame, and ends the session with no
  further event; anything else is `unsupported`.

## The pipe (`wire`)

```rust
pub const MAX_FRAME: usize = areyto_kit::capture::BUFFER;   // 256 KiB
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
