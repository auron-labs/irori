//! Microphones on Windows and macOS, each with the ID PCSX2's audio library
//! names it by.

#[cfg(target_os = "macos")]
mod core_audio;
#[cfg(windows)]
mod wasapi;

#[cfg(target_os = "macos")]
pub use core_audio::microphones;
#[cfg(windows)]
pub use wasapi::microphones;

/// A capture device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Microphone {
    pub id: String,
    pub name: String,
}
