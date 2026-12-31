# `areyto-kit` — API header

Header-file-style reference for the `areyto-kit` crate: every public item with its signature, contract and gotchas, so
the crate can be used without reading its source. It ships inside the package and is self-contained. Development
documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

Feature `http` (off by default): the `http` module, adding `ureq` 3.6 (no TLS feature), `rustls` 0.23 (ring) and
`coqui-syshttp` (pinned by commit). Feature `fetch` (off by default): the `fetch` module, adding `http` and `sha2` 0.10. Feature `capture`
(off by default): the `capture` module, adding `pcap-parser` 0.17 and `etherparse` 0.21. Features `pictures` and `thumbnail` (which turns on
`pictures`; both off by default): the `picture` and `thumbnail` modules, adding `image` 0.25 (JPEG, PNG, WebP, GIF, BMP and TIFF; pure
Rust). Feature `web` (off by default): the `web` module, adding `http`, `httpdate` 1 and `sha2` 0.10. Feature `receiver` (off by default): the `receiver` module, adding `cibucan-media`. MSRV: Rust 1.100. Without them, depends on `areyto-api` only. Modules: `capture`, `chapters`, `cue`,
`dates`, `feeding`, `fetch`, `http`, `network`, `picture`, `receiver`, `score`, `thumbnail`, `web`; the root holds the readers. No `unsafe`: `#![forbid(unsafe_code)]`.

## `Reader`

```rust
pub struct Reader<'a>;   // Debug (shows the offset only)
impl<'a> Reader<'a> {
    pub fn new(stream: &'a mut dyn ByteStream) -> Reader<'a>;          // the stream is at offset 0
    pub fn at(stream: &'a mut dyn ByteStream, at: u64) -> Reader<'a>;  // the stream is already at `at`
    pub fn position(&self) -> u64;                                     // where the next read starts
    pub fn size(&mut self) -> io::Result<Option<u64>>;                 // None: the stream does not know
}
impl Read for Reader<'_>;
impl Seek for Reader<'_>;
```

- `read` passes the stream's answer through; a stream answering a negative length or more than was asked is
  `InvalidData`.
- `seek` uses the stream's `seek` slot, and `SeekFrom::End` also its size. A stream without the slot answers
  `Unsupported`, as does `End` on a stream of unknown size; reading forward still works. A seek to the current
  offset calls nothing. A seek before the start is `InvalidInput`.
- A provider error crossing into `io` keeps its meaning through `from_io`: `not_found` → `NotFound`, `refused` →
  `PermissionDenied`, `unsupported` → `Unsupported`, `bad_value` → `InvalidData`, `busy` → `TimedOut` (never
  `Interrupted`, which std's read loops retry), anything else → `Other`; the error's text is kept.

## `Memory`

```rust
#[derive(Debug, Clone, Default)]
pub struct Memory;
impl Memory { pub fn new(bytes: Vec<u8>) -> Memory; }   // at its start
impl ByteStream for Memory;                              // read, size, seek (past the end clamps to the end)
```

Bytes a slot built, answered as a stream: `Memory::new(out).into_object()`.

## `KeyReader`

```rust
pub struct KeyReader<'a>;   // Debug (shows the key and offset)
impl<'a> KeyReader<'a> {
    pub fn new(access: &'a mut dyn SourceAccess, key: &str) -> KeyReader<'a>;   // from offset 0
    pub fn position(&self) -> u64;
}
impl Read for KeyReader<'_>;
impl Seek for KeyReader<'_>;
```

- `read` asks `access.read(key, position, buf)`; an answer out of range is `InvalidData`; errors cross as for
  `Reader` (a missing key is `NotFound`).
- `seek` only moves the offset, calling nothing, except `SeekFrom::End`, which asks `access.stat(key)` for the size
  (`Unsupported` when the entry has none). A seek before the start is `InvalidInput`; past the end, reads answer 0.

## `hex`

```rust
pub fn file_name(path: &str) -> &str;   // the last part, either slash
pub fn extension(name: &str) -> String; // after the last dot, lowercase; empty for none
pub fn hex(bytes: &[u8]) -> String;   // lowercase, as a digest is written
```

## `from_io`

```rust
pub fn from_io(e: &io::Error) -> ProviderError;
```

`NotFound` → `not_found`; `PermissionDenied` → `refused`; `Unsupported` → `unsupported`; `InvalidData`,
`InvalidInput` and `UnexpectedEof` → `bad_value`; `WouldBlock`, `Interrupted` and `TimedOut` → `busy`; anything else
→ `internal`. The `io::Error`'s text is kept as the message.

## `chapters`

```rust
pub struct Chapter { pub start_ms: u64, pub end_ms: Option<u64>, pub title: String }
pub fn toc(chapters: &[Chapter]) -> Vec<TocEntry>;
```

- `toc`: the chapters in order of start as table-of-contents entries (`areyto_api::shape::TocEntry`), each with a `time`
  selector to the chapter's own end when after its start, else to the next later start, else open, and the trimmed
  title as its label (empty when it has none: `Shape::chapters` numbers it `Chapter <n>`). A chapter is navigation on
  the item's shape, never a part.

## `cue`

```rust
pub const MAX_SIZE: u64 = 1024 * 1024;   // the largest sheet a reader should load
pub struct Sheet { pub title: Option<String>, pub performer: Option<String>, pub files: Vec<File> }
pub struct File { pub name: String, pub tracks: Vec<Track> }
pub struct Track { pub number: u32, pub title: Option<String>, pub performer: Option<String>, pub start_ms: u64 }
pub fn parse(text: &str) -> Result<Sheet, ProviderError>;
pub fn tracks_of<'a>(sheet: &'a Sheet, name: &str) -> &'a [Track];
pub fn parts(tracks: &[Track], item_kind: &str, source: &str) -> Vec<Part>;
```

- `parse` reads a CDRWIN cue sheet: commands in any case, a leading BOM ignored, quoted or bare arguments. `TITLE`
  and `PERFORMER` before any `TRACK` are the album's, after one the track's; `INDEX 01 mm:ss:ff` (75 frames a second,
  minutes unbounded) is the track's start, rounded down to the millisecond; other indexes and commands are skipped.
  Tracks before any `FILE` (a sheet embedded in its audio file) are one file with an empty name. `bad_value` naming
  the line for a `TRACK` without a number, an `INDEX` that is not `mm:ss:ff` or comes before any `TRACK`, a track
  without `INDEX 01`, or no track at all. It never panics.
- `tracks_of`: a sheet of one file gives its tracks whatever the file's name (rippers name the `.wav` they wrote);
  of several, the file whose name matches `name` without case or folder, else none.
- `parts`: each track a part keyed by its number, of `item_kind`, its `time` selector from its start to the next
  track's (the last open-ended), position `{ axis: track, index: number }`, title the track's or `Track <n>`, its
  title and performer as `title` and `people` values written by `source`.

## `dates`

```rust
pub struct Span { pub start: Timestamp, pub end: Timestamp, pub precision: &'static str }   // Copy, Eq
pub fn date(year: i32, month: Option<u32>, day: Option<u32>) -> Option<Span>;
pub fn parse(text: &str) -> Option<Span>;
pub fn day(at: Timestamp) -> String;
```

- `date`: a year (1–9999), a month of it, or a day of that month; `end` is the first second after it, and `precision`
  is `names::precision::{YEAR, MONTH, DAY}`. An impossible date (2011-02-29, month 13, a day without a month) is
  `None`, and so is a span ending past the last `Timestamp` (9999-12-31, December 9999, the year 9999).
- `parse`: `YYYY`, `YYYY-MM` or `YYYY-MM-DD`, `:` also accepted between the parts, after trimming; a full date may be
  followed by `T` or a space and `HH:MM` or `HH:MM:SS`, which makes a one-second span of precision `second`. The time
  is read as UTC: a zone or fraction after it is ignored. Anything else is `None`.
- `day`: the UTC day `at` falls on, `YYYY-MM-DD` (four digits of year up to 9999).

## `capture` (feature `capture`)

A capture is untrusted input: the walk reads through a buffer of `BUFFER` bytes and refuses a larger block
before reading more.

```rust
pub const TYPE: &str = "pcap";                              // the content type captures are items of
pub mod kind { CAPTURE = "capture", CAPTURE_SESSION = "capture_session", FLOW = "flow" }
pub const BUFFER: usize = 256 * 1024;
pub fn walk(reader: impl Read + Send) -> Result<Walk, Stop>;    // frames(reader, |_| true)
pub fn frames(reader: impl Read + Send, visit: impl FnMut(Frame<'_>) -> bool) -> Result<Walk, Stop>;
pub struct Frame<'a> { index: u64, interface: usize, link: i32, at: Option<(i64, u32)>, data: &'a [u8], original: u32 }
pub fn magic(head: &[u8]) -> Option<&'static str>;          // "pcap" or "pcapng"
pub fn link_name(link: i32) -> String;                      // "ethernet", "linux_sll", ...; else "linktype_<n>"
pub fn time(units: u64, resolution: u64, offset: i64) -> (i64, u32);   // seconds and nanoseconds
pub struct Walk { format: &'static str, interfaces: Vec<Interface>, packets: u64, first, last: Option<(i64, u32)> }
pub struct Interface { link: i32, resolution: u64, offset: i64, packets: u64 }
pub enum Stop { NotCapture, TooLarge, Malformed(String), Read }
impl From<Stop> for ProviderError;   // bad_value, refused, bad_value, internal
```

- A legacy capture has one interface, its resolution micro- or nanoseconds by its magic; its `thiszone` is ignored,
  as libpcap does. A pcapng interface's resolution and offset come from its `if_tsresol` and `if_tsoffset`.
- A simple packet block counts as a packet of the first interface and carries no time (`at: None`).
- `frames` shows each packet in file order: `index` from 0 across interfaces, `data` the captured bytes (padding
  trimmed, at most the original length), `original` the length on the wire. The visitor answering `false` ends the walk
  there, `Ok` with what was counted so far, that frame included.
- `Malformed` names what was malformed, never the bytes.

### `capture::flow`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FlowKey { transport: &'static str, low: SocketAddr, high: SocketAddr }   // "tcp" or "udp"
impl FlowKey { pub fn new(transport: &'static str, a: SocketAddr, b: SocketAddr) -> FlowKey; }
impl Display for FlowKey;      // "tcp 10.0.0.1:80 10.0.0.2:49152", IPv6 as "[2001:db8::1]:443"
impl FromStr for FlowKey { type Err = NotAKey; }
pub struct NotAKey;            // std::error::Error
pub const MAX_FLOWS: usize = 100_000;   // the most flows, and hosts, an enricher follows in one capture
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

### `capture::job`

```rust
pub fn walk(input: &mut dyn EnrichInput, visit: impl FnMut(Frame<'_>)) -> Result<Vec<Notice>, ProviderError>;
```

An enricher's walk over the capture its job is for: progress told every 4096 frames and 1 at the end. A cancelled job is
`gone`; a capture that breaks partway keeps what was read, with a warning notice `capture`; one that gives no frame
before it breaks is the walk's error.

### `capture::pace`

```rust
pub fn nanos((seconds, nanos): (i64, u32)) -> u64;   // since the epoch; before it: 0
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

### `capture::write`

```rust
pub fn section_header(out: &mut Vec<u8>);                           // a pcapng section header, little-endian
pub fn interface(out: &mut Vec<u8>, link: u16);                     // a pcapng interface block, nanosecond times
pub fn packet(out: &mut Vec<u8>, interface: u32, frame: &Frame<'_>);   // a pcapng enhanced packet block
pub fn legacy_header(out: &mut Vec<u8>, link: i32);                 // a legacy pcap file header, nanosecond times
pub fn legacy_record(out: &mut Vec<u8>, frame: &Frame<'_>);         // a legacy pcap record
```

Each appends to `out`. A frame with no time is written at 0.

## `http` (feature `http`)

```rust
pub fn agent(config: ureq::config::Config) -> io::Result<ureq::Agent>;   // the system's trust and proxy
pub fn agent_with(config: ureq::config::Config, trust: coqui_syshttp::tls::Trust,
                  resolver: coqui_syshttp::Resolver) -> io::Result<ureq::Agent>;
```

- `config`'s limits and redirects hold; its proxy and TLS settings are unused. An error when the client cannot be
  made. A Unix system with no certificate store still makes one: `http://` works, and an `https://` request fails
  naming the store, which is read for the first server certificate.
- The trust is read when the agent is made: an authority added to the system later is seen by the next agent (on Linux).
- The way is chosen for each request: loopback straight (unless `NO_PROXY` holds `<-loopback>`), else the proxy
  variables, else the system's setting. A proxy is asked for a `CONNECT` tunnel for `http://` too; a route that does not
  connect gives way to the next, and a proxy that refuses the tunnel (`407`, `403`) ends the request.
- Connecting takes at most 30 s where `config` sets no time limit. Resolving a name is bounded by the system alone.
- No client certificate is sent. A redirect to any address goes without `Authorization` (`ureq`'s default).

## `fetch` (feature `fetch`)

```rust
pub struct Pinned<'a> { pub url: &'a str, pub sha256: &'a str, pub size: u64 }   // Copy, Eq; sha256 lowercase hex
pub enum Fetched { Kept, Downloaded }                                          // Copy, Eq
pub fn fetch(pin: &Pinned<'_>, dest: &Path) -> io::Result<Fetched>;
pub fn verify(pin: &Pinned<'_>, path: &Path) -> io::Result<bool>;
pub fn sha256(reader: impl Read) -> io::Result<(String, u64)>;                  // lowercase hex, size
pub struct Latest<'a> { pub url: &'a str, pub max_size: u64 }                  // Copy, Eq
pub fn fetch_latest(file: &Latest<'_>, dest: &Path) -> io::Result<(String, u64)>;   // digest, size
pub fn open(url: &str, bearer: Option<&str>) -> io::Result<impl Read + Send + 'static>;   // a GET's body
```

- `open`: the body as it arrives, with no size limit: for a stream its reader bounds (a play target's ticketed
  input); `bearer` is sent as `Authorization: Bearer <key>`. A failed request or an answer that is not a success is
  an `Other` error naming the URL without its query (a ticket), never the key; so does `fetch`'s. Every request of the
  module is sent by one `http::agent`, made at the first and kept for the process (for each library that links this
  crate); making it can fail, and is tried again by the next request.

- `fetch`: `Kept` when `dest` already has the pinned size and digest (no request is made). Otherwise creates `dest`'s
  folders, downloads into `<dest>.part` reading at most `size + 1` bytes, and renames it to `dest` when size and
  digest match: `Downloaded`. A mismatch deletes the `.part` file and is `InvalidData`, naming the URL, the pinned and
  the received size and digest; a failed request is an `Other` error naming the URL. `fetch` writes nothing to `dest`
  but the pinned file; a stale `dest` stays until a download succeeds.
- `fetch_latest`: for data published only as its latest version (regenerated daily), which no digest can pin. Always
  downloads into `<dest>.part`, reading at most `max_size + 1` bytes; past `max_size` it is deleted and is
  `InvalidData`, leaving `dest` as it was. Otherwise renames it to `dest` and answers its SHA-256 and size, to record.
- Redirects are followed (GitHub's release and LFS addresses redirect); the body is read without a gzip layer.

## `feeding`

A play target's session whose bytes a thread of its own hands on: the session and the thread hold one `Feeding`.

```rust
pub struct Feeding;   // Debug
impl Feeding {
    pub fn new() -> Arc<Feeding>;                       // `starting`
    pub fn state(&self) -> SessionState;
    pub fn cancelled(&self) -> bool;
    pub fn playing(&self, events: &mut dyn PlayEvents);
    pub fn finish<T, E: Display>(&self, events: &mut dyn PlayEvents, outcome: Result<T, E>);   // `ended` or `failed`
    pub fn command(&self, what: &str, command: &Command) -> Result<bool, ProviderError>;       // `cancel` alone
    pub fn cancel(&self) -> bool;                       // whether this was the first
}
pub fn copy(input: impl Read, out: &mut impl Write, stopped: impl Fn() -> bool) -> io::Result<u64>;
```

- A session that ended or failed stays so. A cancelled one is `ended` with the reason `cancelled`, and its events are
  told nothing more: `playing` and `finish` do nothing then.
- `command`: another command than `cancel` is `unsupported`, its message beginning with `what` (`an export`).
- `copy` asks `stopped` before each read and ends with `Interrupted` once it answers true. It does not flush.

## `network`

```rust
pub const SERVICES: &str = "iana.services";   // vocabulary ids
pub const PROTOCOLS: &str = "protocol";       // a term's id is a path: eth/ipv4/tcp/tls
pub fn service(port: u16, transport: &str) -> Option<&'static str>;   // (443, "tcp") → "https"
pub fn system_services() -> PathBuf;
pub fn services(path: &Path) -> &'static [Term];
pub fn parse_services(text: &str) -> Vec<Term>;
pub fn find<'t>(terms: &'t [Term], text: &str) -> impl Iterator<Item = &'t Term>;   // by id, label or alias, any case
```

- `system_services`: `/etc/services`, on Windows `%SystemRoot%\System32\drivers\etc\services`. `services` reads a path
  once a process and keeps it; a file that cannot be read gives none.
- `parse_services`: lines `name port/transport [alias...] [# comment]`; a line without a numeric `port/transport` is
  skipped. One term a name, ordered by lowest port then name.

## `score`

```rust
pub struct Hit { pub title: String, pub original: Option<String>, pub year: Option<i32> }
pub const EXACT: i32 = 70; pub const PREFIX: i32 = 35; pub const YEAR: i32 = 20;   pub const NEAR: i32 = 15;
pub const ONLY: i32 = 10;  pub const TIED: i32 = 60;
pub fn clean(title: &str) -> String;   // runs of non-alphanumerics → one space, trimmed, lowercase
pub fn confidences(name: &str, year: Option<i32>, hits: &[Hit]) -> Vec<u8>;   // in the hits' order
```

`first_of_equals(name, year, &hits, &mut confidences)`: of several hits with exactly this name and year, tied at 60, the
first becomes `FIRST` (80), for a service that lists the best known first; nothing without a year.
`known_otherwise(name, year, &hits, &mut confidences)`: when none is sure (80), the first becomes `FIRST` if it alone is of
this very year with a title much like the name (one's words all in the other, or two thirds shared), for a service that
finds a film by its other names.

A title or original title equal to the name after `clean`: 70; the name its first words: 35; otherwise 0 and nothing
more. Both years known: +20 the same, +15 one apart, −20 further. No year known and the only exact hit: +10. Equal scores are
capped at 60. Clamped to 0..=100.

## `web` (feature `web`)

```rust
pub enum Trust { System, Authorities(PathBuf), Pinned([u8; 32]) }   // Debug shows a pin as hex
impl Trust { pub fn of(ca_file: &str, fingerprint: &str) -> io::Result<Trust>; }   // both given: refused
pub fn fingerprint_of(text: &str) -> io::Result<[u8; 32]>;   // 64 hex digits, ':' between pairs allowed
pub fn certificate_fingerprint(der: &[u8]) -> [u8; 32];      // SHA-256 of the DER bytes
pub fn read_private(path: &Path) -> io::Result<String>;      // trimmed; Unix: refused when group or others may read
pub enum Failure { Wait(u64, String), NotFound(String), TooLarge(String), Other(String) }   // Display; never a header or a query
impl From<Failure> for ProviderError;   // busy_for, not_found, internal
pub const REDIRECTS: usize = 3;   pub const WAIT_UNSAID: u64 = 60;   pub const TIMEOUT: Duration = 60 s;
pub struct Client;   // Clone; Debug shows the address and the headers' names only
impl Client {
    pub fn new(base: &str, trust: &Trust, headers: Vec<(String, String)>) -> io::Result<Client>;
    pub fn following(self, addresses: &[String]) -> Client;   // redirects to these, or within its own address
    pub fn base(&self) -> &str;
    pub fn get(&self, path: &str, limit: u64) -> Result<Answer, Failure>;
    pub fn look_up(&self, path: &str, mime: &str, question: &[u8], limit: u64) -> Result<Answer, Failure>;
    pub fn ask(&self, path: &str, extra: &[(&str, &str)], limit: u64) -> Result<Reply, Failure>;
}
pub struct Answer { pub mime: Option<String>, pub body: Vec<u8> }
pub struct Reply { pub status: u16, pub headers: Vec<(String, String)>, pub body: Vec<u8> }
impl Reply { pub fn header(&self, name: &str) -> Option<&str>;   // the first, any case
             pub fn fresh_s(&self) -> Option<u64>; }
pub fn query_value(value: &str) -> String;   // percent-encoded for a query or a path segment
```

- `Client::new`: `base` is `http://` or `https://` (else refused), no slash after it. `System`: `http::agent`,
  names and dates checked. `Authorities`: the same way out, the PEM file's certificates in place of the system's (refused
  when it holds none). `Pinned`: exactly the certificate whose DER bytes have that SHA-256, as the server's end
  certificate; its name, dates and issuer are not asked, and the handshake still proves the server holds its key.
  Such a service is reached straight, never through a proxy. There is no trust that accepts anything.
- `get`: `GET {base}{path}` with every header; no redirect followed (a `3xx` is `Other`) unless
  `following` names where: then at most `REDIRECTS`, the headers sent to `base` alone; 60 s at most whole; the
  body read up to `limit`. `429` and `503` are `Wait(Retry-After seconds, else WAIT_UNSAID)`, `404` `NotFound`, any
  other status outside 2xx `Other`. Every failure names the path without its query.
- `look_up`: `POST {base}{path}` with the question as its body, for a service whose search takes one; the headers, the
  60 s, the bound and the failures are `get`'s, and no redirect is followed, whatever `following` names. For asking only.
- `ask`: the same request as `get` (redirects as `get` follows them), `extra` headers added to it alone and only where the
  client's own go, answered whatever its status: its headers (names lower-case, values that are not text left out)
  and its body up to `limit`. `Other` only when no answer came or the body is past `limit`.
- `Reply::fresh_s`: seconds the answer may be used without asking again, as a client's own cache reads it (RFC
  9111): `Some(0)` under `no-store` or `no-cache`, else `max-age`, else `Expires` less `Date` (now when absent; an
  `Expires` that is no date is past), else `None`. Dates by the `httpdate` crate.

## `thumbnail` (feature `thumbnail`)

```rust
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;   // the largest encoded picture read
pub const MAX_SIDE: u32 = 16_384;              // the widest or tallest picture decoded
pub const QUALITY: u8 = 85;                    // JPEG written at
pub fn fit(bytes: &[u8], edge: u32) -> Result<Image, ProviderError>;
pub fn written(picture: Picture, edge: u32) -> Result<Image, ProviderError>;
pub fn fit_stream(stream: &mut dyn ByteStream, edge: u32) -> Result<Image, ProviderError>;
pub fn read_capped(reader: impl Read, max: u64) -> Result<Vec<u8>, ProviderError>;
```

- `fit`: a picture (JPEG, PNG, WebP, GIF, BMP, TIFF, told by its bytes) made no larger than `edge` on its longer side, its
  proportions kept; a smaller one is not enlarged. A JPEG that already fits is answered as it is (`image/jpeg`);
  anything else is encoded again, as PNG (`image/png`) when a pixel is not fully opaque, else as JPEG at `QUALITY`.
  `bad_value` for an `edge` of 0, another format, a picture that does not decode or one past `MAX_SIDE`.
- `fit_stream`: the stream read whole (`refused` past `MAX_BYTES`), then `fit`. `read_capped`: a reader read to its
  end, `refused` past `max`, an io error as `from_io` turns it. `written`: a `picture::Picture`, fitted and encoded so.
- Turned upright as the file says, and its RGB colour profile kept.

## `picture` (feature `pictures`)

```rust
pub const WEBP: &str; pub const GIF: &str; pub const TIFF: &str;
pub const WRITES: [&str; 3];        // image/jpeg, image/png, image/webp
pub const MAX_EDGE: u32;            // 8192
pub const MAX_DECODED: u64;         // 512 MiB
pub const MAX_SIDE: u32;            // 16384, the widest or tallest picture decoded
pub const QUALITY: u8;              // 85, JPEG written at
pub fn format_of(bytes: &[u8]) -> Option<&'static str>;
pub fn taken(takes: &[String], format: &str) -> bool;
pub fn fit(bytes: &[u8], edge: Option<u32>, takes: &[String]) -> Result<Unit, ProviderError>;
pub fn check_edge(edge: Option<u32>) -> Result<(), ProviderError>;      // refused for 0 or over MAX_EDGE
pub fn fitted(size: (u32, u32), edge: u32) -> (u32, u32);               // never enlarged, no side under 1
pub struct Header { pub format: &'static str, pub width: u32, pub height: u32, pub alpha: bool }   // size upright
pub fn header(reader: impl BufRead + Seek) -> Result<Header, ProviderError>;                        // no pixel decoded
pub struct Picture;                                                     // decoded, upright, with its profile
impl Picture {
    pub fn read(bytes: &[u8]) -> Result<Picture, ProviderError>;
    pub fn read_turned(bytes: &[u8], turn: Option<u8>) -> Result<Picture, ProviderError>;
    pub fn of_rgb(width: u32, height: u32, pixels: Vec<u8>, profile: Option<Vec<u8>>) -> Result<Picture, ProviderError>;
    pub fn size(&self) -> (u32, u32);
    pub fn within(self, edge: u32) -> Picture;
    pub fn translucent(&self) -> bool;                                  // a pixel is not fully opaque
    pub fn written(&self, format: &str) -> Result<Vec<u8>, ProviderError>;   // one of WRITES; anything else is JPEG
    pub fn unit(self, edge: Option<u32>, takes: &[String]) -> Result<Unit, ProviderError>;
}
```

- `Picture::read` turns the pixels as the file's EXIF says; `read_turned` as `turn` (an EXIF orientation, 1 to 8) says
  in its place, for a picture inside another file. A profile goes along when it is of RGB and at most 1 MiB; a CMYK
  picture's is dropped with its CMYK.

- `fit` answers a content type's `unit` for a picture: the bytes as they are, with their size, when no `edge` is asked
  and their format (by signature) is one of `takes` (patterns allowed; empty takes any); else decoded, made no larger
  than `edge` on the longer side (never enlarged) and written in the first of `takes` that is one of `WRITES`. With
  `takes` empty or a pattern: JPEG, or PNG for a picture with transparency. JPEG drops transparency.
- Refusals: `bad_value` for bytes that are no picture it reads; `refused` for an edge of 0 or over `MAX_EDGE`, a
  picture over `MAX_DECODED` decoded, or `takes` naming nothing in `WRITES`.

## Gotchas

- `Reader` borrows the stream for its life: drop it before using the stream again.
- A format crate that buffers reads ahead leaves the stream, and the reader's `position`, past where it parsed.


## Receiver asks (`receiver` feature)

`receiver::ask(takes: impl IntoIterator<Item = cibucan::receivers::Takes>) -> OutputAsk` projects a receiver's
formats, piece types, encodings and limits into the same ask a player uses. It keeps the order of the receiver's
takes and uses the tighter bound where several track entries limit the same measure.
