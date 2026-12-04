//! [`RommStore`] as services see it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Event, ExtraInfo, GameInfo, HostPlatform, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, PlayStatus,
    RemoveArgs, Runner, SourceReason, SourceState, Store, UpdateRequest, UserInfo,
};
use irori_engines::systems;
use irori_romm_api::{ApiError, Client};
use url::Url;

use crate::records::{self, Auth, InstalledRecord, LibraryCache};
use crate::{
    RommStore, by_app, download_plan, ensure_writable, game_file, install, library, main_on_disk,
    nonempty, read_version, session_error, signin,
};

impl Drop for RommStore {
    /// A hash running for the library folder stops.
    fn drop(&mut self) {
        self.stop_library_check();
    }
}

#[async_trait]
impl Store for RommStore {
    fn runner(&self) -> Runner {
        Runner::Romm
    }

    async fn init(&self) -> Result<()> {
        let layout = self.layout.clone();
        let (auth, library, installed, folder) = Self::blocking(move || {
            (
                records::load_auth(&layout),
                records::load_library(&layout),
                records::load_installed(&layout),
                records::load_library_folder(&layout),
            )
        })
        .await?;
        let mut state = self.state.write();
        // A library cached from another server isn't this account's.
        if auth.as_ref().is_some_and(|a| a.server == library.server) {
            state.roms = by_app(library.roms);
            state.version = library.version;
        }
        state.auth = auth;
        state.installed = installed;
        state.folder = folder;
        state.recompose();
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        let state = self.state.read();
        let auth = state.auth.as_ref()?;
        let host = Url::parse(&auth.server)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default();
        Some(UserInfo {
            account_id: auth.user.id.to_string(),
            display_name: format!("{} ({host})", auth.user.username),
        })
    }

    /// Irori draws the sign-in: the server's address, then RomM's own
    /// approval page in the browser ([`signin`]).
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::InApp
    }

    /// `input` is [`signin::SignIn::login_input`]'s JSON.
    async fn login(&self, input: &str) -> Result<UserInfo> {
        let signed_in: signin::SignedIn =
            serde_json::from_str(input).context("The RomM sign-in did not finish")?;
        let server = irori_romm_api::server_url(&signed_in.server)?;
        let api = Client::new(server.clone(), &signed_in.token)?;
        let user = match api.me().await {
            Ok(u) => u,
            Err(e) if e.downcast_ref::<ApiError>().is_some_and(|a| a.unauthorized) => {
                bail!("RomM did not accept the sign-in. Try again.")
            }
            Err(e) => return Err(e.context("Could not sign in to RomM")),
        };
        let auth = Auth {
            server: server.to_string(),
            token: signed_in.token,
            user,
            device_id: signed_in.device_id,
            scopes: signed_in.scopes,
            // The sign-in asked for every scope of this version.
            rom_user_write_asked: true,
        };
        let version = read_version(&api).await;
        let layout = self.layout.clone();
        let saved = auth.clone();
        Self::blocking(move || records::save_auth(&layout, &saved)).await??;
        {
            let mut state = self.state.write();
            if state.auth.as_ref().is_some_and(|a| a.server != auth.server) {
                state.roms.clear();
                state.version.clear();
            }
            if let Some(version) = version {
                state.version = version;
            }
            state.auth = Some(auth);
            state.recompose();
        }
        self.installs_accepted.store(false, Ordering::Relaxed);
        self.stop_library_check();
        self.bus.emit(Event::AccountChanged(Runner::Romm));
        self.user().context("the sign-in was not kept")
    }

    /// Forgets the token and the library; downloaded ROMs stay.
    async fn logout(&self) -> Result<()> {
        let layout = self.layout.clone();
        Self::blocking(move || {
            for file in [layout.auth_file(), layout.library_file()] {
                match std::fs::remove_file(&file) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        return Err(e).with_context(|| format!("removing {}", file.display()));
                    }
                }
            }
            Ok(())
        })
        .await??;
        {
            let mut state = self.state.write();
            state.auth = None;
            state.version.clear();
            state.roms.clear();
            state.recompose();
        }
        self.stop_library_check();
        self.bus.emit(Event::AccountChanged(Runner::Romm));
        self.bus.emit(Event::LibraryChanged(Runner::Romm));
        Ok(())
    }

    /// A server answering with an error of its own couldn't be reached.
    fn refresh_status(&self, result: &Result<()>) -> SourceState {
        let server_error = result.as_ref().is_err_and(|e| {
            e.downcast_ref::<ApiError>()
                .is_some_and(|api| api.status >= 500)
        });
        if server_error {
            SourceState::Failed(SourceReason::Unreachable)
        } else {
            SourceState::of(result)
        }
    }

    async fn refresh(&self, _full: bool) -> Result<()> {
        if self.state.read().auth.is_none() {
            return Ok(());
        }
        let api = self.api()?;
        let roms = api
            .roms()
            .await
            .map_err(session_error)
            .context("Could not refresh the RomM library")?;
        let version = match read_version(&api).await {
            Some(version) => version,
            None => self.state.read().version.clone(),
        };
        let cache = LibraryCache {
            server: api.base().to_string(),
            version,
            roms,
        };
        let layout = self.layout.clone();
        let saved = cache.clone();
        Self::blocking(move || records::save_library(&layout, &saved)).await??;
        {
            let mut state = self.state.write();
            state.version = cache.version;
            state.roms = by_app(cache.roms);
            state.recompose();
        }
        self.bus.emit(Event::LibraryChanged(Runner::Romm));
        if let Err(e) = self.flush_playtime().await {
            tracing::warn!("sending playtime to RomM: {e:#}");
        }
        if let Err(e) = self.accept_installs().await {
            tracing::warn!("offering RomM installs to this device: {e:#}");
        }
        // Hashing a large library takes long: the refresh doesn't wait.
        let this = self.this.clone();
        tokio::spawn(async move {
            if let Err(e) = Self::check_folder(this).await {
                tracing::warn!("checking the RomM library folder: {e:#}");
            }
        });
        Ok(())
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.state.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.state.read().by_app.get(app_name).cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let game = self
            .game(app_name)
            .with_context(|| format!("{app_name} is not in your RomM library"))?;
        Ok(ExtraInfo {
            short_description: game.description.clone(),
            store_url: game.store_url.clone(),
            ..Default::default()
        })
    }

    async fn install_info(
        &self,
        app_name: &str,
        _platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let (rom, download) = self.download_of(app_name)?;
        let resumable = self.has_partial_download(app_name).await;
        Ok(InstallInfo {
            app_name: app_name.to_string(),
            title: rom.title().to_string(),
            // A ROM is the same file on every system.
            platform: HostPlatform::current().native(),
            download_size: download.size(),
            disk_size: download.size(),
            is_native: true,
            resumable,
            ..Default::default()
        })
    }

    /// Downloaded ROMs whose files changed on the server since, as the
    /// library last fetched shows it.
    async fn updatable_games(&self) -> Result<Vec<String>> {
        let state = self.state.read();
        Ok(state
            .installed
            .iter()
            // The library folder's files are RomM's to update.
            .filter(|(_, record)| !record.pinned_version && !record.library)
            .filter_map(|(app, record)| {
                let rom = state.roms.get(app)?;
                let download = download_plan(rom)?;
                (download.revision() != record.revision).then(|| app.clone())
            })
            .collect())
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let rom = self.rom(app_name)?;
        if self.install_from_library(app_name, &ctx).await? {
            return Ok(Outcome::Done);
        }
        // Canceled or paused while the folder's file was hashed.
        if ctx.cancel.is_cancelled() {
            return Ok(Outcome::Abort);
        }
        // RomM's file name keeps the region and revision, so two releases
        // of one title get folders of their own.
        let folder = nonempty(&rom.fs_name_no_ext).unwrap_or(rom.title());
        let dir = self
            .base_dir(request)
            .join(irori_core::paths::sanitize(folder));
        self.run_pipeline(app_name, dir, false, &ctx).await
    }

    async fn update(
        &self,
        app_name: &str,
        _request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let record = self.require_record(app_name)?;
        if record.library {
            return self.recheck_library_game(app_name, &ctx).await;
        }
        self.run_pipeline(app_name, PathBuf::from(&record.install_path), true, &ctx)
            .await
    }

    /// Downloads the ROM again, replacing files the game changed.
    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        let record = self.require_record(app_name)?;
        if record.library {
            return self.recheck_library_game(app_name, &ctx).await;
        }
        self.run_pipeline(app_name, PathBuf::from(&record.install_path), false, &ctx)
            .await
    }

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let record = self.require_record(app_name)?;
        self.forget_in_library(app_name).await?;
        // A library folder's files are only forgotten.
        if args.delete_files && !record.library {
            let dir = PathBuf::from(&record.install_path);
            let app = (self.settings)();
            Self::blocking(move || -> Result<()> {
                if !dir.exists() {
                    return Ok(());
                }
                irori_core::fs_guard::ensure_deletable(&dir, &app)?;
                std::fs::remove_dir_all(&dir)
                    .with_context(|| format!("Could not delete {}", dir.display()))
            })
            .await??;
        }
        self.update_installed(|m| {
            m.remove(app_name);
        })
        .await
    }

    fn keeps_files(&self, app_name: &str) -> bool {
        self.record(app_name).is_some_and(|r| r.library)
    }

    /// Registers a folder that already holds the ROM's files (by their
    /// place on the server). Updates are offered once RomM's files differ.
    async fn import(&self, app_name: &str, path: &Path, _platform: InstallPlatform) -> Result<()> {
        let (rom, download) = self.download_of(app_name)?;
        ensure_writable(vec![path.to_path_buf()]).await?;
        let mut size = 0;
        let mut places = Vec::new();
        for (place, file) in &download.files {
            let found = irori_depot::path::join(path, place);
            match tokio::fs::metadata(&found).await {
                Ok(meta) => {
                    size += meta.len();
                    places.push(place.clone());
                }
                // Updates and DLC are optional extras of a folder.
                Err(_) if !file.is_game() => {}
                Err(e) => {
                    return Err(e).with_context(|| format!("{place} is not in {}", path.display()));
                }
            }
        }
        let content = download
            .files
            .iter()
            .any(|(place, file)| !file.is_game() && places.contains(place));
        let main = main_on_disk(&download.main, path).await?;
        let served = {
            let (dir, places) = (path.to_path_buf(), places.clone());
            Self::blocking(move || install::served(&dir, &places, Default::default())).await?
        };
        let record = InstalledRecord {
            served,
            title: rom.title().to_string(),
            install_path: path.to_string_lossy().into_owned(),
            file: main,
            files: places,
            system: download.system.id.clone(),
            // Unknown until downloaded by Irori: the next check offers it.
            revision: String::new(),
            size,
            pinned_version: false,
            content,
            library: false,
        };
        self.update_installed(|m| {
            m.insert(app_name.to_string(), record);
        })
        .await
    }

    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()> {
        if self.require_record(app_name)?.library {
            bail!("This game plays from your RomM library folder, which Irori only reads");
        }
        ensure_writable(vec![path.to_path_buf()]).await?;
        let p = path.to_string_lossy().into_owned();
        self.update_installed(|m| {
            if let Some(r) = m.get_mut(app_name) {
                r.install_path = p;
            }
        })
        .await
    }

    async fn set_version_pinned(&self, app_name: &str, pinned: bool) -> Result<()> {
        self.require_record(app_name)?;
        self.update_installed(|m| {
            if let Some(r) = m.get_mut(app_name) {
                r.pinned_version = pinned;
            }
        })
        .await
    }

    async fn is_available(&self, app_name: &str) -> bool {
        let Some(record) = self.record(app_name) else {
            return false;
        };
        // The file may be on a share that stopped answering.
        tokio::time::timeout(
            library::ANSWER_TIMEOUT,
            tokio::fs::try_exists(record.path()),
        )
        .await
        .is_ok_and(|found| found.unwrap_or(false))
    }

    async fn requested_installs(&self) -> Result<Vec<String>> {
        self.claim_pushed_installs().await
    }

    async fn install_ended(&self, app_name: &str, installed: bool) -> Result<()> {
        self.end_pushed_install(app_name, installed).await
    }

    fn supports_cloud_saves(&self) -> bool {
        true
    }

    /// A ROM's saves are the emulator's, found by the store itself.
    async fn default_save_path(&self, _app_name: &str, _prefix: Option<&Path>) -> Result<String> {
        Ok(String::new())
    }

    async fn sync_saves(
        &self,
        app_name: &str,
        direction: irori_core::SyncDirection,
        _save_path: &str,
        ctx: OpContext,
    ) -> Result<String> {
        self.sync_rom_saves(app_name, direction, &ctx).await
    }

    async fn launch_options(
        &self,
        app_name: &str,
        settings: &irori_core::GameSettings,
    ) -> Result<Vec<irori_core::LaunchOption>> {
        let states = self.save_states(app_name, settings).await?;
        Ok(states
            .first()
            .map(irori_core::LaunchOption::continue_from)
            .into_iter()
            .collect())
    }

    async fn save_states(
        &self,
        app_name: &str,
        settings: &irori_core::GameSettings,
    ) -> Result<Vec<irori_core::SaveState>> {
        let Some(record) = self.record(app_name) else {
            return Ok(Vec::new());
        };
        let game = game_file(app_name, &record);
        let (app, settings) = ((self.settings)(), settings.clone());
        tokio::task::spawn_blocking(move || {
            irori_engines::play::save_states(&app, &game, &settings)
        })
        .await
        .context("listing save states stopped")
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let record = self.require_record(app_name)?;
        if record.library {
            self.check_before_launch(app_name, &record, &request.settings.engine)
                .await?;
        }
        let rom = self.state.read().roms.get(app_name).cloned();
        if let Some(system) = systems::get(&record.system)
            && let Some(rom) = rom
            && self.first_firmware_check(&record.system)
        {
            self.fetch_firmware(&rom, system, &ctx).await;
        }
        let game = game_file(app_name, &record);
        let mut plan = irori_engines::play::launch_plan(
            &self.bus,
            (self.settings)(),
            game,
            request,
            &ctx,
            None,
        )
        .await?;
        // Some emulators write their settings and save states where they
        // start, which for a library folder game must not be beside it.
        if record.library
            && let Some(cwd) = &mut plan.command.cwd
            && cwd.starts_with(&record.install_path)
        {
            let work = self.layout.config.join("work");
            tokio::fs::create_dir_all(&work)
                .await
                .with_context(|| format!("creating {}", work.display()))?;
            *cwd = work;
        }
        self.start_session(app_name, &request.settings).await;
        Ok(plan)
    }

    /// Learns which saves the session wrote, before services upload them,
    /// and sends the session's playtime.
    async fn after_exit(&self, app_name: &str, played_secs: u64) -> Result<()> {
        let saves = self.end_session(app_name).await;
        let playtime = self.record_playtime(app_name, played_secs).await;
        // Only one error can be returned.
        if let (Err(_), Err(e)) = (&saves, &playtime) {
            tracing::warn!("RomM playtime of {app_name}: {e:#}");
        }
        saves.and(playtime)
    }

    async fn set_play_status(&self, app_name: &str, status: Option<PlayStatus>) -> Result<()> {
        self.write_play_status(app_name, status).await
    }
}
