//! The people of this node and what they may do: accounts made, changed, removed and signed out, and the grants by
//! group and by person. Nobody takes away their own last way to `manage`.

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::IntoResponse as _;

use super::{
    Answer, ApiError, Model, Person, Shared, State, answer, answer_with, blocking,
};
use crate::access::{Access, AccessError, Account, Change, Grant, Who, kinds, rights};
use crate::node::Node;

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{delete, get, patch, put};
    axum::Router::new()
        .route("/api/v1/accounts", get(accounts).post(make))
        .route("/api/v1/accounts/{name}", patch(change).delete(remove))
        .route("/api/v1/accounts/{name}/sign-ins", delete(sign_out))
        .route("/api/v1/grants", get(grants))
        .route("/api/v1/grants/{subject}", put(grant).delete(ungrant))
}

/// The kind of an account the directory holds.
const DIRECTORY: &str = "directory";

const OWN_LAST_WAY: &str = "this would take away your own last way to `manage`";

/// `GET /api/v1/accounts`: the accounts kept here, why any of them cannot be used, and the directory's signed in now.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Accounts {
    accounts: Vec<Account>,
}

/// `POST /api/v1/accounts`. No `Debug`: it holds a password.
#[derive(FromValue, ToValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct NewAccount {
    name: String,
    /// [`kinds::PASSWORD`] or [`kinds::KEY`].
    kind: String,
    password: Option<String>,
    #[map(default)]
    groups: Vec<String>,
}

/// The key of an account made with one, answered once. No `Debug`: it holds the key.
#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Made {
    key: Option<String>,
}

/// `PATCH /api/v1/accounts/{name}`: what is not said stays. No `Debug`: it holds a password.
#[derive(FromValue, ToValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct AccountChange {
    groups: Option<Vec<String>>,
    disabled: Option<bool>,
    password: Option<String>,
}

/// One right, and what it allows.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Right {
    name: String,
    about: String,
}

/// `GET /api/v1/grants`: the grants, whether areyto.cfg sets them, and the rights there are.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Grants {
    configured: bool,
    grants: Vec<Grant>,
    rights: Vec<Right>,
}

/// `PUT /api/v1/grants/{subject}`.
#[derive(Debug, FromValue, ToValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Rights {
    rights: Vec<String>,
}

fn kept(e: AccessError) -> ApiError {
    ApiError::Internal(e.to_string())
}

fn refused(e: AccessError) -> ApiError {
    ApiError::BadRequest(e.to_string())
}

fn missing(name: &str) -> ApiError {
    ApiError::NotFound(format!("account `{name}`"))
}

/// The accounts kept here, then the directory's signed in now.
fn listed(node: &Node) -> Result<Vec<Account>, ApiError> {
    let mut accounts = node.access.accounts().map_err(kept)?;
    accounts.extend(
        node.sign_ins
            .directory_signed_in()?
            .into_iter()
            .map(|who| Account {
                name: who.name,
                kind: DIRECTORY.to_owned(),
                groups: who.groups,
                disabled: false,
                unreadable_reason: None,
            }),
    );
    Ok(accounts)
}

async fn accounts(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        Ok(answer(Accounts {
            accounts: listed(&node)?,
        }))
    })
    .await
}

async fn make(
    State(node): State<Shared>,
    person: Person,
    body: Result<Model<NewAccount>, ApiError>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    let Model(new) = body?;
    blocking(move || {
        let name = new.name.trim();
        if name.is_empty() {
            return Err(ApiError::BadRequest("`name`: an account has a name".into()));
        }
        if node.access.account_kept(name).map_err(kept)?.is_some() {
            return Err(ApiError::Conflict(format!(
                "`name`: the account name `{name}` is taken"
            )));
        }
        let groups: Vec<&str> = new.groups.iter().map(String::as_str).collect();
        let key = match new.kind.as_str() {
            kinds::KEY => Some(node.access.add_key(name, &groups).map_err(refused)?),
            kinds::PASSWORD => {
                let password = new.password.as_deref().unwrap_or_default();
                if password.is_empty() {
                    return Err(ApiError::BadRequest("`password`: type a password".into()));
                }
                node.access
                    .add_password(name, password, &groups)
                    .map_err(refused)?;
                None
            }
            other => {
                return Err(ApiError::BadRequest(format!(
                    "`kind`: `{other}` is not `password` or `key`"
                )));
            }
        };
        Ok(answer_with(StatusCode::CREATED, Made { key }))
    })
    .await
}

/// The id of the account `name`, kept here or one of the directory's signed in now.
fn id_of(node: &Node, name: &str) -> Result<String, ApiError> {
    if let Some((_, id)) = node.access.account_kept(name).map_err(kept)? {
        return Ok(id);
    }
    node.sign_ins
        .directory_signed_in()?
        .into_iter()
        .find(|who| who.name == name)
        .map(|who| who.person)
        .ok_or_else(|| missing(name))
}

/// Ends every sign-in of the account `name` with id `id`, for every process on the catalog.
fn end_sign_ins(node: &Node, name: &str, id: &str) -> Result<(), ApiError> {
    node.access.end_sign_ins(name).map_err(kept)?;
    node.sign_ins.end_all(id, None)?;
    Ok(())
}

async fn change(
    State(node): State<Shared>,
    person: Person,
    Path(name): Path<String>,
    body: Result<Model<AccountChange>, ApiError>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    let Model(change) = body?;
    blocking(move || {
        let (_, id) = node
            .access
            .account_kept(&name)
            .map_err(kept)?
            .ok_or_else(|| missing(&name))?;
        if id == person.who.person {
            let grouped = change.groups.as_ref().map(|groups| Who {
                groups: groups.clone(),
                ..person.who.clone()
            });
            if change.disabled == Some(true)
                || grouped.is_some_and(|who| !node.access.allows(&who, rights::MANAGE))
            {
                return Err(ApiError::Conflict(OWN_LAST_WAY.into()));
            }
        }
        if change.password.as_deref() == Some("") {
            return Err(ApiError::BadRequest("`password`: type a password".into()));
        }
        let changed = node
            .access
            .change(
                &name,
                &Change {
                    groups: change.groups.as_deref(),
                    disabled: change.disabled,
                    password: change.password.as_deref(),
                },
            )
            .map_err(refused)?;
        if !changed {
            return Err(missing(&name));
        }
        if change.password.is_some() {
            node.sign_ins.end_all(&id, None)?;
        }
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

async fn remove(State(node): State<Shared>, person: Person, Path(name): Path<String>) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        let (_, id) = node
            .access
            .account_kept(&name)
            .map_err(kept)?
            .ok_or_else(|| missing(&name))?;
        if id == person.who.person {
            return Err(ApiError::Conflict(OWN_LAST_WAY.into()));
        }
        node.sign_ins.end_all(&id, None)?;
        if !node.access.remove(&name).map_err(kept)? {
            return Err(missing(&name));
        }
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

async fn sign_out(State(node): State<Shared>, person: Person, Path(name): Path<String>) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        let id = id_of(&node, &name)?;
        end_sign_ins(&node, &name, &id)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

async fn grants(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        Ok(answer(Grants {
            configured: node.access.grants_configured(),
            grants: node.access.grants(),
            rights: Access::rights_said()
                .map(|(name, about)| Right {
                    name: name.to_owned(),
                    about: about.to_owned(),
                })
                .collect(),
        }))
    })
    .await
}

/// Makes `rights` the grant of `subject` for `person`, unless it takes their own last way to `manage`.
fn set_grant(node: &Node, person: &Person, subject: &str, rights: &[&str]) -> Result<(), ApiError> {
    if node.access.grants_configured() {
        return Err(ApiError::Conflict(
            "the grants are set in areyto.cfg; change them there".into(),
        ));
    }
    if !node
        .access
        .allows_with(&person.who, rights::MANAGE, subject, rights)
        .map_err(refused)?
    {
        return Err(ApiError::Conflict(OWN_LAST_WAY.into()));
    }
    node.access.set_grant(subject, rights).map_err(refused)
}

async fn grant(
    State(node): State<Shared>,
    person: Person,
    Path(subject): Path<String>,
    body: Result<Model<Rights>, ApiError>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    let Model(given) = body?;
    blocking(move || {
        let names: Vec<&str> = given.rights.iter().map(String::as_str).collect();
        set_grant(&node, &person, &subject, &names)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

async fn ungrant(
    State(node): State<Shared>,
    person: Person,
    Path(subject): Path<String>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        set_grant(&node, &person, &subject, &[])?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}
