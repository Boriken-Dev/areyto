//! Flows: the conversations of a capture, keyed by transport and the two endpoints, and the
//! frames a flow's key selects. Whoever names a flow by its key and whoever selects by it share this,
//! so a flow's selector selects exactly the frames it was made from.

use core::fmt;
use core::net::{IpAddr, SocketAddr};
use core::str::FromStr;
use std::io::Read;

use etherparse::{EtherType, LaxNetSlice, LaxSlicedPacket, TransportSlice};

use super::{Stop, frames};

/// The most flows, and the most hosts, followed in one capture.
pub const MAX_FLOWS: usize = 100_000;

/// A frame's layers as far as they parse, by its link type; `None` for a link type this does not
/// slice (802.11 among them) or a frame too short for its link header.
pub fn slice(link: i32, data: &[u8]) -> Option<LaxSlicedPacket<'_>> {
    match link {
        // Ethernet.
        1 => LaxSlicedPacket::from_ethernet(data).ok(),
        // Raw IP, and IPv4 or IPv6 alone.
        101 | 228 | 229 => LaxSlicedPacket::from_ip(data).ok(),
        // BSD loopback: a four-byte address family, in the capturing host's byte order (0) or
        // network order (108); 2 is IPv4, and 24, 28 or 30 are IPv6.
        0 | 108 => {
            let family = data.get(..4)?;
            let le = u32::from_le_bytes([family[0], family[1], family[2], family[3]]);
            let be = u32::from_be_bytes([family[0], family[1], family[2], family[3]]);
            [le, be]
                .iter()
                .any(|f| matches!(f, 2 | 24 | 28 | 30))
                .then(|| LaxSlicedPacket::from_ip(&data[4..]).ok())
                .flatten()
        }
        // Linux cooked capture: the protocol type at bytes 14 and 15 of a 16-byte header.
        113 => {
            let kind = data.get(14..16)?;
            Some(LaxSlicedPacket::from_ether_type(
                EtherType(u16::from_be_bytes([kind[0], kind[1]])),
                data.get(16..)?,
            ))
        }
        _ => None,
    }
}

/// A flow's key: its transport and its two endpoints, the lower first, so both directions of a
/// conversation have one key. Written `tcp 10.0.0.1:49152 10.0.0.2:443`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FlowKey {
    /// `tcp` or `udp`.
    pub transport: &'static str,
    /// The lower endpoint.
    pub low: SocketAddr,
    /// The higher endpoint.
    pub high: SocketAddr,
}

impl FlowKey {
    /// The key of a conversation between two endpoints, in either order.
    pub fn new(transport: &'static str, a: SocketAddr, b: SocketAddr) -> FlowKey {
        let (low, high) = if a <= b { (a, b) } else { (b, a) };
        FlowKey {
            transport,
            low,
            high,
        }
    }
}

impl fmt::Display for FlowKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} {}", self.transport, self.low, self.high)
    }
}

/// A string that is not a flow key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotAKey;

impl fmt::Display for NotAKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a flow key: `<tcp|udp> <address:port> <address:port>`")
    }
}

impl core::error::Error for NotAKey {}

impl FromStr for FlowKey {
    type Err = NotAKey;

    fn from_str(text: &str) -> Result<FlowKey, NotAKey> {
        let mut parts = text.split(' ');
        let transport = match parts.next() {
            Some("tcp") => "tcp",
            Some("udp") => "udp",
            _ => return Err(NotAKey),
        };
        let a: SocketAddr = parts.next().and_then(|a| a.parse().ok()).ok_or(NotAKey)?;
        let b: SocketAddr = parts.next().and_then(|b| b.parse().ok()).ok_or(NotAKey)?;
        if parts.next().is_some() {
            return Err(NotAKey);
        }
        Ok(FlowKey::new(transport, a, b))
    }
}

/// A sliced frame's source and destination addresses.
pub fn addresses(packet: &LaxSlicedPacket<'_>) -> Option<(IpAddr, IpAddr)> {
    match packet.net.as_ref()? {
        LaxNetSlice::Ipv4(ip) => Some((
            ip.header().source_addr().into(),
            ip.header().destination_addr().into(),
        )),
        LaxNetSlice::Ipv6(ip) => Some((
            ip.header().source_addr().into(),
            ip.header().destination_addr().into(),
        )),
        LaxNetSlice::Arp(_) => None,
    }
}

/// A sliced frame's flow, its source endpoint first: TCP and UDP only.
pub fn endpoints(packet: &LaxSlicedPacket<'_>) -> Option<(&'static str, SocketAddr, SocketAddr)> {
    let (source, destination) = addresses(packet)?;
    let (transport, sport, dport) = match packet.transport.as_ref()? {
        TransportSlice::Tcp(tcp) => ("tcp", tcp.source_port(), tcp.destination_port()),
        TransportSlice::Udp(udp) => ("udp", udp.source_port(), udp.destination_port()),
        _ => return None,
    };
    Some((
        transport,
        SocketAddr::new(source, sport),
        SocketAddr::new(destination, dport),
    ))
}

/// A sliced frame's TCP SYN and ACK flags; `None` when it is not TCP.
pub fn syn(packet: &LaxSlicedPacket<'_>) -> Option<(bool, bool)> {
    match packet.transport.as_ref()? {
        TransportSlice::Tcp(tcp) => Some((tcp.syn(), tcp.ack())),
        _ => None,
    }
}

/// Which end of a flow is its client, from the flow's first frame: `(client, server)`. The end
/// that sent a SYN, else the end a SYN-ACK went to, else the end facing a well-known port (below
/// 1024) from a higher one, else the first frame's source.
pub fn orient(
    source: SocketAddr,
    destination: SocketAddr,
    syn: Option<(bool, bool)>,
) -> (SocketAddr, SocketAddr) {
    match syn {
        Some((true, false)) => (source, destination),
        Some((true, true)) => (destination, source),
        _ if source.port() < 1024 && destination.port() >= 1024 => (destination, source),
        _ => (source, destination),
    }
}

/// A frame's flow key, when it is TCP or UDP over IP.
pub fn key(link: i32, data: &[u8]) -> Option<FlowKey> {
    let packet = slice(link, data)?;
    let (transport, a, b) = endpoints(&packet)?;
    Some(FlowKey::new(transport, a, b))
}

/// The numbers of the frames in a flow, in file order: what a flow selector selects.
pub fn select(reader: impl Read + Send, flow: &FlowKey) -> Result<Vec<u64>, Stop> {
    let mut selected = Vec::new();
    frames(reader, |frame| {
        if key(frame.link, frame.data).as_ref() == Some(flow) {
            selected.push(frame.index);
        }
        true
    })?;
    Ok(selected)
}
