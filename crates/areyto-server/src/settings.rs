//! Settings records as the API shows and takes them, by the schema of what they set up: a field it marks sensitive is shown
//! as [`HIDDEN`], and one that comes back so keeps what is stored.

use areyto_api::guatiao::schema::read::SchemaRef;
use areyto_api::guatiao::schema::{inline_refs, redact, unredact, validate_map};
use areyto_api::guatiao::{Map, Schema, Value};

use crate::error::ApiError;
use crate::node::SourceSetting;

/// What stands for a secret in settings the API shows.
pub const HIDDEN: &str = "[redacted]";

/// The schema a settings record is shown and checked by.
#[derive(Debug)]
pub(crate) struct Shape(Value);

impl Shape {
    /// Of a provider's settings. With no schema nothing says what is secret, so what they hold is hidden.
    pub(crate) fn of(schema: Option<&Value>) -> Result<Shape, ApiError> {
        let open = Map::new().into();
        inline_refs(schema.unwrap_or(&open))
            .map(Shape)
            .map_err(|e| ApiError::Internal(e.to_string()))
    }

    /// Of a [`SourceSetting`] whose provider's settings have `schema`.
    pub(crate) fn of_source(schema: Option<&Value>) -> Result<Shape, ApiError> {
        let failed = |e: String| ApiError::Internal(format!("a source's schema: {e}"));
        let Shape(settings) = Shape::of(schema)?;
        let whole = SourceSetting::schema().map_err(|e| failed(e.to_string()))?;
        let map = |value: Value| Map::try_from(value).map_err(|e| failed(format!("{e:?}")));
        let mut whole = map(inline_refs(&whole).map_err(|e| failed(e.to_string()))?)?;
        let mut fields = map(whole.get("properties").cloned().unwrap_or_default())?;
        fields.set("settings", settings);
        whole.set("properties", Value::from(fields));
        Ok(Shape(whole.into()))
    }

    fn reader(&self) -> Result<SchemaRef<'_>, ApiError> {
        SchemaRef::new(&self.0).ok_or_else(|| ApiError::Internal("no schema".to_string()))
    }

    /// `stored` with its secrets hidden.
    pub(crate) fn shown(&self, stored: &Value) -> Result<Value, ApiError> {
        redact(self.reader()?, stored, HIDDEN).map_err(|e| ApiError::Internal(e.to_string()))
    }

    /// `given` with the secrets left hidden in it as `stored` has them, checked against the schema.
    ///
    /// # Errors
    ///
    /// [`ApiError::BadRequest`] naming the secrets to type again (nothing is stored for them, or where they are sent to
    /// changed), or the first field the schema refuses.
    pub(crate) fn kept(&self, given: &Value, stored: Option<&Value>) -> Result<Value, ApiError> {
        let schema = self.reader()?;
        // An empty record, not a null one: a null reads as a record that held no secret, and its placeholders are kept.
        let none = Map::new().into();
        let whole = unredact(schema, given, stored.unwrap_or(&none), HIDDEN)
            .map_err(|e| ApiError::BadRequest(e.to_string()))?;
        validate_map(schema, &whole).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        Ok(whole)
    }
}
