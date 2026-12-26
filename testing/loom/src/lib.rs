//! Weaving drafts as areyto items: a medium nobody has, with its own type, facets and measures, that the server's
//! tests load to show how far a library alone goes.
//!
//! A draft is a text file. It says the threading (the shaft of each warp end), the tie-up (the shafts each treadle
//! lifts) and the treadling (the treadle of each weft pick); the cloth they make is its drawdown.
//!
//! ```text
//! LOOM 1
//! title: Rosepath
//! sett: 24
//! threading: 1 2 3 4 1 4 3 2
//! tieup: 12 23 34 14
//! treadling: 1 2 3 4 1
//! ```

#![forbid(unsafe_code)]

use areyto_api::facets::{FacetDef, id};
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::content_type::{
    ContentTypeInfo, ItemKindInfo, Probe, Probed, Recognition, Unit, UnitAsk,
};
use areyto_api::kinds::converter::{ConverterInfo, Cost, Edge};
use areyto_api::models::IconRef;
use areyto_api::shape::{self, SequenceShape, Shape};
use areyto_api::{ByteStream, ContentType, Converter, error, names};
use areyto_kit::Memory;

/// The content type's id.
pub const ID: &str = "loom";
/// The item kind of a draft.
pub const DRAFT: &str = "draft";
/// The format of a draft file.
pub const FORMAT: &str = "text/x-loom-draft";
/// The format of one pick of a draft, a unit: `#` where the weft passes under a lifted end.
pub const ROW: &str = "text/x-loom-row";
/// The format of a draft's whole drawdown, one row a line.
pub const CHART: &str = "text/x-loom-chart";

/// The facets drafts fill: its measures.
pub mod facet {
    /// How many warp ends.
    pub const ENDS: &str = "ends";
    /// How many weft picks.
    pub const PICKS: &str = "picks";
    /// How many shafts the loom needs.
    pub const SHAFTS: &str = "shafts";
    /// Warp ends to a centimetre.
    pub const SETT: &str = "sett";
}

/// The most bytes of a draft that are read.
const MOST: usize = 64 * 1024;

/// A draft, read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    /// Its name.
    pub title: String,
    /// Warp ends to a centimetre, when it says.
    pub sett: Option<u32>,
    /// The shaft of each warp end.
    pub threading: Vec<u32>,
    /// The shafts each treadle lifts.
    pub tieup: Vec<Vec<u32>>,
    /// The treadle of each weft pick, from 1.
    pub treadling: Vec<u32>,
}

impl Draft {
    /// The draft `bytes` write.
    ///
    /// # Errors
    ///
    /// `bad_value` when they are no draft: another first line, a number that is none, no end, no pick, or a pick
    /// naming a treadle the tie-up has not.
    pub fn parse(bytes: &[u8]) -> Result<Draft, ProviderError> {
        let text = core::str::from_utf8(bytes).map_err(|_| error::bad_value("a draft is text"))?;
        let mut lines = text.lines();
        if lines.next().map(str::trim) != Some("LOOM 1") {
            return Err(error::bad_value("a draft starts with `LOOM 1`"));
        }
        let number = |word: &str| {
            word.parse::<u32>()
                .map_err(|_| error::bad_value(&format!("not a number: {word}")))
        };
        let numbers = |value: &str| -> Result<Vec<u32>, ProviderError> {
            value.split_whitespace().map(number).collect()
        };
        let mut draft = Draft::default();
        for line in lines {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "title" => draft.title = value.to_string(),
                "sett" => draft.sett = Some(number(value)?),
                "threading" => draft.threading = numbers(value)?,
                "treadling" => draft.treadling = numbers(value)?,
                "tieup" => {
                    draft.tieup = value
                        .split_whitespace()
                        .map(|shafts| {
                            shafts
                                .chars()
                                .map(|shaft| number(&shaft.to_string()))
                                .collect()
                        })
                        .collect::<Result<_, _>>()?;
                }
                _ => {}
            }
        }
        let treadles = u32::try_from(draft.tieup.len()).unwrap_or(u32::MAX);
        if draft.threading.is_empty() || draft.treadling.is_empty() {
            return Err(error::bad_value("a draft has ends and picks"));
        }
        if draft.treadling.iter().any(|&t| t == 0 || t > treadles) {
            return Err(error::bad_value("a pick names no treadle of the tie-up"));
        }
        Ok(draft)
    }

    /// How many shafts it uses.
    pub fn shafts(&self) -> u32 {
        self.threading.iter().copied().max().unwrap_or(0)
    }

    /// The cloth's row at pick `index`, from 0: `#` where the warp end is lifted, `.` where it is not.
    pub fn row(&self, index: usize) -> Option<String> {
        let treadle = usize::try_from(*self.treadling.get(index)?).ok()?;
        let lifted = self.tieup.get(treadle.checked_sub(1)?)?;
        Some(
            self.threading
                .iter()
                .map(|shaft| if lifted.contains(shaft) { '#' } else { '.' })
                .collect(),
        )
    }

    /// Every row, one a line, a lifted end drawn as `lifted`.
    pub fn chart(&self, lifted: char) -> String {
        (0..self.treadling.len())
            .filter_map(|i| self.row(i))
            .map(|row| row.replace('#', &lifted.to_string()) + "\n")
            .collect()
    }
}

/// Reads a draft whole, at most [`MOST`] bytes.
fn read(stream: &mut dyn ByteStream) -> Result<Draft, ProviderError> {
    let mut bytes = vec![0; MOST];
    let mut at = 0;
    while at < bytes.len() {
        match usize::try_from(stream.read(&mut bytes[at..])?) {
            Ok(0) | Err(_) => break,
            Ok(n) => at += n,
        }
    }
    bytes.truncate(at);
    Draft::parse(&bytes)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn draft_shape(picks: Option<u32>) -> Shape {
    Shape {
        sequence: Some(SequenceShape {
            unit: String::from("pick"),
            count: picks,
            layout: String::from(shape::layout::FIXED),
            direction: String::from(shape::direction::TTB),
            spreads: String::from(shape::spreads::NONE),
            ..SequenceShape::default()
        }),
        ..Shape::new(shape::temporality::STATIC, shape::structure::SEQUENCE)
    }
}

fn facet_defs() -> Vec<FacetDef> {
    use names::use_for::{FILTER, SORT};
    let number = |id: &str, title: &str, unit: Option<&str>| FacetDef {
        id: id.to_string(),
        title: title.to_string(),
        value: names::value::NUMBER.to_string(),
        unit: unit.map(String::from),
        applies_to: vec![DRAFT.to_string()],
        use_for: [FILTER, SORT].map(String::from).to_vec(),
        ..FacetDef::default()
    };
    vec![
        number(facet::ENDS, "Ends", None),
        number(facet::PICKS, "Picks", None),
        number(facet::SHAFTS, "Shafts", None),
        number(facet::SETT, "Sett", Some("ends/cm")),
    ]
}

/// Weaving drafts, as a content type.
#[derive(Debug, Clone, Default, Provider)]
#[provider(ContentType, crate = ::areyto_api::guatiao, id = "areyto_testing_loom", name = "Weaving drafts")]
pub struct Loom;

impl ContentType for Loom {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        Ok(ContentTypeInfo {
            id: ID.to_string(),
            title: "Weaving drafts".to_string(),
            icon: Some(IconRef::symbol(DRAFT)),
            item_kinds: vec![ItemKindInfo {
                id: DRAFT.to_string(),
                title: "Weaving draft".to_string(),
                icon: Some(IconRef::symbol(DRAFT)),
                card: Some(names::card::SQUARE.to_string()),
                shape: draft_shape(None),
                list_columns: [facet::ENDS, facet::PICKS].map(String::from).to_vec(),
                detail: [facet::ENDS, facet::PICKS, facet::SHAFTS, facet::SETT]
                    .map(String::from)
                    .to_vec(),
                ..ItemKindInfo::default()
            }],
            facets: facet_defs(),
            formats: vec![FORMAT.to_string()],
            name_hints: vec!["*.loom".to_string()],
            unit_formats: vec![FORMAT.to_string()],
            reader_version: Some(1),
            ..ContentTypeInfo::default()
        })
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let starts = probe
            .head
            .as_ref()
            .is_some_and(|head| head.as_ref().starts_with(b"LOOM 1"));
        if !starts {
            return Ok(Recognition::not_mine());
        }
        Ok(Recognition {
            item_kind: DRAFT.to_string(),
            confidence: 90,
            format: Some(FORMAT.to_string()),
            ..Recognition::default()
        })
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        let _ = item;
        Ok(IconRef::symbol(DRAFT))
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let draft = read(stream)?;
        let picks = count(draft.treadling.len());
        let mut facts = Map::new();
        if !draft.title.is_empty() {
            facts.set(id::TITLE, draft.title.as_str());
        }
        facts.set(facet::ENDS, i64::from(count(draft.threading.len())));
        facts.set(facet::PICKS, i64::from(picks));
        facts.set(facet::SHAFTS, i64::from(draft.shafts()));
        if let Some(sett) = draft.sett {
            facts.set(facet::SETT, i64::from(sett));
        }
        Ok(Probed {
            facts,
            shape: Some(draft_shape(Some(picks))),
            ..Probed::default()
        })
    }

    fn unit(
        &self,
        item_kind: String,
        stream: &mut dyn ByteStream,
        ask: UnitAsk,
    ) -> Result<Unit, ProviderError> {
        let _ = item_kind;
        if ask.path.is_some() {
            return Err(error::unsupported("a draft has no members"));
        }
        let draft = read(stream)?;
        let row = usize::try_from(ask.index)
            .ok()
            .and_then(|i| draft.row(i))
            .ok_or_else(|| error::not_found(&format!("pick {}", ask.index)))?;
        Ok(Unit {
            format: ROW.to_string(),
            bytes: row.into_bytes().into(),
            ..Unit::default()
        })
    }
}

/// How a drawdown is drawn.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct ChartOptions {
    /// The character a lifted end is drawn with; `#` when not said.
    pub lifted: Option<String>,
}

/// A draft drawn out as its whole drawdown, as a converter.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Converter, crate = ::areyto_api::guatiao, id = "areyto_testing_loom_chart", name = "Weaving charts")]
pub struct Chart;

impl Converter for Chart {
    fn describe(&self) -> Result<ConverterInfo, ProviderError> {
        Ok(ConverterInfo {
            id: "loom-chart".to_string(),
            title: "Weaving charts".to_string(),
            edges: vec![Edge {
                id: "chart".to_string(),
                from: FORMAT.to_string(),
                to: CHART.to_string(),
                cost: Cost {
                    cpu: 1.0,
                    ratio: 1.0,
                    latency_ms: 0,
                },
                options: Some(ChartOptions::schema().map_err(|e| error::internal(&e.to_string()))?),
                ..Edge::default()
            }],
        })
    }

    fn open(
        &self,
        edge: &str,
        mut input: Object<dyn ByteStream>,
        options: Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        if edge != "chart" {
            return Err(error::not_found(edge));
        }
        let options = ChartOptions::from_value(&Value::from(options))
            .map_err(|e| error::bad_value(&format!("the chart's options: {e:?}")))?;
        let lifted = options.lifted.and_then(|l| l.chars().next()).unwrap_or('#');
        let chart = read(&mut *input)?.chart(lifted);
        Ok(Memory::new(chart.into_bytes()).into_object())
    }
}
