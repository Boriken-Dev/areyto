//! Finding packet boundaries in bytes that may start anywhere.

/// The byte every transport stream packet starts with.
pub const SYNC_BYTE: u8 = 0x47;

/// The packet sizes in use: plain, with a four-byte timecode (M2TS), and
/// with sixteen bytes of forward error correction.
pub const PACKET_SIZES: [usize; 3] = [188, 192, 204];

/// How many consecutive packets make the answer as good as certain.
const CERTAIN_PACKETS: usize = 5;

/// Where packets are in a run of bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sync {
    /// The offset of the first sync byte that starts a run.
    pub offset: usize,
    /// The distance from one sync byte to the next.
    pub packet_size: usize,
    /// How many consecutive sync bytes were found at that spacing.
    pub packets: usize,
}

impl Sync {
    /// How sure this is, 0 to 100. A sync byte alone proves little: `0x47`
    /// is an ordinary byte, so the answer is only trusted once it repeats.
    pub fn confidence(&self) -> u32 {
        match self.packets {
            0 | 1 => 10,
            packets if packets >= CERTAIN_PACKETS => 100,
            packets => (packets * 100 / CERTAIN_PACKETS) as u32,
        }
    }
}

/// Finds the packet boundaries in `bytes`, or `None` when no sync byte
/// repeats at any known packet size.
///
/// Of the candidates, the longest run wins; between equal runs, the
/// smallest packet size and then the earliest offset.
pub fn find_sync(bytes: &[u8]) -> Option<Sync> {
    let mut best: Option<Sync> = None;
    for packet_size in PACKET_SIZES {
        for offset in 0..packet_size.min(bytes.len()) {
            let packets = bytes[offset..]
                .iter()
                .step_by(packet_size)
                .take_while(|byte| **byte == SYNC_BYTE)
                .count();
            if packets >= 2 && best.is_none_or(|best| packets > best.packets) {
                best = Some(Sync {
                    offset,
                    packet_size,
                    packets,
                });
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(packet_size: usize, packets: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        for _ in 0..packets {
            bytes.push(SYNC_BYTE);
            bytes.resize(bytes.len() + packet_size - 1, 0xff);
        }
        bytes
    }

    #[test]
    fn packets_are_found_from_the_first_byte() {
        let sync = find_sync(&stream(188, 10)).expect("a transport stream");
        assert_eq!((sync.offset, sync.packet_size, sync.packets), (0, 188, 10));
        assert_eq!(sync.confidence(), 100);
    }

    #[test]
    fn packets_are_found_when_the_bytes_start_mid_packet() {
        let mut bytes = vec![0x00, 0x47, 0x12];
        bytes.extend(stream(188, 6));
        let sync = find_sync(&bytes).expect("a transport stream");
        assert_eq!((sync.offset, sync.packet_size), (3, 188));
    }

    #[test]
    fn the_longer_packet_sizes_are_told_apart() {
        for size in [192, 204] {
            let sync = find_sync(&stream(size, 8)).expect("a transport stream");
            assert_eq!((sync.offset, sync.packet_size), (0, size));
        }
    }

    #[test]
    fn a_short_run_is_reported_with_less_confidence() {
        let sync = find_sync(&stream(188, 2)).expect("two packets");
        assert_eq!(sync.confidence(), 40);
    }

    #[test]
    fn bytes_that_are_not_a_transport_stream_are_not_one() {
        assert_eq!(
            find_sync(b"#EXTM3U\n#EXTINF:-1,One\nhttp://example/1\n"),
            None
        );
        assert_eq!(find_sync(&[]), None);
        assert_eq!(find_sync(&[SYNC_BYTE]), None);
    }
}
