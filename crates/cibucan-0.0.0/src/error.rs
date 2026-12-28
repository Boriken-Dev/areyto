//! The refusals a step answers with, by what they mean.
//!
//! Every slot answers `Result<_, ProviderError>`; these build the error with the status a host acts on. The message is
//! for a person and never quotes an item's name, path or text.

#![forbid(unsafe_code)]

use guatiao::Status;
use guatiao::library::ProviderError;

/// The engine does not do this at all, or not for this input. A host does not retry it with the same engine.
pub fn unsupported(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_UNSUPPORTED, message)
}

/// What was asked for does not exist: a device, a program.
pub fn not_found(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_NOT_FOUND, message)
}

/// The request itself is malformed: a format that does not parse, a limit nobody knows.
pub fn bad_value(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_BAD_VALUE, message)
}

/// Not now: every conversion the engine may run is running. Worth asking again, or of another engine.
pub fn busy(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_BUSY, message)
}

/// What the call was about went away while it ran: a conversion's process ended, a device failed.
pub fn gone(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_GONE, message)
}

/// Anything else that went wrong inside the engine.
pub fn internal(message: &str) -> ProviderError {
    ProviderError::new(Status::GUATIAO_ERR_INTERNAL, message)
}

/// The status of a conversion that stopped because the input's clock went back where the output keeps it. cibucan's
/// own number: Guatiao's status space is shared with its users' codes.
pub const CLOCK_WENT_BACK: u32 = 0x4342_0001;

/// The conversion is over at a clock that went back: a new one takes what follows.
pub fn clock_went_back(message: &str) -> ProviderError {
    ProviderError::new(Status::from(CLOCK_WENT_BACK), message)
}

/// Whether `error` means the input's clock went back ([`CLOCK_WENT_BACK`]).
pub fn is_clock_went_back(error: &ProviderError) -> bool {
    error.status == Status::from(CLOCK_WENT_BACK)
}

/// Whether `error` means "this engine does not do that".
pub fn is_unsupported(error: &ProviderError) -> bool {
    error.status == Status::GUATIAO_ERR_UNSUPPORTED
}

/// Whether `error` means "try again later, or elsewhere".
pub fn is_busy(error: &ProviderError) -> bool {
    error.status == Status::GUATIAO_ERR_BUSY
}

/// Whether trying again could help: the step was busy, or what it ran on went away. Anything else fails the same
/// way again.
pub fn may_help_again(error: &ProviderError) -> bool {
    error.status == Status::GUATIAO_ERR_BUSY || error.status == Status::GUATIAO_ERR_GONE
}
