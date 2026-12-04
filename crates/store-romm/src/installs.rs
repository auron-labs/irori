//! Installs the user queued for this device in RomM ("Install on device",
//! RomM 5.4+). A library refresh takes them for services to queue; each
//! stays in `installs.json` until RomM has its outcome, so an outcome sent
//! offline goes later and the game is not downloaded again.

use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result};
use irori_romm_api::installs::PushedEnd;
use irori_romm_api::{ApiError, Client, at_least};

use crate::RommStore;
use crate::records::{self, Auth, Pushed};

impl RommStore {
    /// The sign-in, when it and the server's version allow pushed installs.
    fn installs_account(&self) -> Option<Auth> {
        let state = self.state.read();
        let auth = state.auth.as_ref()?;
        let allowed = |scope: &str| auth.scopes.iter().any(|s| s == scope);
        (!auth.device_id.is_empty()
            && allowed("devices.write")
            && allowed("roms.read")
            && at_least(&state.version, (5, 4)))
        .then(|| auth.clone())
    }

    /// RomM offers "Install on device" only for devices that declared it.
    pub(crate) async fn accept_installs(&self) -> Result<()> {
        let Some(auth) = self.installs_account() else {
            return Ok(());
        };
        if self.installs_accepted.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.api()?.accept_installs(&auth.device_id).await?;
        self.installs_accepted.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Take what RomM queued: the apps still to install. Ones installed
    /// already, or that Irori can't play, are answered here.
    pub(crate) async fn claim_pushed_installs(&self) -> Result<Vec<String>> {
        let _guard = self.installs_lock.lock().await;
        let Some(auth) = self.installs_account() else {
            return Ok(Vec::new());
        };
        let api = self.api()?;
        let claimed = match api.claim_installs(&auth.device_id).await {
            Ok(claimed) => claimed,
            // The server's admin turned installing on devices off.
            Err(e) if status_of(&e) == Some(404) => return Ok(Vec::new()),
            Err(e) => return Err(e.context("Could not ask RomM for games to install")),
        };
        let (mine, mut installs) = self.load_installs(&auth).await?;
        // What RomM no longer lists was canceled there or expired.
        let mut to_install = Vec::new();
        for request in claimed {
            let app = request.rom_id.to_string();
            let mut end = mine
                .iter()
                .find(|p| p.request_id == request.id)
                .and_then(|p| p.end);
            if end.is_none() {
                if self.record(&app).is_some() {
                    end = Some(PushedEnd::AlreadyInstalled);
                } else if let Err(e) = self.download_of(&app) {
                    tracing::warn!("RomM queued a game Irori can't install: {e:#}");
                    end = Some(PushedEnd::Failed);
                } else {
                    to_install.push(app);
                }
            }
            installs.push(Pushed {
                server: auth.server.clone(),
                user_id: auth.user.id,
                request_id: request.id,
                rom_id: request.rom_id,
                end,
            });
        }
        self.save_installs(installs.clone()).await?;
        // Unsent outcomes wait for the next time; the rest still installs.
        if let Err(e) = self.report_installs(&api, &auth, installs).await {
            tracing::warn!("{e:#}");
        }
        Ok(to_install)
    }

    /// Tell RomM how the install of `app` ended, when RomM asked for it.
    pub(crate) async fn end_pushed_install(&self, app: &str, installed: bool) -> Result<()> {
        let _guard = self.installs_lock.lock().await;
        let Some(auth) = self.installs_account() else {
            return Ok(());
        };
        let (mine, mut installs) = self.load_installs(&auth).await?;
        let end = if installed {
            PushedEnd::Done
        } else {
            PushedEnd::Failed
        };
        let mut asked = false;
        installs.extend(mine.into_iter().map(|mut p| {
            if p.end.is_none() && p.rom_id.to_string() == app {
                p.end = Some(end);
                asked = true;
            }
            p
        }));
        if !asked {
            return Ok(());
        }
        self.save_installs(installs.clone()).await?;
        self.report_installs(&self.api()?, &auth, installs).await
    }

    /// The kept installs: `auth`'s, and other accounts'.
    async fn load_installs(&self, auth: &Auth) -> Result<(Vec<Pushed>, Vec<Pushed>)> {
        let layout = self.layout.clone();
        let all = Self::blocking(move || records::load_installs(&layout)).await?;
        Ok(all
            .into_iter()
            .partition(|p| p.server == auth.server && p.user_id == auth.user.id))
    }

    async fn save_installs(&self, installs: Vec<Pushed>) -> Result<()> {
        let layout = self.layout.clone();
        Self::blocking(move || records::save_installs(&layout, &installs)).await?
    }

    /// Send `auth`'s outcomes in `installs` and forget what RomM took, or no
    /// longer has (404, 409).
    async fn report_installs(
        &self,
        api: &Client,
        auth: &Auth,
        mut installs: Vec<Pushed>,
    ) -> Result<()> {
        let ended: Vec<_> = installs
            .iter()
            .filter(|p| p.server == auth.server && p.user_id == auth.user.id)
            .filter_map(|p| Some((p.request_id.clone(), p.end?)))
            .collect();
        if !ended.is_empty() {
            irori_core::net::ensure_online()?;
        }
        let mut failed = Ok(());
        for (request_id, end) in ended {
            match api.report_install(&auth.device_id, &request_id, end).await {
                Err(e) if !matches!(status_of(&e), Some(404 | 409)) => {
                    failed = Err(e).context("Could not tell RomM how an install ended");
                }
                _ => installs.retain(|p| p.request_id != request_id),
            }
        }
        self.save_installs(installs).await?;
        failed
    }
}

fn status_of(e: &anyhow::Error) -> Option<u16> {
    e.downcast_ref::<ApiError>().map(|a| a.status)
}
