//! The surface kinds of pictures on a device, named once: for each, the exact object a unit's part holds and what
//! its `offset` means; who holds the reference while the unit is held and how a receiver takes its own to keep it
//! longer; how the device is said in the flow's description, and what two equal texts allow; which fence kinds go
//! with it or that readiness is asked; how many units may be held at once; whether units can be shared.
//!
//! For every kind, a unit is given back by [`Unit`](cibucan::Unit)'s drop (its owner's `release`), **from any
//! thread**, also by a receiver that does not know the kind's name: a receiver that cannot read a surface gives the
//! unit back unread, and the producer is never harmed by it, also after its run stopped or was flushed.
//!
//! **A unit is given back only when its receiver's reads have finished**, those it queued on a device included: a
//! fence says when a surface was written, nothing says when it was read, and the producer writes its next picture into
//! a surface given back. Reads queued on the same `d3d11` immediate context come before what the producer queues
//! later; Metal, Vulkan and OpenGL promise no such order, so a receiver there waits for its own work first.
//!
//! A kind's units name it in their flow's description ([`PictureDescription::surface`](crate::PictureDescription))
//! and in each unit's `surface` field (1: the description names one kind). A shared
//! handle (one process's surface opened by another) is a kind of its own, for later: it is not here.

use alloc::format;
use alloc::string::String;

/// What a kind promises. Every field is text for a person and a second language to read; the core reads none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    /// Its name, as a flow's description and an edge's `on` say it.
    pub name: &'static str,
    /// The object a unit's part 0 holds in `ptr`.
    pub object: &'static str,
    /// What part 0's `offset` means.
    pub offset: &'static str,
    /// Who holds the object's reference while the unit is held, and how a receiver keeps it longer.
    pub holding: &'static str,
    /// How the device is said in the flow's description ([`PictureDescription::device`](crate::PictureDescription)).
    pub device: &'static str,
    /// The fence kinds a unit's `fence` may be of ([`fence`]); empty when readiness is asked instead.
    pub fences: &'static [&'static str],
    /// How a receiver learns the surface may be read.
    pub readiness: &'static str,
    /// How many units may be held at once.
    pub held: &'static str,
    /// Whether a unit can be shared ([`Unit::share`](cibucan::Unit::share)); a tee over a kind that cannot is
    /// refused by the planner.
    pub shares: bool,
    /// Whether a unit is shown rather than read ([`Unit::present`](cibucan::Unit::present)).
    pub shown: bool,
    /// The kind of the target ([`target`]) its run is opened with: always, for a kind that is shown; for another,
    /// when the application wants the surfaces on a device of its own and the step takes one.
    pub target: Option<&'static str>,
    /// Whether this repository proves it on a device; `false`: defined by its platform's documentation, not run here.
    pub proved: bool,
}

/// A texture of Direct3D 11.
pub const D3D11: Kind = Kind {
    name: "d3d11",
    object: "`ID3D11Texture2D*` of the producer's pool, of one slice or of many. It may be larger than the picture, \
             which begins at its first pixel: the texture's own size (`GetDesc`) is what coordinates are divided by",
    offset: "the index of the picture's slice in that array",
    holding: "the unit holds what keeps the texture, and keeps the producer from writing into that slice, until it is \
              given back. A receiver that needs the picture longer keeps the unit, or copies the slice into a texture \
              of its own: an `AddRef` of its own keeps the texture and not the picture, which is written over once \
              the unit is given back",
    device: "`luid:` and the adapter's LUID as 16 hex digits, high part first ([`luid`]). Equal text is the same \
             adapter, not the same `ID3D11Device`: use the texture's own (`ID3D11Texture2D::GetDevice`), or compare \
             that pointer with yours; another device of the adapter needs the texture shared. The device is \
             multithread protected (`ID3D11Multithread::SetMultithreadProtected(TRUE)`), which guards each call and \
             not a sequence of them: a receiver that sets state and then draws on the immediate context holds \
             `ID3D11Multithread::Enter` and `Leave` around it all and leaves the state as it was, and a producer \
             holds the same around its own sequences, whatever other lock it has",
    fences: &[fence::D3D11],
    readiness: "a `d3d11.fence` when the unit names one, waited on with `ID3D11DeviceContext4::Wait` or \
                `ID3D11Fence::SetEventOnCompletion`; else ready when given (the producer's work is queued on the \
                same device before the unit is handed on)",
    held: "the description's `held`: the producer's pool less what it keeps in flight; holding more stops it",
    shares: true,
    shown: false,
    target: Some(target::D3D11_DEVICE),
    proved: true,
};

/// A `CVPixelBufferRef` of Core Video.
pub const CVPIXELBUFFER: Kind = Kind {
    name: "cvpixelbuffer",
    object: "`CVPixelBufferRef`, IOSurface-backed and Metal-compatible: a producer asks for both when it makes its \
             buffers, and one that cannot be sure hands its pictures on in memory. Its pixel format is the \
             description's `layout`",
    offset: "0",
    holding: "the unit holds one retain; a receiver keeps it longer with `CVPixelBufferRetain` and \
              `CVPixelBufferRelease`: a pool does not use a retained buffer again",
    device: "`registry:` and the Metal device's `registryID` in hex; equal text is the same device",
    fences: &[],
    readiness: "ready when given: Video Toolbox hands a picture once it is decoded",
    held: "the description's `held`, when the session's pool is bounded",
    shares: true,
    shown: false,
    target: None,
    proved: false,
};

/// An `AHardwareBuffer` of Android.
pub const AHARDWAREBUFFER: Kind = Kind {
    name: "ahardwarebuffer",
    object: "`AHardwareBuffer*`",
    offset: "0",
    holding: "the unit holds the picture and its buffer; a receiver that needs it longer keeps the unit, or copies: an \
              `AHardwareBuffer_acquire` of its own keeps the memory and not the picture, which is written over once \
              the unit is given back",
    device: "`android`: one device a process, so always the same",
    fences: &[fence::SYNC_FILE],
    readiness: "an `android.sync_file` when the unit names one (a file descriptor the unit owns, signalled when \
                written; importing one into EGL or Vulkan takes the descriptor, so a receiver imports a `dup` of it); \
                else ready when given",
    held: "the description's `held`: the image reader's `maxImages` less one",
    shares: true,
    shown: false,
    target: None,
    proved: false,
};

/// A picture still inside Android's codec (`MediaCodec`): shown, never read.
pub const MEDIACODEC_OUTPUT: Kind = Kind {
    name: "mediacodec_output",
    object: "nothing: part 0's `ptr` is null",
    offset: "the codec's output buffer index",
    holding: "the unit holds the output buffer; showing it ([`Unit::present`](cibucan::Unit::present)) renders it \
              to the surface of the application's that its run was opened with \
              ([`Step::open_to`](cibucan::Step::open_to), held by reference for the run) and gives it back; giving \
              it back unshown drops it (`releaseOutputBuffer(index, false)`); a unit given back after its run stopped \
              or was flushed does nothing. A receiver cannot keep one longer than the codec allows. Once the \
              application's surface is gone (Android takes a window away in the background, held or not), showing \
              answers that it could not and the run goes on: its host gives units back unshown until it opens a run \
              on another surface",
    device: "`android`",
    fences: &[],
    readiness: "ready when given",
    held: "the description's `held`: what the codec lets out at once; holding more stops it",
    shares: false,
    shown: true,
    target: Some(target::ANATIVEWINDOW),
    proved: false,
};

/// Every kind, by name.
pub const KINDS: [Kind; 4] = [D3D11, CVPIXELBUFFER, AHARDWAREBUFFER, MEDIACODEC_OUTPUT];

/// The kind named `name`.
pub fn kind(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.name == name)
}

/// The kinds of a target ([`Target::kind`](cibucan::Target::kind)): what units are shown on, or the device a run is
/// to make its surfaces on.
pub mod target {
    /// An `ID3D11Device*` in the target's `handle`, held for as long as the target is, that a run decodes or draws
    /// with and makes its textures on, so the application reads them on its own device. The application made it with
    /// `D3D11_CREATE_DEVICE_VIDEO_SUPPORT`; the run turns its multithread protection on, and both hold
    /// `ID3D11Multithread::Enter` and `Leave` around a sequence on its immediate context.
    pub const D3D11_DEVICE: &str = "d3d11.device";
    /// An `ANativeWindow*` of Android in the target's `handle`, held for as long as the target is
    /// (`ANativeWindow_acquire`), and let go with it.
    pub const ANATIVEWINDOW: &str = "anativewindow";
}

/// The fence kinds, as a flow's description lists them ([`PictureDescription::fences`](crate::PictureDescription)). The
/// rest when somebody needs one.
pub mod fence {
    /// An `ID3D11Fence*` in the unit's `fence`, and the value to wait for in part 0's `capacity`.
    pub const D3D11: &str = "d3d11.fence";
    /// A sync file of Android: a file descriptor in the unit's `fence`, owned by the unit and closed when it is
    /// given back.
    pub const SYNC_FILE: &str = "android.sync_file";
}

/// Who may read a surface ([`PictureDescription::readers`](crate::PictureDescription)).
pub mod reader {
    /// A shader, through a view of the texture.
    pub const SHADER: &str = "shader";
    /// The device's video processor (`ID3D11VideoProcessor`).
    pub const VIDEO_PROCESSOR: &str = "video_processor";
    /// The decoder alone: anything else copies it first.
    pub const DECODER: &str = "decoder";
}

/// A Direct3D adapter's LUID as a description says it: `luid:` and 16 hex digits, high part first.
pub fn luid(high: i32, low: u32) -> String {
    format!("luid:{:08x}{low:08x}", high as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_is_named_once_and_found_by_its_name() {
        for kind in &KINDS {
            assert_eq!(kind.name, super::kind(kind.name).expect("found").name);
            assert_eq!(
                KINDS.iter().filter(|other| other.name == kind.name).count(),
                1
            );
        }
        assert!(super::kind("acme.texture").is_none());
        const { assert!(!MEDIACODEC_OUTPUT.shares && MEDIACODEC_OUTPUT.shown) };
        for kind in &KINDS {
            assert!(!kind.shown || kind.target.is_some(), "{}", kind.name);
        }
        assert_eq!(luid(0, 0x1_2345), "luid:0000000000012345");
        assert_eq!(luid(-1, 1), "luid:ffffffff00000001");
    }
}
