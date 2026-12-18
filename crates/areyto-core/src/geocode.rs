//! Reverse geocoding: names for the places written without one, from the geocoder the core was given.

use areyto_api::Geocoder;
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::models::Notice;
use areyto_api::place::{PlaceName, PlaceValue};

use crate::places::center;
use crate::registry::Providers;
use crate::{Error, Result};

/// Names the places that have no name, in one call to `geocoder`, and answers how many it named; a place it answers
/// an empty name for stays unnamed, and a place with a name keeps it.
///
/// # Errors
///
/// [`Error::Provider`] when the geocoder fails, or answers a different number of names than it was asked for.
pub fn name_places(geocoder: &dyn Geocoder, places: &mut [PlaceValue]) -> Result<usize> {
    let (wanted, points): (Vec<usize>, Vec<_>) = places
        .iter()
        .enumerate()
        .filter(|(_, p)| p.name.is_none())
        .filter_map(|(i, p)| center(&p.geometry).map(|point| (i, point)))
        .unzip();
    if wanted.is_empty() {
        return Ok(0);
    }
    let asked = points.len();
    let names = geocoder
        .reverse(points)
        .map_err(|e| Error::Provider(format!("the geocoder could not name places: {e}")))?;
    if names.len() != asked {
        return Err(Error::Provider(format!(
            "the geocoder answered {} names for {asked} places",
            names.len()
        )));
    }
    let mut named = 0;
    for (i, name) in wanted.into_iter().zip(names) {
        if name != PlaceName::default() {
            places[i].name = Some(name);
            named += 1;
        }
    }
    Ok(named)
}

/// Names a layer's places before it is written, with the providers' geocoder when it keeps coordinates on this
/// machine: one that sends them away is asked only when a person asks. A failure is a warning on the layer; the layer
/// is written all the same.
pub fn name_layer(providers: &Providers, layer: &mut Enrichment) {
    let Some(geocoder) = &providers.geocoder else {
        return;
    };
    if geocoder.info.sends_coordinates || layer.places.is_empty() {
        return;
    }
    if let Err(e) = name_places(&*geocoder.provider, &mut layer.places) {
        layer.notices.push(Notice::warning("places", e.to_string()));
    }
}
