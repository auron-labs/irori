//! A game's power mode (`iroriPowerMode`) for the length of its session.
//!
//! The mode in use is recorded in `state/power-mode.json` before the game's
//! is set, with how many sessions hold it:
//!
//! * the last session to end puts the recorded mode back, unless the mode in
//!   use is no longer the one Irori set: a change by hand wins;
//! * Irori closing or crashing mid-session leaves the record, and the next
//!   start restores from it ([`Backend::restore_power_mode`]).
//!
//! Nothing here fails a launch: what goes wrong is logged and shown as a
//! notice.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use irori_core::{GameId, Notice, NoticeLevel, Paths, json_store};
use serde::{Deserialize, Serialize};

use super::PowerMode;
use crate::Backend;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    /// The mode in use before the first session changed it.
    previous: String,
    /// The mode the latest session set.
    applied: String,
    /// Sessions that haven't ended. Zero once the last has, when putting the
    /// mode back failed.
    holds: u32,
}

impl Record {
    fn previous(&self) -> Option<PowerMode> {
        PowerMode::from_profile(&self.previous)
    }

    fn applied(&self) -> Option<PowerMode> {
        PowerMode::from_profile(&self.applied)
    }
}

pub(super) fn record_path() -> PathBuf {
    Paths::get().state_dir().join("power-mode.json")
}

/// One change of the record and the mode at a time, so a session ending
/// while another starts never loses a hold.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The game's power mode, held until [`PowerHold::end`] or, for every path
/// that leaves the launch early, until it is dropped.
pub(crate) struct PowerHold(Option<Backend>);

impl PowerHold {
    /// Let go of the mode; the last session puts the previous one back.
    pub(crate) async fn end(mut self) {
        if let Some(backend) = self.0.take() {
            backend.release_power_mode().await;
        }
    }
}

impl Drop for PowerHold {
    fn drop(&mut self) {
        if let Some(backend) = self.0.take() {
            let runtime = backend.clone();
            runtime.spawn(async move { backend.release_power_mode().await });
        }
    }
}

impl Backend {
    /// Before a launch: switch to the mode `setting` names. `None` when the
    /// game has no mode, the system can't switch to it, or switching failed
    /// (the launch goes on, with a notice).
    pub(crate) async fn hold_power_mode(&self, game: &GameId, setting: &str) -> Option<PowerHold> {
        let wanted = PowerMode::from_profile(setting.trim())?;
        if !self.power_profiles().available().await.contains(&wanted) {
            return None;
        }
        match self.take_power_mode(wanted).await {
            Ok(held) => held.then(|| PowerHold(Some(self.clone()))),
            Err(e) => {
                tracing::warn!("power mode {} for {game}: {e:#}", wanted.profile());
                self.bus.notice(
                    Notice::new(
                        NoticeLevel::Warning,
                        "The power mode wasn’t changed for this game",
                    )
                    .keys("shell.notice.power_mode_failed", None, &[])
                    .message(format!("{e:#}")),
                );
                None
            }
        }
    }

    /// Whether the session now holds `wanted`; `false` when the system is
    /// in it already.
    async fn take_power_mode(&self, wanted: PowerMode) -> Result<bool> {
        let _turn = TURN.lock().await;
        let system = self.power_profiles();
        let path = record_path();
        let active = system
            .active()
            .await
            .context("Could not read the current power mode")?;
        // A record with no holds is a failed restore: its previous mode is
        // still the one to put back.
        let mut record = match json_store::read::<Record>(&path).unwrap_or_default() {
            Some(record) => record,
            None if active == wanted => return Ok(false),
            None => Record {
                previous: active.profile().into(),
                applied: wanted.profile().into(),
                holds: 0,
            },
        };
        record.applied = wanted.profile().into();
        record.holds += 1;
        // Written before the mode is touched, so a crash at any later point
        // still gets it back at the next start.
        json_store::write(&path, &record).context("Could not save the previous power mode")?;
        if active != wanted
            && let Err(e) = system.set(wanted).await
        {
            record.holds -= 1;
            let kept = if record.holds == 0 {
                std::fs::remove_file(&path).map_err(Into::into)
            } else {
                json_store::write(&path, &record)
            };
            if let Err(e) = kept {
                tracing::warn!("power mode record: {e:#}");
            }
            return Err(e);
        }
        Ok(true)
    }

    async fn release_power_mode(&self) {
        let _turn = TURN.lock().await;
        let path = record_path();
        let Some(mut record) = json_store::read::<Record>(&path).unwrap_or_default() else {
            return;
        };
        record.holds = record.holds.saturating_sub(1);
        if record.holds > 0 {
            if let Err(e) = json_store::write(&path, &record) {
                tracing::warn!("power mode record: {e:#}");
            }
            return;
        }
        self.put_previous_power_mode_back(&record).await;
    }

    /// At start: a record left by a session that never ended is put back.
    pub(crate) async fn restore_power_mode(&self) {
        let _turn = TURN.lock().await;
        let Ok(Some(record)) = json_store::read::<Record>(&record_path()) else {
            return;
        };
        self.put_previous_power_mode_back(&record).await;
    }

    /// Set the recorded mode again if the mode in use is still the one Irori
    /// set, then forget the record. Failures keep it for the next start.
    async fn put_previous_power_mode_back(&self, record: &Record) {
        let system = self.power_profiles();
        let path = record_path();
        let result: Result<()> = async {
            if system.available().await.is_empty() {
                return Ok(());
            }
            let active = system
                .active()
                .await
                .context("Could not read the current power mode")?;
            if let (Some(previous), Some(applied)) = (record.previous(), record.applied())
                && active == applied
                && active != previous
            {
                system.set(previous).await?;
            }
            Ok(())
        }
        .await;
        match result {
            Ok(()) => {
                if let Err(e) = std::fs::remove_file(&path)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!("power mode record: {e:#}");
                }
            }
            Err(e) => {
                tracing::warn!("putting the power mode back: {e:#}");
                let mut kept = record.clone();
                kept.holds = 0;
                if let Err(e) = json_store::write(&path, &kept) {
                    tracing::warn!("power mode record: {e:#}");
                }
                self.bus.startup_notice(
                    Notice::new(NoticeLevel::Warning, "The power mode wasn’t put back")
                        .keys("shell.notice.power_mode_restore_failed", None, &[])
                        .message(format!("{e:#}")),
                );
            }
        }
    }
}
