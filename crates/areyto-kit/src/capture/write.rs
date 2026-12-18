//! Captures written: pcapng blocks and legacy pcap records, little-endian with nanosecond times,
//! for a slice of a capture or a capture streamed again.

use super::Frame;

/// A pcapng block of `kind` around `body`, which is already padded to four bytes.
fn block(out: &mut Vec<u8>, kind: u32, body: &[u8]) {
    let length = u32::try_from(12 + body.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(&length.to_le_bytes());
}

/// A pcapng section header block, little-endian, its length unstated.
pub fn section_header(out: &mut Vec<u8>) {
    let mut body = Vec::with_capacity(16);
    body.extend_from_slice(&0x1A2B_3C4D_u32.to_le_bytes());
    body.extend_from_slice(&1u16.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    // The section's length is not stated.
    body.extend_from_slice(&(-1i64).to_le_bytes());
    block(out, 0x0A0D_0D0A, &body);
}

/// A pcapng interface description block for `link`, with nanosecond times.
pub fn interface(out: &mut Vec<u8>, link: u16) {
    let mut body = Vec::with_capacity(20);
    body.extend_from_slice(&link.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    // if_tsresol: nanoseconds, then the end of the options.
    body.extend_from_slice(&[9, 0, 1, 0, 9, 0, 0, 0, 0, 0, 0, 0]);
    block(out, 1, &body);
}

/// A pcapng enhanced packet block of `frame` on the output interface `interface`; a frame
/// with no time is written at 0.
pub fn packet(out: &mut Vec<u8>, interface: u32, frame: &Frame<'_>) {
    let nanos = frame.at.map_or(0, |(s, n)| {
        u64::try_from(s)
            .unwrap_or(0)
            .saturating_mul(1_000_000_000)
            .saturating_add(u64::from(n))
    });
    let captured = u32::try_from(frame.data.len()).unwrap_or(u32::MAX);
    let mut body = Vec::with_capacity(20 + frame.data.len() + 3);
    body.extend_from_slice(&interface.to_le_bytes());
    body.extend_from_slice(&u32::try_from(nanos >> 32).unwrap_or(0).to_le_bytes());
    body.extend_from_slice(
        &u32::try_from(nanos & 0xFFFF_FFFF)
            .unwrap_or(0)
            .to_le_bytes(),
    );
    body.extend_from_slice(&captured.to_le_bytes());
    body.extend_from_slice(&frame.original.max(captured).to_le_bytes());
    body.extend_from_slice(frame.data);
    body.resize(body.len().next_multiple_of(4), 0);
    block(out, 6, &body);
}

/// A legacy pcap record of `frame`, its time in nanoseconds; a frame with no time is written at 0.
pub fn legacy_record(out: &mut Vec<u8>, frame: &Frame<'_>) {
    let (seconds, nanos) = frame.at.unwrap_or((0, 0));
    let captured = u32::try_from(frame.data.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&u32::try_from(seconds).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(&nanos.to_le_bytes());
    out.extend_from_slice(&captured.to_le_bytes());
    out.extend_from_slice(&frame.original.max(captured).to_le_bytes());
    out.extend_from_slice(frame.data);
}

/// A legacy pcap file header, little-endian with nanosecond times, for `link`.
pub fn legacy_header(out: &mut Vec<u8>, link: i32) {
    // The nanosecond magic, little-endian.
    out.extend_from_slice(&0xA1B2_3C4D_u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&262_144u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(link).unwrap_or(0).to_le_bytes());
}
