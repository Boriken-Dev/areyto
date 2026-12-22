//! What the lookups found for an item, and a person's choice among it: `GET /api/v1/items/{id}/matches` answers each
//! lookup provider's link with its candidates; `POST` chooses one, none of them, or a search again; a candidate's
//! picture is fetched through the provider that found it.

use areyto_api::guatiao::{FromValue, ToValue};
use areyto_api::kinds::metadata::Candidate;
use areyto_api::models::Notice;
use areyto_core::lookup::{self, Choice};
use areyto_core::pair::MetaLink;
use axum::extract::Query as Params;
use axum::extract::rejection::QueryRejection;
use axum::http::{HeaderValue, header};
use axum::response::Response;

use super::{
    Answer, ApiError, Model, Path, Person, Shared, State, answer, blocking, item_id, known, rights,
};
use crate::api::personal::person_key;

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::get;
    axum::Router::new()
        .route("/api/v1/items/{id}/matches", get(list).post(choose))
        .route(
            "/api/v1/items/{id}/matches/{provider}/candidates/{n}/picture",
            get(picture),
        )
        .route("/api/v1/notices", get(notices))
}

/// `GET /api/v1/notices`: what the loaded metadata providers' terms ask to be shown, each with its provider.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Notices {
    notices: Vec<ProviderNotice>,
}

/// One provider's notice.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct ProviderNotice {
    provider: String,
    #[map(flatten)]
    notice: Notice,
}

async fn notices(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::VIEW)?;
    let notices = lookup::notices(node.built().providers())
        .into_iter()
        .map(|(provider, notice)| ProviderNotice { provider, notice })
        .collect();
    Ok(answer(Notices { notices }))
}

/// `GET /api/v1/items/{id}/matches`: each lookup provider's link of the item, its candidates best first, and whether
/// the caller may choose among them.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Matches {
    matches: Vec<MetaLink>,
    may_choose: bool,
}

async fn list(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::VIEW)?;
    let id = item_id(&id)?;
    let may_choose = person.needs(rights::EDIT_METADATA).is_ok();
    blocking(move || {
        known(&node, &id)?;
        let built = node.built();
        let matches = lookup::matches(&*node.store(), built.providers(), &id)?;
        Ok(answer(Matches {
            matches,
            may_choose,
        }))
    })
    .await
}

/// The body of a choice: `provider`, and one of `key` (a candidate's), `none` (none of them) or `again`.
#[derive(Debug, Default, FromValue)]
#[map(crate = ::areyto_api::guatiao, default)]
struct ChoiceBody {
    provider: String,
    key: Option<String>,
    none: bool,
    again: bool,
}

impl ChoiceBody {
    fn choice(&self) -> Result<Choice, ApiError> {
        match (&self.key, self.none, self.again) {
            (Some(key), false, false) => Ok(Choice::Candidate(key.clone())),
            (None, true, false) => Ok(Choice::None),
            (None, false, true) => Ok(Choice::Again),
            _ => Err(ApiError::BadRequest(
                "exactly one of `key`, `none` or `again`".to_string(),
            )),
        }
    }
}

/// `POST /api/v1/items/{id}/matches`: the caller's choice; answers the link as it is now.
async fn choose(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<ChoiceBody>, ApiError>,
) -> Answer {
    person.needs(rights::EDIT_METADATA)?;
    let id = item_id(&id)?;
    let Model(body) = body?;
    let choice = body.choice()?;
    let chooser = person_key(&person);
    blocking(move || {
        let item = known(&node, &id)?;
        let library = item
            .library
            .as_deref()
            .ok_or_else(|| ApiError::NotFound(format!("a library of item {id}")))?;
        let library = node.library(library)?;
        let built = node.built();
        let link = lookup::choose(
            &mut *node.store(),
            built.providers(),
            &library,
            &id,
            &body.provider,
            &choice,
            &chooser,
        )?;
        Ok(answer(link))
    })
    .await
}

/// `edge` in the query: the longer side wanted, in pixels.
#[derive(Debug, Default, serde::Deserialize)]
struct EdgeParam {
    edge: Option<u32>,
}

/// `GET /api/v1/items/{id}/matches/{provider}/candidates/{n}/picture?edge=N`: the first picture of the `n`th
/// candidate, fetched through `provider` and fitted to the edge; not kept, as it is shown only while choosing.
async fn picture(
    State(node): State<Shared>,
    person: Person,
    Path((id, provider, n)): Path<(String, String, usize)>,
    param: Result<Params<EdgeParam>, QueryRejection>,
) -> Answer {
    person.needs(rights::VIEW)?;
    let id = item_id(&id)?;
    let Params(param) = param?;
    let edge = super::edge(param.edge);
    blocking(move || {
        let item = known(&node, &id)?;
        let built = node.built();
        let providers = built.providers();
        let lacks = || ApiError::NotFound(format!("a picture of candidate {n} of {provider}"));
        let candidate: Candidate = lookup::matches(&*node.store(), providers, &id)?
            .into_iter()
            .find(|l| l.provider == provider)
            .and_then(|l| l.candidates.into_iter().nth(n))
            .ok_or_else(lacks)?;
        let mut art = candidate.artwork.into_iter().next().ok_or_else(lacks)?;
        art.edge = Some(edge);
        let metadata = providers.metadata_provider(&provider).ok_or_else(lacks)?;
        let image = metadata
            .provider
            .artwork(item.reference(), art, &mut lookup::Nowhere)
            .and_then(|image| {
                let _turn = node.drawing().turn();
                areyto_kit::thumbnail::fit(image.bytes.as_ref(), edge)
            })
            .map_err(|e| {
                ApiError::NotFound(format!("a picture of candidate {n} of {provider}: {e}"))
            })?;
        let mut response = Response::new(axum::body::Body::from(image.bytes.0));
        if let Ok(mime) = HeaderValue::from_str(&image.mime) {
            response.headers_mut().insert(header::CONTENT_TYPE, mime);
        }
        Ok(response)
    })
    .await
}
