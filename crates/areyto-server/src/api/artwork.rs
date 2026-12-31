//! Items' pictures: `GET /api/v1/items/{ref}/artwork/{role}?edge=N`, and the roles an answered item lists in `art`.
//! `&chapter=N` asks `thumb` of the item's chapter `N` alone, counted from 0: the one a person set, drawn by an output
//! from their time; else one its metadata names of that slice; else one an output draws of the chapter. `PUT`
//! `{position_ms}` and `DELETE` on the same path set and take back a person's, with `edit_metadata`.
//!
//! A role's picture is its metadata's (the most preferred layer naming one), else, for `thumb`, its content type's
//! thumbnail, a container's being one of its members'; what the type does not draw itself (`unsupported`) is asked of
//! the item's outputs, which are lent this node's converters, at [`DEFAULT_EDGE`] at most. It is fitted to the edge
//! asked, rounded up to one of [`EDGES`], and kept under the node's artwork folder as `<k>/<key>.jpg` or `.png` (`<k>`
//! the key's first two characters). The key digests the item, the role, the edge and what the picture is made from (the
//! item's source stamp, the provider and its key for the picture, or the content type), so a changed entry makes a new
//! one; it is also the picture's `ETag`. A thumbnail that cannot be made
//! leaves `<key>.none` under a key without the edge, and is not tried again until the entry changes; one this node
//! merely has nothing to make with leaves none, since a converter may be installed later.

extern crate alloc;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};
use std::path::{Path, PathBuf};

use areyto_api::error;
use areyto_api::facets::Selector;
use areyto_api::formats;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Status};
use areyto_api::models::Image;
use areyto_api::names::art::{BACKDROP, THUMB};
use areyto_api::names::selector;
use areyto_api::shape::structure::CONTAINER;
use areyto_core::art::{self, Named};
use areyto_core::registry::Providers;
use areyto_core::{Item, Store as _};
use axum::body::Body;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path as Segments, Query as Params, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use sha2::{Digest as _, Sha256};

use super::personal::person_key;
use super::{
    Answer, Asked as Auth, Model, Person, Shared, blocking, item_id, item_ref, known, may_read,
};
use crate::error::ApiError;
use crate::node::{Audience, Built, Happening, Node};
use crate::output::{Asker, Waiting};

/// The edges a picture is made at, in pixels on its longer side: an edge asked is rounded up to the next, and one past
/// the last is the last.
pub const EDGES: [u32; 6] = [64, 128, 256, 512, 1024, 2048];

/// The edge when none is asked.
pub const DEFAULT_EDGE: u32 = 512;

/// How long a client may keep a picture before asking again, in seconds: a day. Asking again is cheap, the `ETag`
/// being worked out without the picture, and a 304 carries no bytes.
pub const KEPT_FOR: u64 = 24 * 3600;

/// How many of a container's members are tried for a picture to stand for it.
pub const MOST_TRIED: usize = 4;

/// The formats every browser draws.
pub(super) const DRAWN: [&str; 2] = [formats::JPEG, formats::PNG];

/// The roles an item lacking one shows from the container it is in: a series' backdrop stands behind its episodes.
const INHERITED: [&str; 1] = [BACKDROP];

/// How many containers up such a picture is looked for.
const INHERITED_FROM: usize = 3;

/// Raised when pictures are made differently, so those kept are made again.
const MAKING: &str = "1";

/// Raised when more thumbnails can be made, so those that could not are tried again.
const TRIED: &str = "3";

/// The edge a picture is made at for `asked`: [`DEFAULT_EDGE`] when not given, else the first of [`EDGES`] at least
/// as large, at most the last.
pub fn edge(asked: Option<u32>) -> u32 {
    let asked = asked.unwrap_or(DEFAULT_EDGE);
    EDGES
        .iter()
        .copied()
        .find(|e| *e >= asked)
        .unwrap_or(EDGES[EDGES.len() - 1])
}

/// What a role's picture is made from.
enum Origin {
    /// The picture a metadata layer names.
    Metadata(Named),
    /// The item's content type's thumbnail.
    Type,
    /// A slice of the item, drawn by one of its outputs.
    Slice(Selector),
}

impl Origin {
    /// What tells it apart among an item's pictures.
    fn parts<'a>(&'a self, item: &'a Item) -> Vec<&'a str> {
        match self {
            Origin::Metadata(named) => {
                let mut parts = vec!["metadata", &named.provider, &named.art.key];
                if let Some(slice) = &named.art.slice {
                    parts.extend([slice.kind.as_str(), slice.value.as_str()]);
                }
                parts
            }
            Origin::Type => vec!["type", &item.content_type],
            Origin::Slice(slice) => vec!["slice", &item.content_type, &slice.kind, &slice.value],
        }
    }
}

/// Lowercase hex of the first half of the SHA-256 of `parts`, each ended by a zero byte.
fn digest(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    areyto_kit::hex(&hasher.finalize()[..16])
}

fn stamp(item: &Item) -> &str {
    item.source.as_ref().map_or("", |s| s.stamp.as_str())
}

/// The key a picture of `item` in `role` at `edge` made from `origin` is kept under.
fn key(item: &Item, role: &str, edge: u32, origin: &Origin) -> String {
    let edge = edge.to_string();
    let mut parts = vec![MAKING, &item.id, role, &edge, stamp(item)];
    parts.extend(origin.parts(item));
    digest(&parts)
}

/// Where the mark that `item`'s thumbnail could not be made from `origin` is kept.
fn failed_mark(dir: &Path, item: &Item, origin: &Origin) -> PathBuf {
    let mut parts = vec![TRIED, &item.id, THUMB, stamp(item)];
    parts.extend(origin.parts(item));
    kept(dir, &digest(&parts), "none")
}

fn kept(dir: &Path, key: &str, extension: &str) -> PathBuf {
    dir.join(&key[..2]).join(format!("{key}.{extension}"))
}

/// Whether `item`'s thumbnail could not be made from `origin` before.
fn has_failed(dir: Option<&Path>, item: &Item, origin: &Origin) -> bool {
    dir.is_some_and(|dir| failed_mark(dir, item, origin).exists())
}

/// Whether `item` may show a thumbnail its type makes: the type makes them, the item has bytes, and its type did not
/// fail to make one from them.
fn thumbnail_kept(providers: &Providers, dir: Option<&Path>, item: &Item) -> bool {
    art::thumbnails(providers, item) && !has_failed(dir, item, &Origin::Type)
}

/// Whether `item` may show a member's thumbnail as its own: a container whose type makes them. Which member has one is
/// looked at when the picture is asked for.
fn stands_in(providers: &Providers, item: &Item) -> bool {
    item.source.is_none()
        && item.shape.structure == CONTAINER
        && providers
            .content_type(&item.content_type)
            .is_some_and(|t| t.info.thumbnails)
}

/// The members of a container whose thumbnail may stand for it, at most [`MOST_TRIED`], those in a format every
/// browser draws first: such a one is the quickest to fit, and a raw beside it may not be readable at all.
fn standing_in(providers: &Providers, dir: Option<&Path>, members: Vec<Item>) -> Vec<Item> {
    let mut able: Vec<Item> = members
        .into_iter()
        .filter(|m| thumbnail_kept(providers, dir, m))
        .collect();
    able.sort_by_key(|m| !m.format.as_deref().is_some_and(|f| DRAWN.contains(&f)));
    able.truncate(MOST_TRIED);
    able
}

/// `item` as the API answers it: `art` its metadata's roles, and `thumb` when its type may make one, or one of a
/// container's members.
pub(super) fn answered(node: &Node, providers: &Providers, mut item: Item) -> Item {
    if !item.art.iter().any(|r| r == THUMB)
        && (thumbnail_kept(providers, node.artwork_dir().as_deref(), &item)
            || stands_in(providers, &item))
    {
        item.art.push(THUMB.to_string());
    }
    item
}

/// The nearest container above `item` whose metadata names a picture of `role`, with it, for a role in [`INHERITED`].
///
/// # Errors
///
/// When the store fails.
pub(super) fn inherited(
    node: &Node,
    providers: &Providers,
    item: &Item,
    role: &str,
) -> Result<Option<(Item, Named)>, ApiError> {
    if !INHERITED.contains(&role) {
        return Ok(None);
    }
    let mut parent = item.parent.clone();
    for _ in 0..INHERITED_FROM {
        let Some(id) = parent else { break };
        let Some(up) = node.store().item(&id)? else {
            break;
        };
        if up.art.iter().any(|r| r == role)
            && let Some(library) = &up.library
        {
            let library = node.library(library)?;
            if let Some(named) = art::named(&*node.store(), providers, &library, &up.id, role)? {
                return Ok(Some((up, named)));
            }
        }
        parent = up.parent.clone();
    }
    Ok(None)
}

/// The roles of [`INHERITED`] `item` shows from a container above it, for its detail.
pub(super) fn inherits(
    node: &Node,
    providers: &Providers,
    item: &mut Item,
) -> Result<(), ApiError> {
    for role in INHERITED {
        if !item.art.iter().any(|r| r == role) && inherited(node, providers, item, role)?.is_some()
        {
            item.art.push(role.to_string());
        }
    }
    Ok(())
}

/// Pictures written by this process, naming each partial file apart.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `path` whole: into a file beside it, then renamed, so a reader never sees half.
fn keep(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let partial = path.with_extension(format!("{}-{n}.part", std::process::id()));
    std::fs::write(&partial, bytes)?;
    std::fs::rename(&partial, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })
}

/// The query: `edge`, the longer side wanted, in pixels, and `chapter`, the chapter whose picture is, from 0.
#[derive(Debug, Default, serde::Deserialize)]
pub(super) struct Asked {
    edge: Option<u32>,
    chapter: Option<usize>,
    ticket: Option<String>,
}

/// Whether `If-None-Match` names `etag`.
fn matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|tag| tag.trim().trim_start_matches("W/"))
        .any(|tag| tag == etag || tag == "*")
}

fn picture(status: StatusCode, mime: Option<&str>, etag: &str, bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    if let Some(mime) = mime.and_then(|m| HeaderValue::from_str(m).ok()) {
        headers.insert(header::CONTENT_TYPE, mime);
    }
    if let Ok(etag) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, etag);
    }
    if let Ok(lasts) = HeaderValue::from_str(&format!("private, max-age={KEPT_FOR}")) {
        headers.insert(header::CACHE_CONTROL, lasts);
    }
    response
}

/// The picture already kept under `key`, with its format.
fn kept_picture(dir: &Path, key: &str) -> Option<(&'static str, Vec<u8>)> {
    [("jpg", "image/jpeg"), ("png", "image/png")]
        .into_iter()
        .find_map(|(extension, mime)| {
            std::fs::read(kept(dir, key, extension))
                .ok()
                .map(|bytes| (mime, bytes))
        })
}

/// The picture `origin` names, made from what its provider or type answers and fitted to `edge`. What a service sends
/// is waited for before a turn at drawing is taken, so a slow one holds up nobody's thumbnails. What an output makes for
/// a card is at most [`DEFAULT_EDGE`], whatever is asked: past it a converter may have to read the whole file.
fn made(
    making: &Making<'_>,
    item: &Item,
    origin: &Origin,
    edge: u32,
) -> Result<Image, ProviderError> {
    let (providers, drawing) = (making.built.providers(), making.node.drawing());
    let (image, _turn) = match origin {
        Origin::Metadata(named) => {
            let mut named = named.clone();
            named.art.edge = Some(edge);
            let image = art::picture(providers, item, &named)?;
            (image, drawing.turn())
        }
        Origin::Type => {
            let turn = drawing.turn();
            let image = match art::thumbnail(providers, item, edge) {
                Err(why) if why.status == Status::GUATIAO_ERR_UNSUPPORTED => {
                    let asker = making.asker.clone();
                    let edge = edge.min(DEFAULT_EDGE);
                    super::outputs::drawn(making.node, making.built, item, None, edge, asker)?
                        .ok_or(why)
                }
                made => made,
            };
            (image?, turn)
        }
        Origin::Slice(slice) => {
            let _one = making.node.slices().turn();
            let turn = drawing.turn();
            let (asker, edge) = (making.asker.clone(), edge.min(DEFAULT_EDGE));
            let image =
                super::outputs::drawn(making.node, making.built, item, Some(slice), edge, asker)?
                    .ok_or_else(|| error::unsupported("nothing here draws that slice"))?;
            (image, turn)
        }
    };
    if image.bytes.as_ref().is_empty() {
        return Err(error::bad_value("an empty picture"));
    }
    areyto_kit::thumbnail::fit(image.bytes.as_ref(), edge)
}

/// An artwork grant opens one role of one item.
pub(super) fn ticket_scope(item: &str, role: &str) -> String {
    format!("artwork:{}", crate::output::digest(&[item, role]))
}

/// `GET /api/v1/items/{ref}/artwork/{role}?edge=N`: the picture, `ETag` and `Cache-Control` set; 304 when
/// `If-None-Match` names it; 404 when the item has no picture in that role or it cannot be made.
pub(super) async fn artwork(
    State(node): State<Shared>,
    auth: Result<Auth, ApiError>,
    path: Result<Segments<(String, String)>, PathRejection>,
    param: Result<Params<Asked>, QueryRejection>,
    headers: HeaderMap,
) -> Answer {
    let Segments((reference, role)) = path?;
    let Params(param) = param?;
    let id = item_id(&reference)?;
    if let Some(ticket) = param.ticket.as_deref() {
        if param.chapter.is_some() {
            return Err(ApiError::Unauthorized);
        }
        may_read(&node, &ticket_scope(&id, &role), Some(ticket), auth).await?;
    } else {
        let (node, auth) = (Arc::clone(&node), auth?);
        blocking(move || super::person_of(&node, &auth))
            .await?
            .needs(super::rights::VIEW)?;
    }
    let edge = edge(param.edge);
    // One made with a converter may wait for a place at it, and no longer than this request does.
    let asker = node.outputs.get().map(|state| state.asker());
    let waiting = asker.clone().map(Waiting::new);
    let answered = blocking(move || {
        let item = known(&node, &id)?;
        let built = node.built();
        let providers = built.providers();
        let dir = node.artwork_dir();
        let lacks = || ApiError::NotFound(format!("a {role} of item {id}"));
        let tries: Vec<(Item, Origin)> = match param.chapter {
            Some(_) if role != THUMB => {
                return Err(ApiError::BadRequest(format!("a chapter has no {role}")));
            }
            Some(number) => of_chapter(&node, providers, dir.as_deref(), item, number)?,
            None => {
                let named = match &item.library {
                    Some(library) => {
                        let library = node.library(library)?;
                        art::named(&*node.store(), providers, &library, &id, &role)?
                    }
                    None => None,
                };
                match named.map(Origin::Metadata) {
                    Some(from) => vec![(item, from)],
                    None if role != THUMB => inherited(&node, providers, &item, &role)?
                        .map(|(up, named)| (up, Origin::Metadata(named)))
                        .into_iter()
                        .collect(),
                    None if thumbnail_kept(providers, dir.as_deref(), &item) => {
                        vec![(item, Origin::Type)]
                    }
                    None if stands_in(providers, &item) => {
                        standing_in(providers, dir.as_deref(), node.store().members(&id)?)
                            .into_iter()
                            .map(|member| (member, Origin::Type))
                            .collect()
                    }
                    None => Vec::new(),
                }
            }
        };
        let mut why = lacks();
        let making = Making {
            node: &node,
            built: &built,
            asker,
            dir: dir.as_deref(),
        };
        for (item, origin) in tries {
            match answer(&making, &headers, &item, &role, edge, &origin) {
                Ok(found) => return Ok(found),
                Err(e) => why = ApiError::NotFound(format!("a {role} of item {id}: {e}")),
            }
        }
        Err(why)
    })
    .await;
    if let Some(waiting) = waiting {
        waiting.answered();
    }
    answered
}

/// Chapter `number` of `item`, counted from 0.
fn chapter(item: &Item, number: usize) -> Result<Selector, ApiError> {
    item.shape
        .chapters()
        .into_iter()
        .nth(number)
        .map(|chapter| chapter.selector)
        .ok_or_else(|| ApiError::NotFound(format!("chapter {number} of item {}", item.id)))
}

/// What chapter `number`'s picture is made from, the first that gives one: the time a person set, the picture its
/// metadata names, the chapter itself.
fn of_chapter(
    node: &Node,
    providers: &Providers,
    dir: Option<&Path>,
    item: Item,
    number: usize,
) -> Result<Vec<(Item, Origin)>, ApiError> {
    let slice = chapter(&item, number)?;
    let set = art::set_from(&*node.store(), &item.id, &slice)?;
    let named = match &item.library {
        Some(library) => {
            let library = node.library(library)?;
            art::sliced(&*node.store(), providers, &library, &item.id)?
                .into_iter()
                .find(|n| n.art.slice.as_ref() == Some(&slice))
        }
        None => None,
    };
    Ok([
        set.map(|ms| Origin::Slice(Selector::time(ms, None))),
        named.map(Origin::Metadata),
        Some(Origin::Slice(slice)),
    ]
    .into_iter()
    .flatten()
    .filter(|origin| !has_failed(dir, &item, origin))
    .map(|origin| (item.clone(), origin))
    .collect())
}

/// The time of the item a chapter's picture is to be drawn from.
#[derive(Debug, FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub(super) struct DrawnFrom {
    position_ms: u64,
}

/// `PUT /api/v1/items/{ref}/artwork/thumb?chapter=N`: the chapter's picture is drawn from `position_ms` of the item.
pub(super) async fn set_chapter(
    State(node): State<Shared>,
    person: Person,
    path: Result<Segments<(String, String)>, PathRejection>,
    param: Result<Params<Asked>, QueryRejection>,
    body: Result<Model<DrawnFrom>, ApiError>,
) -> Answer {
    person.needs(super::rights::EDIT_METADATA)?;
    let Segments((reference, role)) = path?;
    let Params(param) = param?;
    let Model(body) = body?;
    change_chapter(node, person, reference, role, param, Some(body.position_ms)).await
}

/// `DELETE /api/v1/items/{ref}/artwork/thumb?chapter=N`: the picture a person set of the chapter is taken back.
pub(super) async fn take_chapter(
    State(node): State<Shared>,
    person: Person,
    path: Result<Segments<(String, String)>, PathRejection>,
    param: Result<Params<Asked>, QueryRejection>,
) -> Answer {
    person.needs(super::rights::EDIT_METADATA)?;
    let Segments((reference, role)) = path?;
    let Params(param) = param?;
    change_chapter(node, person, reference, role, param, None).await
}

async fn change_chapter(
    node: Shared,
    person: Person,
    reference: String,
    role: String,
    param: Asked,
    from_ms: Option<u64>,
) -> Answer {
    let id = item_id(&reference)?;
    let Some(number) = param.chapter.filter(|_| role == THUMB) else {
        return Err(ApiError::BadRequest(format!(
            "only a chapter's {THUMB} is set: {THUMB}?chapter=N"
        )));
    };
    blocking(move || {
        let item = known(&node, &id)?;
        let slice = chapter(&item, number)?;
        if let Some(ms) = from_ms {
            if slice.kind != selector::TIME {
                return Err(ApiError::BadRequest(format!(
                    "chapter {number} is not a time of the item"
                )));
            }
            let length = item.shape.stream.as_ref().and_then(|s| s.duration_ms);
            if length.is_some_and(|length| ms >= length) || i64::try_from(ms).is_err() {
                return Err(ApiError::BadRequest(format!(
                    "{ms} ms is past the item's end"
                )));
            }
        }
        {
            let built = node.built();
            let mut store = node.store();
            art::set_slice_picture(
                &mut *store,
                built.providers(),
                &id,
                &slice,
                from_ms,
                &person_key(&person),
            )?;
        }
        node.send(
            Audience::Everyone,
            &Happening::ItemChanged {
                item: item_ref(&id),
            },
        );
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// What a picture is made with, for whom, and where the made ones are kept.
struct Making<'a> {
    node: &'a Node,
    built: &'a Arc<Built>,
    asker: Option<Arc<Asker>>,
    dir: Option<&'a Path>,
}

/// Whether a thumbnail that failed so would fail again: not when the node was busy, whoever asked left while it waited,
/// or there is nothing here to make it with.
fn is_lasting(why: &ProviderError) -> bool {
    !matches!(
        why.status,
        Status::GUATIAO_ERR_BUSY | Status::GUATIAO_ERR_GONE | Status::GUATIAO_ERR_UNSUPPORTED
    )
}

/// The picture of `item` in `role` made from `origin`: 304 when the client has it, the one kept, or one made now and
/// kept. A thumbnail that cannot be made is marked where that [lasts](is_lasting).
fn answer(
    making: &Making<'_>,
    headers: &HeaderMap,
    item: &Item,
    role: &str,
    edge: u32,
    origin: &Origin,
) -> Result<Response, ProviderError> {
    let dir = making.dir;
    let key = key(item, role, edge, origin);
    let etag = format!("\"{key}\"");
    if matches(headers, &etag) {
        return Ok(picture(StatusCode::NOT_MODIFIED, None, &etag, Vec::new()));
    }
    if let Some((mime, bytes)) = dir.and_then(|dir| kept_picture(dir, &key)) {
        return Ok(picture(StatusCode::OK, Some(mime), &etag, bytes));
    }
    match made(making, item, origin, edge) {
        Ok(image) => {
            let bytes = image.bytes.0;
            if let Some(dir) = dir {
                let extension = if image.mime == "image/png" {
                    "png"
                } else {
                    "jpg"
                };
                // A picture not kept is made again next time.
                let _ = keep(&kept(dir, &key, extension), &bytes);
            }
            Ok(picture(StatusCode::OK, Some(&image.mime), &etag, bytes))
        }
        Err(e) => {
            if !matches!(origin, Origin::Metadata(_))
                && is_lasting(&e)
                && let Some(dir) = dir
            {
                let _ = keep(&failed_mark(dir, item, origin), b"");
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumbnail_nobody_waited_for_is_tried_again() {
        assert!(!is_lasting(&error::gone("whoever asked has gone")));
        assert!(!is_lasting(&error::busy("no place")));
        assert!(!is_lasting(&error::unsupported("no converter")));
        assert!(is_lasting(&error::bad_value("no picture in it")));
    }
}
