//! A model in the catalog's encoding, Guatiao's wire encoding: what the store keeps every model as, and what the
//! server answers a client that asks for it. A model that walks ([`Walk`], which `#[derive(ToValue)]` implements)
//! is written with no tree built, and one built from a walk ([`FromWalk`]) is read the same way.

use areyto_api::guatiao::value::wire;
use areyto_api::guatiao::{FromWalk, Walk};

use crate::{Error, Result};

/// `model` in the wire encoding.
///
/// # Errors
///
/// [`Error::Value`] when the model has no Guatiao value (a float that is not a number, nesting past the limit).
pub fn encode<T: Walk + ?Sized>(model: &T) -> Result<Vec<u8>> {
    Ok(wire::to_bytes_of(model)?)
}

/// The model `bytes` hold.
///
/// # Errors
///
/// [`Error::Value`] for bytes that are not the wire encoding, or a value `T` refuses.
pub fn decode<T: FromWalk>(bytes: &[u8]) -> Result<T> {
    wire::decode_as(bytes).map_err(|e| Error::Value(format!("{e:?}")))
}
