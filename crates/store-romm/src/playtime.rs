//! The user's activity on ROMs, written to RomM with one extra scope.
//!
//! * Playtime: a session waits in `playtime.json` until RomM takes it, sent
//!   when the game exits, else on a later library refresh.
//! * Play status: written when the user sets it. RomM's status is never read
//!   back.

use std::sync::atomic::Ordering;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use irori_core::{Notice, NoticeLevel, PlayStatus, Runner};
use irori_romm_api::{ApiError, PlaySession, RomStatus, at_least};

use crate::RommStore;
use crate::records::{self, PendingPlay};
use crate::saves::{rfc3339, unix_now};

/// Sessions kept waiting; the oldest go first. RomM takes at most this many
/// in one call.
pub(crate) const MAX_PENDING: usize = 100;

impl RommStore {
    /// Send the playtime of `app`'s session that just ended.
    pub(crate) async fn record_playtime(&self, app: &str, seconds: u64) -> Result<()> {
        // A launch that was cancelled or refused played nothing.
        if seconds == 0 {
            return Ok(());
        }
        let (auth, version) = {
            let state = self.state.read();
            (state.auth.clone(), state.version.clone())
        };
        let Some(auth) = auth else {
            return Ok(());
        };
        // The session that asks for the permission waits for the answer.
        // RomM before 5.0 takes none, so nothing is asked there.
        if !auth.can_write_rom_user()
            && !(at_least(&version, (5, 0)) && self.ask_to_allow_writes().await?)
        {
            return Ok(());
        }
        let play = PendingPlay {
            rom_id: app
                .parse()
                .with_context(|| format!("{app} is not a RomM game"))?,
            server: auth.server,
            user_id: auth.user.id,
            ended: unix_now(),
            seconds,
        };
        {
            let _guard = self.playtime_lock.lock().await;
            let layout = self.layout.clone();
            Self::blocking(move || {
                let mut pending = records::load_playtime(&layout);
                pending.push(play);
                let surplus = pending.len().saturating_sub(MAX_PENDING);
                pending.drain(..surplus);
                records::save_playtime(&layout, &pending)
            })
            .await??;
        }
        self.flush_playtime().await
    }

    /// Send the signed-in account's waiting sessions, when the sign-in and
    /// the server's version allow it.
    pub(crate) async fn flush_playtime(&self) -> Result<()> {
        let _guard = self.playtime_lock.lock().await;
        let (auth, version) = {
            let state = self.state.read();
            (state.auth.clone(), state.version.clone())
        };
        // `POST /api/play-sessions` came with RomM 5.0.
        let Some(auth) = auth.filter(|a| a.can_write_rom_user() && at_least(&version, (5, 0)))
        else {
            return Ok(());
        };
        let layout = self.layout.clone();
        let pending = Self::blocking(move || records::load_playtime(&layout)).await?;
        let (mine, mut kept): (Vec<_>, Vec<_>) = pending
            .into_iter()
            .partition(|p| p.server == auth.server && p.user_id == auth.user.id);
        if mine.is_empty() {
            return Ok(());
        }
        let at = |secs| rfc3339(UNIX_EPOCH + Duration::from_secs(secs));
        let sessions: Vec<PlaySession> = mine
            .iter()
            .map(|p| PlaySession {
                rom_id: p.rom_id,
                start_time: at(p.ended.saturating_sub(p.seconds)),
                end_time: at(p.ended),
                duration_ms: p.seconds.saturating_mul(1000),
            })
            .collect();
        irori_core::net::ensure_online()?;
        let refused = match self
            .api()?
            .send_play_sessions(&auth.device_id, &sessions)
            .await
        {
            Ok(refused) => refused,
            Err(e) => {
                self.check_write_refused(&e);
                return Err(e.context("Could not send playtime to RomM"));
            }
        };
        // A refused session (one ending in the server's future) waits.
        kept.extend(
            mine.into_iter()
                .enumerate()
                .filter(|(i, _)| refused.contains(i))
                .map(|(_, p)| p),
        );
        kept.sort_by_key(|p| p.ended);
        let layout = self.layout.clone();
        Self::blocking(move || records::save_playtime(&layout, &kept)).await?
    }

    /// Write the status the user gave `app` to RomM.
    // shortcut: a write that fails (offline) is not retried; queue it as
    // playtime is if offline changes should reach RomM.
    pub(crate) async fn write_play_status(
        &self,
        app: &str,
        status: Option<PlayStatus>,
    ) -> Result<()> {
        let (auth, version) = {
            let state = self.state.read();
            (state.auth.clone(), state.version.clone())
        };
        let Some(auth) = auth else {
            return Ok(());
        };
        // `PUT /api/roms/{id}/props` is checked from RomM 5.0.
        if !at_least(&version, (5, 0)) {
            return Ok(());
        }
        if !auth.can_write_rom_user() {
            self.ask_to_allow_writes().await?;
            return Ok(());
        }
        let rom_id = app
            .parse()
            .with_context(|| format!("{app} is not a RomM game"))?;
        irori_core::net::ensure_online()?;
        self.api()?
            .set_rom_status(rom_id, &rom_status(status))
            .await
            .inspect_err(|e| self.check_write_refused(e))
            .context("Could not send the play status to RomM")
    }

    /// A 403 is not a lost sign-in: only this permission is missing.
    fn check_write_refused(&self, e: &anyhow::Error) {
        if e.downcast_ref::<ApiError>()
            .is_some_and(|a| a.status == 403)
            && !self.writes_refused_told.swap(true, Ordering::Relaxed)
        {
            self.tell_writes_denied();
        }
    }

    /// A sign-in older than these writes gets one notice, remembered across
    /// runs; after that, and when the user declined, only the log says so.
    /// Whether this call asked.
    async fn ask_to_allow_writes(&self) -> Result<bool> {
        let unasked = {
            let mut state = self.state.write();
            state
                .auth
                .as_mut()
                .filter(|a| !a.rom_user_write_asked)
                .map(|auth| {
                    auth.rom_user_write_asked = true;
                    auth.clone()
                })
        };
        let Some(auth) = unasked else {
            tracing::info!(
                "the RomM sign-in doesn't allow writing playtime or play status; not sent"
            );
            return Ok(false);
        };
        self.tell_writes_denied();
        let layout = self.layout.clone();
        Self::blocking(move || records::save_auth(&layout, &auth)).await??;
        Ok(true)
    }

    fn tell_writes_denied(&self) {
        self.bus.notice(
            Notice::new(
                NoticeLevel::Warning,
                "RomM didn’t let Irori send your playtime or play status. Sign in to RomM again to allow it.",
            )
            .keys("shell.notice.romm_playtime_denied", None, &[])
            .account(Runner::Romm),
        );
    }
}

/// RomM's nearest to Irori's status. RomM keeps backlog and now-playing
/// flags beside its status, and has nothing for not played yet.
fn rom_status(status: Option<PlayStatus>) -> RomStatus {
    RomStatus {
        backlogged: status == Some(PlayStatus::PlanToPlay),
        now_playing: status == Some(PlayStatus::Playing),
        status: match status {
            Some(PlayStatus::OnHold) => Some("incomplete"),
            Some(PlayStatus::Beaten) => Some("finished"),
            Some(PlayStatus::Abandoned) => Some("retired"),
            Some(PlayStatus::NotPlayed | PlayStatus::PlanToPlay | PlayStatus::Playing) | None => {
                None
            }
        },
    }
}
