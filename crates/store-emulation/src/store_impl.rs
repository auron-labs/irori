//! [`Store`] trait implementation and [`GameInfo`] projection for
//! [`EmulationStore`].

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Event, ExtraInfo, GameInfo, HostPlatform, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, InstalledInfo, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome,
    RemoveArgs, Runner, SourceState, Store, UpdateRequest, UserInfo, json_store,
};
use irori_engines::launch::GameFile;
use irori_engines::systems;

use crate::cover::{CoverSlot, cached_cover_slot, thumbnail_url};
use crate::{EmulationStore, LibraryFile, RomEntry, exo, retro};

/// Availability checks give up on hung network mounts after this.
const AVAILABILITY_TIMEOUT: Duration = Duration::from_secs(3);

const NOT_INSTALLABLE: &str =
    "Games in your ROM folders are not installed by Irori; add the folder that holds them";

/// What the library shows for an entry; `lb` is LaunchBox's matched Layer 1
/// art, and `probed` is disk-cached Libretro media (when previously probed).
pub(crate) fn game_info(
    e: &RomEntry,
    lb: crate::launchbox::LaunchBoxArt,
    probed: Option<&irori_extras::libretro_thumbs::probe::ProbedMedia>,
) -> GameInfo {
    let native = HostPlatform::current().native();
    let exo = e.exo.as_ref();
    // ScummVM games are their folder; eXo games live in `exo.game_dir`;
    // everything else is a file in one.
    let install_dir = if let Some(exo) = exo {
        exo.game_dir.clone()
    } else if e.system == "scummvm" {
        e.path.clone()
    } else {
        e.discs
            .first()
            .unwrap_or(&e.path)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    };
    let system = systems::get(&e.system);
    let local_cover = exo
        .and_then(|x| x.local_cover.as_deref())
        .map(exo::media::path_to_file_url);
    let is_installed = exo.is_none_or(|x| x.installed);
    let installable = exo.is_some_and(|x| x.archive_path.is_some());
    let probed_box = probed.and_then(|p| p.boxart_url.clone());
    let from_probed = local_cover.is_none() && lb.cover.is_none() && probed_box.is_some();
    let box_art = local_cover.or(lb.cover).or(probed_box).or_else(|| {
        system
            .filter(|s| !s.libretro.is_empty())
            .and_then(|s| thumbnail_url(&s.libretro, e.stem.trim()))
    });
    let probed_slot = from_probed
        .then(|| {
            probed
                .and_then(|p| p.boxart_size)
                .map(|(w, h)| crate::cover::cover_slot_for_dimensions(w, h))
        })
        .flatten();
    let slot = box_art
        .as_deref()
        .and_then(cached_cover_slot)
        .or(probed_slot)
        .unwrap_or(CoverSlot::Cover);
    let (art_cover, art_square, art_wide) = match slot {
        CoverSlot::Cover => (box_art, None, None),
        CoverSlot::Square => (None, box_art, None),
        CoverSlot::Wide => (None, None, box_art),
    };
    let art_logo = exo
        .and_then(|x| x.local_logo.as_deref())
        .map(exo::media::path_to_file_url)
        .or(lb.logo)
        .or_else(|| probed.and_then(|p| p.logo_url.clone()));
    let art_background = exo
        .and_then(|x| x.local_background.as_deref())
        .map(exo::media::path_to_file_url)
        .or(lb.fanart);
    GameInfo {
        runner: Some(Runner::Emulation),
        app_name: e.app_name.clone(),
        title: e.title.clone(),
        developer: exo.and_then(|x| x.developer.clone()),
        publisher: exo.and_then(|x| x.publisher.clone()),
        description: exo.and_then(|x| x.notes.clone()),
        genres: exo.map(|x| x.genres.clone()).unwrap_or_default(),
        release_date: exo.and_then(|x| x.release_date.clone()),
        art_cover,
        art_square,
        art_wide,
        art_logo,
        art_media: lb.media,
        art_background,
        is_installed,
        install: is_installed.then(|| InstalledInfo {
            install_path: install_dir.display().to_string(),
            executable: e.path.display().to_string(),
            install_size: String::new(),
            install_size_bytes: e.size,
            platform: native,
            scummvm_target: e.scummvm.as_ref().map(|m| m.target.clone()),
            ..Default::default()
        }),
        installable,
        can_run_offline: true,
        is_linux_native: native == InstallPlatform::Linux,
        is_mac_native: native == InstallPlatform::Mac,
        platforms: vec![native],
        system: Some(e.system.clone()),
        exo_collection: exo.map(|x| x.collection.id().to_string()),
        tags: e.tags.clone(),
        ..Default::default()
    }
    .finalize()
}

#[async_trait]
impl Store for EmulationStore {
    fn runner(&self) -> Runner {
        Runner::Emulation
    }

    async fn init(&self) -> Result<()> {
        *self.runtime.lock() = tokio::runtime::Handle::try_current().ok();
        let path = self.library_file.clone();
        let file: LibraryFile =
            irori_core::task::spawn_blocking(move || json_store::read_or_default(&path))
                .await
                .context("loading the ROM library stopped")?;
        self.publish_file(file, true);
        self.retro.load().await;
        self.watch();
        // Reading LaunchBox's index is disk only, but needn't hold up the
        // first render: the covers follow when it is read.
        if let Some(runtime) = self.runtime.lock().clone() {
            let me = self.me.clone();
            runtime.spawn(async move {
                if let Some(store) = me.upgrade() {
                    store.update_covers().await;
                }
            });
        }
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo {
            account_id: "local".into(),
            display_name: "Local".into(),
        })
    }

    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }

    /// Sign in to RetroAchievements ([`retro::login_input`]).
    async fn login(&self, input: &str) -> Result<UserInfo> {
        let user = self.retro.login(input).await?;
        self.bus.emit(Event::AccountChanged(Runner::Emulation));
        Ok(user)
    }

    /// Sign out of RetroAchievements.
    async fn logout(&self) -> Result<()> {
        self.retro.logout().await?;
        self.bus.emit(Event::AccountChanged(Runner::Emulation));
        Ok(())
    }

    /// The RetroAchievements account, when signed in.
    fn accounts(&self) -> Vec<irori_core::StoreAccount> {
        self.retro
            .user()
            .map(|u| irori_core::StoreAccount {
                slot: retro::SLOT.into(),
                account_id: u.account_id,
                display_name: u.display_name,
                signed_in: true,
                ..Default::default()
            })
            .into_iter()
            .collect()
    }

    async fn achievements(
        &self,
        app_name: &str,
        _language: &str,
    ) -> Result<Vec<irori_core::Achievement>> {
        retro::batch::achievements_for_app(self, app_name).await
    }

    async fn achievement_summaries(
        &self,
        app_names: &[String],
    ) -> Result<HashMap<String, irori_core::AchievementSummary>> {
        retro::batch::summaries_for_apps(self, app_names).await
    }

    async fn search_achievement_games(
        &self,
        system: &str,
        query: &str,
    ) -> Vec<irori_core::AchievementGameCandidate> {
        self.retro.search_games(system, query).await
    }

    async fn achievement_signal(&self, app_name: &str) -> irori_core::AchievementSignal {
        match self.entry(app_name) {
            Some(entry) => retro::achievement_signal_for(&entry).await,
            None => irori_core::AchievementSignal::None,
        }
    }

    async fn forget_achievements(&self, app_name: &str) {
        self.retro.forget(app_name).await
    }

    /// Rescan the ROM folders.
    async fn refresh(&self, _full: bool) -> Result<()> {
        self.rescan().await
    }

    fn folder_statuses(&self) -> BTreeMap<String, SourceState> {
        self.folder_statuses.read().clone()
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.state.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.state
            .read()
            .games
            .iter()
            .find(|g| g.app_name == app_name)
            .cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        if let Some(exo) = entry.exo {
            return Ok(ExtraInfo {
                description: exo.notes,
                release_date: exo.release_date,
                genres: exo.genres,
                developers: exo.developer.into_iter().collect(),
                screenshots: exo
                    .local_screenshots
                    .iter()
                    .map(|p| exo::media::path_to_file_url(p))
                    .collect(),
                details_from: Some(exo.collection.id().to_string()),
                ..Default::default()
            });
        }
        Ok(self.rom_extra_info(&entry).await)
    }

    async fn forget_extra_cache(&self, app_name: &str) {
        self.forget_rom_media(app_name).await;
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        let Some(exo) = entry.exo else {
            bail!(NOT_INSTALLABLE);
        };
        let Some(zip_path) = exo.archive_path else {
            bail!(NOT_INSTALLABLE);
        };
        let disk_size = irori_core::task::spawn_blocking(move || {
            exo::extract::archive_uncompressed_size(&zip_path)
        })
        .await
        .context("inspecting eXo archive stopped")??;
        Ok(InstallInfo {
            app_name: entry.app_name,
            title: entry.title,
            platform,
            download_size: 0,
            disk_size,
            is_native: true,
            ..Default::default()
        })
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn install(
        &self,
        app_name: &str,
        _request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let Some(entry) = self.entry(app_name) else {
            return Ok(Outcome::Error("This game is not in the library".into()));
        };
        let Some(exo) = entry.exo else {
            return Ok(Outcome::Error(NOT_INSTALLABLE.into()));
        };
        if exo.archive_path.is_none() {
            return Ok(Outcome::Error(NOT_INSTALLABLE.into()));
        }
        let exo_for_extract = exo.clone();
        let outcome = irori_core::task::spawn_blocking(move || {
            exo::extract::extract_local_archive(&exo_for_extract, &ctx)
        })
        .await
        .context("extracting eXo archive stopped")??;
        if outcome != Outcome::Done {
            return Ok(outcome);
        }
        self.mutate_state(|s| {
            for list in [&mut s.entries, &mut s.added] {
                for e in list.iter_mut().filter(|e| e.app_name == app_name) {
                    exo::launch::sync_installed_state(e, true);
                }
            }
        });
        self.save().await?;
        Ok(Outcome::Done)
    }

    async fn update(
        &self,
        _app_name: &str,
        _request: &UpdateRequest,
        _ctx: OpContext,
    ) -> Result<Outcome> {
        Ok(Outcome::Error(NOT_INSTALLABLE.into()))
    }

    async fn repair(&self, _app_name: &str, _ctx: OpContext) -> Result<Outcome> {
        Ok(Outcome::Error(NOT_INSTALLABLE.into()))
    }

    /// Remove a game from the library (without touching user ROM files), or for
    /// an extracted eXo game backed by a local `.zip` archive, remove only its
    /// extracted folder when `args.delete_files` is set while preserving the
    /// archive so it can be re-extracted later.
    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        if args.delete_files
            && let Some(exo) = entry.exo.as_ref()
            && exo.installed
            && exo.archive_path.is_some()
        {
            let exo_clone = exo.clone();
            let app = (self.settings)();
            irori_core::task::spawn_blocking(move || {
                exo::extract::remove_extracted_game(&exo_clone, &app)
            })
            .await
            .context("removing extracted eXo game stopped")??;
            self.mutate_state(|s| {
                for list in [&mut s.entries, &mut s.added] {
                    for e in list.iter_mut().filter(|e| e.app_name == app_name) {
                        exo::launch::sync_installed_state(e, false);
                    }
                }
            });
            return self.save().await;
        }
        self.mutate_state(|s| {
            // A game added by hand is simply forgotten; a scanned one is
            // remembered as removed so the next scan doesn't bring it back.
            if s.added.iter().any(|e| e.app_name == app_name) {
                s.added.retain(|e| e.app_name != app_name);
            } else {
                s.removed.insert(entry.path);
            }
        });
        self.save().await
    }

    async fn import(
        &self,
        _app_name: &str,
        _path: &Path,
        _platform: InstallPlatform,
    ) -> Result<()> {
        bail!(NOT_INSTALLABLE)
    }

    async fn set_install_path(&self, _app_name: &str, _path: &Path) -> Result<()> {
        bail!(NOT_INSTALLABLE)
    }

    async fn is_available(&self, app_name: &str) -> bool {
        let Some(entry) = self.entry(app_name) else {
            return false;
        };
        let target = match &entry.exo {
            Some(exo) if !exo.installed => return false,
            Some(exo) if exo.collection == exo::ExoCollectionKind::ExoIf => &entry.path,
            Some(exo) => &exo.game_dir,
            None => &entry.path,
        };
        matches!(
            tokio::time::timeout(AVAILABILITY_TIMEOUT, tokio::fs::try_exists(target)).await,
            Ok(Ok(true))
        )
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
        let Some(entry) = self.entry(app_name).filter(|e| e.exo.is_none()) else {
            return Ok(Vec::new());
        };
        let scummvm = crate::scummvm::launch_meta(&entry);
        let game = GameFile {
            path: entry.path,
            system: entry.system,
            title: entry.title,
            content_dir: None,
            saves_key: None,
            scummvm,
        };
        let (app, settings) = ((self.settings)(), settings.clone());
        irori_core::task::spawn_blocking(move || {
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
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        // An eXo title names the emulator its collection was built for; the
        // game's own choice still wins.
        let preferred_engine = entry
            .exo
            .as_ref()
            .and_then(|x| x.preferred_engine.clone())
            .filter(|_| request.settings.engine.trim().is_empty());
        let scummvm = crate::scummvm::launch_meta(&entry);
        let prepare = match entry.exo {
            Some(exo) => {
                if !exo.installed {
                    bail!(
                        "This eXo game archive has not been extracted yet. Choose Install to unpack the local archive."
                    );
                }
                if request.settings.exo_use_native_script {
                    let command = irori_core::task::spawn_blocking(move || {
                        exo::conf::native_script_command(&exo)
                    })
                    .await
                    .context("preparing eXo launch script stopped")??;
                    let env = &request.environment;
                    let command = command
                        .envs(env.env.clone())
                        .env_removes(env.env_remove.clone())
                        .args(request.extra_args.clone());
                    return Ok(LaunchPlan {
                        command: command.wrapped(&env.wrappers),
                        track_wineserver: false,
                        watch: None,
                    });
                }
                Some(exo_prepare(
                    exo,
                    self.exo_launch.clone(),
                    entry.app_name.clone(),
                ))
            }
            None => None,
        };
        let game = GameFile {
            path: entry.path,
            system: entry.system,
            title: entry.title,
            content_dir: None,
            saves_key: None,
            scummvm,
        };
        let mut request = request.clone();
        if let Some(engine) = preferred_engine {
            request.settings.engine = engine;
        }
        irori_engines::play::launch_plan(
            &self.bus,
            (self.settings)(),
            game,
            &request,
            &ctx,
            prepare,
        )
        .await
    }
}

/// Points the emulator at an eXo game's translated configuration or folder,
/// in the working directory and Flatpak sandbox the collection needs.
fn exo_prepare(
    exo: exo::ExoEntryMeta,
    launch_dir: PathBuf,
    app_name: String,
) -> irori_engines::play::Prepare {
    Box::new(move |manifest, values, mut game, build| {
        let prepared =
            exo::launch::prepare(&exo, manifest, &launch_dir, &app_name, values, &mut game)?;
        let mut command = build(&game)?;
        prepared.apply(&mut command);
        Ok(command)
    })
}
