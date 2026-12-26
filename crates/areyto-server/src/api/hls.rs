//! An item converted as it is watched: a playlist of the whole of it and its segments, each made when asked for, and a
//! playlist of the sizes it is given in, where there are several ([`crate::convert`]).
//!
//! A player follows a playlist's relative links with no header of its own, so the item's ticket rides in the path, as
//! it does for a publication's members. Each request is judged anew: once the ticket, its session or its account
//! ended, the next segment is refused.

use axum::body::Body;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};

use super::{
    Answer, ApiError, Path, PathRejection, Shared, State, blocking, escape, item_id, item_ref,
    known, rights,
};
use crate::access::Access;
use crate::convert::{NoSegment, Subject, Viewer, ways};
use crate::tickets::Ticket;

/// The routes, outside the model negotiation: they answer bytes.
pub(super) fn routes() -> axum::Router<Shared> {
    axum::Router::new().route(
        "/api/v1/items/{id}/hls/{ticket}/{way}/{file}",
        axum::routing::get(file),
    )
}

/// The path of `way` of item `id`, a way's name and its playlist's, with `ticket` in it.
pub(super) fn playlist_path(id: &str, ticket: &str, way: &str) -> String {
    let way: Vec<String> = way.split('/').map(escape).collect();
    format!(
        "/api/v1/items/{}/hls/{}/{}",
        item_ref(id),
        escape(ticket),
        way.join("/")
    )
}

/// What a request names under a way: `index.m3u8`, the playlist of its sizes, or `{n}.ts` as the playlist writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    Playlist,
    /// The sizes converted to at most so many lines.
    Sizes(Option<u32>),
    Segment(usize),
}

fn named(file: &str) -> Option<Named> {
    if file == ways::INDEX {
        return Some(Named::Playlist);
    }
    if let Some(most) = ways::sizes_of(file) {
        return Some(Named::Sizes(most));
    }
    let digits = file.strip_suffix(".ts")?;
    let number: usize = digits.parse().ok()?;
    (number.to_string() == digits).then_some(Named::Segment(number))
}

/// Whether the account `ticket` was issued to is still there and may still stream. A directory's account is judged by
/// its sign-in, which the ticket's check looked at.
fn may_still(access: &Access, ticket: &Ticket) -> Result<bool, ApiError> {
    if Access::of_directory(&ticket.person) {
        return Ok(true);
    }
    let who = access
        .by_person(&ticket.person)
        .map_err(|why| super::sign_in::unasked(&why))?;
    Ok(who.is_some_and(|who| access.allows(&who, rights::STREAM)))
}

/// What a request is answered with.
enum Found {
    Playlist(String),
    Segment(Vec<u8>),
    Busy(u64),
}

/// `GET /api/v1/items/{id}/hls/{ticket}/{way}/{file}`: the playlist of a way the item's plan offers, the playlist of
/// the sizes that way is given in, or a segment of it. 404 for any other way, size or segment; 503 with `Retry-After` when as many conversions run as may; 502 when the
/// source or the converter failed.
async fn file(
    State(node): State<Shared>,
    path: Result<Path<(String, String, String, String)>, PathRejection>,
) -> Answer {
    let Path((id, ticket, way, file)) = path?;
    let id = item_id(&id)?;
    let found = blocking(move || {
        let granted = node
            .check_ticket(&ticket, &id)?
            .ok_or(ApiError::Unauthorized)?;
        if !may_still(&node.access, &granted)? {
            return Err(ApiError::Unauthorized);
        }
        let named = named(&file).ok_or_else(|| ApiError::NotFound(file.clone()))?;
        let item = known(&node, &id)?;
        let conversions = node
            .conversions()
            .ok_or_else(|| ApiError::NotFound(format!("way {way} of this item")))?;
        let built = node.built();
        let subject = Subject {
            item: &item,
            providers: built.providers(),
        };
        let answered = match named {
            Named::Sizes(most) => conversions
                .sizes(subject, &way, most)
                .map(|sizes| Found::Playlist(sizes.playlist())),
            Named::Playlist => conversions
                .offer(subject, &way)
                .map(|offer| Found::Playlist(offer.playlist())),
            Named::Segment(number) => conversions.offer(subject, &way).and_then(|offer| {
                let viewer = Viewer {
                    who: granted.session.clone().unwrap_or(ticket),
                    item: id,
                };
                conversions
                    .segment(subject, &offer, number, &viewer)
                    .map(Found::Segment)
            }),
        };
        match answered {
            Ok(found) => Ok(found),
            Err(NoSegment::Busy(after)) => Ok(Found::Busy(after)),
            Err(NoSegment::NotFound(what)) => Err(ApiError::NotFound(what)),
            Err(NoSegment::Failed(why)) => Err(ApiError::Provider(why)),
        }
    })
    .await?;
    let bytes = |body: Body, format: &'static str| {
        let mut response = Response::new(body);
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(format));
        response
    };
    Ok(match found {
        Found::Playlist(text) => bytes(Body::from(text), ways::PLAYLIST),
        Found::Segment(segment) => bytes(Body::from(segment), ways::SEGMENT),
        Found::Busy(after) => {
            let why = "as many conversions run here as may; try again in a moment";
            let mut response = ApiError::Unavailable(why.to_string()).into_response();
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(after));
            response
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_the_playlist_or_a_segment_as_the_playlist_writes_it() {
        assert_eq!(named("index.m3u8"), Some(Named::Playlist));
        assert_eq!(named("sizes.m3u8"), Some(Named::Sizes(None)));
        assert_eq!(named("sizes-720.m3u8"), Some(Named::Sizes(Some(720))));
        assert_eq!(named("0.ts"), Some(Named::Segment(0)));
        assert_eq!(named("120.ts"), Some(Named::Segment(120)));
        for other in [
            "",
            ".ts",
            "01.ts",
            "+1.ts",
            "-1.ts",
            "1.mp4",
            "1",
            "index.m3u",
        ] {
            assert_eq!(named(other), None, "{other}");
        }
    }
}
