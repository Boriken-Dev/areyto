# `areyto-content-pcap` — API header

Header-file-style reference for the `areyto-content-pcap` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` and `pcap-parser` 0.17. No `unsafe`.
`plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_content_pcap::Pcap)`.

## The content type (`Pcap`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_content_pcap`, kind ContentType
pub struct Pcap;
pub const ID: &str = "pcap";
pub mod kind  { CAPTURE = "capture", CAPTURE_SESSION = "capture_session", FLOW = "flow" }
pub mod facet { LINK_TYPE = "link_type", PACKETS = "packets", INTERFACES = "interfaces" }
```

- `describe`: item kinds `capture` (parent `capture_session`), `capture_session` (a container) and `flow` (parent
  `capture`, for derived parts); `capture` and `flow` are `recorded` `stream` with the `wall` clock. Facets
  `link_type` (term, multi), `packets` and `interfaces` (numbers). Formats `application/vnd.tcpdump.pcap` and
  `application/x-pcapng` (`formats::PCAP`, `PCAPNG`). Name hints `*.pcap`, `*.pcapng`, `*.cap`, `*.ntar`.
- `recognise`: confidence 95 for a head starting with a capture's magic, 0 otherwise (no head included). A name
  `<prefix>_<5 digits>_<14 digits>.<ext>` adds the group `capture_session` keyed `<folder>/<prefix>` and a position on
  the `part` axis with the file's number.
- `icon`: the item kind's symbol.
- `probe`: walks every block header. Answers the shape with one `packets` track per interface (its `format` the link
  type's name), `start_wall` the first packet and `duration_ms` to the last; one time, reason `captured`, from the
  first packet to the last; facets `link_type` (each distinct type), `packets`, `interfaces`; facts `format` and
  `packets`. All values name the source `type:pcap`.
- `probe` errors: not a capture → `bad_value`; a block larger than `walk::BUFFER` or past the end of the file →
  `refused`; a malformed block → `bad_value`; a failed read → `internal`. The core reports each as a notice.

## The walk (`walk`)

```rust
pub const BUFFER: usize = 256 * 1024;
pub fn walk(reader: impl Read + Send) -> Result<Walk, Stop>;
pub fn magic(head: &[u8]) -> Option<&'static str>;          // "pcap" or "pcapng"
pub fn link_name(link: i32) -> String;                      // "ethernet", "linux_sll", ...; else "linktype_<n>"
pub fn time(units: u64, resolution: u64, offset: i64) -> (i64, u32);   // seconds and nanoseconds
pub struct Walk { format: &'static str, interfaces: Vec<Interface>, packets: u64, first, last: Option<(i64, u32)> }
pub struct Interface { link: i32, resolution: u64, offset: i64, packets: u64 }
pub enum Stop { NotCapture, TooLarge, Malformed(String), Read }
```

- A legacy capture has one interface, its resolution micro- or nanoseconds by its magic; its `thiszone` is ignored,
  as libpcap does. A pcapng interface's resolution and offset come from its `if_tsresol` and `if_tsoffset`.
- A simple packet block counts as a packet of the first interface and carries no time.
- `Malformed` names what was malformed, never the bytes.

## Gotchas

- The walk reads the whole file: probing a large capture takes as long as reading it.
- A packet's time is computed with 128-bit arithmetic, so any `if_tsresol` the format allows is exact to the
  nanosecond.
