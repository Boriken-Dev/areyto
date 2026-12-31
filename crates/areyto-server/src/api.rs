//! The HTTP API under `/api/v1`: models in and out, in the format a request negotiates ([`crate::negotiate`]:
//! JSON by default, Guatiao's wire encoding, YAML).
//!
//! Every route but signing in needs a person: `Authorization: Bearer <key or sign-in token>`, or a sign-in's cookie from
//! a page of the node's own. A stream also takes the ticket
//! its URL carries (`?ticket=`), which is all a player or a play target holds. Bytes are proxied:
//! a client never reaches a source. An item is named in a path by its ref ([`item_ref`]), and
//! every refusal is a [`Refusal`](crate::error::Refusal), `{"error", "code"}`, but where a person signs in
//! (`sign_in`): there it is a sign-in's answer.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::net::SocketAddr;
use core::time::Duration;

use areyto_api::facets::FacetValue;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Map, Status, ToValue, Value, Walk};
use areyto_api::kinds::play_target::{
    Alternative, Destination, Input, RemotePlayback, Resume, SessionState,
};
use areyto_api::models::Notice;
use areyto_api::{ByteStream, PlayEvents};
use areyto_core::jobs::RunReport;
use areyto_core::library::{Gone, Library};
use areyto_core::places::{Cluster, Line};
use areyto_core::play::{self, Offer, Opening};
use areyto_core::query::{Query, Term, text};
use areyto_core::registry::Providers;
use areyto_core::scan::{ScanOptions, ScanReport};
use areyto_core::{FacetCount, Item, Store};
use axum::Router;
use axum::body::Body;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Path, Query as Params, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use guatiao_serde::{Presentation, Walked};

use crate::access::{Access, Who, rights};
use crate::caller::{Caller, Peer};
use crate::error::ApiError;
use crate::forms::Group;
use crate::negotiate::{Format, Model, answer, answer_with};
use crate::node::{Audience, Happening, Kept, Node, PlayGrants, SourceSetting, family};
use crate::plugins::{PluginProvider, ScanSummary};
use crate::schedule;
use crate::tickets::{Holder, Ticket};
use crate::tls::{Tls, TlsListener};

extern crate alloc;

mod account;
mod artwork;
mod certificates;
mod cookie;
mod cors;
mod matches;
mod media;
mod nodes;
pub(crate) mod outputs;
mod page;
mod parts;
mod people;
mod personal;
mod playback;
mod records;
mod server;
mod sessions;
mod sign_in;
mod site;
pub mod units;
mod views;
mod visibility;

pub use artwork::{DEFAULT_EDGE, EDGES, KEPT_FOR, edge};
pub(crate) use outputs::NodeForms;
pub use sessions::{MOST_PIXELS, PIXELS};

type Shared = Arc<Node>;
type Answer = Result<Response, ApiError>;

/// The items a page answers unless `limit` says otherwise, and the most it answers.
pub const PAGE: usize = 100;
/// The bytes read from a source at a time while streaming.
pub const CHUNK: usize = 64 * 1024;
/// How often the event stream pings a quiet client.
pub const PING: Duration = Duration::from_secs(30);

/// Whether the account `ticket` was issued to is still there and may still stream or cast, which fetches the same
/// bytes. A directory's account is judged by
/// its sign-in, which the ticket's check looked at.
fn may_still(access: &Access, ticket: &Ticket) -> Result<bool, ApiError> {
    if Access::of_directory(&ticket.person) {
        return Ok(true);
    }
    let who = access
        .by_person(&ticket.person)
        .map_err(|why| sign_in::unasked(&why))?;
    Ok(who.is_some_and(|who| {
        access.allows(&who, rights::STREAM) || access.allows(&who, rights::CAST)
    }))
}

/// The API's routes over `node`. The routes answering models refuse an `Accept` they cannot meet before they run;
/// the byte routes (a stream, a tile, an item's picture, the event stream) answer bytes whatever it says.
pub fn router(node: Shared) -> Router {
    router_with_site(node, None)
}

/// [`router`], and at every path outside `/api/` the files of `site`, its `index.html` answering a path it lacks so
/// a web app's own routes load it.
pub fn router_with_site(node: Shared, site: Option<std::path::PathBuf>) -> Router {
    Router::new()
        .route("/api/v1/plugins", get(plugins))
        .route(
            "/api/v1/providers/{id}/settings",
            put(put_provider_settings),
        )
        .route("/api/v1/providers/{id}/form", get(provider_form))
        .route("/api/v1/forms/{family}", get(family_form))
        .route("/api/v1/sources", get(sources))
        .route(
            "/api/v1/sources/{id}",
            put(put_source).delete(delete_source),
        )
        .route("/api/v1/libraries", get(libraries))
        .route(
            "/api/v1/libraries/{id}",
            put(put_library).get(get_library).delete(delete_library),
        )
        .route("/api/v1/libraries/{id}/scans", post(scan).get(scans))
        .route(
            "/api/v1/libraries/{id}/missing",
            get(missing).delete(delete_missing),
        )
        .route("/api/v1/tasks/{id}", get(task))
        .route("/api/v1/items", get(items))
        .route(
            "/api/v1/items/{id}",
            get(item).patch(parts::edit).delete(parts::remove),
        )
        .route("/api/v1/items/{id}/parts", get(part_list).post(parts::make))
        .route("/api/v1/items/{id}/ticket", post(ticket))
        .route("/api/v1/items/{id}/targets", get(targets))
        .route("/api/v1/items/{id}/play", post(start_play))
        .route("/api/v1/sessions", get(sessions))
        .route("/api/v1/sessions/{id}", axum::routing::delete(stop_session))
        .route("/api/v1/keys/{name}/rotate", post(rotate_key))
        .route("/api/v1/map", get(map))
        .route("/api/v1/tiles", get(tile_sets))
        .merge(crate::health::routes())
        .merge(nodes::routes())
        .merge(views::routes())
        .merge(visibility::routes())
        .merge(people::routes())
        .merge(personal::routes())
        .merge(records::routes())
        .merge(server::routes())
        .merge(matches::routes())
        .merge(sessions::routes())
        .merge(sign_in::routes())
        .merge(account::routes())
        .merge(certificates::routes())
        .merge(playback::routes())
        .merge(outputs::model_routes())
        .route_layer(axum::middleware::from_fn(crate::negotiate::acceptable))
        .merge(sign_in::signing_in())
        .merge(
            Router::new()
                .route(
                    "/api/v1/items/{id}/stream",
                    get(stream).options(cors::preflight),
                )
                .merge(units::routes())
                .merge(outputs::byte_routes())
                .route(
                    "/api/v1/items/{id}/artwork/{role}",
                    get(artwork::artwork)
                        .put(artwork::set_chapter)
                        .delete(artwork::take_chapter)
                        .options(cors::preflight),
                )
                .route_layer(axum::middleware::from_fn_with_state(
                    Arc::clone(&node),
                    cors::bytes,
                )),
        )
        .route("/api/v1/tiles/{set}/{z}/{x}/{y}", get(tile))
        .route("/api/v1/events", get(events))
        .fallback(
            move |State(node): State<Shared>, request: axum::extract::Request| {
                site_or_no_route(node, site.clone(), request)
            },
        )
        .layer(axum::middleware::from_fn(crate::negotiate::render))
        .layer(crate::negotiate::compression())
        .layer(axum::middleware::map_response(guarded))
        .with_state(node)
}

/// The stream route alone, for the play targets of a node whose own listener speaks TLS: they read a ticket's URL on
/// this machine, and need not trust the listener's certificate or reach it by a name it holds.
fn stream_router(node: Shared) -> Router {
    Router::new()
        .route("/api/v1/items/{id}/stream", get(stream))
        .fallback(no_route)
        .layer(axum::middleware::from_fn(crate::negotiate::render))
        .layer(axum::middleware::map_response(guarded))
        .with_state(node)
}

async fn no_route() -> ApiError {
    ApiError::NotFound("such route".to_string())
}

/// A file of the site for a path outside `/api/`; an unknown API path stays the API's own refusal.
async fn site_or_no_route(
    node: Shared,
    folder: Option<std::path::PathBuf>,
    request: axum::extract::Request,
) -> Response {
    match folder {
        Some(folder) if !request.uri().path().starts_with("/api/") => {
            let mut response = site::answer(&node, &folder, request).await;
            response.headers_mut().insert(
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(SITE_POLICY),
            );
            response
        }
        _ => no_route().await.into_response(),
    }
}

/// What a page of the site may load: only the node's own files and API. Flutter's CanvasKit compiles WebAssembly
/// and the engine sets inline styles; a font Flutter would fetch from Google's CDN is refused. A player plays the
/// node's streams and the buffers it fills; a reader frames a book's sections, served under [`units::POLICY`].
const SITE_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; \
    media-src 'self' blob:; frame-src 'self'; worker-src 'self' blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

/// Every answer: no sniffing, no referrer (a stream URL carries a ticket), not cached unless the
/// route says so.
async fn guarded(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

impl From<PathRejection> for ApiError {
    fn from(e: PathRejection) -> Self {
        ApiError::BadRequest(e.body_text())
    }
}

impl From<QueryRejection> for ApiError {
    fn from(e: QueryRejection) -> Self {
        ApiError::BadRequest(e.body_text())
    }
}

/// A model as a `serde_json` value, in one step: for a client that builds its requests with `serde_json` (the
/// worker). `null` for a model with no JSON form.
pub fn to_json<T: Walk + ?Sized>(model: &T) -> serde_json::Value {
    serde_json::to_value(Walked::new(model, Presentation::new())).unwrap_or_default()
}

/// A `serde_json` value as a Guatiao value, in one step: for a client that reads answers with `serde_json` (the
/// worker).
///
/// # Errors
///
/// [`ApiError::BadRequest`] for JSON with no value form.
pub fn from_json(json: &serde_json::Value) -> Result<Value, ApiError> {
    guatiao_serde::from_serde(json).map_err(|e| ApiError::BadRequest(e.to_string()))
}

/// An item's ref: its id as base64url without padding, the one form a path names it by. Ids hold
/// `/` and a source's paths; a ref passes every proxy as one segment and keeps paths out of logs.
pub fn item_ref(id: &str) -> String {
    URL_SAFE_NO_PAD.encode(id)
}

/// The id a ref names.
///
/// # Errors
///
/// [`ApiError::NotFound`] for text that is not a ref.
pub fn item_id(item: &str) -> Result<String, ApiError> {
    URL_SAFE_NO_PAD
        .decode(item)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| ApiError::NotFound(format!("item {item}")))
}

/// An item or a part as the API answers it: the item's own keys and the `ref` a path names it by.
#[derive(Debug, Clone, PartialEq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Referenced {
    /// The item.
    #[map(flatten)]
    pub item: Item,
    /// Its ref ([`item_ref`]).
    #[map(rename = "ref")]
    pub reference: String,
}

impl From<Item> for Referenced {
    fn from(item: Item) -> Referenced {
        let reference = item_ref(&item.id);
        Referenced { item, reference }
    }
}

/// Text as one URL query value or path segment: every byte but the unreserved ones escaped.
pub fn escape(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Runs `work` on a blocking thread: the core and the providers are synchronous.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?
}

/// A model's value, for a record or an answer that holds it as one.
fn valued<T: ToValue + ?Sized>(model: &T) -> Result<Value, ApiError> {
    model
        .to_value()
        .map_err(|e| ApiError::Internal(e.to_string()))
}

/// The person a request's key or sign-in names, with their rights.
#[derive(Debug, Clone)]
pub struct Person {
    /// Who they are.
    pub who: Who,
    /// Every right they hold.
    pub rights: Vec<String>,
    /// The sign-in the request came with; `None` for a key.
    pub sign_in: Option<crate::node::SignIn>,
}

impl Person {
    fn needs(&self, right: &str) -> Result<(), ApiError> {
        if self.rights.iter().any(|r| r == right) {
            Ok(())
        } else {
            Err(ApiError::Forbidden(right.to_string()))
        }
    }

    /// Whether they may see where a file lies: they may edit metadata or manage the node.
    fn places(&self) -> bool {
        self.rights
            .iter()
            .any(|r| r == rights::EDIT_METADATA || r == rights::MANAGE)
    }

    /// `item` as they are shown it: without its `source` (where its file lies) unless they may see it ([`places`]).
    fn shown(&self, mut item: Item) -> Item {
        if !self.places() {
            item.source = None;
        }
        item
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            let (scheme, key) = v.split_once(' ')?;
            scheme.eq_ignore_ascii_case("bearer").then_some(key)
        })
        .map(str::trim)
}

/// What a request says of who sent it: the token it carries, as its bearer or in the cookie, and where it came from.
#[derive(Clone)]
struct Asked {
    token: String,
    /// Whether the token is the cookie's, read only when no `Authorization` came.
    cookie: bool,
    caller: Caller,
}

impl FromRequestParts<Shared> for Asked {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, node: &Shared) -> Result<Self, ApiError> {
        let cookie = !parts.headers.contains_key(header::AUTHORIZATION);
        let token = if cookie {
            cookie::token(parts, node)?
        } else {
            bearer(&parts.headers)
                .ok_or(ApiError::Unauthorized)?
                .to_string()
        };
        let Ok(caller) = Caller::from_request_parts(parts, node).await;
        Ok(Asked {
            token,
            cookie,
            caller,
        })
    }
}

/// The person a request's token names: a key's, wherever it is used from, or a sign-in's, as its account and the
/// sign-in rules stand now.
fn person_of(node: &Node, asked: &Asked) -> Result<Person, ApiError> {
    identified(node, asked).map(|(person, _)| person)
}

/// [`person_of`], and the sign-in the token is; `None` for a key.
fn identified(
    node: &Node,
    asked: &Asked,
) -> Result<(Person, Option<crate::node::SignIn>), ApiError> {
    // The cookie holds a sign-in and nothing else.
    let keyed = if asked.cookie {
        None
    } else {
        node.access
            .by_key(&asked.token)
            .map_err(|e| sign_in::unasked(&e))?
    };
    let (who, signed) = match keyed {
        Some(who) => (who, None),
        None => {
            let (who, signed) = sign_in::resumed(node, &asked.token, &asked.caller)?;
            (who, Some(signed))
        }
    };
    let rights = node.access.rights(&who);
    let person = Person {
        who,
        rights,
        sign_in: signed.clone(),
    };
    Ok((person, signed))
}

impl FromRequestParts<Shared> for Person {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, node: &Shared) -> Result<Self, ApiError> {
        let asked = Asked::from_request_parts(parts, node).await?;
        // Reading the key records and checking a key is blocking work.
        let node = Arc::clone(node);
        blocking(move || person_of(&node, &asked)).await
    }
}

/// `GET /api/v1/plugins`.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Plugins {
    scan: ScanSummary,
    providers: Vec<PluginProvider>,
    notices: Vec<String>,
}

async fn plugins(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::MANAGE)?;
    let built = node.built();
    let mut notices = built.assembled.notices.clone();
    notices.extend(built.notices.iter().cloned());
    let mut providers = node.host().providers();
    for provider in &mut providers {
        let prefix = format!("{}: ", provider.id);
        provider.off = built.assembled.off.get(&provider.id).cloned().or_else(|| {
            built
                .assembled
                .notices
                .iter()
                .find_map(|notice| notice.strip_prefix(&prefix))
                .map(str::to_string)
        });
    }
    Ok(answer(Plugins {
        scan: node.host().summary().clone(),
        providers,
        notices,
    }))
}

async fn put_provider_settings(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<Value>, ApiError>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    let Model(value) = body?;
    blocking(move || {
        let value = node.kept_provider(&id, &value)?;
        node.store().put_setting(family::PROVIDER, &id, &value)?;
        node.rebuild()?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// A settings form: guatiao-intake's form, the schema, the layout a client draws, and for a provider its current
/// settings (null when none).
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Form {
    form: Value,
    schema: Value,
    layout: Vec<Group>,
    settings: Option<Value>,
}

async fn provider_form(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        let settings = Some(node.shown_provider(&id)?);
        let form = match crate::forms::provider(node.host(), &id)? {
            Some((form, schema)) => Form {
                layout: crate::forms::layout(&schema, &form),
                form,
                schema,
                settings,
            },
            None => Form {
                form: Value::null(),
                schema: Value::null(),
                layout: Vec::new(),
                settings,
            },
        };
        Ok(answer(form))
    })
    .await
}

async fn family_form(
    State(node): State<Shared>,
    person: Person,
    Path(name): Path<String>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    drop(node);
    let (form, schema) = crate::forms::of_family(&name)?;
    Ok(answer(Form {
        layout: crate::forms::layout(&schema, &form),
        form,
        schema,
        settings: None,
    }))
}

/// `GET /api/v1/sources`: each source's settings record by id, and the sources that could not be built.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Sources {
    sources: BTreeMap<String, Value>,
    notices: Vec<String>,
}

async fn sources(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        let sources = node.shown_sources()?;
        let notices = node.built().notices.clone();
        Ok(answer(Sources { sources, notices }))
    })
    .await
}

async fn put_source(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<SourceSetting>, ApiError>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    let Model(setting) = body?;
    blocking(move || {
        let setting = node.kept_source(&id, &setting)?;
        areyto_core::library::check(node.built().providers(), &setting.values)?;
        let value = valued(&setting)?;
        node.store().put_setting(family::SOURCE, &id, &value)?;
        node.rebuild()?;
        // The items already read from it take what it says now from the catalog alone; a scan running meanwhile
        // says it again as it ends.
        let built = node.built();
        areyto_core::library::say(&mut *node.store(), built.providers(), &id)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

async fn delete_source(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        if let Some(library) = node.libraries_using(&id)?.first() {
            return Err(ApiError::Conflict(format!(
                "library `{library}` uses source `{id}`"
            )));
        }
        if !node.store().remove_setting(family::SOURCE, &id)? {
            return Err(ApiError::NotFound(format!("source {id}")));
        }
        node.store().remove_entries(&id)?;
        node.rebuild()?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// `POST /api/v1/keys/{name}/rotate`: the account's new key, answered once. No `Debug`: it holds the key.
#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Rotated {
    key: String,
}

async fn rotate_key(
    State(node): State<Shared>,
    person: Person,
    Path(name): Path<String>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        let key = node
            .access
            .rotate_key(&name)
            .map_err(|e| ApiError::Internal(e.to_string()))?
            .ok_or_else(|| ApiError::NotFound(format!("key `{name}`")))?;
        Ok(answer(Rotated { key }))
    })
    .await
}

/// `GET /api/v1/libraries`: every library's record.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Libraries {
    libraries: Vec<Value>,
}

async fn libraries(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::LIST)?;
    blocking(move || {
        let list = node.store().settings(family::LIBRARY)?;
        Ok(answer(Libraries {
            libraries: list.into_iter().map(|(_, v)| v).collect(),
        }))
    })
    .await
}

async fn get_library(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::LIST)?;
    blocking(move || Ok(answer(node.library(&id)?))).await
}

async fn put_library(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<Library>, ApiError>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    let Model(mut library) = body?;
    blocking(move || {
        library.id = id.clone();
        node.check_library(&library)?;
        let value = valued(&library)?;
        let before = match node.library(&id) {
            Ok(before) => Some(before),
            Err(ApiError::NotFound(_)) => None,
            Err(e) => return Err(e),
        };
        let dropped: Vec<String> = before
            .iter()
            .flat_map(|b| &b.sources)
            .filter(|s| !library.sources.contains(s))
            .cloned()
            .collect();
        if let Some(before) = before.filter(|_| !dropped.is_empty()) {
            forget(&node, &before, Gone::Sources(&dropped), || {
                node.store().put_setting(family::LIBRARY, &id, &value)?;
                Ok(())
            })?;
        } else {
            node.store().put_setting(family::LIBRARY, &id, &value)?;
        }
        crate::output::lock(&node.named_outputs).invalidate(None);
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// `DELETE /api/v1/libraries/{id}`: its items and the entries of its sources no other library names go, then its
/// setting; the sources and their files stay.
async fn delete_library(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        let library = node.library(&id)?;
        forget(&node, &library, Gone::Library, || {
            let mut store = node.store();
            store.remove_setting(family::SCANNED, &id)?;
            store.remove_setting(family::REPORT, &id)?;
            store.remove_setting(family::LIBRARY, &id)?;
            Ok(())
        })?;
        crate::output::lock(&node.named_outputs).invalidate(None);
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// `GET /api/v1/libraries/{id}/missing`: how many items' files a scan found gone, and the first [`MISSING_SHOWN`].
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct MissingFiles {
    count: usize,
    items: Vec<MissingFile>,
}

#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct MissingFile {
    #[map(rename = "ref")]
    reference: String,
    title: Option<String>,
    source: String,
    key: String,
    gone: i64,
}

/// The most missing files named in one answer.
const MISSING_SHOWN: usize = 100;

async fn missing(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        let library = node.library(&id)?;
        let missing = areyto_core::library::missing(&*node.store(), &library)?;
        Ok(answer(MissingFiles {
            count: missing.len(),
            items: missing
                .into_iter()
                .take(MISSING_SHOWN)
                .map(|m| MissingFile {
                    reference: item_ref(&m.id),
                    title: m.title,
                    source: m.source,
                    key: m.key,
                    gone: m.gone,
                })
                .collect(),
        }))
    })
    .await
}

/// `DELETE /api/v1/libraries/{id}/missing`: the items whose file a scan found gone leave the catalog.
async fn delete_missing(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        let library = node.library(&id)?;
        forget(&node, &library, Gone::Missing, || Ok(()))?;
        crate::output::lock(&node.named_outputs).invalidate(None);
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// Takes `gone` out of `library` ([`areyto_core::library::forget`]), then runs `last`, which writes the library's
/// setting: written last, a request cut off half-way finds the setting as it was and can be made again. Scans are held
/// meanwhile, and one waiting reads the library anew once it runs ([`run_scan`]), so none puts the items back.
fn forget(
    node: &Node,
    library: &Library,
    gone: Gone<'_>,
    last: impl FnOnce() -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    if node.scan_running(&library.id) {
        return Err(ApiError::Conflict(format!(
            "library `{}` is being scanned",
            library.id
        )));
    }
    let mut scanning = node.scanning();
    let mut shared = Vec::new();
    for source in &library.sources {
        if node
            .libraries_using(source)?
            .iter()
            .any(|other| *other != library.id)
        {
            shared.push(source.clone());
        }
    }
    let built = node.built();
    let providers = built.providers();
    match scanning.as_mut() {
        Some(store) => {
            areyto_core::library::forget(store, providers, library, gone, &shared)?;
        }
        None => {
            areyto_core::library::forget(&mut *node.store(), providers, library, gone, &shared)?;
        }
    }
    last()?;
    drop(scanning);
    Ok(())
}

/// `POST /api/v1/libraries/{id}/scans`: the task started.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Started {
    task: String,
}

/// Records a scan of `library` as a task that runs, by the id answered.
fn scan_started(node: &Node, library: &str, options: &ScanOptions) -> Result<String, ApiError> {
    let task = node.new_id()?;
    let mut about = Map::new();
    about.set("library", library);
    about.set("full", options.full);
    node.task_started(&task, "scan", about);
    Ok(task)
}

/// Scans `library` on this thread, as a task like one asked for.
pub(crate) fn scan_unasked(node: &Node, library: &Library) -> Result<(), ApiError> {
    let options = ScanOptions::default();
    let task = scan_started(node, &library.id, &options)?;
    let outcome = run_scan(node, library, &options);
    let failed = outcome.as_ref().err().map(ToString::to_string);
    node.task_finished(&task, outcome.map_err(|e| e.to_string()));
    failed.map_or(Ok(()), |why| Err(ApiError::Internal(why)))
}

/// The body is a [`ScanOptions`], or nothing for its defaults: `{"full": true}` reads every entry again.
async fn scan(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Option<Model<ScanOptions>>, ApiError>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    let options = body?.map(|Model(options)| options).unwrap_or_default();
    let task = blocking({
        let node = Arc::clone(&node);
        move || {
            let library = node.library(&id)?;
            let task = scan_started(&node, &id, &options)?;
            let worker = Arc::clone(&node);
            let named = task.clone();
            std::thread::Builder::new()
                .name("areyto-scan".to_string())
                .spawn(move || {
                    let outcome = run_scan(&worker, &library, &options).map_err(|e| e.to_string());
                    worker.task_finished(&named, outcome);
                })
                .map_err(|e| ApiError::Internal(e.to_string()))?;
            Ok(task)
        }
    })
    .await?;
    let location = format!("/api/v1/tasks/{task}");
    let mut response = answer_with(StatusCode::ACCEPTED, Started { task });
    if let Ok(v) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(header::LOCATION, v);
    }
    Ok(response)
}

/// What a scan reports: the refs of its new and changed items, its counts and notices, and its jobs.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct ScanAnswer {
    new: Vec<String>,
    changed: Vec<String>,
    unchanged: usize,
    gone: usize,
    unrecognised: usize,
    notices: Vec<Notice>,
    jobs: JobCounts,
}

/// The jobs a scan queued (those waiting for another task of their item included), and of those it ran, how many
/// were done, failed or blocked.
#[derive(Debug, Clone, Default, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct JobCounts {
    queued: usize,
    done: usize,
    failed: usize,
    blocked: usize,
}

/// A scan of `library` through `store`, its jobs queued and run: the report, how many were queued, and the run.
fn scan_through(
    store: &mut areyto_core::DbStore,
    node: &Node,
    providers: &Providers,
    library: &Library,
    options: &ScanOptions,
) -> Result<(ScanReport, usize, RunReport), ApiError> {
    let report = areyto_core::scan::scan_with(store, providers, library, options)?;
    let scheduler = node.scheduler();
    let mut found: Vec<String> = report.new.clone();
    found.extend(report.changed.iter().cloned());
    let queued = scheduler.queue_new(store, providers, &found)?;
    // Metadata from a service or another catalog is looked up by jobs of their own, off the scan; the containers made
    // are looked up with their members.
    let lookups = areyto_core::lookup::queue(
        store,
        providers,
        library,
        &found,
        areyto_core::jobs::priority::INGEST,
    )? + areyto_core::lookup::queue_unasked(
        store,
        providers,
        library,
        &report.kept,
        areyto_core::jobs::priority::INGEST,
    )?;
    // Without the worker role the jobs wait for a process that has it.
    let run = if node.works() {
        scheduler.run(store, providers, false)?
    } else {
        RunReport::default()
    };
    Ok((report, queued + lookups, run))
}

/// Scans `library` and queues the enrichment jobs of its new and changed items, running them when this process
/// works ([`Node::works`]); the caller holds `own`, so one scan runs at a time. Answers the task's report, `{new,
/// changed, unchanged, gone, unrecognised, notices, jobs: {queued, done, failed, blocked}}`, and what the catalog keeps.
fn scan_library(
    node: &Node,
    own: &mut Option<areyto_core::DbStore>,
    library: &Library,
    options: &ScanOptions,
) -> Result<(Value, LastScan), ApiError> {
    let built = node.built();
    let providers = built.providers();
    // Before it runs too: one that never ends is not begun again at every look.
    schedule::scanned(node, &library.id)?;
    let (report, queued, run) = match own.as_mut() {
        Some(store) => {
            // This connection learns of a provider's tables here: a rebuild declares them on the node's own.
            areyto_core::records::register(store, providers)?;
            scan_through(store, node, providers, library, options)?
        }
        None => scan_through(&mut node.store(), node, providers, library, options)?,
    };
    schedule::scanned(node, &library.id)?;
    // A source's values changed while it ran: its items read with the earlier ones take the new.
    let now = node.built();
    if !Arc::ptr_eq(&built, &now) {
        for source in &library.sources {
            match own.as_mut() {
                Some(store) => areyto_core::library::say(store, now.providers(), source)?,
                None => areyto_core::library::say(&mut *node.store(), now.providers(), source)?,
            };
        }
    }
    for id in &report.new {
        node.send(
            Audience::Everyone,
            &Happening::ItemAdded { item: item_ref(id) },
        );
    }
    for id in &report.changed {
        node.send(
            Audience::Everyone,
            &Happening::ItemChanged { item: item_ref(id) },
        );
    }
    let refs = |ids: &[String]| ids.iter().map(|id| item_ref(id)).collect::<Vec<_>>();
    let jobs = JobCounts {
        queued,
        done: run.done,
        failed: run.failed,
        blocked: run.blocked,
    };
    let kept = LastScan {
        at: node.now(),
        error: None,
        new: report.new.len(),
        changed: report.changed.len(),
        unchanged: report.unchanged,
        gone: report.gone,
        unrecognised: report.unrecognised,
        notice_count: report.notices.len(),
        notices: report.notices.iter().take(KEPT_NOTICES).cloned().collect(),
        jobs: jobs.clone(),
    };
    let answer = valued(&ScanAnswer {
        new: refs(&report.new),
        changed: refs(&report.changed),
        unchanged: report.unchanged,
        gone: report.gone,
        unrecognised: report.unrecognised,
        notices: report.notices,
        jobs,
    })?;
    Ok((answer, kept))
}

/// The most notices of a scan the catalog keeps.
const KEPT_NOTICES: usize = 100;

/// What the last scan of a library to end reported, as the catalog keeps it: `error` when it ended with one, the counts
/// all zero then.
#[derive(Debug, Default, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct LastScan {
    at: i64,
    error: Option<String>,
    new: usize,
    changed: usize,
    unchanged: usize,
    gone: usize,
    unrecognised: usize,
    notice_count: usize,
    notices: Vec<Notice>,
    jobs: JobCounts,
}

/// `GET /api/v1/libraries/{id}/scans`: whether a scan runs here, and what the last one to end reported.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Scans {
    scanning: bool,
    last: Option<Value>,
}

async fn scans(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        node.library(&id)?;
        // Read before the report: one that ends between the two is seen as running, not as never run.
        let scanning = node.scan_running(&id);
        let last = node.store().setting(family::REPORT, &id)?;
        Ok(answer(Scans { scanning, last }))
    })
    .await
}

/// Scans `library` once it is this scan's turn, keeping what it reported; answers the task's report.
fn run_scan(node: &Node, library: &Library, options: &ScanOptions) -> Result<Value, ApiError> {
    let mut own = node.scanning();
    // Read again now that it is this scan's turn: a library removed, or a source taken from it, while it waited is
    // not scanned back in.
    let library = &node.library(&library.id)?;
    let outcome = scan_library(node, &mut own, library, options);
    let kept = match &outcome {
        Ok((_, kept)) => valued(kept)?,
        Err(why) => valued(&LastScan {
            at: node.now(),
            error: Some(why.to_string()),
            ..LastScan::default()
        })?,
    };
    node.store()
        .put_setting(family::REPORT, &library.id, &kept)?;
    outcome.map(|(answer, _)| answer)
}

async fn task(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::MANAGE)?;
    node.task(&id)
        .map(answer)
        .ok_or_else(|| ApiError::NotFound(format!("task {id}")))
}

/// `q` (the text query), `offset`, `limit`, `sort` (`areyto_core::query::sort`: `id`, the default, or `played`,
/// the asking person's latest played first), `full` (each item whole, as its own page has it, not as a list
/// shows it: [`listed`]) and `counts` (the facet values to filter by, with how many items have each: [`offered`]).
#[derive(Debug, Default, serde::Deserialize)]
struct Page {
    q: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
    sort: Option<String>,
    #[serde(default)]
    full: bool,
    #[serde(default)]
    counts: bool,
}

/// The most values of one facet an answer offers to filter by: its commonest.
const MOST_VALUES: usize = 200;

/// The longest value offered to filter by, in characters: a longer one is a text to read, not to pick.
const LONGEST_VALUE: usize = 120;

/// Of a result's facet counts, those worth offering as filters, by facet and the commonest first: a title or a
/// summary has a value for nearly every item, which would outweigh the page itself many times over.
fn offered(mut counts: Vec<FacetCount>) -> Vec<FacetCount> {
    counts.retain(|c| c.value.chars().count() <= LONGEST_VALUE);
    counts.sort_by(|a, b| {
        a.facet
            .cmp(&b.facet)
            .then(b.count.cmp(&a.count))
            .then_with(|| a.value.cmp(&b.value))
    });
    let (mut facet, mut taken) = (String::new(), 0);
    counts.retain(|c| {
        if c.facet != facet {
            facet.clone_from(&c.facet);
            taken = 0;
        }
        taken += 1;
        taken <= MOST_VALUES
    });
    counts
}

/// `item` as a list shows it, unless `full`: without its chapters (`shape.toc`) and its stream's tracks, which no
/// list reads and which make most of a film's bytes. Its own page (`GET /api/v1/items/{ref}`) has them.
fn listed(mut item: Item, full: bool) -> Item {
    if !full {
        item.shape.toc = Vec::new();
        if let Some(stream) = &mut item.shape.stream {
            stream.tracks = Vec::new();
        }
    }
    item
}

/// The text query `q` as `person` asks it: what is out of their view is left out unless it says otherwise. Every
/// route that gathers items reads its query here.
fn parsed(q: Option<&str>, person: &Person) -> Result<Query, ApiError> {
    let mut query = q.map_or_else(|| Ok(Query::default()), text::parse)?;
    query.person = Some(personal::person_key(person));
    Ok(query)
}

/// `GET /api/v1/items`: how many items the query matches, a page of them, the views they fill and, asked with
/// `counts=true`, the facet values to filter them by.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Items {
    total: usize,
    items: Vec<Listed>,
    counts: Vec<FacetCount>,
    views: Vec<String>,
}

/// An item as a page lists it: its own keys and `ref`, the values of the facets its kind lists as columns, and the
/// asking person's state of it (null when they have none).
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Listed {
    #[map(flatten)]
    item: Item,
    #[map(rename = "ref")]
    reference: String,
    values: Vec<FacetValue>,
    state: Option<areyto_core::state::UserState>,
}

/// The list columns each item kind names, by content type and item kind, from the types loaded.
fn list_columns(node: &Node) -> BTreeMap<(String, String), Vec<String>> {
    let built = node.built();
    let mut columns = BTreeMap::new();
    for registered in &built.providers().content_types {
        for kind in &registered.info.item_kinds {
            columns.insert(
                (registered.info.id.clone(), kind.id.clone()),
                kind.list_columns.clone(),
            );
        }
    }
    columns
}

async fn items(
    State(node): State<Shared>,
    person: Person,
    page: Result<Params<Page>, QueryRejection>,
) -> Answer {
    person.needs(rights::LIST)?;
    let Params(page) = page?;
    blocking(move || {
        let query = parsed(page.q.as_deref(), &person)?;
        let columns = list_columns(&node);
        let built = node.built();
        let store = node.store();
        let sort = page.sort.as_deref().unwrap_or(areyto_core::query::sort::ID);
        let result = store.query_sorted(&query, sort, page.counts)?;
        let offset = page.offset.unwrap_or(0);
        let limit = page.limit.unwrap_or(PAGE).min(PAGE);
        let person_key = personal::person_key(&person);
        let ids: Vec<String> = result
            .ids
            .iter()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect();
        let found = store.items(&ids)?;
        let any_columns = found.iter().any(|item| {
            columns
                .get(&(item.content_type.clone(), item.item_kind.clone()))
                .is_some_and(|c| !c.is_empty())
        });
        let mut values = if any_columns {
            store.values_of(&ids)?
        } else {
            BTreeMap::new()
        };
        let mut states = store.user_states(&person_key, &ids)?;
        drop(store);
        let mut items = Vec::with_capacity(found.len());
        for item in found {
            let shown = columns
                .get(&(item.content_type.clone(), item.item_kind.clone()))
                .filter(|c| !c.is_empty());
            let values = match shown {
                Some(shown) => values
                    .remove(&item.id)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|v| shown.contains(&v.facet))
                    .collect(),
                None => Vec::new(),
            };
            let state = states.remove(&item.id);
            items.push(Listed {
                reference: item_ref(&item.id),
                item: person.shown(listed(
                    artwork::answered(&node, built.providers(), item),
                    page.full,
                )),
                values,
                state,
            });
        }
        Ok(answer(Items {
            total: result.ids.len(),
            items,
            counts: offered(result.counts),
            views: result.views,
        }))
    })
    .await
}

/// How long `item` runs, when it says.
fn running(item: &Item) -> Option<Duration> {
    item.shape
        .stream
        .as_ref()
        .and_then(|stream| stream.duration_ms)
        .map(Duration::from_millis)
}

fn known(node: &Node, id: &str) -> Result<Item, ApiError> {
    node.store()
        .item(id)?
        .ok_or_else(|| ApiError::NotFound(format!("item {id}")))
}

/// `GET /api/v1/items/{id}`: the item (its visibility with it), its facet values, its chapters (navigation inside it,
/// in order, each a title and the slice it spans; empty when it has none) and the ids and refs of its parts in view
/// of the one asking. An item out of view answers as any other.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct ItemAnswer {
    item: Referenced,
    values: Vec<FacetValue>,
    chapters: Vec<areyto_api::shape::Chapter>,
    /// Whether its chapters may have pictures: `artwork/thumb?chapter=N`, counted from 0.
    chapter_art: bool,
    parts: Vec<PartRef>,
    /// The people named by the most preferred record naming any.
    people: Vec<areyto_api::models::Person>,
    /// What the providers its records came from ask to be shown beside them.
    notices: Vec<Notice>,
    /// What its file is made of: where it is, its picture, sound and subtitle tracks, badges for under its title.
    media: media::MediaInfo,
    page: areyto_api::kinds::content_type::Page,
}

/// A part named by its id and its ref.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct PartRef {
    id: String,
    #[map(rename = "ref")]
    reference: String,
}

/// The item `id` as `GET /api/v1/items/{id}` answers it to `person`.
fn detail(node: &Node, id: &str, person: &Person) -> Result<ItemAnswer, ApiError> {
    let item = known(node, id)?;
    let built = node.built();
    let providers = built.providers();
    let library = item
        .library
        .as_deref()
        .map(|l| node.library(l))
        .transpose()?;
    let (values, parts, layers, own, siblings, record) = {
        let store = node.store();
        let layers = match &library {
            Some(library) => areyto_core::pair::ordered(&*store, providers, library, id)?,
            None => Vec::new(),
        };
        // The type's own rows, which `ordered` leaves out: a picture's size is there.
        let own_layer =
            areyto_api::names::source::of(areyto_api::names::source::TYPE, &item.content_type);
        let own = store
            .records(id)?
            .into_iter()
            .find(|(layer, _)| *layer == own_layer)
            .map(|(_, record)| record);
        let within = parsed(None, person)?;
        let record = areyto_core::records::item_record(
            &*store,
            providers,
            library
                .as_ref()
                .unwrap_or(&areyto_core::library::Library::default()),
            &item,
        )?;
        (
            store.values(id)?,
            areyto_core::query::members(&*store, id, &within)?,
            layers,
            own,
            areyto_core::forms::siblings(&*store, &item)?,
            record,
        )
    };
    let parts = parts
        .into_iter()
        .map(|p| PartRef {
            reference: item_ref(&p.id),
            id: p.id,
        })
        .collect();
    let people = layers
        .iter()
        .rev()
        .map(|(_, record)| &record.people)
        .find(|people| !people.is_empty())
        .cloned()
        .unwrap_or_default();
    let mut notices: Vec<Notice> = areyto_core::lookup::notices(providers)
        .into_iter()
        .filter(|(provider, _)| {
            let layer =
                areyto_api::names::source::of(areyto_api::names::source::METADATA, provider);
            layers.iter().any(|(l, _)| *l == layer)
        })
        .map(|(_, notice)| notice)
        .collect();
    if let Some(source) = &item.source
        && let Some(entry) = node.store().entry(&source.source, &source.key)?
        && entry.gone.is_some()
    {
        notices.push(Notice::warning(
            id,
            "The last scan did not find it: its file is gone, or no extension reads it any more.",
        ));
    }
    let chapters = item.shape.chapters();
    let beside = media::belonging(&item, providers, &siblings);
    let media = media::of(
        &item,
        providers,
        own.as_ref(),
        beside.clone(),
        person.places(),
    );
    let page = page::of(
        providers,
        &values,
        areyto_api::kinds::content_type::PageItem {
            item: record,
            own: own.map_or_else(Vec::new, |record| record.own),
            beside,
            size: media.file.as_ref().and_then(|file| file.size),
        },
    );
    let named = match &library {
        Some(library) => areyto_core::art::sliced(&*node.store(), providers, library, id)?,
        None => Vec::new(),
    };
    let chapter_art = chapters.iter().any(|chapter| {
        outputs::draws(node, &built, &item, &chapter.selector)
            || named
                .iter()
                .any(|n| n.art.slice.as_ref() == Some(&chapter.selector))
    });
    let mut item = artwork::answered(node, providers, item);
    artwork::inherits(node, providers, &mut item)?;
    Ok(ItemAnswer {
        item: Referenced::from(person.shown(item)),
        values,
        chapters,
        chapter_art,
        parts,
        people,
        notices,
        media,
        page,
    })
}

async fn item(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::VIEW)?;
    let id = item_id(&id)?;
    blocking(move || Ok(answer(detail(&node, &id, &person)?))).await
}

/// `GET /api/v1/items/{id}/parts?q=`: what is in it, a container's members or the parts cut from a whole, that the
/// text query `q` answers too (`visibility:any` for those out of view as well).
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct PartList {
    parts: Vec<Referenced>,
}

async fn part_list(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    page: Result<Params<Page>, QueryRejection>,
) -> Answer {
    person.needs(rights::LIST)?;
    let id = item_id(&id)?;
    let Params(page) = page?;
    blocking(move || {
        known(&node, &id)?;
        let within = parsed(page.q.as_deref(), &person)?;
        let parts = areyto_core::query::members(&*node.store(), &id, &within)?;
        let built = node.built();
        Ok(answer(PartList {
            parts: parts
                .into_iter()
                .map(|p| {
                    Referenced::from(person.shown(listed(
                        artwork::answered(&node, built.providers(), p),
                        page.full,
                    )))
                })
                .collect(),
        }))
    })
    .await
}

/// The path that streams item `id` with `ticket`.
fn stream_path(id: &str, ticket: &str) -> String {
    format!("/api/v1/items/{}/stream?ticket={ticket}", item_ref(id))
}

/// What the ticket of a job's form opens: that format of that item.
fn form_scope(id: &str, format: &str) -> String {
    format!("form:{}", crate::output::digest(&[id, format]))
}

fn form_path(id: &str, ticket: &str) -> String {
    format!("/api/v1/items/{}/form?ticket={ticket}", item_ref(id))
}

/// A ticket for `person` to read `id`, through `store`: the caller may already hold the node's catalog.
fn issue(
    node: &Node,
    store: &mut dyn areyto_core::Store,
    id: &str,
    person: &str,
) -> Result<(String, Duration), ApiError> {
    let lasts = node.tickets.lasts();
    node.tickets
        .issue(store, id, &Holder::Person(person.to_owned()), lasts)
        .map(|ticket| (ticket, lasts))
        .map_err(ApiError::Internal)
}

/// `POST /api/v1/items/{id}/ticket`: the ticket, how many seconds it lasts, and the stream's URL and path.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct TicketAnswer {
    ticket: String,
    seconds: u64,
    url: String,
    path: String,
}

async fn ticket(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::STREAM)?;
    let id = item_id(&id)?;
    blocking(move || {
        let item = known(&node, &id)?;
        let (ticket, lasts) = node.issue_ticket(
            &id,
            &person.who.person,
            person.sign_in.as_ref(),
            running(&item),
        )?;
        let path = stream_path(&id, &ticket);
        Ok(answer(TicketAnswer {
            ticket,
            seconds: lasts.as_secs(),
            url: format!("{}{path}", node.public_base()),
            path,
        }))
    })
    .await
}

#[derive(Debug, Default, serde::Deserialize)]
struct TicketParam {
    ticket: Option<String>,
}

/// A request's byte range over a stream of `size` bytes: `Ok(None)` for the whole.
fn range(headers: &HeaderMap, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes="))
    else {
        return Ok(None);
    };
    if spec.contains(',') {
        return Ok(None);
    }
    let (from, to) = spec.split_once('-').ok_or(())?;
    let last = size.checked_sub(1).ok_or(())?;
    let (start, end) = if from.is_empty() {
        let n: u64 = to.parse().map_err(|_| ())?;
        (size.saturating_sub(n), last)
    } else {
        let start: u64 = from.parse().map_err(|_| ())?;
        let end = if to.is_empty() {
            last
        } else {
            to.parse::<u64>().map_err(|_| ())?.min(last)
        };
        (start, end)
    };
    if start > end || start > last {
        return Err(());
    }
    Ok(Some((start, end)))
}

/// Whether a request may read `id`'s bytes: by the ticket it carries for that item, else by its person's
/// `stream` right, whose token is a bearer or the sign-in cookie: a player, an `<img>` or a frame sends no header.
async fn may_read(
    node: &Shared,
    id: &str,
    ticket: Option<&str>,
    asked: Result<Asked, ApiError>,
) -> Result<(), ApiError> {
    match ticket {
        Some(ticket) => {
            let (node, ticket, id) = (Arc::clone(node), ticket.to_string(), id.to_string());
            blocking(move || {
                node.check_ticket(&ticket, &id)?
                    .map(drop)
                    .ok_or(ApiError::Unauthorized)
            })
            .await
        }
        None => {
            let (node, asked) = (Arc::clone(node), asked?);
            blocking(move || person_of(&node, &asked))
                .await?
                .needs(rights::STREAM)
        }
    }
}

async fn stream(
    State(node): State<Shared>,
    Path(id): Path<String>,
    param: Result<Params<TicketParam>, QueryRejection>,
    asked: Result<Asked, ApiError>,
    headers: HeaderMap,
    method: axum::http::Method,
) -> Answer {
    let Params(param) = param?;
    let id = item_id(&id)?;
    may_read(&node, &id, param.ticket.as_deref(), asked).await?;
    let opened = blocking({
        let node = Arc::clone(&node);
        let id = id.clone();
        move || {
            let item = known(&node, &id)?;
            let built = node.built();
            let mut stream = play::bytes(&*node.store(), built.providers(), &item)?;
            let size =
                ByteStream::size(&mut *stream).map_err(|e| ApiError::Provider(e.to_string()))?;
            Ok((item, stream, size))
        }
    })
    .await?;
    let (item, source, size) = opened;
    stream_answer(
        source,
        size,
        item.format.as_deref(),
        &headers,
        method == axum::http::Method::HEAD,
    )
}

fn stream_answer(
    mut source: areyto_api::guatiao::library::Object<dyn ByteStream>,
    size: i64,
    format: Option<&str>,
    asked: &HeaderMap,
    head: bool,
) -> Answer {
    let size = u64::try_from(size).ok();
    let wanted = match size {
        Some(size) => range(asked, size),
        None => Ok(None),
    };
    let Ok(wanted) = wanted else {
        let mut refused = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
        if let Some(size) = size
            && let Ok(v) = HeaderValue::from_str(&format!("bytes */{size}"))
        {
            refused.headers_mut().insert(header::CONTENT_RANGE, v);
        }
        return Ok(refused);
    };
    let (start, length) = match (wanted, size) {
        (Some((start, end)), _) => (start, Some(end - start + 1)),
        (None, size) => (0, size),
    };
    let body = if head {
        Body::empty()
    } else {
        let (sender, receiver) = tokio::sync::mpsc::channel::<Result<Vec<u8>, std::io::Error>>(4);
        tokio::task::spawn_blocking(move || {
            let failed = |e: String| std::io::Error::other(e);
            if let Err(why) = crate::output::seek_or_skip(&mut *source, start) {
                let _ = sender.blocking_send(Err(failed(why.to_string())));
                return;
            }
            let mut left = length;
            let mut buf = vec![0_u8; CHUNK];
            loop {
                let want = left.map_or(CHUNK, |l| usize::try_from(l).unwrap_or(CHUNK).min(CHUNK));
                if want == 0 {
                    return;
                }
                match ByteStream::read(&mut *source, &mut buf[..want]) {
                    Ok(n) if n > 0 => {
                        let n = usize::try_from(n).unwrap_or(0);
                        left = left.map(|l| l - n as u64);
                        if sender.blocking_send(Ok(buf[..n].to_vec())).is_err() {
                            return;
                        }
                    }
                    Ok(_) => return,
                    Err(e) => {
                        let _ = sender.blocking_send(Err(failed(e.to_string())));
                        return;
                    }
                }
            }
        });
        Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(receiver))
    };
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    if size.is_some() {
        headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    let format = format.unwrap_or("application/octet-stream");
    if let Ok(v) = HeaderValue::from_str(format) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    if let Some(length) = length
        && let Ok(v) = HeaderValue::from_str(&length.to_string())
    {
        headers.insert(header::CONTENT_LENGTH, v);
    }
    if let (Some((start, end)), Some(size)) = (wanted, size) {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
            response.headers_mut().insert(header::CONTENT_RANGE, v);
        }
    }
    Ok(response)
}

/// `GET /api/v1/items/{id}/targets`: the play targets that would take the item, and the devices that
/// would not, with why.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Targets {
    targets: Vec<Offer>,
}

async fn targets(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::PLAY)?;
    let id = item_id(&id)?;
    blocking(move || {
        let item = known(&node, &id)?;
        let built = node.built();
        let profile = node.play_profile(&person.who);
        let mut targets = play::offers(
            &*node.store(),
            built.providers(),
            &item,
            &person.rights,
            &profile,
        )?;
        for offer in &mut targets {
            let Some(ask) = offer.fit.ask.as_ref() else {
                continue;
            };
            offer.notice = match playback::choose(&node, &built, &item, ask, None) {
                Ok(plan) => match plan.choices.iter().find(|choice| choice.takes) {
                    Some(choice) if choice.how == areyto_api::playback::how::ORIGINAL => None,
                    Some(choice) => Some(format!("the node will prepare {}", choice.format)),
                    None => plan.why.or_else(|| {
                        Some("the node makes nothing this destination takes".to_string())
                    }),
                },
                Err(why) => Some(scrub(&why.to_string())),
            };
        }
        Ok(answer(Targets { targets }))
    })
    .await
}

/// What starting a play session takes.
#[derive(Debug, FromValue)]
#[map(crate = ::areyto_api::guatiao)]
struct PlayBody {
    target: String,
    #[map(default)]
    destination: String,
    options: Option<Map>,
    start: Option<Resume>,
    #[map(default)]
    paused: bool,
}

/// `text` with every ticket a URL in it carries replaced by `…`: a target's reasons quote the
/// input URL it failed to read.
pub fn scrub(text: &str) -> String {
    let mut safe = text.to_string();
    for marker in ["ticket=", "/content/", "/tickets/"] {
        let mut out = String::with_capacity(safe.len());
        let mut rest = safe.as_str();
        while let Some(at) = rest.find(marker) {
            let (before, after) = rest.split_at(at + marker.len());
            out.push_str(before);
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
                .unwrap_or(after.len());
            out.push('…');
            rest = &after[end..];
        }
        out.push_str(rest);
        safe = out;
    }
    safe
}

/// A session's state, its reason scrubbed of tickets.
fn scrubbed(state: &SessionState) -> SessionState {
    let mut state = state.clone();
    state.reason = state.reason.as_deref().map(scrub);
    state
}

/// How long ago, in milliseconds, the position of `state` was so: a client's clock is not the node's.
fn age_ms(state: &SessionState) -> Option<u64> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some((now.as_millis() as u64).saturating_sub(state.position_unix_ms?))
}

/// Forwards a session's events to its owner (and managers) on the event stream.
#[derive(Debug)]
struct Forward {
    node: alloc::sync::Weak<Node>,
    session: String,
    owner: String,
    item: String,
    target: String,
    remote: bool,
    grants: alloc::sync::Weak<PlayGrants>,
}

impl Forward {
    fn send(&self, event: &Happening) {
        if let Some(node) = self.node.upgrade() {
            node.send(Audience::Owner(self.owner.clone()), event);
        }
    }

    fn keep_place(&self, place: areyto_core::state::Place) {
        if self.remote
            && let Some(node) = self.node.upgrade()
            && let Ok(at) = areyto_api::guatiao::Timestamp::from_unix(node.now(), 0)
            && let Err(why) = node.store().set_place(
                &format!("person:{}", self.owner),
                &self.item,
                place,
                at,
                Some(&self.target),
            )
        {
            eprintln!("areyto: a playback place was not kept: {why}");
        }
    }

    fn end_access(&self) {
        if self.remote
            && let (Some(node), Some(grants)) = (self.node.upgrade(), self.grants.upgrade())
        {
            grants.revoke(&node);
        }
    }
}

impl PlayEvents for Forward {
    fn state_changed(&mut self, mut state: SessionState) -> Result<(), ProviderError> {
        if let Some(grants) = self.grants.upgrade() {
            for track in &mut state.tracks {
                track.kind = grants.scrub(&track.kind);
                track.id = grants.scrub(&track.id);
                track.language = track.language.as_deref().map(|v| grants.scrub(v));
                track.title = track.title.as_deref().map(|v| grants.scrub(v));
            }
        }
        if matches!(
            state.state.as_str(),
            areyto_api::names::state::ENDED | areyto_api::names::state::FAILED
        ) {
            self.end_access();
        }
        self.send(&Happening::PlayState {
            session: self.session.clone(),
            item: item_ref(&self.item),
            age_ms: age_ms(&state),
            state: Box::new(scrubbed(&state)),
        });
        Ok(())
    }
    fn progress(&mut self, done: u64, of: u64) -> Result<(), ProviderError> {
        self.keep_place(areyto_core::state::Place::At {
            position_ms: Some(done),
            unit: None,
        });
        self.send(&Happening::PlayProgress {
            session: self.session.clone(),
            item: item_ref(&self.item),
            done,
            of,
        });
        Ok(())
    }
    fn ended(&mut self) -> Result<(), ProviderError> {
        self.keep_place(areyto_core::state::Place::Finished);
        self.end_access();
        self.send(&Happening::PlayEnded {
            session: self.session.clone(),
            item: item_ref(&self.item),
        });
        Ok(())
    }
    fn failed(&mut self, reason: &str) -> Result<(), ProviderError> {
        self.end_access();
        self.send(&Happening::PlayFailed {
            session: self.session.clone(),
            item: item_ref(&self.item),
            reason: scrub(reason),
        });
        Ok(())
    }
}

/// `POST /api/v1/items/{id}/play`: the session started.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Opened {
    session: String,
}

async fn start_play(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<PlayBody>, ApiError>,
) -> Answer {
    person.needs(rights::PLAY)?;
    let id = item_id(&id)?;
    let Model(body) = body?;
    blocking(move || {
        use areyto_api::PlayEvents as _;
        let item = known(&node, &id)?;
        let built = node.built();
        let target = built
            .providers()
            .target(&body.target)
            .ok_or_else(|| ApiError::NotFound(format!("play target {}", body.target)))?;
        person.needs(&target.info.right)?;
        let remote = target.info.mode == areyto_api::names::mode::CAST;
        if body.paused && !remote {
            return Err(ApiError::BadRequest(
                "only an item sent to a device can be loaded paused".to_string(),
            ));
        }
        let destination = target
            .provider
            .destinations()
            .ok()
            .and_then(|all| all.into_iter().find(|d| d.id == body.destination))
            .unwrap_or_else(|| Destination {
                id: body.destination.clone(),
                ..Destination::default()
            });
        let mut opening = Opening {
            person: person.who.person.clone(),
            rights: person.rights.clone(),
            profile: node.play_profile(&person.who),
            target: body.target.clone(),
            destination: body.destination,
            start: body.start,
            options: body.options.unwrap_or_default(),
            ..Opening::default()
        };
        let fit = play::fit(&*node.store(), built.providers(), &item, &opening)?;
        let ask = fit.ask.ok_or_else(|| {
            ApiError::BadRequest(
                fit.reason
                    .unwrap_or_else(|| "the item does not play there".to_string()),
            )
        })?;
        let grants = Arc::new(PlayGrants::new(&node));
        let issue = |scope: &str| {
            let (ticket, lasts) = node.issue_ticket(
                scope,
                &person.who.person,
                person.sign_in.as_ref(),
                running(&item),
            )?;
            grants.keep(scope, &ticket);
            Ok((ticket, lasts))
        };
        let (ticket, lasts) = issue(&id)?;
        let mut scoped = |scope: &str| issue(scope).map(|(ticket, _)| ticket);
        let plan = playback::choose(&node, &built, &item, &ask, Some((&ticket, &mut scoped)))?;
        let mut choices = plan.choices.into_iter().filter(|choice| choice.takes);
        let choice = choices.next().ok_or_else(|| {
            ApiError::BadRequest(
                plan.why
                    .unwrap_or_else(|| "the node makes nothing this destination takes".to_string()),
            )
        })?;
        let session = node.new_id()?;
        let expires_s = Some(lasts.as_secs());
        opening.input = Input {
            url: if !remote && choice.how == areyto_api::playback::how::ORIGINAL {
                format!("{}{}", node.base(), choice.path)
            } else {
                choice.url
            },
            expires_s,
        };
        opening.format = choice.format;
        if remote {
            let item = artwork::answered(&node, built.providers(), item.clone());
            let role = [
                areyto_api::names::art::POSTER,
                areyto_api::names::art::THUMB,
            ]
            .into_iter()
            .find(|role| item.art.iter().any(|art| art == role));
            let artwork = if let Some(role) = role {
                let (ticket, _) = issue(&artwork::ticket_scope(&id, role))?;
                Some(Input {
                    url: format!(
                        "{}/api/v1/items/{}/artwork/{role}?ticket={ticket}",
                        node.public_base(),
                        item_ref(&id)
                    ),
                    expires_s,
                })
            } else {
                None
            };
            opening.remote = Some(RemotePlayback {
                id: session.clone(),
                artwork,
                piece_format: choice.piece_format,
                alternatives: choices
                    .map(|choice| Alternative {
                        input: Input {
                            url: choice.url,
                            expires_s,
                        },
                        format: choice.format,
                        piece_format: choice.piece_format,
                    })
                    .collect(),
                live: item.shape.temporality == areyto_api::shape::temporality::LIVE,
                paused: body.paused,
                duration_ms: plan.item.duration_ms,
            });
        }
        let events = Forward {
            node: Arc::downgrade(&node),
            session: session.clone(),
            owner: person.who.person.clone(),
            item: id.clone(),
            target: body.target.clone(),
            remote,
            grants: Arc::downgrade(&grants),
        }
        .into_object();
        let prepared = play::prepare_open(&mut *node.store(), built.providers(), &item, opening)?;
        let opened = prepared
            .open(events)
            .map_err(|why| ApiError::Provider(grants.scrub(&why.to_string())))?;
        node.keep_session(
            &session,
            Kept {
                owner: person.who.person.clone(),
                item: id,
                target: body.target,
                destination,
                grants,
                session: opened,
            },
        );
        Ok(answer_with(StatusCode::CREATED, Opened { session }))
    })
    .await
}

/// `GET /api/v1/sessions`.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Sessions {
    sessions: Vec<SessionAnswer>,
}

/// A session, its item's ref, where it plays, whether the person asking started it, its state (null when the target
/// would not say) and how long ago, in milliseconds, the state's position was so.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct SessionAnswer {
    session: String,
    item: String,
    target: String,
    destination: Destination,
    yours: bool,
    state: Value,
    age_ms: Option<u64>,
}

async fn sessions(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::PLAY)?;
    blocking(move || {
        let manages = person.rights.iter().any(|r| r == rights::MANAGE);
        let me = &person.who.person;
        let sessions = node
            .session_states(me, manages, |id, kept, state| {
                Ok(SessionAnswer {
                    session: id.to_string(),
                    item: item_ref(&kept.item),
                    target: kept.target.clone(),
                    destination: kept.destination.clone(),
                    yours: kept.owner == *me,
                    age_ms: state.as_ref().and_then(age_ms),
                    state: match state {
                        Some(state) => valued(&scrubbed(&state))?,
                        None => Value::null(),
                    },
                })
            })
            .into_iter()
            .collect::<Result<_, ApiError>>()?;
        Ok(answer(Sessions { sessions }))
    })
    .await
}

async fn stop_session(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
) -> Answer {
    person.needs(rights::PLAY)?;
    blocking(move || {
        let manages = person.rights.iter().any(|r| r == rights::MANAGE);
        if node.stop_session(&id, &person.who.person, manages) {
            Ok(StatusCode::NO_CONTENT.into_response())
        } else {
            Err(ApiError::NotFound(format!("session {id}")))
        }
    })
    .await
}

/// `q`, `zoom` and `box` (`west,south,east,north` degrees).
#[derive(Debug, serde::Deserialize)]
struct MapParams {
    q: Option<String>,
    zoom: u8,
    #[serde(rename = "box")]
    bounds: Option<String>,
}

/// `GET /api/v1/map`: the zoom, its clusters, and the traffic between placed hosts of the same items.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct MapAnswer {
    zoom: u8,
    clusters: Vec<Cluster>,
    lines: Vec<Line>,
}

async fn map(
    State(node): State<Shared>,
    person: Person,
    p: Result<Params<MapParams>, QueryRejection>,
) -> Answer {
    person.needs(rights::LIST)?;
    let Params(p) = p?;
    blocking(move || {
        let mut query = parsed(p.q.as_deref(), &person)?;
        if let Some(bounds) = &p.bounds {
            query.all.push(Term::new(
                areyto_core::query::field::ANY_PLACE,
                areyto_core::query::op::WITHIN,
                bounds,
            ));
        }
        let store = node.store();
        let clusters = store.clusters(&query, p.zoom)?;
        let lines = store.lines(&query)?;
        Ok(answer(MapAnswer {
            zoom: p.zoom,
            clusters,
            lines,
        }))
    })
    .await
}

/// `GET /api/v1/tiles`: each set's description with its `set` id, or the `set` and the `error` describing it gave.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct TileSets {
    sets: Vec<Map>,
}

async fn tile_sets(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::LIST)?;
    blocking(move || {
        let built = node.built();
        let mut sets = Vec::new();
        for (id, tiles) in &built.assembled.tiles {
            let mut set = match tiles.describe() {
                Ok(info) => Map::try_from(valued(&info)?)
                    .map_err(|_| ApiError::Internal(format!("tile set {id}: not a map")))?,
                Err(e) => {
                    let mut set = Map::new();
                    set.set("error", e.to_string());
                    set
                }
            };
            set.set("set", id.as_str());
            sets.push(set);
        }
        Ok(answer(TileSets { sets }))
    })
    .await
}

async fn tile(
    State(node): State<Shared>,
    person: Person,
    path: Result<Path<(String, u8, u32, u32)>, PathRejection>,
) -> Answer {
    person.needs(rights::LIST)?;
    let Path((set, z, x, y)) = path?;
    blocking(move || {
        let built = node.built();
        let (_, tiles) = built
            .assembled
            .tiles
            .iter()
            .find(|(id, _)| *id == set)
            .ok_or_else(|| ApiError::NotFound(format!("tile set {set}")))?;
        let tile = tiles.fresh_tile(z, x, y).map_err(|e| tile_refused(&e))?;
        let mut response = Response::new(Body::from(tile.image.bytes.as_ref().to_vec()));
        if let Ok(v) = HeaderValue::from_str(&tile.image.mime) {
            response.headers_mut().insert(header::CONTENT_TYPE, v);
        }
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, tile_kept(tile.fresh_s));
        Ok(response)
    })
    .await
}

/// How long a browser keeps a tile: as long as its tile set says it stays good, else it asks again each time.
fn tile_kept(fresh_s: Option<u64>) -> HeaderValue {
    match fresh_s {
        Some(seconds) if seconds > 0 => {
            HeaderValue::from_str(&format!("private, max-age={seconds}"))
                .unwrap_or_else(|_| HeaderValue::from_static("private, no-cache"))
        }
        _ => HeaderValue::from_static("private, no-cache"),
    }
}

/// A tile set's refusal as the API answers it: no such tile 404, coordinates it has not 400, a service that asks to
/// wait 503, one that failed or cannot be reached 502.
fn tile_refused(e: &ProviderError) -> ApiError {
    let why = e.to_string();
    if areyto_api::error::is_not_found(e) {
        ApiError::NotFound(format!("tile: {why}"))
    } else if e.status == Status::GUATIAO_ERR_BAD_VALUE {
        ApiError::BadRequest(why)
    } else if areyto_api::error::is_busy(e) {
        ApiError::Unavailable(why)
    } else {
        ApiError::Provider(why)
    }
}

async fn events(State(node): State<Shared>, asked: Asked, upgrade: WebSocketUpgrade) -> Answer {
    let person = still(&node, &asked).await?;
    let receiver = node.listen();
    Ok(upgrade.on_upgrade(move |socket| relay(socket, receiver, node, asked, person)))
}

/// The most events a listener relays at once: what is waiting for it, up to this many, is told apart with one query.
const RELAY_BATCH: usize = 256;

/// What `person` hears of `events`, in order, as JSON text: those for their audience, and of those about an item out
/// of their view, an `item.changed` as `item.left` and nothing of an `item.added`. One query for the whole batch;
/// when it cannot be told, every event is sent as it is.
async fn heard(
    node: &Shared,
    person: &Person,
    events: Vec<Arc<crate::node::Event>>,
) -> Vec<String> {
    let events: Vec<_> = events
        .into_iter()
        .filter(|e| e.audience.hears(&person.who.person, &person.rights))
        .collect();
    let items: Vec<String> = events
        .iter()
        .filter_map(|e| e.item.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let seen = if items.is_empty() {
        None
    } else {
        let (node, person) = (Arc::clone(node), person.clone());
        blocking(move || {
            let within = parsed(None, &person)?;
            Ok(node.store().seen(&within, &items)?)
        })
        .await
        .ok()
        .map(|seen| seen.into_iter().collect::<BTreeSet<_>>())
    };
    events
        .iter()
        .filter_map(|e| match (&e.item, &seen) {
            (Some(item), Some(seen)) if !seen.contains(item) => e.left.clone(),
            _ => Some(e.text.clone()),
        })
        .collect()
}

/// `lagged`, as JSON text.
fn lagged(missed: u64) -> Option<String> {
    Format::Json
        .render(&Happening::Lagged { missed })
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Who a request to hear events is now, when they may.
async fn still(node: &Shared, asked: &Asked) -> Result<Person, ApiError> {
    let (node, asked) = (Arc::clone(node), asked.clone());
    let person = blocking(move || person_of(&node, &asked)).await?;
    person.needs(rights::LIST)?;
    Ok(person)
}

/// Sends `person` the events they hear ([`heard`]), each as the JSON text it was rendered as once; a client that falls
/// behind hears `lagged` with how many it missed. A socket is pinged every [`PING`], when who `asked` is judged again: a
/// sign-in that ended ends it, as a close or a read error does.
async fn relay(
    mut socket: WebSocket,
    mut receiver: tokio::sync::broadcast::Receiver<Arc<crate::node::Event>>,
    node: Shared,
    asked: Asked,
    mut person: Person,
) {
    use tokio::sync::broadcast::error::{RecvError, TryRecvError};
    let mut ping = tokio::time::interval(PING);
    ping.tick().await;
    loop {
        let texts: Vec<String> = tokio::select! {
            event = receiver.recv() => match event {
                Ok(event) => {
                    let mut events = vec![event];
                    let mut missed = None;
                    while events.len() < RELAY_BATCH {
                        match receiver.try_recv() {
                            Ok(event) => events.push(event),
                            Err(TryRecvError::Lagged(n)) => {
                                missed = Some(n);
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    let mut texts = heard(&node, &person, events).await;
                    texts.extend(missed.and_then(lagged));
                    texts
                }
                Err(RecvError::Lagged(missed)) => lagged(missed).into_iter().collect(),
                Err(RecvError::Closed) => return,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => continue,
            },
            _ = ping.tick() => {
                match still(&node, &asked).await {
                    Ok(now) => person = now,
                    Err(ApiError::Unauthorized | ApiError::Forbidden(_)) => return,
                    // Accounts that cannot be read now say nothing of the person.
                    Err(_) => {}
                }
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    return;
                }
                continue;
            }
        };
        for text in texts {
            if socket.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }
}

/// A server running on its own thread, until stopped or dropped.
#[derive(Debug)]
pub struct Running {
    addr: SocketAddr,
    tls: bool,
    stop: Option<tokio::sync::watch::Sender<bool>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    /// Serves `node` on `listen` (`address:port`; port 0 takes a free one).
    ///
    /// # Errors
    ///
    /// When the runtime cannot start or the address cannot be bound.
    pub fn start(node: Shared, listen: &str) -> std::io::Result<Running> {
        Running::serve(node, listen, None, None)
    }

    /// [`Running::start`], serving the files of `site` beside the API ([`router_with_site`]).
    ///
    /// # Errors
    ///
    /// As [`Running::start`].
    pub fn start_with_site(
        node: Shared,
        listen: &str,
        site: Option<std::path::PathBuf>,
    ) -> std::io::Result<Running> {
        Running::serve(node, listen, None, site)
    }

    /// Serves `node` on `listen` over TLS, and its streams alone on a free loopback port over plain HTTP, which is
    /// where the node's own play targets read them.
    ///
    /// # Errors
    ///
    /// As [`Running::start`].
    pub fn start_tls(node: Shared, listen: &str, tls: &Tls) -> std::io::Result<Running> {
        Running::serve(node, listen, Some(tls), None)
    }

    /// Serves `node` on `listen`, over TLS when `tls` is given (as [`Running::start_tls`]), with the files of `site`
    /// beside the API when it is given (as [`Running::start_with_site`]).
    ///
    /// # Errors
    ///
    /// As [`Running::start`].
    pub fn serve(
        node: Shared,
        listen: &str,
        tls: Option<&Tls>,
        site: Option<std::path::PathBuf>,
    ) -> std::io::Result<Running> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let listener = runtime.block_on(tokio::net::TcpListener::bind(listen))?;
        let addr = listener.local_addr()?;
        // A wildcard address cannot be connected to: the node reaches itself on loopback.
        let reach = match addr.ip() {
            core::net::IpAddr::V4(ip) if ip.is_unspecified() => {
                SocketAddr::from((core::net::Ipv4Addr::LOCALHOST, addr.port()))
            }
            core::net::IpAddr::V6(ip) if ip.is_unspecified() => {
                SocketAddr::from((core::net::Ipv6Addr::LOCALHOST, addr.port()))
            }
            _ => addr,
        };
        let (stop, stopped) = tokio::sync::watch::channel(false);
        // Stopped when told to, or when nobody is left to say so.
        let until = move || {
            let mut stopped = stopped.clone();
            async move {
                let _ = stopped.wait_for(|stop| *stop).await;
            }
        };
        let app =
            router_with_site(Arc::clone(&node), site).into_make_service_with_connect_info::<Peer>();
        let thread = if let Some(tls) = tls {
            let own = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))?;
            node.set_base(&format!("http://{}", own.local_addr()?));
            node.set_served(&format!("https://{reach}"));
            let streams = stream_router(node).into_make_service_with_connect_info::<Peer>();
            let listener = {
                let _inside = runtime.enter();
                TlsListener::new(listener, tls)?
            };
            std::thread::spawn(move || {
                runtime.block_on(async move {
                    let _ = tokio::join!(
                        axum::serve(listener, app).with_graceful_shutdown(until()),
                        axum::serve(own, streams).with_graceful_shutdown(until()),
                    );
                });
            })
        } else {
            node.set_base(&format!("http://{reach}"));
            std::thread::spawn(move || {
                runtime.block_on(async move {
                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(until())
                        .await;
                });
            })
        };
        Ok(Running {
            addr,
            tls: tls.is_some(),
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// The address it listens on.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// `http://<addr>`, or `https://<addr>` over TLS.
    pub fn url(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://{}", self.addr)
    }

    /// Blocks until it stops.
    pub fn wait(mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(true);
        }
    }
}
