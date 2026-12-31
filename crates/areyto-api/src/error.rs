//! The refusals an extension answers with, by what they mean.
//!
//! Every slot answers `Result<_, ProviderError>`; these build the error with the status the core reads.

use guatiao::Status;
use guatiao::library::ProviderError;

/// The slot is not offered: the extension does not do this, or not for this input. The core falls back where the
/// kind documents a fallback (listing instead of `stat`, a rescan instead of `changes`) and otherwise reports it.
pub fn unsupported(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_UNSUPPORTED, message)
}

/// What was asked for does not exist: a key, a term, an edge.
pub fn not_found(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_NOT_FOUND, message)
}

/// An argument is not one the slot accepts.
pub fn bad_value(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_BAD_VALUE, message)
}

/// Not now: every receiver, tuner or worker is in use. Worth asking again later.
pub fn busy(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_BUSY, message)
}

/// The thing the call was about went away while it ran: a device unplugged, a session ended.
pub fn gone(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_GONE, message)
}

/// The call is refused by a check or a setting: a write while writing is off, a key outside a library, an exit the
/// access check refused.
pub fn refused(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_REFUSED, message)
}

/// The words that start an [`off`] message.
pub const OFF: &str = "off: ";

/// Turned off by its settings (`enabled = false`): a provider refusing to be built this way is left out without a
/// notice, and the settings are taken as they are. `message` says how to turn it on.
pub fn off(message: &str) -> ProviderError {
    refused(&format!("{OFF}{message}"))
}

/// Whether `error` says the provider is turned off by its settings ([`off`]).
pub fn is_off(error: &ProviderError) -> bool {
    error.status == Status::GUATIAO_ERR_REFUSED && error.message().starts_with(OFF)
}

/// Something failed that the caller can do nothing about.
pub fn internal(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_INTERNAL, message)
}

/// Whether `error` says the slot is not offered.
pub fn is_unsupported(error: &ProviderError) -> bool {
    error.status == Status::GUATIAO_ERR_UNSUPPORTED
}

/// Whether `error` says what was asked for does not exist.
pub fn is_not_found(error: &ProviderError) -> bool {
    error.status == Status::GUATIAO_ERR_NOT_FOUND
}

/// The words that start a [`busy_for`] message, before the seconds.
const RETRY_AFTER: &str = "retry after ";

/// Not now, and not for `seconds`: a service answered `429` or `503` with `Retry-After`. The core asks this provider
/// nothing more until then.
pub fn busy_for(seconds: u64, message: &str) -> ProviderError {
    busy(&format!("{RETRY_AFTER}{seconds} s: {message}"))
}

/// How long a [`busy_for`] error asks the caller to wait, in seconds; `None` for any other error.
pub fn retry_after(error: &ProviderError) -> Option<u64> {
    if error.status != Status::GUATIAO_ERR_BUSY {
        return None;
    }
    let rest = error.message().strip_prefix(RETRY_AFTER)?;
    rest.split_once(" s")?.0.parse().ok()
}

/// Whether `error` says not now ([`busy`] or [`busy_for`]).
pub fn is_busy(error: &ProviderError) -> bool {
    error.status == Status::GUATIAO_ERR_BUSY
}
