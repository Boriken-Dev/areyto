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

/// Something failed that the caller can do nothing about.
pub fn internal(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_INTERNAL, message)
}

/// Whether `error` says the slot is not offered.
pub fn is_unsupported(error: &ProviderError) -> bool {
    error.status == Status::GUATIAO_ERR_UNSUPPORTED
}
