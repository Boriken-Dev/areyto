//! Settings forms, made from schemas by guatiao-intake: a client draws one form for any provider
//! or settings record, and the server never hand-writes a settings screen.

use areyto_api::guatiao::schema::read::SchemaRef;
use areyto_api::guatiao::{Alloc, Schema, ToValue, Value};
use areyto_core::library::Library;
use areyto_core::play::PlayProfile;
use guatiao_intake::FormRef;

use crate::error::ApiError;

/// One group of a form as a client draws it: its section's id (`""` for the default) and its
/// fields' keys, in order.
#[derive(Debug, Clone, PartialEq, Eq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Group {
    /// The section's id.
    pub section: String,
    /// The fields' keys.
    pub fields: Vec<String>,
}

/// `schema`'s fields grouped and ordered as `form` says.
pub fn layout(schema: &Value, form: &Value) -> Vec<Group> {
    let (Some(schema), Some(form)) = (SchemaRef::new(schema), FormRef::new(form)) else {
        return Vec::new();
    };
    guatiao_intake::layout(schema, form)
        .into_iter()
        .map(|g| Group {
            section: g.section.map(|s| s.id().to_string()).unwrap_or_default(),
            fields: g.fields.iter().map(|f| f.field.key().to_string()).collect(),
        })
        .collect()
}
use crate::node::{SourceSetting, family};
use crate::plugins::PluginHost;

/// A provider's settings form and schema: the form it declares, else the one its schema implies;
/// `Ok(None)` when it takes no settings.
///
/// # Errors
///
/// [`ApiError::NotFound`] for an unknown provider; [`ApiError::Internal`] for a schema no form
/// can be made of.
pub fn provider(host: &PluginHost, id: &str) -> Result<Option<(Value, Value)>, ApiError> {
    let (schema, meta) = host
        .provider_schema(id)
        .ok_or_else(|| ApiError::NotFound(format!("provider {id}")))?;
    let Some(schema) = schema else {
        return Ok(None);
    };
    let form = guatiao_intake::provider_form(Some(&schema), meta.as_ref(), Alloc::rust())
        .map_err(|e| ApiError::Internal(format!("{id}: {e:?}")))?;
    Ok(form.map(|form| (form, schema)))
}

/// The form and schema of a settings family's records.
///
/// # Errors
///
/// [`ApiError::NotFound`] for a family with no form.
pub fn of_family(name: &str) -> Result<(Value, Value), ApiError> {
    let schema = match name {
        family::LIBRARY => Library::schema(),
        family::SOURCE => SourceSetting::schema(),
        family::PLAY_PROFILE => PlayProfile::schema(),
        other => return Err(ApiError::NotFound(format!("form {other}"))),
    }
    .map_err(|e| ApiError::Internal(format!("{name}: {e:?}")))?;
    let reader =
        SchemaRef::new(&schema).ok_or_else(|| ApiError::Internal(format!("{name}: no schema")))?;
    let form = guatiao_intake::for_schema(reader, Alloc::rust())
        .map_err(|e| ApiError::Internal(format!("{name}: {e:?}")))?;
    Ok((form, schema))
}
