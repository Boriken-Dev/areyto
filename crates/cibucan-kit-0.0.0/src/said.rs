//! What a process says on its standard error, read to its end whatever bytes it is made of.

use alloc::string::String;
use alloc::vec::Vec;
use std::io::{BufRead, BufReader, Read};

/// The most of one line kept, in bytes; the rest of a longer line is read and left out.
pub const LINE_BYTES: usize = 64 * 1024;

/// Hands each line `from` gives to `each`, without its end, until `from` ends or fails. A byte that is no UTF-8 becomes
/// U+FFFD: reading goes on, since a process whose standard error nobody reads fails or stops when it says more.
pub fn each_line(from: impl Read, mut each: impl FnMut(&str)) {
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    loop {
        let (used, ended) = match from.fill_buf() {
            Ok([]) => break,
            Ok(bytes) => {
                let end = bytes.iter().position(|byte| *byte == b'\n');
                let said = &bytes[..end.unwrap_or(bytes.len())];
                let room = LINE_BYTES.saturating_sub(line.len()).min(said.len());
                line.extend_from_slice(&said[..room]);
                (said.len() + usize::from(end.is_some()), end.is_some())
            }
            Err(why) if why.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        from.consume(used);
        if ended {
            tell(&mut line, &mut each);
        }
    }
    if !line.is_empty() {
        tell(&mut line, &mut each);
    }
}

fn tell(line: &mut Vec<u8>, each: &mut impl FnMut(&str)) {
    let text = String::from_utf8_lossy(line);
    each(text.strip_suffix('\r').unwrap_or(&text));
    line.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(bytes: &[u8]) -> Vec<String> {
        let mut said = Vec::new();
        each_line(bytes, |line| said.push(line.into()));
        said
    }

    #[test]
    fn a_line_that_is_not_text_does_not_end_the_others() {
        assert_eq!(
            lines(b"one\r\n\xff two\n\nlast"),
            ["one", "\u{fffd} two", "", "last"]
        );
        assert!(lines(b"").is_empty());
    }

    #[test]
    fn a_line_without_end_is_kept_to_a_bound_and_the_next_is_whole() {
        let mut bytes = alloc::vec![b'a'; 3 * LINE_BYTES];
        bytes.extend_from_slice(b"\nnext\n");
        let said = lines(&bytes);
        assert_eq!((said[0].len(), said[1].as_str()), (LINE_BYTES, "next"));
    }
}
