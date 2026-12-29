//! Text of a movie box that is not UTF-8, for which mp4-atom refuses the whole box. The box is mended in memory,
//! each mend leaving every box where it was.

use core::ops::Range;

/// How deep the boxes of a movie box are walked.
const DEPTH: usize = 8;

/// The box at `at` of `bytes`: its kind, and where its own bytes lie. None for one that does not stand whole in them.
fn boxed(bytes: &[u8], at: usize) -> Option<([u8; 4], Range<usize>)> {
    let head = bytes.get(at..at.checked_add(8)?)?;
    let kind = [head[4], head[5], head[6], head[7]];
    let (header, size) = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
        0 => (8, bytes.len() - at),
        1 => {
            let long = bytes.get(at + 8..at.checked_add(16)?)?;
            let size = u64::from_be_bytes(long.try_into().ok()?);
            (16, usize::try_from(size).ok()?)
        }
        size => (8, usize::try_from(size).ok()?),
    };
    let end = at.checked_add(size).filter(|end| *end <= bytes.len())?;
    (size >= header).then_some((kind, at + header..end))
}

/// Gives `each` every box among `bytes` and inside those that hold boxes: the box from its header on, its kind and
/// the header's length.
fn walk(bytes: &mut [u8], depth: usize, each: &mut impl FnMut(&mut [u8], [u8; 4], usize)) {
    let mut at = 0;
    while let Some((kind, body)) = boxed(bytes, at) {
        let end = body.end;
        // What stands before the boxes inside: `meta` as ISO writes it has a version and flags, QuickTime's none.
        let inside = match &kind {
            b"trak" | b"mdia" | b"minf" | b"dinf" | b"udta" => Some(0),
            b"meta" if bytes[body.clone()].starts_with(&[0; 4]) => Some(4),
            b"meta" => Some(0),
            b"dref" => Some(8),
            _ => None,
        };
        each(&mut bytes[at..end], kind, body.start - at);
        if depth < DEPTH
            && let Some(skip) = inside
            && let Some(held) = bytes.get_mut(body.start.saturating_add(skip)..body.end)
        {
            walk(held, depth + 1, each);
        }
        at = end;
    }
}

/// Writes `?` over every byte that is not part of a UTF-8 character.
fn utf8(bytes: &mut [u8]) {
    let mut from = 0;
    while let Err(why) = core::str::from_utf8(&bytes[from..]) {
        let at = from + why.valid_up_to();
        let bad = why.error_len().unwrap_or(bytes.len() - at);
        bytes[at..at + bad].fill(b'?');
        from = at + bad;
    }
}

/// Mends the text a box of `kind` holds: a handler's name, a data reference's, a chapter list's titles.
fn mend_box(kind: [u8; 4], body: &mut [u8]) {
    match &kind {
        // Version and flags, a type and a handler, twelve reserved bytes, then the name.
        b"hdlr" => {
            if let Some(name) = body.get_mut(24..) {
                utf8(name);
            }
        }
        b"url " | b"urn " => {
            if let Some(names) = body.get_mut(4..) {
                utf8(names);
            }
        }
        b"chpl" => chapter_titles(body),
        _ => {}
    }
}

/// Nero's chapter list: a version and flags, four bytes more after version 0, a count, then each chapter's start
/// and its title behind the title's length.
fn chapter_titles(body: &mut [u8]) {
    let mut at = match body.first() {
        Some(0) => 4,
        _ => 8,
    };
    let Some(count) = body.get(at).copied() else {
        return;
    };
    at += 1;
    for _ in 0..count {
        let Some(length) = body.get(at + 8).map(|n| usize::from(*n)) else {
            return;
        };
        let Some(title) = body.get_mut(at + 9..at + 9 + length) else {
            return;
        };
        utf8(title);
        at += 9 + length;
    }
}

/// Writes the names and titles among a movie box's bytes in UTF-8.
pub(crate) fn mend(movie: &mut [u8]) {
    walk(movie, 0, &mut |boxed, kind, header| {
        mend_box(kind, &mut boxed[header..]);
    });
}

/// Makes every `udta` and `meta` box among a movie box's bytes free space, which is passed over. Whether there was
/// one.
pub(crate) fn drop_user_data(movie: &mut [u8]) -> bool {
    let mut dropped = false;
    walk(movie, 0, &mut |boxed, kind, _| {
        if matches!(&kind, b"udta" | b"meta") {
            boxed[4..8].copy_from_slice(b"free");
            dropped = true;
        }
    });
    dropped
}
