//! The computer's own battery, for Big Picture's header: a handheld or laptop
//! has one, a desktop doesn't.
//!
//! - **Linux** (`linux.rs`): UPower's display device on the system bus, read
//!   again whenever it signals a change, so nothing polls. Inside Irori's
//!   Flatpak the manifest's `--system-talk-name=org.freedesktop.UPower` reaches
//!   it.
//! - **Elsewhere**: not available.
//!
//! Inside gamescope (Steam's Game Mode) Steam shows the battery, so nothing is
//! reported. [`BatterySource`] is the seam between the backend and the system,
//! so tests never read the real battery.

use futures::StreamExt as _;
use futures::stream::{self, BoxStream};
use tokio::sync::watch;

use crate::Backend;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(not(target_os = "linux"))]
mod platform {
    use super::*;

    pub(super) fn watch() -> BoxStream<'static, Option<SystemBattery>> {
        stream::once(std::future::ready(None)).boxed()
    }
}

/// How the computer's battery is being used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryState {
    Discharging,
    Charging,
    /// Plugged in and charged.
    Full,
}

/// The computer's battery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemBattery {
    /// Charge level, 0 to 100.
    pub percent: u8,
    pub state: BatteryState,
}

/// The system's side: what the battery reads, now and as it changes.
pub trait BatterySource: Send + Sync {
    /// The battery now, then again after each change; `None` when there is no
    /// battery to report. Dropping the stream ends the watching.
    fn watch(&self) -> BoxStream<'static, Option<SystemBattery>>;
}

/// This computer.
pub(crate) struct ThisSystem;

impl BatterySource for ThisSystem {
    fn watch(&self) -> BoxStream<'static, Option<SystemBattery>> {
        if irori_runtime::locations::is_steam_deck_game_mode() {
            return stream::once(std::future::ready(None)).boxed();
        }
        platform::watch()
    }
}

impl Backend {
    /// Use another source than this computer's battery: a fake one in tests.
    pub fn set_battery_source(&self, source: std::sync::Arc<dyn BatterySource>) {
        *self.battery_source.write() = source;
    }

    /// The computer's battery as it changes; `None` while it is unread or when
    /// there is no battery. The watching ends when the receiver is dropped.
    pub fn watch_system_battery(&self) -> watch::Receiver<Option<SystemBattery>> {
        let mut readings = self.battery_source.read().clone().watch();
        let (tx, rx) = watch::channel(None);
        self.spawn(async move {
            loop {
                tokio::select! {
                    () = tx.closed() => break,
                    reading = readings.next() => match reading {
                        Some(battery) => {
                            tx.send_replace(battery);
                        }
                        None => break,
                    },
                }
            }
        });
        rx
    }
}

#[cfg(test)]
mod tests;
