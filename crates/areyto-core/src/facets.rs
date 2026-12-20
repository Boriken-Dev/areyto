//! How facet values are indexed, and where a second meaning of a facet id is filed.

use areyto_api::facets::FacetDef;
use areyto_api::guatiao::{FromValue, Value};
use areyto_api::models::Notice;

use crate::{Error, Result};

/// A value as the index holds it: its text, which every value has, and its number, when it is one.
///
/// # Errors
///
/// [`Error::Invalid`] for a value that is not text, a number or a bool.
pub fn indexed(value: &Value) -> Result<(String, Option<f64>)> {
    if let Ok(text) = <&str>::try_from(value) {
        return Ok((text.to_string(), None));
    }
    if let Ok(flag) = bool::from_value(value) {
        return Ok((flag.to_string(), None));
    }
    if let Ok(number) = f64::from_value(value) {
        return Ok((value.to_string(), Some(number)));
    }
    Err(Error::Invalid(format!(
        "a facet value is text, a number or a bool, not {value}"
    )))
}

/// Where a type's declaration of `def` is filed, given what is already filed under its id: under the id itself when
/// it is new or means the same (`value` agrees), else under `<type>.<id>` with a notice.
pub fn filed_as(
    type_id: &str,
    def: &FacetDef,
    existing: Option<&FacetDef>,
) -> (String, Option<Notice>) {
    match existing {
        Some(known) if known.value != def.value => {
            let filed = format!("{type_id}.{}", def.id);
            let notice = Notice::warning(
                &def.id,
                format!(
                    "'{type_id}' declares facet '{}' as {}, but it is already {}; filed as '{filed}'",
                    def.id, def.value, known.value
                ),
            );
            (filed, Some(notice))
        }
        _ => (def.id.clone(), None),
    }
}

/// The character [`under_pattern`] escapes `LIKE`'s wildcards with: a query's text that holds a backslash is refused
/// inside a filter, as databases read it in strings differently.
pub const UNDER_ESCAPE: char = '!';

/// The pattern `LIKE` matches the values under `value` in a hierarchy with, escaped with [`UNDER_ESCAPE`].
pub fn under_pattern(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len() + 2);
    for c in value.chars() {
        if matches!(c, '%' | '_' | UNDER_ESCAPE) {
            escaped.push(UNDER_ESCAPE);
        }
        escaped.push(c);
    }
    escaped.push_str("/%");
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hierarchy_pattern_escapes_like_wildcards() {
        assert_eq!(under_pattern("eth/ipv4"), "eth/ipv4/%");
        assert_eq!(under_pattern("a_b%c!\\"), "a!_b!%c!!\\/%");
    }
}
