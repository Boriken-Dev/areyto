//! What a node lends, in memory, and an output that gives a mock item every way there is.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use std::sync::{Mutex, MutexGuard};

use cibucan::outlet::{Item, Listing, OutletInfo, Piece, Pieces, Rendition};
use cibucan::{Open, Run, Signal, Step};
use guatiao::library::{Object, ProviderError};
use guatiao::{Bytes, Map};

use super::{MOCK_TYPE, MockStream};
use crate::kinds::output::{
    Engine, Lent, Making, Measure, Next, Offer, Offers, Original, Output, OutputAsk, OutputInfo,
    OutputItem, Wanted, given,
};
use crate::kinds::source::ByteStream;
use crate::playback::{how, seek};
use crate::shape::{self, Shape};
use crate::testing::read_all;
use crate::{error, formats};

/// The outlet [`MockLent::with_outlet`] lends.
pub const MOCK_OUTLET: &str = "mockoutlet";

/// The lines each piece of a [`MockOutput`] holds.
const PER_PIECE: usize = 2;

#[derive(Default)]
struct Loan {
    bytes: Vec<u8>,
    beside: BTreeMap<String, Vec<u8>>,
    steps: Vec<(String, Arc<dyn Step>)>,
    outlets: Vec<OutletInfo>,
    kept: BTreeMap<String, Vec<u8>>,
    refusing: bool,
}

/// What a mock node lends for one item, and what was kept for it. Clones share it, so a test reads what a provider
/// did through the clone it holds.
#[derive(Clone, Default)]
pub struct MockLent {
    loan: Arc<Mutex<Loan>>,
}

impl core::fmt::Debug for MockLent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MockLent").finish_non_exhaustive()
    }
}

impl MockLent {
    /// Lends `bytes` as the item's, with nothing beside them, no engine and no outlet.
    pub fn new(bytes: impl Into<Vec<u8>>) -> MockLent {
        let lent = MockLent::default();
        lent.loan().bytes = bytes.into();
        lent
    }

    /// One that refuses every slot.
    pub fn refusing() -> MockLent {
        let lent = MockLent::default();
        lent.loan().refusing = true;
        lent
    }

    /// The same, with a file `name` of `bytes` beside the item.
    #[must_use]
    pub fn with_beside(self, name: &str, bytes: impl Into<Vec<u8>>) -> MockLent {
        self.loan().beside.insert(name.to_string(), bytes.into());
        self
    }

    /// The same, with the engine's step `step` under `id`.
    #[must_use]
    pub fn with_step(self, id: &str, step: Arc<dyn Step>) -> MockLent {
        self.loan().steps.push((id.to_string(), step));
        self
    }

    /// The same, with the outlet [`MOCK_OUTLET`], which takes pieces in the formats `takes` names, of a whole item.
    #[must_use]
    pub fn with_outlet(self, takes: &[&str]) -> MockLent {
        self.loan().outlets.push(OutletInfo {
            id: MOCK_OUTLET.to_string(),
            title: "Mock outlet".to_string(),
            format: formats::MOCK.to_string(),
            entry: "list".to_string(),
            takes: takes.iter().map(|t| (*t).to_string()).collect(),
            whole: true,
            ..OutletInfo::default()
        });
        self
    }

    /// One loan of it, as a slot takes it.
    pub fn lend(&self) -> Object<dyn Lent> {
        self.clone().into_object()
    }

    /// What a provider has had it keep.
    pub fn kept(&self) -> BTreeMap<String, Vec<u8>> {
        self.loan().kept.clone()
    }

    fn loan(&self) -> MutexGuard<'_, Loan> {
        self.loan.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn served(&self) -> Result<MutexGuard<'_, Loan>, ProviderError> {
        let loan = self.loan();
        if loan.refusing {
            return Err(error::refused("this mock lends nothing"));
        }
        Ok(loan)
    }
}

impl Lent for MockLent {
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        let mut stream = MockStream::new(self.served()?.bytes.clone());
        stream.seek(offset)?;
        Ok(stream.into_object())
    }

    fn beside(&mut self, name: &str) -> Result<Object<dyn ByteStream>, ProviderError> {
        let bytes = self.served()?.beside.get(name).cloned();
        let bytes = bytes.ok_or_else(|| error::not_found("no such file beside the item"))?;
        Ok(MockStream::new(bytes).into_object())
    }

    fn engines(&mut self) -> Result<Vec<Engine>, ProviderError> {
        let steps = self.served()?.steps.clone();
        steps
            .iter()
            .map(|(id, step)| {
                Ok(Engine {
                    id: id.clone(),
                    edges: step.edges()?,
                })
            })
            .collect()
    }

    fn run(
        &mut self,
        engine: &str,
        open: Open,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        let step = self
            .served()?
            .steps
            .iter()
            .find(|(id, _)| id == engine)
            .map(|(_, step)| Arc::clone(step));
        step.ok_or_else(|| error::not_found("no such engine"))?
            .open(open, wake)
    }

    fn outlets(&mut self) -> Result<Vec<OutletInfo>, ProviderError> {
        Ok(self.served()?.outlets.clone())
    }

    fn recall(&mut self, name: &str) -> Result<Option<Bytes>, ProviderError> {
        Ok(self.served()?.kept.get(name).cloned().map(Bytes::from))
    }

    fn remember(&mut self, name: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        self.served()?.kept.insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
}

/// An output for a mock item's lines: the whole in capitals, a line at a time, pairs of lines as pieces where an
/// outlet takes them, and each file beside the item as it is. It judges `max_lines`.
#[derive(Debug, Clone, Default)]
pub struct MockOutput;

impl MockOutput {
    /// An item it gives, with the files beside it named `beside`.
    pub fn item(beside: &[&str]) -> OutputItem {
        OutputItem {
            id: "mock-item".to_string(),
            content_type: MOCK_TYPE.to_string(),
            item_kind: "mockstill".to_string(),
            format: Some(formats::MOCK.to_string()),
            shape: Shape::new(shape::temporality::STATIC, shape::structure::SINGLE),
            beside: beside.iter().map(|n| (*n).to_string()).collect(),
            ..OutputItem::default()
        }
    }
}

/// The item's lines, each with its end.
fn lines(lent: &mut Object<dyn Lent>) -> Result<Vec<Vec<u8>>, ProviderError> {
    let mut stream = lent.open(0)?;
    Ok(read_all(&mut *stream)?
        .split_inclusive(|b| *b == b'\n')
        .map(<[u8]>::to_vec)
        .collect())
}

/// How many lines the item has, counted once for its bytes.
fn count(lent: &mut Object<dyn Lent>) -> Result<u64, ProviderError> {
    if let Some(kept) = lent.recall("lines")?
        && let Ok(kept) = <[u8; 8]>::try_from(kept.as_ref())
    {
        return Ok(u64::from_le_bytes(kept));
    }
    let count = lines(lent)?.len() as u64;
    lent.remember("lines", &count.to_le_bytes())?;
    Ok(count)
}

fn measured(lines: u64) -> Map {
    let mut measures = Map::new();
    measures.set("lines", i64::try_from(lines).unwrap_or(i64::MAX));
    measures
}

fn offer(key: &str, format: &str, how: &str, given: &str, played: bool) -> Offer {
    Offer {
        key: key.to_string(),
        format: format.to_string(),
        how: how.to_string(),
        given: given.to_string(),
        played,
        ..Offer::default()
    }
}

impl Output for MockOutput {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        Ok(OutputInfo {
            id: "mockoutput".to_string(),
            title: "Mock output".to_string(),
            takes: vec![formats::MOCK.to_string()],
            gives: vec![formats::MOCK.to_string(), formats::MOCK_UPPER.to_string()],
            measures: vec![Measure {
                id: "lines".to_string(),
                title: "Lines".to_string(),
                unit: None,
            }],
            limits: vec!["max_lines".to_string()],
            pieces: true,
            ..OutputInfo::default()
        })
    }

    fn offers(
        &self,
        item: OutputItem,
        ask: OutputAsk,
        mut lent: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        let ask = match ask.key {
            Some(key) => OutputAsk {
                key: Some(key),
                ..OutputAsk::default()
            },
            None => ask,
        };
        let format = item.format.as_deref().unwrap_or_default();
        if !formats::matches(formats::MOCK, format) {
            return Ok(Offers {
                why: vec![format!("this output takes {} alone", formats::MOCK)],
                ..Offers::default()
            });
        }
        let lines = count(&mut lent)?;
        // Whether a take matches `format` within the lines it allows.
        let played = |format: &str| {
            ask.takes.iter().any(|take| {
                let allowed = ask.limits_for(take);
                let most = allowed
                    .get("max_lines")
                    .and_then(|v| i64::try_from(v).ok())
                    .and_then(|v| u64::try_from(v).ok());
                formats::matches(&take.format, format) && most.is_none_or(|most| lines <= most)
            })
        };
        let mut offers = vec![
            Offer {
                differs: vec!["its letters are capitals".to_string()],
                measures: measured(lines),
                ..offer(
                    "capitals",
                    formats::MOCK_UPPER,
                    how::CONVERTED,
                    given::WHOLE,
                    played(formats::MOCK_UPPER),
                )
            },
            Offer {
                seek: Some(seek::UNITS.to_string()),
                units: Some(lines),
                ..offer(
                    "lines",
                    formats::MOCK,
                    how::CONTAINER,
                    given::UNITS,
                    played(formats::MOCK),
                )
            },
        ];
        let mut why = Vec::new();
        let outlet = lent
            .outlets()?
            .into_iter()
            .find(|o| o.takes.iter().any(|t| formats::matches(t, formats::MOCK)));
        match outlet {
            Some(outlet) => offers.push(Offer {
                seek: Some(seek::TIME.to_string()),
                through: Some(outlet.id),
                ..offer(
                    "pairs",
                    formats::MOCK,
                    how::CONTAINER,
                    given::PIECES,
                    played(formats::MOCK),
                )
            }),
            None => why.push("no outlet takes its pieces".to_string()),
        }
        for (i, name) in item.beside.iter().enumerate() {
            offers.push(Offer {
                beside: Some(name.clone()),
                ..offer(
                    &format!("beside-{i}"),
                    formats::MOCK,
                    how::ORIGINAL,
                    given::WHOLE,
                    played(formats::MOCK),
                )
            });
        }
        if let Some(key) = &ask.key {
            offers.retain(|offer| &offer.key == key);
        }
        let original = Original {
            played: played(formats::MOCK),
            measures: measured(lines),
            ..Original::default()
        };
        Ok(Offers {
            offers,
            original: Some(original),
            why,
        })
    }

    fn open(
        &self,
        item: OutputItem,
        wanted: Wanted,
        mut lent: Object<dyn Lent>,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let none = || error::not_found("no such offer");
        match (wanted.key.as_str(), wanted.unit) {
            ("capitals", None) => {
                let bytes = lines(&mut lent)?.concat().to_ascii_uppercase();
                Ok(MockStream::new(bytes).into_object())
            }
            ("lines", Some(unit)) => {
                let mut all = lines(&mut lent)?;
                let at = usize::try_from(unit).ok().filter(|at| *at < all.len());
                let at = at.ok_or_else(|| error::not_found("no such line"))?;
                Ok(MockStream::new(all.swap_remove(at)).into_object())
            }
            ("pairs", None) => Err(error::unsupported("pairs are given in pieces")),
            (key, None) => {
                let name = key
                    .strip_prefix("beside-")
                    .and_then(|i| item.beside.get(i.parse::<usize>().ok()?))
                    .ok_or_else(none)?;
                lent.beside(name)
            }
            _ => Err(none()),
        }
    }

    fn listing(
        &self,
        _item: OutputItem,
        key: String,
        mut lent: Object<dyn Lent>,
    ) -> Result<Object<dyn Listing>, ProviderError> {
        if key != "pairs" {
            return Err(error::not_found("no such offer"));
        }
        let pieces = lines(&mut lent)?.len().div_ceil(PER_PIECE) as u64;
        Ok(MockListing { pieces }.into_object())
    }

    fn make(
        &self,
        _item: OutputItem,
        key: String,
        rendition: String,
        first: u64,
        mut lent: Object<dyn Lent>,
        _wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Making>, ProviderError> {
        if key != "pairs" || rendition != "all" {
            return Err(error::not_found("no such rendition"));
        }
        let pieces = lines(&mut lent)?
            .chunks(PER_PIECE)
            .map(<[Vec<u8>]>::concat)
            .collect();
        Ok(MockMaking {
            pieces,
            next: first,
        }
        .into_object())
    }
}

/// The pieces a [`MockOutput`] lists.
struct MockListing {
    pieces: u64,
}

impl Listing for MockListing {
    fn item(&mut self) -> Result<Item, ProviderError> {
        Ok(Item {
            renditions: vec![Rendition {
                id: "all".to_string(),
                format: formats::MOCK.to_string(),
                ..Rendition::default()
            }],
            length_ms: Some(self.pieces * 1000),
            ..Item::default()
        })
    }

    fn pieces(&mut self, rendition: &str) -> Result<Pieces, ProviderError> {
        if rendition != "all" {
            return Err(error::not_found("no such rendition"));
        }
        Ok(Pieces {
            pieces: (0..self.pieces)
                .map(|number| Piece {
                    number,
                    start_ms: number * 1000,
                    length_ms: 1000,
                    ..Piece::default()
                })
                .collect(),
            ..Pieces::default()
        })
    }
}

struct MockMaking {
    pieces: Vec<Vec<u8>>,
    next: u64,
}

impl Making for MockMaking {
    fn next(&mut self) -> Result<Next, ProviderError> {
        let piece = usize::try_from(self.next)
            .ok()
            .and_then(|i| self.pieces.get(i));
        Ok(match piece {
            Some(bytes) => {
                let number = self.next;
                self.next += 1;
                Next::Piece {
                    number,
                    bytes: bytes.clone().into(),
                }
            }
            None => Next::Ended,
        })
    }

    fn cancel(&mut self) -> Result<(), ProviderError> {
        self.pieces.clear();
        Ok(())
    }
}
