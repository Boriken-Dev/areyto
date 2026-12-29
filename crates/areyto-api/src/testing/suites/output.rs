//! The output suite.

use alloc::sync::Arc;
use core::panic::AssertUnwindSafe;
use core::time::Duration;
use std::panic::catch_unwind;
use std::sync::{Condvar, Mutex, PoisonError};

use cibucan::Signal;
use cibucan::outlet::OutletInfo;
use guatiao::Map;
use guatiao::library::Object;

use super::{Report, is_id, repeats};
use crate::kinds::output::{
    Next, Offer, Offers, Output, OutputAsk, OutputInfo, OutputItem, Wanted, given, is_key,
};
use crate::playback::{how, seek};
use crate::testing::mocks::MockLent;
use crate::testing::read_all;
use crate::{error, formats};

/// The most answers the suite takes of one making.
const MOST_ANSWERS: usize = 10_000;
/// How long a making that answered `Wait` has to call its signal.
const WAKE_WITHIN: Duration = Duration::from_secs(30);

/// What the output suite asks about: an item, an ask, and what is lent for it.
#[derive(Debug, Clone, Default)]
pub struct OutputProbe {
    /// The item.
    pub item: OutputItem,
    /// The ask.
    pub ask: OutputAsk,
    /// The item's bytes, the files beside it, the engines and the outlets.
    pub lent: MockLent,
}

/// The output suite. `probes` are items the output gives, and any it should offer nothing for.
pub fn output(provider: &dyn Output, probes: &[OutputProbe]) -> Report {
    let mut r = Report::default();
    let Some(info) = r.answer("describe", provider.describe()) else {
        return r;
    };
    described(&mut r, &info);
    let mut offered = 0;
    for probe in probes {
        let Some(offers) = r.answer("offers", offers(provider, probe, &probe.lent)) else {
            continue;
        };
        offered += offers.offers.len();
        r.crosses("offers", &offers);
        answered(&mut r, &info, probe, &offers);
        let again = offers_keys(provider, probe);
        r.check(
            again == Some(keys(&offers)),
            "the same ask of the same item is offered the same",
            || format!("{:?} then {again:?}", keys(&offers)),
        );
        refused_offers(&mut r, provider, probe);
        for offer in &offers.offers {
            let keyed = provider.offers(
                probe.item.clone(),
                OutputAsk {
                    key: Some(offer.key.clone()),
                    ..OutputAsk::default()
                },
                probe.lent.lend(),
            );
            if let Some(found) = r.answer("offer by key", keyed) {
                let mut expected = offer.clone();
                if let [actual] = found.offers.as_slice() {
                    // Whether the client plays it depends on the takes, which the key lookup does not carry.
                    expected.played = actual.played;
                }
                r.check(
                    found.offers == [expected],
                    "an offer is found by its key alone",
                    || format!("{}: {:?}", offer.key, found.offers),
                );
            }
            match offer.given.as_str() {
                given::WHOLE => whole(&mut r, provider, probe, offer),
                given::UNITS => units(&mut r, provider, probe, offer),
                given::PIECES => pieces(&mut r, provider, probe, offer),
                _ => {}
            }
        }
    }
    r.check(
        offered > 0,
        "the output offers something for one of the probes",
        || format!("{} probes", probes.len()),
    );
    r
}

fn offers(
    provider: &dyn Output,
    probe: &OutputProbe,
    lent: &MockLent,
) -> Result<Offers, guatiao::library::ProviderError> {
    provider.offers(probe.item.clone(), probe.ask.clone(), lent.lend())
}

fn keys(offers: &Offers) -> Vec<String> {
    offers.offers.iter().map(|o| o.key.clone()).collect()
}

fn offers_keys(provider: &dyn Output, probe: &OutputProbe) -> Option<Vec<String>> {
    offers(provider, probe, &probe.lent).ok().map(|o| keys(&o))
}

fn described(r: &mut Report, info: &OutputInfo) {
    r.crosses("describe", info);
    r.check(
        is_id(&info.id),
        "the output's id is a lowercase word",
        || info.id.clone(),
    );
    r.check(
        !info.takes.is_empty() && !info.gives.is_empty(),
        "an output says what it takes and gives",
        || format!("{:?} to {:?}", info.takes, info.gives),
    );
    for (what, names) in [
        (
            "measure",
            info.measures
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
        ),
        ("limit", info.limits.iter().map(String::as_str).collect()),
        ("track", info.tracks.iter().map(String::as_str).collect()),
    ] {
        let twice = repeats(names.iter().copied());
        r.check(
            twice.is_empty() && names.iter().all(|n| is_id(n)),
            "measures, limits and tracks are lowercase words, each declared once",
            || format!("{what}: {names:?}"),
        );
    }
}

/// The rules an answer of offers keeps.
fn answered(r: &mut Report, info: &OutputInfo, probe: &OutputProbe, offers: &Offers) {
    let format = probe.item.format.as_deref().unwrap_or_default();
    if !info.takes.iter().any(|p| formats::matches(p, format)) {
        r.check(
            offers.offers.is_empty(),
            "a format it does not take is offered nothing",
            || format!("{format}: {:?}", keys(offers)),
        );
    }
    r.check(
        !info.accompanies || offers.original.is_none(),
        "an output that only accompanies an item judges none as it is",
        || format!("{:?}", offers.original),
    );
    let twice = repeats(offers.offers.iter().map(|o| o.key.as_str()));
    r.check(twice.is_empty(), "each offer's key is its own", || {
        format!("{twice:?}")
    });
    let outlets = outlets(&probe.lent);
    for offer in &offers.offers {
        let key = &offer.key;
        r.check(is_key(key), "an offer's key is safe in a path", || {
            key.clone()
        });
        r.check(
            info.gives
                .iter()
                .any(|p| formats::matches(p, &offer.format)),
            "an offer is in a format the output gives",
            || format!("{key}: {}", offer.format),
        );
        r.check(
            [how::ORIGINAL, how::CONTAINER, how::CONVERTED].contains(&offer.how.as_str()),
            "an offer says how it is made",
            || format!("{key}: {}", offer.how),
        );
        r.check(
            offer
                .seek
                .as_deref()
                .is_none_or(|s| [seek::RANGE, seek::TIME, seek::UNITS].contains(&s)),
            "an offer is sought a known way or not at all",
            || format!("{key}: {:?}", offer.seek),
        );
        r.check(
            given::ALL.contains(&offer.given.as_str()),
            "an offer says how it is given",
            || format!("{key}: {}", offer.given),
        );
        r.check(
            (offer.given == given::UNITS) == offer.units.is_some_and(|n| n > 0),
            "an offer given by unit, and no other, says how many",
            || format!("{key}: {:?}", offer.units),
        );
        // A node with no outlet tells its operator which outputs cannot be played by this.
        r.check(
            offer.given != given::PIECES || info.pieces,
            "an output that offers pieces says it does",
            || key.clone(),
        );
        let through = offer.through.as_deref();
        r.check(
            (offer.given == given::PIECES) == through.is_some(),
            "an offer in pieces, and no other, names its outlet",
            || format!("{key}: {through:?}"),
        );
        r.check(
            through.is_none_or(|id| outlets.iter().any(|o| o.id == id)),
            "an offer's outlet is one the node lends",
            || format!("{key}: {through:?}"),
        );
        r.check(
            offer
                .beside
                .as_ref()
                .is_none_or(|name| probe.item.beside.contains(name)),
            "a file given beside the item is one of its files",
            || format!("{key}: {:?}", offer.beside),
        );
        measures(r, info, key, &offer.measures);
        for variant in &offer.variants {
            measures(r, info, key, &variant.measures);
        }
    }
    if let Some(original) = &offers.original {
        measures(r, info, "the original", &original.measures);
    }
}

fn measures(r: &mut Report, info: &OutputInfo, of: &str, measures: &Map) {
    for entry in measures {
        r.check(
            info.measures.iter().any(|m| m.id == entry.key()),
            "every measure is one the output declares",
            || format!("{of}: {}", entry.key()),
        );
    }
}

fn outlets(lent: &MockLent) -> Vec<OutletInfo> {
    lent.lend().outlets().unwrap_or_default()
}

/// Runs `call`, reporting a panic as the fault it is.
fn unpanicked<T>(r: &mut Report, what: &str, call: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(call)) {
        Ok(answer) => Some(answer),
        Err(_) => {
            r.fail(
                "a refused loan is an error, not a panic",
                format!("{what} panicked"),
            );
            None
        }
    }
}

fn refused_offers(r: &mut Report, provider: &dyn Output, probe: &OutputProbe) {
    unpanicked(r, "offers", || {
        drop(offers(provider, probe, &MockLent::refusing()));
    });
}

fn bytes_of(
    provider: &dyn Output,
    probe: &OutputProbe,
    key: &str,
    unit: Option<u64>,
    lent: &MockLent,
) -> Result<Vec<u8>, guatiao::library::ProviderError> {
    let wanted = Wanted {
        key: key.to_string(),
        unit,
        options: probe.ask.options.clone(),
    };
    let mut stream = provider.open(probe.item.clone(), wanted, lent.lend())?;
    read_all(&mut *stream)
}

/// What a whole offer and a unit have in common: it opens, gives the same again, and fails when nothing is lent.
fn opens(
    r: &mut Report,
    provider: &dyn Output,
    probe: &OutputProbe,
    offer: &Offer,
    unit: Option<u64>,
) {
    let key = &offer.key;
    let Some(first) = r.answer("open", bytes_of(provider, probe, key, unit, &probe.lent)) else {
        return;
    };
    if !offer.varies {
        let second = bytes_of(provider, probe, key, unit, &probe.lent);
        r.check(
            second.as_ref().is_ok_and(|s| *s == first),
            "an offer opened again gives the same bytes",
            || format!("{key}: {unit:?}"),
        );
    }
    let refused = unpanicked(r, "open", || {
        bytes_of(provider, probe, key, unit, &MockLent::refusing()).is_err()
    });
    r.check(
        refused != Some(false),
        "an offer opened with nothing lent is an error",
        || key.clone(),
    );
}

fn whole(r: &mut Report, provider: &dyn Output, probe: &OutputProbe, offer: &Offer) {
    opens(r, provider, probe, offer, None);
    r.check(
        bytes_of(provider, probe, "no-such-offer", None, &probe.lent).is_err(),
        "a key that is none of its own does not open",
        String::new,
    );
}

fn units(r: &mut Report, provider: &dyn Output, probe: &OutputProbe, offer: &Offer) {
    let Some(units) = offer.units.filter(|n| *n > 0) else {
        return;
    };
    opens(r, provider, probe, offer, Some(0));
    if units > 1 {
        opens(r, provider, probe, offer, Some(units - 1));
    }
    r.check(
        bytes_of(provider, probe, &offer.key, Some(units), &probe.lent).is_err(),
        "a unit past the last does not open",
        || format!("{}: {units}", offer.key),
    );
}

/// What a making gave: its start and its pieces.
#[derive(Debug, Default)]
struct Made {
    start: Option<Vec<u8>>,
    pieces: Vec<(u64, Vec<u8>)>,
}

/// A signal a making wakes the suite by, and the wait for it.
#[derive(Clone, Default)]
struct Woken(Arc<(Mutex<bool>, Condvar)>);

impl Woken {
    fn signal(&self) -> Object<dyn Signal> {
        let woken = self.clone();
        cibucan::flow::signal(move || {
            let (flag, changed) = &*woken.0;
            *flag.lock().unwrap_or_else(PoisonError::into_inner) = true;
            changed.notify_all();
        })
    }

    /// Whether it was called since the last wait, waiting for it up to [`WAKE_WITHIN`].
    fn wait(&self) -> bool {
        let (flag, changed) = &*self.0;
        let guard = flag.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut woken, _) = changed
            .wait_timeout_while(guard, WAKE_WITHIN, |woken| !*woken)
            .unwrap_or_else(PoisonError::into_inner);
        core::mem::take(&mut *woken)
    }
}

/// Makes `rendition` from `first` to its end.
fn make(
    provider: &dyn Output,
    probe: &OutputProbe,
    key: &str,
    rendition: &str,
    first: u64,
    lent: &MockLent,
) -> Result<Made, guatiao::library::ProviderError> {
    let woken = Woken::default();
    let mut making = provider.make(
        probe.item.clone(),
        key.to_string(),
        rendition.to_string(),
        first,
        lent.lend(),
        woken.signal(),
    )?;
    let mut made = Made::default();
    for _ in 0..MOST_ANSWERS {
        match making.next()? {
            Next::Start { bytes } => {
                if made.start.is_some() || !made.pieces.is_empty() {
                    return Err(error::internal("a start after the start or a piece"));
                }
                made.start = Some(bytes.as_ref().to_vec());
            }
            Next::Piece { number, bytes } => made.pieces.push((number, bytes.as_ref().to_vec())),
            Next::Wait => {
                if !woken.wait() {
                    return Err(error::internal("it waits and never calls its signal"));
                }
            }
            Next::Ended => return Ok(made),
        }
    }
    Err(error::internal("a making that does not end"))
}

fn pieces(r: &mut Report, provider: &dyn Output, probe: &OutputProbe, offer: &Offer) {
    let key = &offer.key;
    r.check(
        bytes_of(provider, probe, key, None, &probe.lent).is_err_and(|e| error::is_unsupported(&e)),
        "an offer given in pieces does not open",
        || key.clone(),
    );
    unpanicked(r, "listing", || {
        if let Ok(mut listing) =
            provider.listing(probe.item.clone(), key.clone(), MockLent::refusing().lend())
        {
            drop(listing.item());
        }
    });
    let listing = provider.listing(probe.item.clone(), key.clone(), probe.lent.lend());
    let Some(mut listing) = r.answer("listing", listing) else {
        return;
    };
    let Some(item) = r.answer("listing.item", listing.item()) else {
        return;
    };
    r.crosses("listing.item", &item);
    r.check(
        !item.renditions.is_empty(),
        "an offer in pieces lists a rendition",
        || key.clone(),
    );
    let twice = repeats(item.renditions.iter().map(|x| x.id.as_str()));
    r.check(twice.is_empty(), "each rendition's id is its own", || {
        format!("{key}: {twice:?}")
    });
    let outlets = outlets(&probe.lent);
    let outlet = outlets
        .iter()
        .find(|o| Some(&o.id) == offer.through.as_ref());
    for rendition in &item.renditions {
        let of = format!("{key}/{}", rendition.id);
        // An outlet compares the type alone.
        let kind = rendition
            .format
            .split(';')
            .next()
            .unwrap_or_default()
            .trim();
        r.check(
            outlet.is_none_or(|o| o.takes.iter().any(|t| formats::matches(t, kind))),
            "the outlet takes every rendition",
            || format!("{of}: {}", rendition.format),
        );
        let Some(listed) = r.answer("listing.pieces", listing.pieces(&rendition.id)) else {
            continue;
        };
        r.crosses("listing.pieces", &listed);
        let numbers: Vec<u64> = listed.pieces.iter().map(|p| p.number).collect();
        r.check(
            item.live || (!numbers.is_empty() && numbers.iter().zip(0..).all(|(n, at)| *n == at)),
            "a whole item lists every piece, numbered from 0",
            || format!("{of}: {numbers:?}"),
        );
        made(r, provider, probe, offer, &rendition.id, &numbers);
    }
}

/// The rules the making of one rendition keeps, whose listed pieces are numbered `listed`.
fn made(
    r: &mut Report,
    provider: &dyn Output,
    probe: &OutputProbe,
    offer: &Offer,
    rendition: &str,
    listed: &[u64],
) {
    let key = &offer.key;
    let of = format!("{key}/{rendition}");
    let Some(&first) = listed.first() else {
        return;
    };
    let whole = make(provider, probe, key, rendition, first, &probe.lent);
    let Some(whole) = r.answer("make", whole) else {
        return;
    };
    let numbers: Vec<u64> = whole.pieces.iter().map(|p| p.0).collect();
    r.check(
        numbers == listed,
        "the pieces made are numbered as listed",
        || format!("{of}: listed {listed:?}, made {numbers:?}"),
    );
    // From the middle: check the shared piece numbers and whether a rendition start is needed.
    if let Some(&middle) = listed.get(listed.len() / 2).filter(|m| **m != first) {
        let late = make(provider, probe, key, rendition, middle, &probe.lent);
        if let Some(late) = r.answer("make from a later piece", late) {
            let after: Vec<_> = whole.pieces.iter().filter(|p| p.0 >= middle).collect();
            r.check(
                late.pieces
                    .iter()
                    .map(|p| p.0)
                    .eq(after.iter().map(|p| p.0)),
                "a making gives the pieces from the one asked, and none before",
                || format!("{of}: from {middle}"),
            );
            r.check(
                offer.varies || late.start.is_some() == whole.start.is_some(),
                "interchangeable makings agree on whether the rendition needs a start",
                || format!("{of}: from {first} and from {middle}"),
            );
        }
    }
    let woken = Woken::default();
    let making = provider.make(
        probe.item.clone(),
        key.clone(),
        rendition.to_string(),
        first,
        probe.lent.lend(),
        woken.signal(),
    );
    if let Some(mut making) = r.answer("make", making) {
        r.answer("cancel", making.cancel());
        let after = making.next();
        r.check(
            matches!(after, Ok(Next::Ended)),
            "a cancelled making has ended",
            || format!("{of}: {after:?}"),
        );
    }
    let refused = unpanicked(r, "make", || {
        make(
            provider,
            probe,
            key,
            rendition,
            first,
            &MockLent::refusing(),
        )
        .is_err()
    });
    r.check(
        refused != Some(false),
        "a making with nothing lent is an error",
        || of.clone(),
    );
}
