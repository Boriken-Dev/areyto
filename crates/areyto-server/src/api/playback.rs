//! How a client and the node agree on how an item is played: the client says what it takes, the node answers its
//! choices, best first, each with a ticketed address ([`areyto_core::playback`] chooses); and what this node can
//! convert, from the converters it has.

use areyto_api::guatiao::{FromValue, Map, Schema, ToValue, Value};
use areyto_api::kinds::output::{OutputAsk, OutputInfo};
use areyto_api::playback::{Conversion, Conversions, Limits, Playback, PlaybackAsk};
use areyto_core::playback::{self, Serve, Ways};

use super::{
    Answer, ApiError, Path, Person, Shared, State, blocking, item_id, item_ref, known, rights,
    stream_path,
};
use crate::convert::Subject;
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
        Serve::Way(way) => super::hls::playlist_path(id, ticket, way),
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
        let ask = legacy_ask(&requested, &built)?;
        let (extra, has_units) =
            super::outputs::playback_choices(&node, &built, &item, &requested, &person)?;
        let unit_formats = built
            .providers()
            .content_type(&item.content_type)
            .map(|t| t.info.unit_formats.clone())
            .unwrap_or_default();
        let chosen = playback::chosen_tracks(&item, &ask.tracks)?;
        let ways = node
            .conversions()
            .map_or_else(Ways::default, |conversions| {
                let subject = Subject {
                    item: &item,
                    providers: built.providers(),
                };
                conversions.ways(subject, chosen, &ask)
            });
        let plan = playback::plan(
            &item,
            &ask,
            if has_units { &[] } else { &unit_formats },
            &ways,
        )?;
        let (ticket, _) = node.issue_ticket(
            &id,
            &person.who.person,
            person.sign_in.as_ref(),
            super::running(&item),
        )?;
        let base = node.public_base().to_string();
        let mut choices: Vec<_> = plan
            .choices
            .into_iter()
            .map(|planned| {
                let path = path_of(&id, &ticket, &planned.serve);
                let mut choice = planned.choice;
                choice.url = format!("{base}{path}");
                choice.path = path;
                choice
            })
            .collect();
        // Why today's choices fall short is not so when an output gives one that does not.
        let why = plan
            .why
            .filter(|_| !extra.iter().any(|choice| choice.takes));
        choices.extend(extra);
        Ok(answer(Playback {
            item: plan.item,
            choices,
            why,
        }))
    })
    .await
}

fn legacy_ask(asked: &OutputAsk, built: &crate::node::Built) -> Result<PlaybackAsk, ApiError> {
    let limits = Limits::schema().map_err(|e| ApiError::Internal(e.to_string()))?;
    let tracks = areyto_api::playback::TrackChoice::schema()
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let limits = super::outputs::properties(Some(&limits));
    let tracks = super::outputs::properties(Some(&tracks));
    let legacy = OutputInfo {
        limits: limits.keys().map(str::to_string).collect(),
        tracks: tracks.keys().map(str::to_string).collect(),
        ..OutputInfo::default()
    };
    let known: Vec<_> = core::iter::once(legacy)
        .chain(built.assembled.outputs.iter().map(|(info, _)| info.clone()))
        .collect();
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
    for take in &mut asked.takes {
        retain(&mut take.limits, &limits);
    }
    let mut raw = Map::try_from(
        asked
            .to_value()
            .map_err(|e| ApiError::BadRequest(e.to_string()))?,
    )
    .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    raw.remove("options");
    raw.remove("key");
    PlaybackAsk::from_value(&Value::from(raw)).map_err(|e| ApiError::BadRequest(e.to_string()))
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
        let engines = node.conversions().map(|c| c.abilities());
        for ability in engines.iter().flatten().flat_map(|e| &e.abilities) {
            conversions.push(Conversion {
                from: ability.from.clone(),
                to: ability.to.clone(),
                limits: Limits::default(),
                devices: Vec::new(),
                node: here.clone(),
            });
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
