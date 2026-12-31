//! What this process was started with: what areyto.cfg says, its secrets hidden by the schemas' marks, where the
//! catalog is and the folders it writes in.

use std::path::PathBuf;

use areyto_api::guatiao::schema::{inline_refs, read::SchemaRef, redact};
use areyto_api::guatiao::{FromValue as _, Map, Schema, ToValue as _, Value};
use areyto_core::store::Location;
use coqui_access_ldap::LdapAccountsConfig;
use guatiao_builder::Described;

use crate::config::{self, Config, Loaded};
use crate::directory::PASSWORD_FILE;
use crate::plugins::PluginHost;
use crate::settings::{HIDDEN, Shape};

/// What a process was started with, as it may be shown.
#[derive(Debug)]
pub struct Launch {
    /// The configuration file read; none when there was none.
    pub file: Option<PathBuf>,
    /// What it says, its secrets hidden.
    pub says: Value,
    /// Where the catalog is.
    pub catalog: Location,
    /// The folders written in: the state folder, and a catalog file's when it is elsewhere.
    pub writes: Vec<PathBuf>,
}

impl Launch {
    /// Of `loaded`, `host` saying which settings of its sources are secret.
    ///
    /// # Errors
    ///
    /// Why the file cannot be read again, never what it holds.
    pub fn of(loaded: &Loaded, host: &PluginHost) -> Result<Launch, String> {
        let catalog = loaded.catalog().map_err(|e| e.to_string())?;
        let state = loaded.state_dir();
        let mut writes = vec![state.clone()];
        if let Some(folder) = catalog.file_path().and_then(std::path::Path::parent)
            && !folder.starts_with(&state)
        {
            writes.push(folder.to_path_buf());
        }
        let says = match &loaded.file {
            Some(file) => hidden(&config::said(file).map_err(|e| e.to_string())?, host)?,
            None => Map::new().into(),
        };
        Ok(Launch {
            file: loaded.file.clone(),
            says,
            catalog,
            writes,
        })
    }
}

fn map(value: Value) -> Result<Map, String> {
    Map::try_from(value).map_err(|e| format!("areyto.cfg's schema: {e:?}"))
}

/// `schema` with the property at `path` replaced by `property`.
fn with(schema: Value, path: &[&str], property: Value) -> Result<Value, String> {
    let Some((first, rest)) = path.split_first() else {
        return Ok(property);
    };
    let mut whole = map(schema)?;
    let mut fields = map(whole.get("properties").cloned().unwrap_or_default())?;
    let inner = fields.get(first).cloned().unwrap_or_default();
    fields.set(first, with(inner, rest, property)?);
    whole.set("properties", Value::from(fields));
    Ok(whole.into())
}

/// The directory's schema: its provider's settings, and the file its password is read from.
fn directory() -> Result<Value, String> {
    let schema = <Described<LdapAccountsConfig> as Schema>::schema().map_err(|e| e.to_string())?;
    let file = <String as Schema>::schema().map_err(|e| e.to_string())?;
    with(
        inline_refs(&schema).map_err(|e| e.to_string())?,
        &[PASSWORD_FILE],
        file,
    )
}

/// `said` with its secrets hidden. A part no schema describes is hidden whole.
fn hidden(said: &Value, host: &PluginHost) -> Result<Value, String> {
    let schema = Config::schema().map_err(|e| e.to_string())?;
    let schema = inline_refs(&schema).map_err(|e| e.to_string())?;
    let schema = with(schema, &["access", "ldap"], directory()?)?;
    let reader = SchemaRef::new(&schema).ok_or("areyto.cfg has no schema")?;
    let mut shown = map(redact(reader, said, HIDDEN).map_err(|e| e.to_string())?)?;

    // Each source's settings are its provider's to mark.
    let section = |of: &Map, name: &str| of.get(name).and_then(|v| map(v.clone()).ok());
    if let Some(mut node) = section(&shown, "node")
        && let Some(sources) = section(&map(said.clone())?, "node").and_then(|node| {
            node.get("sources")
                .and_then(|s| Vec::<Value>::from_value(s).ok())
        })
    {
        let mut each = Vec::new();
        for source in sources {
            let mut source = map(source)?;
            let provider = source
                .get("provider")
                .and_then(|p| String::from_value(p).ok())
                .unwrap_or_default();
            if let Some(settings) = source.get("settings").cloned() {
                let schema = host
                    .provider_schema(&provider)
                    .and_then(|(schema, _)| schema);
                let shape = Shape::of(schema.as_ref()).map_err(|e| e.to_string())?;
                let settings = shape.shown(&settings).map_err(|e| e.to_string())?;
                source.set("settings", settings);
            }
            each.push(Value::from(source));
        }
        node.set("sources", each.to_value().map_err(|e| e.to_string())?);
        shown.set("node", Value::from(node));
    }

    // A location may carry a password in itself.
    if let Some(mut database) = section(&shown, "database")
        && let Some(text) = database
            .get("location")
            .and_then(|l| String::from_value(l).ok())
    {
        let redacted = Location::parse(&text).map_or_else(|_| HIDDEN.to_string(), |l| l.redacted());
        database.set("location", Value::from(redacted));
        shown.set("database", Value::from(database));
    }
    Ok(shown.into())
}
