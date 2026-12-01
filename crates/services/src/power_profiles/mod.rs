//! The system's power mode (power saver, balanced, performance), for Big
//! Picture's quick menu: a handheld has no desktop panel to change it from.
//!
//! - **Linux** (`linux.rs`): power-profiles-daemon on the system bus, under
//!   its current name with the legacy one as a fallback. Inside Irori's
//!   Flatpak the manifest's `--system-talk-name` entries reach it.
//! - **Elsewhere**: not available.
//!
//! Inside gamescope (Steam's Game Mode) the session owns the power mode, so
//! nothing is offered. [`PowerProfiles`] is the seam between the backend and
//! the system, so tests never change the real power mode.

use anyhow::Result;
use futures::future::BoxFuture;

use crate::Backend;

mod session;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(not(target_os = "linux"))]
mod platform {
    use super::*;

    pub(super) async fn available() -> Vec<PowerMode> {
        Vec::new()
    }

    pub(super) async fn active() -> Result<PowerMode> {
        anyhow::bail!("This system has no power modes to switch between")
    }

    pub(super) async fn set(_mode: PowerMode) -> Result<()> {
        anyhow::bail!("Irori can't change the power mode on this system")
    }
}

/// A power mode, as power-profiles-daemon names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PowerMode {
    PowerSaver,
    Balanced,
    Performance,
}

impl PowerMode {
    /// Every mode, in the order they are offered.
    pub const ALL: [PowerMode; 3] = [
        PowerMode::PowerSaver,
        PowerMode::Balanced,
        PowerMode::Performance,
    ];

    /// power-profiles-daemon's name for the mode.
    pub fn profile(self) -> &'static str {
        match self {
            PowerMode::PowerSaver => "power-saver",
            PowerMode::Balanced => "balanced",
            PowerMode::Performance => "performance",
        }
    }

    /// The mode for a power-profiles-daemon profile name; `None` for one
    /// Irori doesn't know.
    pub fn from_profile(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.profile() == name)
    }
}

/// The modes this computer offers and the one in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerModes {
    /// In [`PowerMode::ALL`]'s order; never empty.
    pub available: Vec<PowerMode>,
    /// `None` when the system didn't say, or named a mode Irori doesn't know.
    pub active: Option<PowerMode>,
}

/// The system's side: what modes exist, which is active, and switching.
pub trait PowerProfiles: Send + Sync {
    /// The modes the system offers, in [`PowerMode::ALL`]'s order. Empty when
    /// there is no way to switch them.
    fn available(&self) -> BoxFuture<'_, Vec<PowerMode>>;
    /// The mode in use.
    fn active(&self) -> BoxFuture<'_, Result<PowerMode>>;
    /// Switch to `mode`.
    fn set(&self, mode: PowerMode) -> BoxFuture<'_, Result<()>>;
}

/// This computer.
pub(crate) struct ThisSystem;

impl PowerProfiles for ThisSystem {
    fn available(&self) -> BoxFuture<'_, Vec<PowerMode>> {
        Box::pin(async {
            if irori_runtime::locations::is_steam_deck_game_mode() {
                return Vec::new();
            }
            platform::available().await
        })
    }

    fn active(&self) -> BoxFuture<'_, Result<PowerMode>> {
        Box::pin(platform::active())
    }

    fn set(&self, mode: PowerMode) -> BoxFuture<'_, Result<()>> {
        Box::pin(platform::set(mode))
    }
}

impl Backend {
    /// Use another system than this computer: a fake one in tests, so the
    /// real power mode stays as it is.
    pub fn set_power_profiles(&self, system: std::sync::Arc<dyn PowerProfiles>) {
        *self.power_profiles.write() = system;
    }

    fn power_profiles(&self) -> std::sync::Arc<dyn PowerProfiles> {
        self.power_profiles.read().clone()
    }

    /// The power modes to offer and the active one; `None` when this system
    /// has none to switch between.
    pub async fn power_modes(&self) -> Option<PowerModes> {
        let system = self.power_profiles();
        let available = system.available().await;
        if available.is_empty() {
            return None;
        }
        let active = match system.active().await {
            Ok(mode) => Some(mode),
            Err(e) => {
                tracing::debug!("reading the power mode: {e:#}");
                None
            }
        };
        Some(PowerModes { available, active })
    }

    /// Switch the system to `mode`.
    pub async fn set_power_mode(&self, mode: PowerMode) -> Result<()> {
        self.power_profiles().set(mode).await
    }
}

#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod tests;
