//! How a client and the node agree on how an item is played: the client says what it takes, the node answers its
//! choices, best first, each with a ticketed address ([`areyto_core::playback`] chooses); and what this node can
//! convert, from the converters it has.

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
    body: Result<Option<Model<PlaybackAsk>>, ApiError>,
) -> Answer {
    person.needs(rights::STREAM)?;
    let id = item_id(&id)?;
    let ask = body?.map(|Model(ask)| ask).unwrap_or_default();
    blocking(move || {
        let item = known(&node, &id)?;
        let built = node.built();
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
        let plan = playback::plan(&item, &ask, &unit_formats, &ways)?;
        let (ticket, _) = node.issue_ticket(
            &id,
            &person.who.person,
            person.sign_in.as_ref(),
            super::running(&item),
        )?;
        let base = node.public_base().to_string();
        let choices = plan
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
        Ok(answer(Playback {
            item: plan.item,
            choices,
            why: plan.why,
        }))
    })
    .await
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
