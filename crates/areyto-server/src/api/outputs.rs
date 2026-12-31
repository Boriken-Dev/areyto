//! Negotiation for items given by output providers.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::cmp::Reverse;
use std::sync::Mutex;
use std::time::Instant;

extern crate alloc;

mod form;
pub(crate) use form::NodeForms;

use areyto_api::ByteStream;
use areyto_api::facets::Selector;
use areyto_api::formats;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::schema::FieldRef;
use areyto_api::guatiao::{FromValue, Map, Status, ToValue, Value};
use areyto_api::kinds::output::{
    Offer, Original, Output, OutputAsk, OutputInfo, OutputTake, Wanted, given, is_key,
};
use areyto_api::models::Image;
use areyto_api::playback::limit;
use areyto_core::forms::Subject;
use areyto_core::{Item, Store};
use axum::body::Body;
use axum::extract::RawQuery;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::IntoResponse;
use cibucan::outlet::{
    Answer as Named, Asked as OutletAsk, Item as ListingItem, Listing, OutletInfo, Pieces,
};

use super::{
    Answer, ApiError, Asked, Path, PathRejection, Person, Shared, State, blocking, escape, item_id,
    item_ref, known, rights, running, stream_answer,
};
use crate::negotiate::{answer, answer_with};
use crate::node::{Built, Node};
use crate::output::{Asker, Input, Job, PieceRequest, Viewer, Waiting, digest, lock};
use crate::tickets::{Holder, Ticket};

const RAW: &str = "application/octet-stream";

/// What an item's bytes are answered under: opened by itself, one runs no script and loads nothing else.
const POLICY: &str = "sandbox; default-src 'none'; img-src 'self' data:; media-src 'self'; \
    style-src 'unsafe-inline'";

pub(super) fn model_routes() -> axum::Router<Shared> {
    axum::Router::new().route("/api/v1/items/{id}/outputs", axum::routing::get(outputs))
}

/// Issues a ticket for a scope.
pub(super) type Issue<'a> = dyn FnMut(&str) -> Result<String, ApiError> + 'a;

pub(super) fn byte_routes() -> axum::Router<Shared> {
    axum::Router::new()
        .route(
            "/api/v1/items/{id}/content",
            axum::routing::get(content).options(super::cors::preflight),
        )
        .route("/api/v1/items/{id}/form", axum::routing::get(form::route))
        .route(
            "/api/v1/items/{id}/content/{ticket}/{provider}/{key}/{*name}",
            axum::routing::get(named).options(super::cors::preflight),
        )
}

fn failed(error: ProviderError) -> ApiError {
    match error.status {
        Status::GUATIAO_ERR_BAD_VALUE => ApiError::BadRequest(error.to_string()),
        Status::GUATIAO_ERR_NOT_FOUND => ApiError::NotFound("output resource".to_string()),
        Status::GUATIAO_ERR_BUSY => {
            ApiError::Busy(areyto_api::error::retry_after(&error).unwrap_or(1))
        }
        _ => ApiError::Provider(error.to_string()),
    }
}

fn item_path(id: &str) -> String {
    format!("/api/v1/items/{}/content", item_ref(id))
}

#[derive(Clone, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Offered {
    provider: String,
    #[map(flatten)]
    offer: Offer,
    outlet: Option<OutletInfo>,
    path: String,
}

impl Offered {
    fn format(&self) -> &str {
        self.outlet
            .as_ref()
            .map_or(&self.offer.format, |outlet| &outlet.format)
    }

    /// An outlet supplies the listing's format while the offer supplies its parameters.
    fn playback_format(&self) -> String {
        match (&self.outlet, self.offer.format.split_once(';')) {
            (Some(outlet), Some((_, parameters))) => format!("{};{parameters}", outlet.format),
            _ => self.format().to_string(),
        }
    }
}

#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Judgement {
    provider: String,
    #[map(flatten)]
    original: Original,
}

#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct AsIs {
    format: String,
    path: String,
    judgements: Vec<Judgement>,
}

#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Available {
    original: Option<AsIs>,
    offers: Vec<Offered>,
    outputs: Vec<OutputInfo>,
    why: Vec<String>,
    /// Said when nothing fits what was asked, as every refusal says it.
    error: Option<String>,
    code: Option<String>,
}

pub(super) fn properties(schema: Option<&Value>) -> Map {
    schema
        .cloned()
        .and_then(|schema| Map::try_from(schema).ok())
        .and_then(|schema| schema.get("properties").cloned())
        .and_then(|properties| Map::try_from(properties).ok())
        .unwrap_or_default()
}

fn declares(properties: &Map, name: &str) -> bool {
    properties.get(name).is_some()
}

fn ask_fits(info: &OutputInfo, ask: &OutputAsk) -> bool {
    if ask.key.is_some() {
        return true;
    }
    let options = properties(info.options.as_ref());
    ask.options.keys().all(|name| declares(&options, name))
        && ask
            .limits
            .keys()
            .all(|name| info.limits.iter().any(|limit| limit == name))
        && ask
            .tracks
            .keys()
            .all(|name| info.tracks.iter().any(|track| track == name))
        && ask
            .selector
            .as_ref()
            .is_none_or(|slice| info.selectors.contains(&slice.kind))
        && ask.takes.iter().all(|take| {
            take.limits
                .keys()
                .all(|name| info.limits.iter().any(|limit| limit == name))
        })
}

fn input(node: &Node, built: &Built, item: &Item) -> Result<Input, ApiError> {
    let subject = Subject::read(&*node.store(), item)?;
    Ok(input_of(built, &subject))
}

/// What outputs are shown of an item, from what was read of it.
fn input_of(built: &Built, subject: &Subject) -> Input {
    let item = &subject.item;
    let beside = super::media::belonging(item, built.providers(), &subject.siblings);
    let mut input = Input::new(built, item, subject.whole.as_ref(), beside);
    input.item.facets = subject.facts.clone();
    crate::output::facets(&mut input.item, subject.values.clone());
    input
}

/// An option's value as a parameter of an address spells it.
fn as_text(value: &Value) -> String {
    String::from_value(value).unwrap_or_else(|_| {
        let bytes = crate::negotiate::Format::Json
            .render(value)
            .unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Each of `fields` as a parameter named after `prefix`.
fn push_fields(path: &mut String, prefix: &str, fields: &Map) {
    for field in fields {
        let text = as_text(field.value());
        path.push_str(&format!(
            "&{prefix}{}={}",
            escape(field.key()),
            escape(&text)
        ));
    }
}

/// An offer's address, using its key to carry the plan.
fn content_path(id: &str, offered: &Offered) -> String {
    let selected = format!("{}:{}", offered.provider, offered.offer.key);
    let mut path = format!(
        "{}?format={}&output={}",
        item_path(id),
        escape(offered.format()),
        escape(&selected)
    );
    if offered.offer.given == given::UNITS {
        path.push_str("&unit=0");
    }
    path
}

fn takes_item(info: &OutputInfo, item: &Item) -> bool {
    let format = item.format.as_deref().unwrap_or(RAW);
    info.takes.iter().any(|take| formats::matches(take, format))
}

/// Which outputs are asked.
#[derive(Clone, Copy)]
enum Wants<'a> {
    /// Every one, for a list of what there is.
    Listed,
    /// What plays the item, or the one output named. One that accompanies an item is asked only when named.
    Played(Option<&'a str>),
}

fn available(
    state: Option<&crate::output::State>,
    built: &Arc<Built>,
    item: &Item,
    input: &Input,
    ask: &OutputAsk,
    wanted: Wants<'_>,
    failure: &mut Option<ProviderError>,
) -> Result<Available, ApiError> {
    let only = match wanted {
        Wants::Listed => None,
        Wants::Played(only) => only,
    };
    let mut available = Available {
        original: item.source.as_ref().map(|_| AsIs {
            format: item.format.clone().unwrap_or_else(|| RAW.to_string()),
            path: item_path(&item.id),
            judgements: Vec::new(),
        }),
        outputs: built
            .assembled
            .outputs
            .iter()
            .filter(|(info, _)| takes_item(info, item))
            .map(|(info, _)| info.clone())
            .collect(),
        offers: Vec::new(),
        why: Vec::new(),
        error: None,
        code: None,
    };
    if !available.outputs.is_empty() && state.is_some_and(|state| !state.enabled) {
        available
            .why
            .push("this node is set to convert nothing".to_string());
    }
    for (info, provider) in &built.assembled.outputs {
        if !takes_item(info, item) || !ask_fits(info, ask) || only.is_some_and(|id| id != info.id) {
            continue;
        }
        if info.accompanies && matches!(wanted, Wants::Played(None)) {
            continue;
        }
        let mut asked = match &ask.key {
            Some(key) => OutputAsk {
                key: Some(key.clone()),
                ..OutputAsk::default()
            },
            None => ask.clone(),
        };
        for take in &mut asked.takes {
            take.format = pattern(&take.format);
        }
        for take in asked.takes.clone() {
            let (essence, parameters) = take.format.split_once(';').unwrap_or((&take.format, ""));
            for (outlet, _) in &built.assembled.outlets {
                if core::iter::once(&outlet.format)
                    .chain(&outlet.also)
                    .any(|f| formats::matches(essence, f))
                {
                    asked.takes.extend(
                        outlet
                            .takes
                            .iter()
                            .filter(|format| {
                                take.piece_format
                                    .as_ref()
                                    .is_none_or(|piece| formats::matches(format, piece))
                            })
                            .map(|format| OutputTake {
                                format: if parameters.is_empty() {
                                    format.clone()
                                } else {
                                    format!("{format};{parameters}")
                                },
                                piece_format: take.piece_format.clone(),
                                limits: take.limits.clone(),
                            }),
                    );
                }
            }
        }
        let offered = match provider.offers(
            input.item.clone(),
            asked,
            input.lent(built, state, &info.id),
        ) {
            Ok(offered) => offered,
            // A wrong ask is the asker's to hear, and so is the failure of the output they named.
            Err(why) if only.is_some() || why.status == Status::GUATIAO_ERR_BAD_VALUE => {
                return Err(failed(why));
            }
            Err(why) => {
                available.why.push(format!("{}: {why}", info.id));
                failure.get_or_insert(why);
                continue;
            }
        };
        available.why.extend(offered.why);
        if let (Some(as_is), Some(original), false) =
            (&mut available.original, offered.original, info.accompanies)
        {
            as_is.judgements.push(Judgement {
                provider: info.id.clone(),
                original,
            });
        }
        for offer in offered.offers {
            if ask.key.as_ref().is_some_and(|key| *key != offer.key) {
                continue;
            }
            if !is_key(&offer.key) || !given::ALL.contains(&offer.given.as_str()) {
                available
                    .why
                    .push(format!("{} gave an invalid offer", info.id));
                continue;
            }
            let outlet = if offer.given == given::PIECES {
                let Some(outlet) = built
                    .assembled
                    .outlets
                    .iter()
                    .map(|(outlet, _)| outlet)
                    .find(|outlet| Some(outlet.id.as_str()) == offer.through.as_deref())
                    .filter(|outlet| safe_name(&outlet.entry))
                    .filter(|_| state.is_some_and(|state| state.enabled))
                else {
                    continue;
                };
                if !ask.takes.is_empty()
                    && !ask.takes.iter().any(|take| {
                        take.piece_format
                            .as_ref()
                            .is_none_or(|piece| formats::matches(piece, &offer.format))
                            && (ask.takes.iter().all(|take| take.piece_format.is_none())
                                || core::iter::once(&outlet.format).chain(&outlet.also).any(
                                    |format| {
                                        formats::matches(
                                            take.format.split(';').next().unwrap_or_default(),
                                            format,
                                        )
                                    },
                                ))
                    })
                {
                    continue;
                }
                Some(outlet.clone())
            } else {
                None
            };
            let mut offered = Offered {
                provider: info.id.clone(),
                offer,
                outlet,
                path: String::new(),
            };
            offered.path = content_path(&item.id, &offered);
            available.offers.push(offered);
        }
    }
    Ok(available)
}

/// The most bytes of a picture an output makes for a card.
const MAX_DRAWN: u64 = 64 * 1024 * 1024;

/// Whether an output says that it gives pictures of `slice` alone, for an item such as `item`, on a node that converts.
pub(super) fn draws(node: &Node, built: &Built, item: &Item, slice: &Selector) -> bool {
    let ask = picture_ask(Some(slice), super::artwork::DEFAULT_EDGE);
    node.outputs.get().is_some_and(|state| state.enabled)
        && item.source.is_some()
        && built
            .assembled
            .outputs
            .iter()
            .any(|(info, _)| takes_item(info, item) && ask_fits(info, &ask))
}

/// What is asked for a picture browsers draw, of `slice` or of the whole item, no larger than `edge`.
fn picture_ask(slice: Option<&Selector>, edge: u32) -> OutputAsk {
    let mut ask = OutputAsk {
        takes: super::artwork::DRAWN
            .map(|format| OutputTake {
                piece_format: None,
                format: format.to_string(),
                ..OutputTake::default()
            })
            .to_vec(),
        selector: slice.cloned(),
        ..OutputAsk::default()
    };
    ask.limits.set(limit::MAX_EDGE, edge);
    ask
}

/// `item`, or `slice` of it alone, as a picture no larger than `edge`, from the first of its outputs that gives it as
/// one whole; `None` when none does.
///
/// # Errors
///
/// What the first output that failed answers, when no other gives one.
pub(super) fn drawn(
    node: &Node,
    built: &Arc<Built>,
    item: &Item,
    slice: Option<&Selector>,
    edge: u32,
    asker: Option<Arc<Asker>>,
) -> Result<Option<Image>, ProviderError> {
    let input =
        input(node, built, item).map_err(|why| areyto_api::error::internal(&why.to_string()))?;
    let state = node.outputs.get().map(Arc::as_ref);
    let ask = picture_ask(slice, edge);
    let made = |info: &OutputInfo, provider: &dyn Output| {
        let lent = input.lent(built, state, &info.id);
        let offers = provider.offers(input.item.clone(), ask.clone(), lent)?;
        let whole =
            |offer: &Offer| offer.played && offer.given == given::UNITS && offer.units == Some(1);
        let Some(offer) = offers.offers.into_iter().find(whole) else {
            return Ok(None);
        };
        let wanted = Wanted {
            key: offer.key,
            unit: Some(0),
            ..Wanted::default()
        };
        let lent = input.lent_for_unit(built, state, &info.id, asker.clone());
        let mut source = provider.open(input.item.clone(), wanted, lent)?;
        let reader = areyto_kit::Reader::new(&mut *source);
        Ok(Some(Image {
            mime: offer.format,
            bytes: areyto_kit::thumbnail::read_capped(reader, MAX_DRAWN)?.into(),
        }))
    };
    let mut failed = None;
    for (info, provider) in &built.assembled.outputs {
        // One that only accompanies the item does not stand for the whole of it.
        if (info.accompanies && slice.is_none()) || !takes_item(info, item) || !ask_fits(info, &ask)
        {
            continue;
        }
        match made(info, &**provider) {
            Ok(Some(image)) => return Ok(Some(image)),
            Ok(None) => {}
            Err(why) => failed = failed.or(Some(why)),
        }
    }
    failed.map_or(Ok(None), Err)
}

async fn outputs(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::STREAM)?;
    let id = item_id(&id)?;
    blocking(move || {
        let item = known(&node, &id)?;
        let built = node.built();
        let input = input(&node, &built, &item)?;
        Ok(answer(available(
            node.outputs.get().map(Arc::as_ref),
            &built,
            &item,
            &input,
            &OutputAsk::default(),
            Wants::Listed,
            &mut None,
        )?))
    })
    .await
}

#[derive(Default)]
struct Query {
    format: Option<String>,
    output: Option<String>,
    unit: Option<u64>,
    ticket: Option<String>,
    fields: Vec<(String, String)>,
}

fn query(params: Option<&str>) -> Result<Query, ApiError> {
    let mut query = Query::default();
    let params = params.unwrap_or_default();
    if params.len() > 8192 {
        return Err(ApiError::BadRequest("output query is too long".to_string()));
    }
    let mut seen = std::collections::HashSet::new();
    for pair in params.split('&').filter(|part| !part.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = decode(name, true)
            .ok_or_else(|| ApiError::BadRequest("invalid query name".to_string()))?;
        let value = decode(value, true)
            .ok_or_else(|| ApiError::BadRequest(format!("invalid value for {name}")))?;
        if !seen.insert(name.clone()) {
            return Err(ApiError::BadRequest(format!("repeated {name}")));
        }
        match name.as_str() {
            "format" => query.format = Some(value),
            "output" => query.output = Some(value),
            "ticket" => query.ticket = Some(value),
            "unit" => {
                query.unit = Some(
                    value
                        .parse()
                        .map_err(|_| ApiError::BadRequest("invalid unit".to_string()))?,
                )
            }
            _ => query.fields.push((name, value)),
        }
    }
    Ok(query)
}

fn decode(text: &str, form: bool) -> Option<String> {
    let mut bytes = text.bytes();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        decoded.push(match byte {
            b'%' => {
                let a = char::from(bytes.next()?).to_digit(16)?;
                let b = char::from(bytes.next()?).to_digit(16)?;
                (a * 16 + b) as u8
            }
            b'+' if form => b' ',
            _ => byte,
        });
    }
    String::from_utf8(decoded).ok()
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 1024
        && name.split('/').all(|part| {
            !part.is_empty()
                && part.len() <= 255
                && part.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'%')
                })
                && decode(part, false).is_some_and(|part| {
                    !matches!(part.as_str(), "." | "..")
                        && !part.contains(['/', '\\', '%', ':'])
                        && !part.chars().any(char::is_control)
                })
        })
}

fn atom(text: &str, most: usize) -> bool {
    !text.is_empty()
        && text.len() <= most
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Clone)]
struct Take {
    format: String,
    weight: u16,
    specificity: usize,
}

fn header_fields(text: &str, separator: char) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    let mut escaped = false;
    text.split(move |ch| {
        if escaped {
            escaped = false;
            return false;
        }
        match ch {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            _ => return !quoted && ch == separator,
        }
        false
    })
}

/// `*/*` as the pattern [`formats::matches`] takes every format by.
fn pattern(format: &str) -> String {
    format
        .strip_prefix("*/*")
        .map_or_else(|| format.to_string(), |rest| format!("*{rest}"))
}

fn takes(format: Option<&str>, headers: &HeaderMap) -> Vec<Take> {
    if let Some(format) = format {
        return vec![Take {
            format: pattern(format),
            weight: 1000,
            specificity: 0,
        }];
    }
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|line| header_fields(line, ','))
        .filter_map(|range| {
            let mut parts = header_fields(range, ';');
            let kind = parts.next()?.trim();
            if kind.is_empty() {
                return None;
            }
            let mut format = pattern(kind);
            let mut weight = 1000;
            let mut specificity =
                usize::from(!kind.starts_with('*')) + usize::from(!kind.ends_with('*'));
            for parameter in parts {
                if let Some((name, value)) = parameter.trim().split_once('=') {
                    if name.trim().eq_ignore_ascii_case("q") {
                        let q: f32 = value.trim().parse().ok()?;
                        if !(0.0..=1.0).contains(&q) {
                            return None;
                        }
                        weight = (q * 1000.0).round() as u16;
                        break;
                    }
                    format.push(';');
                    format.push_str(parameter);
                    specificity += 1;
                }
            }
            Some(Take {
                format,
                weight,
                specificity,
            })
        })
        .collect()
}

fn rank(format: &str, takes: &[Take]) -> Option<(u16, usize, Reverse<usize>)> {
    let (index, take) = takes
        .iter()
        .enumerate()
        .filter(|(_, take)| formats::matches(&take.format, format))
        .max_by_key(|(at, take)| (take.specificity, Reverse(*at)))?;
    (take.weight > 0).then_some((take.weight, take.specificity, Reverse(index)))
}

fn query_ask(query: &Query, takes: &[Take], infos: &[OutputInfo]) -> Result<OutputAsk, ApiError> {
    let mut wanted: Vec<_> = takes.iter().filter(|take| take.weight > 0).collect();
    wanted.sort_by_key(|take| Reverse(take.weight));
    let mut ask = OutputAsk {
        key: query
            .output
            .as_deref()
            .and_then(|selected| selected.split_once(':').map(|(_, key)| key.to_string())),
        takes: wanted
            .into_iter()
            .map(|take| OutputTake {
                piece_format: None,
                format: take.format.clone(),
                limits: Map::new(),
            })
            .collect(),
        ..OutputAsk::default()
    };
    for (name, text) in &query.fields {
        if let Some(limit) = name.strip_prefix("limit.") {
            ask.limits.set(limit, query_value(text)?);
        } else if let Some(track) = name.strip_prefix("track.") {
            let index: u32 = text
                .parse()
                .map_err(|_| ApiError::BadRequest(format!("invalid track {track}")))?;
            ask.tracks.set(track, index);
        } else {
            let requested = query
                .output
                .as_deref()
                .map(|output| output.split(':').next().unwrap_or_default());
            let property = infos
                .iter()
                .filter(|info| Some(info.id.as_str()) == requested)
                .chain(infos)
                .find_map(|info| properties(info.options.as_ref()).get(name).cloned())
                .ok_or_else(|| ApiError::BadRequest(format!("unknown option {name}")))?;
            let is_string = FieldRef::new(name, &property).and_then(|field| field.declared_type())
                == Some("string");
            ask.options.set(
                name,
                if is_string {
                    Value::from(text.as_str())
                } else {
                    query_value(text)?
                },
            );
        }
    }
    ask.check(infos).map_err(failed)?;
    Ok(ask)
}

fn query_value(text: &str) -> Result<Value, ApiError> {
    match serde_json::from_str(text) {
        Ok(value) => super::from_json(&value),
        Err(_) => Ok(Value::from(text)),
    }
}

/// Whether a request is answered by the item as it is with no output asked: then none has anything to say.
fn plainly(query: &Query, item: &Item, takes: &[Take]) -> bool {
    query.output.is_none()
        && query.unit.is_none()
        && query.fields.is_empty()
        && item.source.is_some()
        && takes_best(item.format.as_deref().unwrap_or(RAW), takes)
}

/// What gives `ask`: the item as it is, or the best offer of the outputs asked. `as_made` judges an offer by the format
/// it makes, not by what an outlet hands its pieces out as. `failure` is the first output's that failed.
#[allow(clippy::too_many_arguments)]
fn chosen(
    state: Option<&crate::output::State>,
    built: &Arc<Built>,
    item: &Item,
    input: &Input,
    (query, takes, ask): (&Query, &[Take], &OutputAsk),
    as_made: bool,
    failure: &mut Option<ProviderError>,
    why: &mut Vec<String>,
) -> Result<Chosen, ApiError> {
    if ask.key.as_deref().is_some_and(|key| !is_key(key)) {
        return Ok(Chosen::Missing);
    }
    let only = query
        .output
        .as_deref()
        .and_then(|selected| selected.split(':').next());
    let constrained = !ask.limits.is_empty() || !ask.tracks.is_empty();
    let found = available(state, built, item, input, ask, Wants::Played(only), failure)?;
    let chosen = choose(&found, query, takes, constrained, as_made);
    *why = found.why;
    Ok(chosen)
}

/// The unit of `offered` a request that names `unit` or none means: an item of one unit is that unit.
fn unit_of(offered: &Offered, unit: Option<u64>) -> Option<u64> {
    let one = offered.offer.given == given::UNITS && offered.offer.units == Some(1);
    unit.or(one.then_some(0))
}

enum Chosen {
    Original,
    Output(Box<Offered>),
    Missing,
}

fn choose(
    available: &Available,
    query: &Query,
    takes: &[Take],
    constrained: bool,
    as_made: bool,
) -> Chosen {
    let mut best = None;
    let mut chosen = Chosen::Missing;
    // An offer named by its key was judged when it was offered.
    let exact = query
        .output
        .as_ref()
        .is_some_and(|selected| selected.contains(':'));
    if query.output.is_none()
        && query.unit.is_none()
        && let Some(original) = &available.original
        && !query
            .fields
            .iter()
            .any(|(name, _)| !name.starts_with("limit.") && !name.starts_with("track."))
        && (!constrained || original.judgements.iter().any(|said| said.original.played))
        && let Some(score) = rank(&original.format, takes)
    {
        best = Some(score);
        chosen = Chosen::Original;
    }
    for offered in &available.offers {
        let unit = unit_of(offered, query.unit);
        if query.output.as_ref().is_some_and(|selected| {
            let (id, key) = selected
                .split_once(':')
                .map_or((selected.as_str(), None), |(id, key)| (id, Some(key)));
            id != offered.provider || key.is_some_and(|key| key != offered.offer.key)
        }) || (offered.offer.given == given::UNITS) != unit.is_some()
            || unit
                .zip(offered.offer.units)
                .is_some_and(|(unit, count)| unit >= count)
            || (constrained && !exact && !offered.offer.played && !takes.is_empty())
        {
            continue;
        }
        let score = if as_made {
            rank(&offered.offer.format, takes)
        } else {
            core::iter::once(offered.format())
                .chain(
                    offered
                        .outlet
                        .iter()
                        .flat_map(|outlet| outlet.also.iter().map(String::as_str)),
                )
                .filter_map(|format| rank(format, takes))
                .max()
        };
        if let Some(score) = score
            && best.is_none_or(|best| score > best)
        {
            best = Some(score);
            chosen = Chosen::Output(Box::new(offered.clone()));
        }
    }
    chosen
}

enum Content {
    Response(Box<axum::response::Response>),
    Bytes {
        source: areyto_api::guatiao::library::Object<dyn ByteStream>,
        size: i64,
        format: String,
        tag: Option<String>,
    },
}

fn vary(response: &mut axum::response::Response) {
    response
        .headers_mut()
        .append(header::VARY, HeaderValue::from_static("Accept"));
    sandbox(response);
}

fn sandbox(response: &mut axum::response::Response) {
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(POLICY),
    );
}

fn grant(node: &Node, token: &str, id: &str) -> Result<Ticket, ApiError> {
    let ticket = node
        .check_ticket(token, id)?
        .ok_or(ApiError::Unauthorized)?;
    if !super::may_still(&node.access, &ticket)? {
        return Err(ApiError::Unauthorized);
    }
    Ok(ticket)
}

pub(super) fn named_grant(
    id: &str,
    token: &str,
    provider: &str,
    key: &str,
) -> Option<(String, String)> {
    let mut fields = token.splitn(3, '.');
    let ticket = fields.next()?;
    let mode = fields.next()?;
    let outlet = fields.next()?;
    if atom(ticket, 2048)
        && matches!(mode, "v" | "s")
        && is_key(outlet)
        && is_key(provider)
        && is_key(key)
    {
        Some((scope(id, provider, key, outlet, mode), ticket.to_string()))
    } else {
        None
    }
}

fn scope(id: &str, output: &str, key: &str, outlet: &str, mode: &str) -> String {
    format!("output:{}", digest(&[id, output, key, outlet, mode]))
}

fn output_entry(
    node: &Node,
    item: &Item,
    offered: &Offered,
    person: &str,
    sign_in: Option<&crate::node::SignIn>,
    inherited: Option<&Ticket>,
) -> Result<String, ApiError> {
    let entry = EntryAddress::new(item, offered)?;
    let scope = entry.scope();
    let ticket = match inherited {
        Some(ticket) => {
            let holder = match &ticket.session {
                Some(session) => Holder::Session(session.clone()),
                None => Holder::Person(person.to_owned()),
            };
            let left = node.tickets.left(ticket);
            node.tickets
                .issue(&mut *node.store(), &scope, &holder, left)
                .map_err(ApiError::Internal)?
        }
        None => node.issue_ticket(&scope, person, sign_in, running(item))?.0,
    };
    Ok(entry.path(&ticket))
}

struct EntryAddress<'a> {
    item: &'a str,
    outlet: &'a OutletInfo,
    provider: &'a str,
    key: &'a str,
    mode: &'static str,
}

impl<'a> EntryAddress<'a> {
    fn new(item: &'a Item, offered: &'a Offered) -> Result<Self, ApiError> {
        Ok(Self {
            item: &item.id,
            outlet: offered
                .outlet
                .as_ref()
                .ok_or_else(|| ApiError::Internal("the offer has no outlet".to_string()))?,
            provider: &offered.provider,
            key: &offered.offer.key,
            mode: if offered.offer.varies { "v" } else { "s" },
        })
    }

    fn scope(&self) -> String {
        scope(
            self.item,
            self.provider,
            self.key,
            &self.outlet.id,
            self.mode,
        )
    }

    fn path(&self, ticket: &str) -> String {
        format!(
            "{}/{}.{}.{}/{}/{}/{}",
            item_path(self.item),
            ticket,
            self.mode,
            self.outlet.id,
            self.provider,
            self.key,
            self.outlet.entry
        )
    }
}

/// Whether a request for an item's bytes begins it: a look at its headers or a seek within it does not.
// A strong entity-tag is the validator this route supplies for range resumption (RFC 9110 §13.1.5).
fn range_matches(headers: &HeaderMap, tag: Option<&str>) -> bool {
    let mut validators = headers.get_all(header::IF_RANGE).iter();
    validators.next().is_none_or(|validator| {
        validators.next().is_none() && tag.is_some_and(|tag| validator.as_bytes() == tag.as_bytes())
    })
}

/// The validator of what an output makes: the same item, offer, unit and options give the same bytes.
fn made_tag(stamp: &str, offered: &Offered, unit: Option<u64>, options: &Map) -> String {
    let mut asked = unit.map_or_else(String::new, |unit| unit.to_string());
    push_fields(&mut asked, "", options);
    let made = digest(&[stamp, &offered.provider, &offered.offer.key, &asked]);
    format!("\"{made}\"")
}

/// The answer to one who holds the bytes `tag` names.
fn unchanged(tag: &str) -> Result<Content, ApiError> {
    let mut response = StatusCode::NOT_MODIFIED.into_response();
    response.headers_mut().insert(header::ETAG, as_header(tag)?);
    Ok(Content::Response(Box::new(response)))
}

/// Whether the item as it is beats whatever could be offered: nothing outranks the best liked of what is taken.
fn takes_best(format: &str, takes: &[Take]) -> bool {
    let best = takes
        .iter()
        .enumerate()
        .filter(|(_, take)| take.weight > 0)
        .map(|(at, take)| (take.weight, take.specificity, Reverse(at)))
        .max();
    best.is_some() && rank(format, takes) == best
}

async fn content(
    State(node): State<Shared>,
    Path(id): Path<String>,
    RawQuery(params): RawQuery,
    asked: Result<Asked, ApiError>,
    headers: HeaderMap,
    method: Method,
) -> Answer {
    if !atom(&id, 4096) {
        return Err(ApiError::BadRequest("invalid item reference".to_string()));
    }
    let id = item_id(&id)?;
    let query = query(params.as_deref())?;
    let head = method == Method::HEAD;
    let mut headers = headers;
    // What is made may wait for a place at an engine, and no longer than this request does.
    let asker = node.outputs.get().map(|state| state.asker());
    let waiting = asker.clone().map(Waiting::new);
    let content = blocking({
        let headers = headers.clone();
        move || {
            let (person, sign_in, inherited) = if let Some(token) = &query.ticket {
                if !atom(token, 2048) {
                    return Err(ApiError::Unauthorized);
                }
                let granted = grant(&node, token, &id)?;
                (granted.person.clone(), None, Some(granted))
            } else {
                let person = super::person_of(&node, &asked?)?;
                person.needs(rights::STREAM)?;
                (person.who.person, person.sign_in, None)
            };
            let item = known(&node, &id)?;
            let built = node.built();
            // Naming an output or a unit, and no format, takes whatever that gives.
            let unsaid = if query.output.is_some() || query.unit.is_some() {
                "*/*"
            } else {
                item.format.as_deref().unwrap_or(RAW)
            };
            let default_format = (!headers.contains_key(header::ACCEPT)).then_some(unsaid);
            let takes = takes(query.format.as_deref().or(default_format), &headers);
            let original = plainly(&query, &item, &takes);
            let input = if original {
                let whole = match (&item.part_of, &item.parent) {
                    (Some(_), Some(parent)) => node.store().item(parent)?,
                    _ => None,
                };
                Input::new(&built, &item, whole.as_ref(), Vec::new())
            } else {
                input(&node, &built, &item)?
            };
            let ask = query_ask(
                &query,
                &takes,
                &built
                    .assembled
                    .outputs
                    .iter()
                    .map(|(info, _)| info.clone())
                    .collect::<Vec<_>>(),
            )?;
            let state = node.outputs.get().map(Arc::as_ref);
            let chosen = if original {
                Chosen::Original
            } else {
                match chosen(
                    state,
                    &built,
                    &item,
                    &input,
                    (&query, &takes, &ask),
                    false,
                    &mut None,
                    &mut Vec::new(),
                )? {
                    Chosen::Missing => {
                        let available = available_for_refusal(state, &built, &item, &input)?;
                        return Ok(Content::Response(Box::new(answer_with(
                            StatusCode::NOT_ACCEPTABLE,
                            available,
                        ))));
                    }
                    chosen => chosen,
                }
            };
            let (mut source, format, tag) = match chosen {
                Chosen::Original => {
                    let tag = format!("\"{}\"", input.stamp);
                    if super::units::fresh(&headers, &tag) {
                        return unchanged(&tag);
                    }
                    let source =
                        areyto_core::play::bytes(&*node.store(), built.providers(), &item)?;
                    (
                        source,
                        item.format.unwrap_or_else(|| RAW.to_string()),
                        Some(tag),
                    )
                }
                Chosen::Output(offered) if offered.outlet.is_some() => {
                    let path = output_entry(
                        &node,
                        &item,
                        &offered,
                        &person,
                        sign_in.as_ref(),
                        inherited.as_ref(),
                    )?;
                    let mut response = StatusCode::SEE_OTHER.into_response();
                    response
                        .headers_mut()
                        .insert(header::LOCATION, as_header(&path)?);
                    return Ok(Content::Response(Box::new(response)));
                }
                Chosen::Output(offered) => {
                    let (_, provider) = built
                        .assembled
                        .outputs
                        .iter()
                        .find(|(info, _)| info.id == offered.provider)
                        .ok_or_else(|| ApiError::NotFound("output".to_string()))?;
                    let unit = unit_of(&offered, query.unit);
                    let tag = (!offered.offer.varies)
                        .then(|| made_tag(&input.stamp, &offered, unit, &ask.options));
                    if let Some(tag) = &tag
                        && super::units::fresh(&headers, tag)
                    {
                        return unchanged(tag);
                    }
                    let lent = input.lent_for_unit(&built, state, &offered.provider, asker);
                    let wanted = Wanted {
                        unit,
                        key: offered.offer.key,
                        options: ask.options,
                    };
                    // A unit is made as it is opened, whole, in memory.
                    let turn = (offered.offer.given == given::UNITS).then(|| node.drawing().turn());
                    let source = provider.open(input.item, wanted, lent).map_err(failed)?;
                    drop(turn);
                    (source, offered.offer.format, tag)
                }
                Chosen::Missing => unreachable!("a missing offer is answered above"),
            };
            let size = ByteStream::size(&mut *source).map_err(failed)?;
            Ok(Content::Bytes {
                source,
                size,
                format,
                tag,
            })
        }
    })
    .await?;
    if let Some(waiting) = waiting {
        waiting.answered();
    }
    let mut response = match content {
        Content::Response(response) => *response,
        Content::Bytes {
            source,
            size,
            format,
            tag,
        } => {
            if !range_matches(&headers, tag.as_deref()) {
                headers.remove(header::RANGE);
            }
            let mut response = stream_answer(source, size, Some(&format), &headers, head)?;
            if let Some(tag) = tag {
                response
                    .headers_mut()
                    .insert(header::ETAG, as_header(&tag)?);
            }
            response
        }
    };
    vary(&mut response);
    Ok(response)
}

/// Gives the outlet and the host the same listing object for a request.
#[derive(Clone)]
struct RequestListing(Arc<Mutex<Object<dyn Listing>>>);

impl Listing for RequestListing {
    fn item(&mut self) -> Result<ListingItem, ProviderError> {
        crate::output::lock(&self.0).item()
    }

    fn pieces(&mut self, rendition: &str) -> Result<Pieces, ProviderError> {
        crate::output::lock(&self.0).pieces(rendition)
    }
}

fn as_header(text: &str) -> Result<HeaderValue, ApiError> {
    HeaderValue::from_str(text)
        .map_err(|_| ApiError::Provider("an output gave an invalid header value".to_string()))
}

fn available_for_refusal(
    state: Option<&crate::output::State>,
    built: &Arc<Built>,
    item: &Item,
    input: &Input,
) -> Result<Available, ApiError> {
    let mut available = available(
        state,
        built,
        item,
        input,
        &OutputAsk::default(),
        Wants::Listed,
        &mut None,
    )?;
    available.error = Some("nothing this item is given in fits what was asked".to_string());
    available.code = Some("not_acceptable".to_string());
    Ok(available)
}

#[derive(Default)]
pub(super) struct PlaybackOutputs {
    pub choices: Vec<areyto_api::playback::Choice>,
    pub has_units: bool,
    pub original: Option<Original>,
    pub why: Vec<String>,
}

pub(super) fn playback_choices(
    node: &Node,
    built: &Arc<Built>,
    item: &Item,
    ask: &OutputAsk,
    ticket: Option<&str>,
    mut issue: Option<&mut Issue<'_>>,
) -> Result<PlaybackOutputs, ApiError> {
    use areyto_api::playback::{Choice, Size};
    if !built
        .assembled
        .outputs
        .iter()
        .any(|(info, _)| !info.accompanies && takes_item(info, item))
    {
        return Ok(PlaybackOutputs::default());
    }
    let input = input(node, built, item)?;
    let offers = available(
        node.outputs.get().map(Arc::as_ref),
        built,
        item,
        &input,
        ask,
        Wants::Played(None),
        &mut None,
    )?;
    let has_units = offers
        .offers
        .iter()
        .any(|offer| offer.offer.given == given::UNITS);
    let base = node.public_base();
    let mut choices = Vec::new();
    for offered in offers.offers {
        let path = match (offered.outlet.as_ref(), ticket, issue.as_deref_mut()) {
            (Some(_), _, Some(issue)) => {
                let entry = EntryAddress::new(item, &offered)?;
                entry.path(&issue(&entry.scope())?)
            }
            (None, Some(ticket), _) => {
                let mut path = format!("{}&ticket={ticket}", offered.path);
                push_fields(&mut path, "", &ask.options);
                path
            }
            _ => String::new(),
        };
        choices.push(Choice {
            format: offered.playback_format(),
            piece_format: offered
                .outlet
                .as_ref()
                .map(|_| offered.offer.format.clone()),
            how: offered.offer.how,
            takes: offered.offer.played,
            changes: offered.offer.differs,
            seek: offered.offer.seek.unwrap_or_default(),
            limits: offered.offer.measures,
            sizes: offered
                .offer
                .variants
                .into_iter()
                .map(|variant| Size {
                    name: variant.name,
                    limits: variant.measures,
                })
                .collect(),
            url: if path.is_empty() {
                String::new()
            } else {
                format!("{base}{path}")
            },
            path,
        });
    }
    let original = offers.original.and_then(|as_is| {
        as_is
            .judgements
            .into_iter()
            .map(|judgement| judgement.original)
            .max_by_key(|original| (original.format.is_some(), original.played))
    });
    Ok(PlaybackOutputs {
        choices,
        has_units,
        original,
        why: offers.why,
    })
}

const NAMED_SECONDS: i64 = 5;
const NAMED_ENTRIES: usize = 128;

struct NamedInput {
    built: Arc<Built>,
    item: Item,
    input: Input,
    read_at: i64,
}

struct NamedListing {
    input: Arc<NamedInput>,
    provider: String,
    key: String,
    listing: RequestListing,
}

/// The recent inputs and resolved listings for ticketed piece requests. No access decisions are kept here.
#[derive(Default)]
pub(crate) struct NamedCache {
    epoch: u64,
    inputs: VecDeque<Arc<NamedInput>>,
    listings: VecDeque<NamedListing>,
}

impl core::fmt::Debug for NamedCache {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("NamedCache")
            .field("inputs", &self.inputs.len())
            .field("listings", &self.listings.len())
            .finish()
    }
}

impl NamedCache {
    pub(crate) fn invalidate(&mut self, item: Option<&str>) {
        self.epoch = self.epoch.wrapping_add(1);
        self.inputs
            .retain(|kept| item.is_some_and(|id| kept.item.id != id));
        self.listings
            .retain(|kept| item.is_some_and(|id| kept.input.item.id != id));
    }

    fn expire(&mut self, now: i64) {
        let fresh =
            |input: &NamedInput| (0..NAMED_SECONDS).contains(&now.saturating_sub(input.read_at));
        self.inputs.retain(|kept| fresh(kept));
        self.listings.retain(|kept| fresh(&kept.input));
    }
}

fn named_input(node: &Node, built: &Arc<Built>, item: &Item) -> Result<Arc<NamedInput>, ApiError> {
    let read_at = node.now();
    let epoch = {
        let mut recent = lock(&node.named_outputs);
        recent.expire(read_at);
        if let Some(kept) = recent
            .inputs
            .iter()
            .find(|kept| Arc::ptr_eq(built, &kept.built) && kept.item == *item)
        {
            return Ok(Arc::clone(kept));
        }
        if recent.inputs.iter().any(|kept| kept.item.id == item.id) {
            recent.invalidate(Some(&item.id));
        }
        recent.epoch
    };
    let found = Arc::new(NamedInput {
        built: Arc::clone(built),
        item: item.clone(),
        input: input(node, built, item)?,
        read_at,
    });
    let mut recent = lock(&node.named_outputs);
    if recent.epoch == epoch {
        if let Some(kept) = recent
            .inputs
            .iter()
            .find(|kept| Arc::ptr_eq(built, &kept.built) && kept.item == *item)
        {
            return Ok(Arc::clone(kept));
        }
        recent.inputs.push_back(Arc::clone(&found));
        if recent.inputs.len() > NAMED_ENTRIES
            && let Some(evicted) = recent.inputs.pop_front()
        {
            recent
                .listings
                .retain(|kept| !Arc::ptr_eq(&evicted, &kept.input));
        }
    }
    Ok(found)
}

fn named_listing(
    node: &Node,
    input: &Arc<NamedInput>,
    provider: &str,
    key: &str,
    output: &dyn areyto_api::kinds::output::Output,
) -> Result<RequestListing, ApiError> {
    {
        let recent = lock(&node.named_outputs);
        if let Some(kept) = recent.listings.iter().find(|kept| {
            Arc::ptr_eq(input, &kept.input) && kept.provider == provider && kept.key == key
        }) {
            return Ok(kept.listing.clone());
        }
    }
    let lent = input
        .input
        .lent(&input.built, node.outputs.get().map(Arc::as_ref), provider);
    let listing = RequestListing(Arc::new(Mutex::new(
        output
            .listing(input.input.item.clone(), key.to_string(), lent)
            .map_err(failed)?,
    )));
    let mut recent = lock(&node.named_outputs);
    if recent.inputs.iter().any(|kept| Arc::ptr_eq(input, kept)) {
        recent.listings.push_back(NamedListing {
            input: Arc::clone(input),
            provider: provider.to_string(),
            key: key.to_string(),
            listing: listing.clone(),
        });
        if recent.listings.len() > NAMED_ENTRIES {
            recent.listings.pop_front();
        }
    }
    Ok(listing)
}

type NamedPath = Result<Path<(String, String, String, String, String)>, PathRejection>;

async fn named(State(node): State<Shared>, path: NamedPath, uri: Uri, method: Method) -> Answer {
    let started = Instant::now();
    let Path((id, token, provider, key, _)) = path?;
    let raw = uri
        .path()
        .splitn(10, '/')
        .nth(9)
        .unwrap_or_default()
        .to_string();
    let query = uri.query().map(str::to_string);
    let mut fields = token.splitn(3, '.');
    let ticket = fields.next().unwrap_or_default();
    let mode = fields.next().unwrap_or_default();
    let outlet = fields.next().unwrap_or_default();
    if !atom(&id, 4096)
        || !atom(ticket, 2048)
        || !matches!(mode, "v" | "s")
        || !is_key(outlet)
        || !is_key(&provider)
        || !is_key(&key)
        || !safe_name(&raw)
        || uri
            .path()
            .split('/')
            .skip(3)
            .take(6)
            .any(|part| part.contains('%'))
        || query.as_ref().is_some_and(|query| query.len() > 8192)
    {
        return Err(ApiError::BadRequest("invalid output address".to_string()));
    }
    let id = item_id(&id)?;
    let scoped = scope(&id, &provider, &key, outlet, mode);
    let varies = mode == "v";
    let ticket = ticket.to_string();
    let outlet = outlet.to_string();
    let head = method == Method::HEAD;
    blocking(move || {
        let granted = grant(&node, &ticket, &scoped)?;
        let viewer = Viewer {
            who: granted.session.clone().unwrap_or(ticket.clone()),
            owner: granted.session.unwrap_or(granted.person),
            item: id.clone(),
            behind: false,
        };
        let item = known(&node, &id)?;
        let built = node.built();
        let state = node
            .outputs
            .get()
            .filter(|state| state.enabled)
            .ok_or_else(|| ApiError::NotFound("making service".to_string()))?;
        let (_, output) = built
            .assembled
            .outputs
            .iter()
            .find(|(info, _)| info.id == provider)
            .ok_or_else(|| ApiError::NotFound("output".to_string()))?;
        let (told, outlet) = built
            .assembled
            .outlets
            .iter()
            .find(|(info, _)| info.id == outlet)
            .ok_or_else(|| ApiError::NotFound("outlet".to_string()))?;
        let held = named_input(&node, &built, &item)?;
        let input = &held.input;
        let begins = !head && raw == told.entry;
        let mut listing = named_listing(&node, &held, &provider, &key, &**output)?;
        let answer = outlet
            .answer(
                listing.clone().into_object(),
                OutletAsk {
                    name: raw,
                    query,
                    options: Map::new(),
                },
            )
            .map_err(failed)?;
        let mut response = match answer {
            Named::Text { format, body, .. } => {
                if begins {
                    state.makings.visit(&viewer.owner, &viewer.item);
                }
                served(&format, body.into_bytes(), head)?
            }
            Named::Missing => return Err(ApiError::NotFound("outlet name".to_string())),
            answer => {
                let (rendition, part, piece) = match answer {
                    Named::Start { rendition } => (rendition, None, None),
                    Named::Piece {
                        rendition,
                        piece,
                        part,
                    }
                    | Named::Later {
                        rendition,
                        piece,
                        part,
                    } => (rendition, part, Some(piece)),
                    _ => unreachable!("a list or missing resource was answered above"),
                };
                if part.is_some() {
                    return Err(ApiError::NotFound("partial piece".to_string()));
                }
                let described = listing
                    .item()
                    .map_err(failed)?
                    .renditions
                    .into_iter()
                    .find(|r| r.id == rendition)
                    .ok_or_else(|| ApiError::NotFound("rendition".to_string()))?;
                let pieces = listed(&mut listing, &rendition)?;
                let request = match piece {
                    None => PieceRequest::Start,
                    Some(number) => {
                        let at = pieces
                            .binary_search_by_key(&number, |piece| piece.number)
                            .map_err(|_| ApiError::NotFound("listed piece".to_string()))?;
                        PieceRequest::Piece(at)
                    }
                };
                if head {
                    let mut response = Body::empty().into_response();
                    response
                        .headers_mut()
                        .insert(header::CONTENT_TYPE, as_header(&described.format)?);
                    return Ok(response);
                }
                let lent = input.lender(&built, Some(state), &provider);
                let bytes = state.makings.get(
                    Job {
                        cache_key: digest(&[&input.stamp, &provider, &key, &rendition]),
                        group: digest(&[&input.stamp, &provider, &key]),
                        beside: described.beside,
                        provider,
                        output: Arc::clone(output),
                        item: input.item.clone(),
                        key,
                        rendition,
                        lent,
                        pieces,
                        varies,
                    },
                    request,
                    &viewer,
                    started,
                )?;
                grant(&node, &ticket, &scoped)?;
                served(&described.format, bytes, false)?
            }
        };
        sandbox(&mut response);
        Ok(response)
    })
    .await
}

/// A rendition's pieces, in the order they are made.
fn listed(
    listing: &mut RequestListing,
    rendition: &str,
) -> Result<Vec<cibucan::outlet::Piece>, ApiError> {
    let pieces = listing.pieces(rendition).map_err(failed)?.pieces;
    if pieces.is_empty()
        || pieces
            .windows(2)
            .any(|pair| pair[0].number.checked_add(1) != Some(pair[1].number))
    {
        return Err(ApiError::Provider(
            "the listing has no pieces or is out of order".to_string(),
        ));
    }
    Ok(pieces)
}

fn served(format: &str, bytes: Vec<u8>, head: bool) -> Answer {
    let length = bytes.len();
    let mut response = if head {
        Body::empty()
    } else {
        Body::from(bytes)
    }
    .into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, as_header(format)?);
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    Ok(response)
}
