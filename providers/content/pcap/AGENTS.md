# `areyto-content-pcap` — API header

Header-file-style reference for the `areyto-content-pcap` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit`, `pcap-parser` 0.17, `etherparse` 0.21 and
`pktbaffle` 0.2 (feature `vm`: capture filters compiled to classic BPF and run in memory, no libpcap). No `unsafe`.
`plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_content_pcap::Pcap)`.

## The content type (`Pcap`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_content_pcap`, kind ContentType
pub struct Pcap;
pub const ID: &str = "pcap";
pub mod kind  { CAPTURE = "capture", CAPTURE_SESSION = "capture_session", FLOW = "flow" }
pub mod facet { LINK_TYPE = "link_type", PACKETS = "packets", INTERFACES = "interfaces" }
pub const FILE_RECORD: &str = "file";
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct CaptureFile {
    pub format: String,                  // `pcapng`, or `pcap` for the legacy format
    pub link_type: Vec<String>,          // x-facet link_type, each distinct type
    pub packets: Option<u64>,            // x-facet packets
    pub interfaces: Option<u64>,         // x-facet interfaces
}
impl CaptureFile { pub fn declaration() -> Result<RecordDecl, ProviderError>; }   // table `file`, one row a capture, version 1
```

- `describe`: item kinds `capture` (parent `capture_session`), `capture_session` (a container) and `flow` (parent
  `capture`, for a capture's parts); `capture` declares the selectors `time`, `flow` and `filter`; `capture` and `flow` are `recorded` `stream` with the `wall` clock. Facets
  `link_type` (term, multi), `packets` and `interfaces` (numbers). Formats `application/vnd.tcpdump.pcap` and
  `application/x-pcapng` (`formats::PCAP`, `PCAPNG`). Name hints `*.pcap`, `*.pcapng`, `*.cap`, `*.ntar`.
  `records`: the `file` table (`CaptureFile::declaration`): `format` a column, each `x-facet` field that facet's
  value of the capture.
- `recognise`: confidence 95 for a head starting with a capture's magic, 0 otherwise (no head included). A name
  `<prefix>_<5 digits>_<14 digits>.<ext>` adds the group `capture_session` keyed `<folder>/<prefix>` and a position on
  the `part` axis with the file's number.
- `icon`: the item kind's symbol.
- `probe`: walks every block header. Answers the shape with one `packets` track per interface (its `format` the link
  type's name), `start_wall` the first packet and `duration_ms` to the last; one time, reason `captured`, from the
  first packet to the last, source `type:pcap`; and one `file` row in `own`: `format`, `link_type` (each distinct
  type), `packets`, `interfaces`. No facts and no facets of its own.
- `probe` errors: not a capture → `bad_value`; a block larger than `walk::BUFFER` or past the end of the file →
  `refused`; a malformed block → `bad_value`; a failed read → `internal`. The core reports each as a notice.
- `check_selector("capture", selector)`: `time` (`START_MS-END_MS` after the earliest frame), `flow` (a `FlowKey`'s
  text, either endpoint first) or `filter` (a capture filter, its words joined by one space) in its plain form. Any
  other kind, a value that does not read (the filter compiler's message names the word it stopped at), or an item
  kind other than `capture` is `bad_value`.
- `select("capture", input, selector)`: the frames the slice keeps, in file order, held in memory in the input's
  format: a legacy pcap as a little-endian nanosecond pcap with the input's link type (even with no frame kept); a
  pcapng as a pcapng with one interface per input interface with a kept frame, its link type kept, nanosecond times. A time slice reads the
  capture twice, so `input` must seek. Past `slice::MAX_SLICE` it is `refused`.

## The walk (`walk`)

`walk` is `areyto_kit::capture` (the kit's feature `capture`), re-exported: its API is in the kit's `AGENTS.md`.

## Flows (`flow`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FlowKey { transport: &'static str, low: SocketAddr, high: SocketAddr }   // "tcp" or "udp"
impl FlowKey { pub fn new(transport: &'static str, a: SocketAddr, b: SocketAddr) -> FlowKey; }
impl Display for FlowKey;      // "tcp 10.0.0.1:80 10.0.0.2:49152", IPv6 as "[2001:db8::1]:443"
impl FromStr for FlowKey { type Err = NotAKey; }
pub struct NotAKey;            // std::error::Error
pub fn slice(link: i32, data: &[u8]) -> Option<etherparse::LaxSlicedPacket<'_>>;
pub fn addresses(packet: &LaxSlicedPacket<'_>) -> Option<(IpAddr, IpAddr)>;              // source, destination
pub fn endpoints(packet: &LaxSlicedPacket<'_>) -> Option<(&'static str, SocketAddr, SocketAddr)>;
pub fn syn(packet: &LaxSlicedPacket<'_>) -> Option<(bool, bool)>;                       // TCP SYN, ACK
pub fn orient(source: SocketAddr, destination: SocketAddr, syn: Option<(bool, bool)>)
    -> (SocketAddr, SocketAddr);                                                         // client, server
pub fn key(link: i32, data: &[u8]) -> Option<FlowKey>;
pub fn select(reader: impl Read + Send, flow: &FlowKey) -> Result<Vec<u64>, Stop>;   // frame indexes
```

- A flow is TCP or UDP over IPv4 or IPv6; its key puts the lower endpoint first, so both directions share it.
  `FlowKey::new` orders its endpoints; parsing accepts either order and gives the same key. A key's text is the value
  of a `flow` selector.
- `slice` reads Ethernet (1), Linux cooked capture (113, by its protocol type after a 16-byte header), BSD loopback
  (0 and 108, a four-byte family 2, 24, 28 or 30 in either byte order) and raw IP (101, 228, 229); any other link, or
  a frame too short for its link header, is `None`. Layers past one that does not parse are absent: etherparse's
  `stop_err` says where it stopped.
- `orient` takes a flow's first frame: the end that sent a SYN is the client, else the end a SYN-ACK went to, else
  the end facing a port below 1024 from a higher one, else the frame's source.
- `select` walks the whole capture and answers the indexes, as `Frame::index` counts them, of the frames whose `key`
  is the flow's.

## Slices (`slice`)

```rust
pub const MAX_SLICE: usize = 1 << 30;   // bytes of pcapng
pub struct Filter;                       // Debug, Clone
impl Filter {
    pub fn parse(text: &str) -> Result<Filter, String>;   // compiled for Ethernet to check it
    pub fn text(&self) -> &str;
    pub fn matches(&mut self, link: i32, data: &[u8]) -> bool;
}
pub enum Slice { Time(selector::TimeRange), Flow(FlowKey), Filter(Filter) }
impl Slice {
    pub fn parse(selector: &Selector) -> Result<Slice, ProviderError>;   // bad_value for another kind
    pub fn selector(&self) -> Selector;                                  // the plain form
}
pub fn cut(reader: impl Read + Send, slice: &mut Slice, origin: Option<(i64, u32)>, out: &mut Vec<u8>)
    -> Result<u64, Stop>;   // frames kept
```

- A filter is `tcpdump`'s capture filter syntax: `host`, `net`, `port`, `portrange`, protocols, `src`/`dst`, `and`,
  `or`, `not`, parentheses. `inbound`/`outbound` and an empty filter are refused. It matches Ethernet (1), raw IP
  (101, 228, 229), BSD loopback (0, 108, after the four-byte family) and Linux cooked (113) frames; a frame of any other
  link matches nothing. A program is compiled per link type the first time a frame of it is met.
- A time slice keeps frames from `start_ms` to before `end_ms` after `origin`; a frame with no time is not kept.

## Gotchas

- The walk reads the whole file: probing a large capture takes as long as reading it.
- A packet's time is computed with 128-bit arithmetic, so any `if_tsresol` the format allows is exact to the
  nanosecond.
