//! How a client and the node agree on how an item is played: the client says what it takes, the node answers its
//! choices, best first, each with a ticketed address ([`areyto_core::playback`] chooses); and what this node can
//! convert, from the converters it has.

extern crate alloc;

use areyto_api::guatiao::{FromValue, Map, Schema, ToValue, Value};
use areyto_api::kinds::output::{OutputAsk, OutputInfo};
use areyto_api::playback::{Conversion, Conversions, Limits, Playback, PlaybackAsk, how, prefer};
use areyto_core::playback::{self, Serve};

use super::{
    Answer, ApiError, Path, Person, Shared, State, blocking, item_id, item_ref, known, rights,
    stream_path,
};
use crate::negotiate::{Model, answer};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/v1/items/{id}/playback", post(playback))
        .route("/api/v1/conversions", get(conversions))
}

/// The path of a choice served as `serve`, for item `id` with `ticket`.
fn path_of(id: &str, ticket: &str, serve: &Serve) -> String {
    match serve {
        Serve::Bytes => stream_path(id, ticket),
        Serve::Units { edge, format } => {
            let mut path = format!("/api/v1/items/{}/units/0?ticket={ticket}", item_ref(id));
            if let Some(edge) = edge {
                path.push_str(&format!("&edge={edge}"));
            }
            if let Some(format) = format {
                path.push_str(&format!("&format={}", super::escape(format)));
            }
            path
        }
    }
}

/// `POST /api/v1/items/{id}/playback`: the item's choices for what the body says the client takes; an empty body
/// says nothing, and every choice is answered. Needs `play.stream`: every choice carries a ticket.
async fn playback(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Option<Model<OutputAsk>>, ApiError>,
) -> Answer {
    person.needs(rights::STREAM)?;
    let id = item_id(&id)?;
    let requested = body?.map(|Model(ask)| ask).unwrap_or_default();
    blocking(move || {
        let item = known(&node, &id)?;
        let built = node.built();
        let issue = |scope: &str| {
            node.issue_ticket(
                scope,
                &person.who.person,
                person.sign_in.as_ref(),
                super::running(&item),
            )
            .map(|(ticket, _)| ticket)
        };
        let ticket = issue(&id)?;
        let mut issue = issue;
        Ok(answer(choose(
            &node,
            &built,
            &item,
            &requested,
            Some((&ticket, &mut issue)),
        )?))
    })
    .await
}

/// The same ordered choices for browser and target. Offers can be previewed without issuing a ticket.
pub(super) fn choose(
    node: &super::Node,
    built: &alloc::sync::Arc<crate::node::Built>,
    item: &areyto_core::Item,
    requested: &OutputAsk,
    tickets: Option<(&str, &mut super::outputs::Issue<'_>)>,
) -> Result<Playback, ApiError> {
    let (ticket, issue) = match tickets {
        Some((ticket, issue)) => (Some(ticket), Some(issue)),
        None => (None, None),
    };
    let ask = core_ask(requested, built)?;
    // Which tracks an item has is for its outputs to judge, but one with none has none to choose from.
    let trackless = item
        .shape
        .stream
        .as_ref()
        .is_none_or(|stream| stream.tracks.is_empty());
    if trackless && !requested.tracks.is_empty() {
        return Err(ApiError::BadRequest(
            "the item has no tracks to choose from".to_string(),
        ));
    }
    let extra = super::outputs::playback_choices(node, built, item, requested, ticket, issue)?;
    let unit_formats = built
        .providers()
        .content_type(&item.content_type)
        .map(|t| t.info.unit_formats.clone())
        .unwrap_or_default();
    let mut plan = playback::plan(
        item,
        &ask,
        if extra.has_units { &[] } else { &unit_formats },
    )?;
    let mut different_original = false;
    if let Some(original) = extra.original {
        let choice = &mut plan
            .choices
            .iter_mut()
            .find(|planned| planned.serve == Serve::Bytes)
            .expect("the original is always a choice")
            .choice;
        choice.takes = original.played
            && (!requested
                .takes
                .iter()
                .any(|take| take.piece_format.is_some())
                || requested.takes.iter().any(|take| {
                    take.piece_format.is_none()
                        && areyto_api::formats::matches(
                            take.format.split(';').next().unwrap_or_default(),
                            original.format.as_deref().unwrap_or(&choice.format),
                        )
                }));
        different_original = original.played && !original.differs.is_empty();
        choice.limits = original.measures;
        if let Some(format) = original.format {
            plan.item.format = Some(format.clone());
            choice.format = format;
        }
        if !choice.takes && !ask.takes.is_empty() {
            plan.why = Some(match original.differs.first() {
                Some(why) => format!("the original, {}, is taken but {why}", choice.format),
                None => format!(
                    "the original, {}, is in none of the formats taken",
                    choice.format
                ),
            });
        }
    }
    let base = node.public_base();
    let mut choices: Vec<_> = plan
        .choices
        .into_iter()
        .map(|planned| {
            let mut choice = planned.choice;
            if let Some(ticket) = ticket {
                let path = path_of(&item.id, ticket, &planned.serve);
                choice.url = format!("{base}{path}");
                choice.path = path;
            }
            choice
        })
        .collect();
    if !extra.choices.is_empty() {
        choices.extend(extra.choices);
        let original_first = ask.prefer.as_deref() == Some(prefer::ORIGINAL);
        choices.sort_by_key(|choice| {
            let original = choice.how == how::ORIGINAL;
            if original_first {
                (!original, !choice.takes, false)
            } else {
                (false, !choice.takes, original == different_original)
            }
        });
    }
    let why = plan
        .why
        .filter(|_| !choices.iter().any(|choice| choice.takes))
        .map(|why| {
            let rest = if extra.why.is_empty() {
                "this node makes no other format that is taken".to_string()
            } else {
                extra.why.join("; ")
            };
            format!("{why}; {rest}")
        });
    Ok(Playback {
        item: plan.item,
        choices,
        why,
    })
}

/// What the core's planner, which knows the original and an item's units, is asked: `asked` without what only an output
/// declares. A limit, a track or an option that neither knows is refused.
fn core_ask(asked: &OutputAsk, built: &crate::node::Built) -> Result<PlaybackAsk, ApiError> {
    let limits = Limits::schema().map_err(|e| ApiError::Internal(e.to_string()))?;
    let tracks = areyto_api::playback::TrackChoice::schema()
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let limits = super::outputs::properties(Some(&limits));
    let tracks = super::outputs::properties(Some(&tracks));
    let core = OutputInfo {
        limits: limits.keys().map(str::to_string).collect(),
        tracks: tracks.keys().map(str::to_string).collect(),
        ..OutputInfo::default()
    };
    let known: Vec<_> = core::iter::once(core)
        .chain(built.assembled.outputs.iter().map(|(info, _)| info.clone()))
        .collect();
    if asked.selector.is_some() {
        return Err(ApiError::BadRequest(
            "an item is played whole: ask for the part it is, not for a slice".to_string(),
        ));
    }
    asked
        .check(&known)
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    for option in asked.options.keys() {
        if !known.iter().any(|info| {
            super::outputs::properties(info.options.as_ref())
                .get(option)
                .is_some()
        }) {
            return Err(ApiError::BadRequest(format!("unknown option {option}")));
        }
    }
    let retain = |values: &mut Map, keys: &Map| {
        let unknown: Vec<_> = values
            .keys()
            .filter(|key| keys.get(key).is_none())
            .map(str::to_string)
            .collect();
        for key in unknown {
            values.remove(&key);
        }
    };
    let mut asked = asked.clone();
    retain(&mut asked.limits, &limits);
    retain(&mut asked.tracks, &tracks);
    asked.takes.retain(|take| take.piece_format.is_none());
    for take in &mut asked.takes {
        retain(&mut take.limits, &limits);
    }
    let mut raw = Map::try_from(
        asked
            .to_value()
            .map_err(|e| ApiError::BadRequest(e.to_string()))?,
    )
    .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let takes = asked
        .takes
        .into_iter()
        .map(|take| {
            Ok(areyto_api::playback::Take {
                format: take.format,
                limits: Limits::from_value(&Value::from(take.limits))
                    .map_err(|e| ApiError::BadRequest(e.to_string()))?,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    raw.set(
        "takes",
        takes
            .to_value()
            .map_err(|e| ApiError::BadRequest(e.to_string()))?,
    );
    raw.remove("options");
    raw.remove("key");
    raw.remove("selector");
    PlaybackAsk::from_value(&Value::from(raw)).map_err(|e| ApiError::BadRequest(e.to_string()))
}

/// The media types an engine's input is for. One that names none takes a form the node knows nothing of.
fn taken(accepts: &[cibucan::Limit]) -> Vec<String> {
    accepts
        .iter()
        .filter_map(|limit| match limit.property.as_str() {
            cibucan::model::bytes::TYPE => Vec::<String>::from_value(&limit.value).ok(),
            "top" => String::from_value(&limit.value)
                .ok()
                .map(|top| vec![format!("{top}/*")]),
            _ => None,
        })
        .flatten()
        .collect()
}

/// `GET /api/v1/conversions`: every edge of every converter this node has. Needs `play`.
async fn conversions(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::PLAY)?;
    blocking(move || {
        let here = node.identity().0.id;
        let built = node.built();
        let mut conversions: Vec<Conversion> = built
            .providers()
            .converters
            .iter()
            .flat_map(|c| c.info.edges.iter())
            .map(|edge| Conversion {
                from: edge.from.clone(),
                to: edge.to.clone(),
                limits: Limits::default(),
                devices: edge.compute.clone(),
                node: here.clone(),
            })
            .collect();
        // A node set to make nothing has its engines' steps loaded all the same.
        if node.outputs.get().is_some_and(|outputs| outputs.enabled) {
            for engine in built.output_engines.known() {
                for edge in &engine.edges.edges {
                    for from in edge.takes.iter().flat_map(|input| taken(&input.accepts)) {
                        conversions.extend(edge.gives.iter().filter_map(|output| {
                            let to = output
                                .sets
                                .get("format")
                                .or_else(|| output.sets.get(cibucan::model::bytes::TYPE))?;
                            Some(Conversion {
                                from: from.clone(),
                                to: String::from_value(to).ok()?,
                                limits: Limits::default(),
                                devices: Vec::new(),
                                node: here.clone(),
                            })
                        }));
                    }
                }
            }
        }
        Ok(answer(Conversions { conversions }))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_units_path_names_unit_0_with_its_edge_and_format() {
        let serve = Serve::Units {
            edge: Some(800),
            format: Some("image/webp".to_string()),
        };
        assert_eq!(
            path_of("a", "T", &serve),
            format!(
                "/api/v1/items/{}/units/0?ticket=T&edge=800&format=image%2Fwebp",
                item_ref("a")
            )
        );
    }
}
