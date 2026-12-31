//! A walk over a capture's blocks: interfaces, packet count, first and last times, and each frame.
//!
//! The reader's buffer has a fixed size, and a block larger than it is refused before more is
//! read: a capture is untrusted input, and a stated length is never a reason to allocate.

use std::io::Read;

pub mod flow;
pub mod job;
pub mod pace;
pub mod write;

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use pcap_parser::pcapng::Block;
use pcap_parser::traits::PcapNGPacketBlock;
use pcap_parser::{PcapBlockOwned, PcapError, create_reader};

/// The content type captures are items of.
pub const TYPE: &str = "pcap";

/// The item kinds of that type.
pub mod kind {
    /// One capture file.
    pub const CAPTURE: &str = "capture";
    /// The files of one ring buffer, in order.
    pub const CAPTURE_SESSION: &str = "capture_session";
    /// A flow derived from a capture.
    pub const FLOW: &str = "flow";
}

/// The reader's buffer, which bounds the largest block a capture may hold.
pub const BUFFER: usize = 256 * 1024;

/// One capture interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    /// Its link type's number, as the file states it.
    pub link: i32,
    /// Its timestamp resolution, in units per second.
    pub resolution: u64,
    /// Seconds added to each of its timestamps.
    pub offset: i64,
    /// Its packets.
    pub packets: u64,
}

/// What a walk found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Walk {
    /// `pcapng`, or `pcap` for the legacy format.
    pub format: &'static str,
    /// The interfaces, in the order the file declares them; a legacy capture has one.
    pub interfaces: Vec<Interface>,
    /// Every packet, of every interface.
    pub packets: u64,
    /// The earliest packet time, as Unix seconds and nanoseconds.
    pub first: Option<(i64, u32)>,
    /// The latest packet time.
    pub last: Option<(i64, u32)>,
}

/// Why a walk stopped short.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// Not a capture this walk reads.
    NotCapture,
    /// A block larger than the buffer, or past what the file holds.
    TooLarge,
    /// Malformed, with what was malformed.
    Malformed(String),
    /// The reader failed.
    Read,
}

impl From<Stop> for ProviderError {
    fn from(stop: Stop) -> ProviderError {
        match stop {
            Stop::NotCapture => error::bad_value("not a pcap or pcapng capture"),
            Stop::TooLarge => error::refused(&format!(
                "a capture block larger than {} KiB or past the end of the file",
                BUFFER / 1024
            )),
            Stop::Malformed(what) => error::bad_value(&format!("a malformed capture: {what}")),
            Stop::Read => error::internal("the capture could not be read"),
        }
    }
}

/// One packet as the walk meets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    /// Its number in the file, from zero, across every interface.
    pub index: u64,
    /// Its interface, in the order the file declares them.
    pub interface: usize,
    /// Its interface's link type.
    pub link: i32,
    /// When it was captured, as Unix seconds and nanoseconds; a simple packet block has no time.
    pub at: Option<(i64, u32)>,
    /// The bytes captured, at most its original length.
    pub data: &'a [u8],
    /// Its length on the wire.
    pub original: u32,
}

impl Walk {
    fn saw(&mut self, at: Option<(i64, u32)>) {
        self.packets += 1;
        let Some(at) = at else {
            return;
        };
        if self.first.is_none_or(|first| at < first) {
            self.first = Some(at);
        }
        if self.last.is_none_or(|last| at > last) {
            self.last = Some(at);
        }
    }
}

/// Seconds and nanoseconds from a timestamp of `units` at `resolution` units per second.
pub fn time(units: u64, resolution: u64, offset: i64) -> (i64, u32) {
    let resolution = resolution.max(1);
    let seconds = i64::try_from(units / resolution)
        .unwrap_or(i64::MAX)
        .saturating_add(offset);
    let fraction = u128::from(units % resolution) * 1_000_000_000 / u128::from(resolution);
    (seconds, u32::try_from(fraction).unwrap_or(999_999_999))
}

/// Walks a whole capture from its start.
pub fn walk(reader: impl Read + Send) -> Result<Walk, Stop> {
    frames(reader, |_| true)
}

/// Walks a capture from its start, showing `visit` each frame in file order until it answers
/// `false`; the walk then ends there, with what it found so far.
pub fn frames(
    reader: impl Read + Send,
    mut visit: impl FnMut(Frame<'_>) -> bool,
) -> Result<Walk, Stop> {
    let mut blocks = create_reader(BUFFER, reader).map_err(|e| match e {
        PcapError::HeaderNotRecognized => Stop::NotCapture,
        PcapError::ReadError => Stop::Read,
        _ => Stop::Malformed("the file header".to_string()),
    })?;
    let mut found = Walk::default();
    loop {
        match blocks.next() {
            Ok((used, block)) => {
                match block {
                    PcapBlockOwned::LegacyHeader(header) => {
                        found.format = "pcap";
                        let resolution = if header.is_nanosecond_precision() {
                            1_000_000_000
                        } else {
                            1_000_000
                        };
                        found.interfaces.push(Interface {
                            link: header.network.0,
                            resolution,
                            // `thiszone` is always 0 in practice, and libpcap ignores it.
                            offset: 0,
                            packets: 0,
                        });
                    }
                    PcapBlockOwned::Legacy(packet) => {
                        let Some(interface) = found.interfaces.first_mut() else {
                            return Err(Stop::Malformed(
                                "a packet before the file header".to_string(),
                            ));
                        };
                        interface.packets += 1;
                        let at = time(
                            u64::from(packet.ts_sec) * interface.resolution
                                + u64::from(packet.ts_usec),
                            interface.resolution,
                            interface.offset,
                        );
                        let frame = Frame {
                            index: found.packets,
                            interface: 0,
                            link: interface.link,
                            at: Some(at),
                            data: &packet.data[..packet.data.len().min(packet.caplen as usize)],
                            original: packet.origlen,
                        };
                        found.saw(Some(at));
                        if !visit(frame) {
                            return Ok(found);
                        }
                    }
                    PcapBlockOwned::NG(Block::SectionHeader(_)) => found.format = "pcapng",
                    PcapBlockOwned::NG(Block::InterfaceDescription(description)) => {
                        let resolution = description.ts_resolution().ok_or_else(|| {
                            Stop::Malformed("an interface's time resolution".to_string())
                        })?;
                        found.interfaces.push(Interface {
                            link: description.linktype.0,
                            resolution,
                            offset: description.ts_offset(),
                            packets: 0,
                        });
                    }
                    PcapBlockOwned::NG(Block::EnhancedPacket(packet)) => {
                        let index = usize::try_from(packet.if_id)
                            .ok()
                            .filter(|i| *i < found.interfaces.len())
                            .ok_or_else(|| {
                                Stop::Malformed("a packet of an undeclared interface".to_string())
                            })?;
                        let interface = &mut found.interfaces[index];
                        interface.packets += 1;
                        let units = (u64::from(packet.ts_high) << 32) | u64::from(packet.ts_low);
                        let at = time(units, interface.resolution, interface.offset);
                        let frame = Frame {
                            index: found.packets,
                            interface: index,
                            link: interface.link,
                            at: Some(at),
                            data: packet.packet_data(),
                            original: packet.origlen,
                        };
                        found.saw(Some(at));
                        if !visit(frame) {
                            return Ok(found);
                        }
                    }
                    PcapBlockOwned::NG(Block::SimplePacket(packet)) => {
                        // A simple packet has no time and belongs to the first interface.
                        let interface = found.interfaces.first_mut().ok_or_else(|| {
                            Stop::Malformed("a packet before any interface".to_string())
                        })?;
                        interface.packets += 1;
                        let frame = Frame {
                            index: found.packets,
                            interface: 0,
                            link: interface.link,
                            at: None,
                            data: packet.packet_data(),
                            original: packet.origlen,
                        };
                        found.saw(None);
                        if !visit(frame) {
                            return Ok(found);
                        }
                    }
                    PcapBlockOwned::NG(_) => {}
                }
                blocks.consume(used);
            }
            Err(PcapError::Eof) => return Ok(found),
            Err(PcapError::Incomplete(_)) => blocks.refill().map_err(|_| Stop::Read)?,
            Err(PcapError::BufferTooSmall | PcapError::UnexpectedEof) => {
                return Err(Stop::TooLarge);
            }
            Err(PcapError::ReadError) => return Err(Stop::Read),
            Err(_) => return Err(Stop::Malformed("a block".to_string())),
        }
    }
}

/// A link type's name, as libpcap spells it in lower case; others as `linktype_<n>`.
pub fn link_name(link: i32) -> String {
    match link {
        0 => "null",
        1 => "ethernet",
        101 => "raw",
        105 => "ieee802_11",
        108 => "loop",
        113 => "linux_sll",
        127 => "ieee802_11_radiotap",
        228 => "ipv4",
        229 => "ipv6",
        276 => "linux_sll2",
        _ => return format!("linktype_{link}"),
    }
    .to_string()
}

/// The capture format named by the first bytes, when they are a capture's magic.
pub fn magic(head: &[u8]) -> Option<&'static str> {
    match head.get(..4)? {
        [0xd4, 0xc3, 0xb2, 0xa1]
        | [0xa1, 0xb2, 0xc3, 0xd4]
        | [0x4d, 0x3c, 0xb2, 0xa1]
        | [0xa1, 0xb2, 0x3c, 0x4d] => Some("pcap"),
        [0x0a, 0x0d, 0x0d, 0x0a] => Some("pcapng"),
        _ => None,
    }
}
