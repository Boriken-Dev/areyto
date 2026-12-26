//! The contract suite every engine runs, and two mock engines: one of picture-and-sound streams, one of still
//! pictures. Only for tests; never needed by an engine at run time.

pub mod mocks;
pub mod suite;

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;
use std::time::Instant;

use crate::kinds::{Session, readiness};

/// Drives `session` to its end: writes all of `input`, ends it, and reads everything that comes out. Gives up after
/// `within`, answering what came out so far as the error.
///
/// # Errors
///
/// Why the session could not be driven to its end, with what it had answered.
pub fn drive(session: &mut dyn Session, input: &[u8], within: Duration) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + within;
    let mut written = 0;
    let mut ended = false;
    let mut output = Vec::new();
    let mut buffer = alloc::vec![0u8; 64 * 1024];
    loop {
        if Instant::now() > deadline {
            return Err(alloc::format!(
                "not over after {within:?}: {written} of {} bytes taken, {} out",
                input.len(),
                output.len()
            ));
        }
        let interest = readiness::READABLE | if ended { 0 } else { readiness::WRITABLE };
        let ready = session
            .poll(interest, 50)
            .map_err(|failed| alloc::format!("poll: {failed:?}"))?;
        if ready & readiness::READABLE != 0 {
            let got = session
                .read(&mut buffer)
                .map_err(|failed| alloc::format!("read: {failed:?}"))?;
            let got = usize::try_from(got)
                .map_err(|_| String::from("read answered less than nothing"))?;
            output.extend_from_slice(&buffer[..got]);
            continue;
        }
        if ready & readiness::ENDED != 0 {
            return Ok(output);
        }
        if !ended && ready & readiness::WRITABLE != 0 {
            if written == input.len() {
                session
                    .end_input()
                    .map_err(|failed| alloc::format!("end_input: {failed:?}"))?;
                ended = true;
                continue;
            }
            let took = session
                .write(&input[written..])
                .map_err(|failed| alloc::format!("write: {failed:?}"))?;
            written += usize::try_from(took)
                .map_err(|_| String::from("write answered less than nothing"))?;
        }
    }
}
