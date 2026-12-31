# `areyto-target-wireshark` — API header

Header-file-style reference: every public item with its signature, contract and gotchas, so the crate can be used
without reading its source. It ships inside the package and is self-contained. Development documentation lives with
the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api` and `areyto-kit` (features `capture`, `fetch`). No
`unsafe`. `plugin/` beside it is the `cdylib` areyto loads (`providers!(areyto_target_wireshark::Wireshark)`);
`extcap/` is the program `areyto-extcap`.

## The stream

```rust
pub enum Pace { None, Original }   // Copy, Eq, Default (Original)
impl Pace { pub fn parse(text: &str) -> Result<Pace, ProviderError>; }   // "none" | "original"; else bad_value
pub fn stream(input: impl Read + Send, pace: Pace, out: &mut impl Write, stopped: impl Fn() -> bool) -> io::Result<u64>;
```

- `Pace::None`: copies the bytes as they are, answering how many; any bytes, not only captures.
- `Pace::Original`: walks the capture and writes a pcapng (one interface per input interface, in the order first
  seen, nanosecond times), each frame when the capture recorded it after the first, flushed as written; answers the
  frames. A frame with no time goes at once. A capture that does not read is `InvalidData`.
- `stopped`, asked before each write, ends it with `Interrupted` once it answers true.

## The target (`Wireshark`)

```rust
#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_target_wireshark`, kind PlayTarget
pub struct Wireshark { /* private */ }
impl TryFrom<WiresharkConfig> for Wireshark;   // its settings
impl Default for Wireshark;         // the folder AREYTO_WIRESHARK_PIPES names
impl Wireshark { pub fn new(pipes: Option<PathBuf>) -> Wireshark; }
pub const ID: &str = "wireshark";
pub const PIPES_ENV: &str = "AREYTO_WIRESHARK_PIPES";
pub struct WiresharkConfig { pub pipes: Option<PathBuf> }   // absent, PIPES_ENV's

#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Options { #[map(default)] pub pace: Pace }   // a choice; default "original"
```

- `describe`: mode `stream`, runs in `server`, accepts pcap and pcapng, needs `fs.write`, right `play.stream`,
  not privileged, platform `linux`.
- `destinations`: each named pipe (a FIFO, not a link to one) in the folder, sorted, kind `tool`,
  `detail.command` = `wireshark -k -i <path>`. No folder, or one that cannot be read, is `unsupported`.
- `fit`: direct for pcap and pcapng at an existing pipe; otherwise not, with the reason.
- `open`: the destination must be a pipe in the folder (`not_found` otherwise); a thread waits for a reader to open
  the pipe (`starting`), then reads the input URL and streams it (`playing`), then `ended` with
  `progress(n, n)`, or `failed` with the reason.
- `StreamSession`: `cancel` (and dropping the session) stops the stream; a writer still waiting for a reader is let
  through by opening the pipe once for reading. Other commands are `unsupported`.

## Gotchas

- Named pipes exist only on Unix here: elsewhere no entry is a pipe, so the target offers nothing.

The target’s `Fit::ask` lists the supported capture formats at a configured destination. The node supplies the selected input and its format.
