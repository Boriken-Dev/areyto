//! What a cartridge or disc image's own header says: its platform, internal title and product code. Each format is
//! known by bytes its console checks at boot (Nintendo's logo, a disc's magic word, Sega's `TMR SEGA`), never by the
//! file's name.

/// What a header says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    /// The header's format: `ines`, `gb`, `gba`, `nds`, `n64`, `wii`, `gc`, `wbfs`, `sms`, `md`.
    pub format: &'static str,
    /// The platform's id in [`PLATFORMS`](crate::PLATFORMS).
    pub platform: &'static str,
    /// The title the maker wrote in the header.
    pub title: Option<String>,
    /// The product or game code: `AXVE`, `NSME`.
    pub code: Option<String>,
    /// The maker's code.
    pub maker: Option<String>,
    /// The iNES mapper number.
    pub mapper: Option<u16>,
}

/// How many first bytes [`read`] looks at: enough for the Master System's header at `0x7FF0`.
pub const HEAD: usize = 0x8000;

/// Nintendo's logo, as a Game Boy cartridge carries it at `0x104`.
const GB_LOGO: [u8; 8] = [0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B];
/// The start of Nintendo's logo as the Game Boy Advance (at `0x04`) and DS (at `0xC0`) carry it.
const ARM_LOGO: [u8; 8] = [0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21];

fn at(head: &[u8], offset: usize, len: usize) -> Option<&[u8]> {
    head.get(offset..offset + len)
}

/// Printable ASCII, trimmed of padding; none when nothing is left.
fn text(bytes: &[u8]) -> Option<String> {
    let s: String = bytes
        .iter()
        .take_while(|b| **b != 0)
        .map(|b| {
            if b.is_ascii_graphic() || *b == b' ' {
                *b as char
            } else {
                ' '
            }
        })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}

fn ines(head: &[u8]) -> Option<Header> {
    if at(head, 0, 4)? != b"NES\x1a" {
        return None;
    }
    let (six, seven) = (*head.get(6)?, *head.get(7)?);
    Some(Header {
        format: "ines",
        platform: "nes",
        mapper: Some(u16::from(six >> 4) | u16::from(seven & 0xF0)),
        ..Header::default()
    })
}

fn game_boy(head: &[u8]) -> Option<Header> {
    if at(head, 0x104, 8)? != GB_LOGO {
        return None;
    }
    let cgb = *head.get(0x143)?;
    let color = cgb == 0x80 || cgb == 0xC0;
    // A colour cartridge's title is 11 bytes, then a 4-byte product code; an older one's is 16.
    let (title, code) = if color {
        (text(at(head, 0x134, 11)?), text(at(head, 0x13F, 4)?))
    } else {
        (text(at(head, 0x134, 16)?), None)
    };
    Some(Header {
        format: "gb",
        platform: if color { "gbc" } else { "gb" },
        title,
        code: code.filter(|c| c.len() == 4 && c.bytes().all(|b| b.is_ascii_alphanumeric())),
        maker: text(at(head, 0x144, 2)?).filter(|m| m != "00"),
        ..Header::default()
    })
}

fn advance(head: &[u8]) -> Option<Header> {
    if at(head, 0x04, 8)? != ARM_LOGO {
        return None;
    }
    Some(Header {
        format: "gba",
        platform: "gba",
        title: text(at(head, 0xA0, 12)?),
        code: text(at(head, 0xAC, 4)?),
        maker: text(at(head, 0xB0, 2)?),
        ..Header::default()
    })
}

fn ds(head: &[u8]) -> Option<Header> {
    if at(head, 0xC0, 8)? != ARM_LOGO {
        return None;
    }
    Some(Header {
        format: "nds",
        platform: "nds",
        title: text(at(head, 0x00, 12)?),
        code: text(at(head, 0x0C, 4)?),
        maker: text(at(head, 0x10, 2)?),
        ..Header::default()
    })
}

fn n64(head: &[u8]) -> Option<Header> {
    let first = at(head, 0, 0x40)?;
    // Big-endian (`.z64`), byte-swapped (`.v64`) or word-swapped little-endian (`.n64`).
    let order: fn(usize) -> usize = match first.get(0..4)? {
        [0x80, 0x37, 0x12, 0x40] => |i| i,
        [0x37, 0x80, 0x40, 0x12] => |i| i ^ 1,
        [0x40, 0x12, 0x37, 0x80] => |i| (i & !3) | (3 - (i & 3)),
        _ => return None,
    };
    let big: Vec<u8> = (0..0x40).map(|i| first[order(i)]).collect();
    Some(Header {
        format: "n64",
        platform: "n64",
        title: text(&big[0x20..0x34]),
        code: text(&big[0x3B..0x3F]),
        ..Header::default()
    })
}

fn sega_8bit(head: &[u8]) -> Option<Header> {
    let base = [0x7FF0, 0x3FF0, 0x1FF0]
        .into_iter()
        .find(|b| at(head, *b, 8) == Some(b"TMR SEGA"))?;
    // The region code's high nibble: 3 and 4 are the Master System, 5 to 7 the Game Gear.
    let region = head.get(base + 0xF)? >> 4;
    let platform = if (5..=7).contains(&region) {
        "gg"
    } else {
        "sms"
    };
    Some(Header {
        format: "sms",
        platform,
        ..Header::default()
    })
}

fn mega_drive(head: &[u8]) -> Option<Header> {
    if at(head, 0x100, 4)? != b"SEGA" {
        return None;
    }
    let overseas = text(at(head, 0x150, 48)?);
    Some(Header {
        format: "md",
        platform: "md",
        title: overseas.or(text(at(head, 0x120, 48)?)),
        code: text(at(head, 0x180, 14)?),
        ..Header::default()
    })
}

/// A Wii or GameCube disc, as it is or as the first disc of a WBFS file.
fn disc(head: &[u8]) -> Option<Header> {
    let packed = at(head, 0, 4)? == b"WBFS";
    // A WBFS file's first sector is its own; the disc's header begins the second. Byte 8 is the sector's power of two.
    let base = if packed {
        1usize.checked_shl(u32::from(*head.get(8)?))?
    } else {
        0
    };
    let disc = head.get(base..)?;
    let platform = if at(disc, 0x18, 4)? == [0x5D, 0x1C, 0x9E, 0xA3] {
        "wii"
    } else if at(disc, 0x1C, 4)? == [0xC2, 0x33, 0x9F, 0x3D] {
        "gc"
    } else {
        return None;
    };
    Some(Header {
        format: if packed { "wbfs" } else { platform },
        platform,
        title: text(at(disc, 0x20, 64)?),
        code: text(at(disc, 0, 4)?),
        maker: text(at(disc, 4, 2)?),
        ..Header::default()
    })
}

/// The header at the start of `head`, a cartridge or disc image's first bytes (at most [`HEAD`] are looked at).
pub fn read(head: &[u8]) -> Option<Header> {
    ines(head)
        .or_else(|| game_boy(head))
        .or_else(|| advance(head))
        .or_else(|| ds(head))
        .or_else(|| n64(head))
        .or_else(|| disc(head))
        .or_else(|| mega_drive(head))
        .or_else(|| sega_8bit(head))
}
