//! What a play target does to the world ([`TargetInfo::needs`](crate::kinds::play_target::TargetInfo)): a closed
//! list.
//!
//! The core shows a target's needs to the person before its first use and checks them against the person's profile.
//! Unlike every other word in the contract this list is closed: a need this build does not know cannot be shown or
//! checked, so a target that names one fails its contract suite and is not offered.

/// Draws on a screen.
pub const DISPLAY: &str = "display";
/// Plays sound.
pub const AUDIO: &str = "audio";
/// Opens connections to other hosts.
pub const NET_CONNECT: &str = "net.connect";
/// Listens for connections.
pub const NET_LISTEN: &str = "net.listen";
/// Sends frames it builds itself onto a network.
pub const NET_RAW: &str = "net.raw";
/// Writes files.
pub const FS_WRITE: &str = "fs.write";
/// Starts processes.
pub const PROCESS_SPAWN: &str = "process.spawn";
/// Sends the item's content to a service outside; a receiver the administrator set up is none.
pub const SENDS_CONTENT: &str = "sends_content";

/// Every need there is.
pub const ALL: [&str; 8] = [
    DISPLAY,
    AUDIO,
    NET_CONNECT,
    NET_LISTEN,
    NET_RAW,
    FS_WRITE,
    PROCESS_SPAWN,
    SENDS_CONTENT,
];

/// Whether `need` is one this build knows.
pub fn is_known(need: &str) -> bool {
    ALL.contains(&need)
}
