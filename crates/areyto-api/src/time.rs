//! When an item happened. An item has several times, each with its reason; the timeline and calendar read them.

use guatiao::{FromValue, Schema, Timestamp, ToValue};

/// One time of an item.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
pub struct TimeValue {
    /// When it starts, or the instant.
    pub start: Timestamp,
    /// When it ends, for a span.
    pub end: Option<Timestamp>,
    /// [`names::time_reason`](crate::names::time_reason).
    pub reason: String,
    /// [`names::precision`](crate::names::precision); `second` when not said.
    #[map(default = String::from(crate::names::precision::SECOND))]
    pub precision: String,
    /// The time zone it was local to, as an IANA name, when known.
    pub tz: Option<String>,
    /// Who said so, as for a [`FacetValue`](crate::facets::FacetValue).
    pub source: String,
}
