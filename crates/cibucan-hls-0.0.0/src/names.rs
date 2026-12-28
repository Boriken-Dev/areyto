//! What each name is: the outlet's answer.

use alloc::string::{String, ToString};

use cibucan::error;
use cibucan::guatiao::Provider;
use cibucan::guatiao::library::{Object, ProviderError};
use cibucan::outlet::{Answer, Asked, Item, Listing, Outlet, OutletInfo, Pieces, Rendition};
use cibucan_media::outlets::{
    self, Cuts, File, essence, extension, folder, read_file, read_number,
};

use crate::lists::{in_parts, listed, master, part_target, playlist};
use crate::{ALSO, ENTRY, FORMAT, TAKES};

/// The HLS outlet. It keeps nothing: every answer comes from the listing it is lent.
#[derive(Debug, Default, Provider)]
#[provider(Outlet, crate = ::cibucan::guatiao, id = "cibucan_hls", name = "HLS")]
pub struct HlsOutlet;

/// What a player that has a playlist says of the one it wants next: a piece, and with it a part of it.
type Wanted = (u64, Option<u32>);

/// `_HLS_msn` and `_HLS_part` of a query. `Err` for one that asks nothing that can be answered: a part with no piece,
/// a number that is none, either of them twice.
fn wanted(query: Option<&str>) -> Result<Option<Wanted>, ()> {
    let (mut piece, mut part) = (None, None);
    for pair in query.unwrap_or_default().split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let slot = match name {
            "_HLS_msn" => &mut piece,
            "_HLS_part" => &mut part,
            _ => continue,
        };
        if slot.replace(read_number(value).ok_or(())?).is_some() {
            return Err(());
        }
    }
    match (piece, part) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err(()),
        (Some(piece), None) => Ok(Some((piece, None))),
        (Some(piece), Some(part)) => Ok(Some((piece, Some(u32::try_from(part).map_err(|_| ())?)))),
    }
}

/// What a blocking reload comes to.
enum Reload {
    /// The playlist has what was wanted.
    Listed,
    /// It has not yet: the same is to be asked once this is.
    Later(u64, Option<u32>),
    /// It is further ahead than a player of this playlist could know of.
    Refused,
}

/// Whether the playlist of `pieces` has `wanted`, as the format says a server decides it.
fn reload(pieces: &Pieces, parts: bool, (mut number, mut part): Wanted) -> Reload {
    let making = pieces.making.as_ref().filter(|_| parts);
    let last = pieces.pieces.last();
    let next = match (last, making) {
        (Some(last), _) => last.number.saturating_add(1),
        (None, Some(making)) => making.number,
        (None, None) => return Reload::Refused,
    };
    if number > next.saturating_add(1) {
        return Reload::Refused;
    }
    if !parts {
        part = None;
    }
    if number < next {
        // A part past a whole piece's last is the first part of the one after it.
        let past = last.is_some_and(|last| {
            last.number == number && part.is_some_and(|part| part as usize >= last.parts.len())
        });
        if !past {
            return Reload::Listed;
        }
        (number, part) = (next, Some(0));
    }
    let made = making.filter(|making| making.number == number);
    let made_parts = made.map_or(0, |making| making.parts.len());
    if number == next
        && let Some(wanted) = part
    {
        if (wanted as usize) < made_parts {
            return Reload::Listed;
        }
        if made.is_some_and(|making| making.full) {
            return Reload::Later(number.saturating_add(1), Some(0));
        }
        // No further past the last part than the format lets a player be: three seconds of parts, three at least.
        let target = part_target(pieces);
        let ahead = if target < 1000 {
            3000u64.div_ceil(target)
        } else {
            3
        };
        if u64::from(wanted) >= (made_parts as u64).saturating_add(ahead) {
            return Reload::Refused;
        }
    }
    Reload::Later(number, part)
}

/// What the file `file` of `rendition` is.
fn piece(
    listing: &mut Object<dyn Listing>,
    item: &Item,
    rendition: &Rendition,
    file: &str,
) -> Result<Answer, ProviderError> {
    let Some(extension) = extension(&essence(&rendition.format)) else {
        return Ok(Answer::Missing);
    };
    let Some(file) = read_file(file, extension) else {
        return Ok(Answer::Missing);
    };
    let rendition = rendition.id.clone();
    if file == File::Start {
        return Ok(Answer::Start { rendition });
    }
    let pieces = listing.pieces(&rendition)?;
    let listed = |number| pieces.pieces.iter().find(|p| p.number == number);
    let answer = |piece, part| Answer::Piece {
        rendition: rendition.clone(),
        piece,
        part,
    };
    let later = |piece, part| Answer::Later {
        rendition: rendition.clone(),
        piece,
        part: Some(part),
    };
    Ok(match file {
        File::Piece(number) if listed(number).is_some() => answer(number, None),
        File::Part(number, part) if in_parts(item, &pieces) => {
            if let Some(whole) = listed(number) {
                return Ok(if (part as usize) < whole.parts.len() {
                    answer(number, Some(part))
                } else {
                    Answer::Missing
                });
            }
            if pieces.ended {
                return Ok(Answer::Missing);
            }
            // Not whole: a part of the one being made, the one a playlist named before it exists, or the first of the
            // piece after.
            let next = pieces.pieces.last().map(|p| p.number.saturating_add(1));
            match &pieces.making {
                Some(making) if making.number == number => {
                    match (part as usize).cmp(&making.parts.len()) {
                        core::cmp::Ordering::Less => answer(number, Some(part)),
                        core::cmp::Ordering::Equal => later(number, part),
                        core::cmp::Ordering::Greater => Answer::Missing,
                    }
                }
                Some(making) if part == 0 && number == making.number.saturating_add(1) => {
                    later(number, part)
                }
                None if part == 0 && next == Some(number) => later(number, part),
                _ => Answer::Missing,
            }
        }
        _ => Answer::Missing,
    })
}

/// The media playlist of `rendition`, when it has what `query` wants of it.
fn media(
    listing: &mut Object<dyn Listing>,
    item: &Item,
    rendition: &str,
    query: Option<&str>,
) -> Result<Answer, ProviderError> {
    let mut cuts = Cuts::new();
    for one in listed(item) {
        cuts.insert(one.id.clone(), listing.pieces(&one.id)?);
    }
    let Some(pieces) = cuts.get(rendition) else {
        return Ok(Answer::Missing);
    };
    // A list that will not change is answered whatever a player says it wants of it.
    if item.live && !pieces.ended {
        let Ok(wanted) = wanted(query) else {
            return Ok(Answer::Missing);
        };
        let parts = in_parts(item, pieces);
        match wanted.map(|wanted| reload(pieces, parts, wanted)) {
            Some(Reload::Later(piece, part)) => {
                return Ok(Answer::Later {
                    rendition: rendition.to_string(),
                    piece,
                    part,
                });
            }
            Some(Reload::Refused) => return Ok(Answer::Missing),
            Some(Reload::Listed) | None => {}
        }
    }
    Ok(match playlist(item, rendition, &cuts) {
        Some(body) => text(body),
        None => Answer::Missing,
    })
}

fn text(body: String) -> Answer {
    Answer::Text {
        format: FORMAT.to_string(),
        body,
        keep_ms: 0,
    }
}

impl Outlet for HlsOutlet {
    fn describe(&self) -> Result<OutletInfo, ProviderError> {
        Ok(OutletInfo {
            id: "cibucan_hls".to_string(),
            title: "HLS".to_string(),
            format: FORMAT.to_string(),
            also: ALSO.map(ToString::to_string).to_vec(),
            entry: ENTRY.to_string(),
            takes: TAKES.map(ToString::to_string).to_vec(),
            live: true,
            whole: true,
            options: None,
        })
    }

    fn answer(
        &self,
        mut listing: Object<dyn Listing>,
        asked: Asked,
    ) -> Result<Answer, ProviderError> {
        if let Some(option) = asked.options.iter().next() {
            return Err(error::bad_value(option.key()));
        }
        let item = listing.item()?;
        let listed = listed(&item);
        let Some(first) = listed.first() else {
            return Err(error::unsupported(
                "no rendition of this item is in a format HLS takes",
            ));
        };
        let only = listed.len() == 1;
        if asked.name == ENTRY {
            return if only {
                media(&mut listing, &item, &first.id, asked.query.as_deref())
            } else {
                master(&item).map(text)
            };
        }
        let Some((of, file)) = outlets::split(&asked.name) else {
            return Ok(Answer::Missing);
        };
        let Some(rendition) = listed.iter().find(|r| folder(&r.id) == of) else {
            return Ok(Answer::Missing);
        };
        if file == ENTRY {
            // The only rendition's playlist is the entry, and has no other name.
            return if only {
                Ok(Answer::Missing)
            } else {
                media(&mut listing, &item, &rendition.id, asked.query.as_deref())
            };
        }
        piece(&mut listing, &item, rendition, file)
    }
}
