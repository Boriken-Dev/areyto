//! `areyto_converter`: edges between formats; the core plans chains over every available edge.
//!
//! `open` is a pull: reading the output pulls the input, so back-pressure is the reads. A step that makes many
//! outputs from one input (a comic's pages) is asked once per output, with a selector.

use guatiao::library::{Object, ProviderError};
use guatiao::{FromValue, Map, Schema, ToValue, Value};

use crate::kinds::source::ByteStream;

/// Converts between formats.
#[guatiao::kind(name = "areyto_converter")]
pub trait Converter: Send + Sync {
    /// Its edges.
    fn describe(&self) -> Result<ConverterInfo, ProviderError>;

    /// The output of `edge` over `input`. `options` is checked against the edge's schema first.
    fn open(
        &self,
        edge: &str,
        input: Object<dyn ByteStream>,
        options: Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError>;

    /// What the output will be (size, page count, duration) without converting.
    fn predict(&self, edge: &str, input: &mut dyn ByteStream) -> Result<Map, ProviderError> {
        let _ = (edge, input);
        Err(crate::error::unsupported("predict"))
    }
}

/// A converter, described.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct ConverterInfo {
    /// Its id.
    pub id: String,
    /// What to show.
    pub title: String,
    /// Its edges.
    pub edges: Vec<Edge>,
}

/// One conversion.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Edge {
    /// Its id, unique in its converter.
    pub id: String,
    /// The input format; a pattern (`image/*`) is allowed.
    pub from: String,
    /// The output format.
    pub to: String,
    /// The selector kind it applies, when it slices: [`names::selector`](crate::names::selector).
    pub selector: Option<String>,
    /// What it costs.
    pub cost: Cost,
    /// Whether nothing is lost.
    #[map(default)]
    pub lossless: bool,
    /// Whether output begins before the input ends.
    #[map(default)]
    pub streaming: bool,
    /// How its output can be sought: [`names::seek`](crate::names::seek); `none` when not said.
    #[map(default = String::from(crate::names::seek::NONE))]
    pub seek: String,
    /// What a redacting edge takes out: `payload`, `addresses`, `gps`, `faces`, `credentials`.
    #[map(default)]
    pub removes: Vec<String>,
    /// Where it may run: [`names::compute`](crate::names::compute).
    #[map(default)]
    pub compute: Vec<String>,
    /// Whether it sends the bytes off this node.
    #[map(default)]
    pub sends_content: bool,
    /// The schema of its options.
    pub options: Option<Value>,
}

/// What an edge costs, for planning.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Cost {
    /// Relative work per input MiB.
    #[map(default)]
    pub cpu: f32,
    /// Output size over input size.
    #[map(default = 1.0)]
    pub ratio: f32,
    /// Time to the first output byte, in milliseconds.
    #[map(default)]
    pub latency_ms: u32,
}
