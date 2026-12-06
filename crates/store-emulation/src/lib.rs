//! The ROM library ([`Runner::Emulation`]): console and retro games in the
//! folders the user chose (`iroriRomFolders`), played with emulators from
//! `irori-engines`.
//!
//! The store's optional account is a RetroAchievements one ([`retro`]),
//! which adds the games' achievements. Covers are LaunchBox's box of the
//! game's region where its games database has the game ([`launchbox`]),
//! else libretro's thumbnail. The library is `<store config>/library.json`;
//! [`Store::refresh`] rescans the folders (incrementally: unchanged files are
//! not looked at again) and a file watcher rescans after changes while Irori
//! runs. Removing a game from the library never deletes its files; it is
//! remembered so a rescan doesn't bring it back.
//!
//! Launching picks the game's emulator (its own choice, else the system's
//! default, else the first recommended one installed), installs a missing
//! RetroArch core on the way, checks the system's BIOS files and hands back
//! the emulator's command for the services layer to run like any game.

pub mod exo;
pub mod launchbox;
mod report;
pub mod retro;
mod scan;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Event, EventBus, ExtraInfo, GameInfo, HostPlatform, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, InstalledInfo, LaunchPlan, LaunchRequest, LoginFlow,
    OpContext, Outcome, Paths, RemoveArgs, Runner, SettingsFn, SourceState, Store, UpdateRequest,
    UserInfo, json_store,
};
use irori_engines::launch::GameFile;
use irori_engines::rom_names as names;
use irori_engines::{EngineKind, systems};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

pub use irori_engines::rom_names::{RomName, parse as parse_name};
pub use irori_engines::systems::dos_program;
pub use launchbox::LaunchBoxStatus;
pub use scan::RomEntry;

/// How long the watcher waits for a burst of changes to settle.
const SETTLE: Duration = Duration::from_secs(2);
/// Availability checks give up on hung network mounts after this.
const AVAILABILITY_TIMEOUT: Duration = Duration::from_secs(3);

/// LaunchBox games a search lists at most.
const LAUNCHBOX_RESULTS: usize = 30;

const NOT_INSTALLABLE: &str =
    "Games in your ROM folders are not installed by Irori; add the folder that holds them";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LibraryFile {
    entries: Vec<RomEntry>,
    /// Games added one by one (Add game, Lutris import), kept across scans.
    added: Vec<RomEntry>,
    /// Files and folders the user removed from the library.
    removed: BTreeSet<PathBuf>,
}

#[derive(Default)]
struct State {
    entries: Vec<RomEntry>,
    added: Vec<RomEntry>,
    removed: BTreeSet<PathBuf>,
    games: Vec<Arc<GameInfo>>,
}

/// The ROM library store.
pub struct EmulationStore {
    me: Weak<EmulationStore>,
    bus: EventBus,
    settings: SettingsFn,
    library_file: PathBuf,
    cache_file: PathBuf,
    playlists: PathBuf,
    exo_launch: PathBuf,
    state: RwLock<State>,
    /// One scan at a time.
    scan_lock: tokio::sync::Mutex<()>,
    scanning: AtomicBool,
    /// How the last scan read each ROM folder.
    folder_statuses: RwLock<BTreeMap<String, SourceState>>,
    watcher: Mutex<Option<(Vec<PathBuf>, notify::RecommendedWatcher)>>,
    runtime: Mutex<Option<tokio::runtime::Handle>>,
    retro: retro::Retro,
    launchbox: launchbox::Covers,
}

impl EmulationStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        Self::with_parts(
            bus,
            settings,
            paths.store_config_dir(Runner::Emulation),
            paths.store_cache_dir(Runner::Emulation),
            Some(irori_extras::launchbox::METADATA_URL.into()),
        )
    }

    /// A store keeping its files in the given folders (tests). It never
    /// downloads LaunchBox's database.
    pub fn with_dirs(
        bus: EventBus,
        settings: SettingsFn,
        config_dir: PathBuf,
        cache_dir: PathBuf,
    ) -> Arc<Self> {
        Self::with_parts(bus, settings, config_dir, cache_dir, None)
    }

    /// A store downloading LaunchBox's database from `launchbox_url`, when
    /// given (the app's store, or a test's own server).
    pub fn with_parts(
        bus: EventBus,
        settings: SettingsFn,
        config_dir: PathBuf,
        cache_dir: PathBuf,
        launchbox_url: Option<String>,
    ) -> Arc<Self> {
        let retro = retro::Retro::new(&config_dir, &cache_dir, Default::default());
        let launchbox = launchbox::Covers::new(cache_dir.join("launchbox"), launchbox_url);
        Arc::new_cyclic(|me| Self {
            retro,
            launchbox,
            me: me.clone(),
            bus,
            settings,
            library_file: config_dir.join("library.json"),
            cache_file: cache_dir.join("scan-cache.json"),
            playlists: cache_dir.join("playlists"),
            exo_launch: cache_dir.join("exo-launch"),
            state: RwLock::new(State::default()),
            scan_lock: tokio::sync::Mutex::new(()),
            scanning: AtomicBool::new(false),
            folder_statuses: Default::default(),
            watcher: Mutex::new(None),
            runtime: Mutex::new(None),
        })
    }

    /// Whether a scan is running.
    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::Relaxed)
    }

    /// The library entry of `app_name`.
    pub fn entry(&self, app_name: &str) -> Option<RomEntry> {
        let s = self.state.read();
        s.entries
            .iter()
            .chain(&s.added)
            .find(|e| e.app_name == app_name)
            .cloned()
    }

    /// Add one game outside the ROM folders: a ROM, disc image or program,
    /// or a DOS or ScummVM game folder. `system` is detected from the file
    /// when not given. Adding a game that is already there returns its id.
    pub async fn add_game(
        &self,
        path: &Path,
        system: Option<&str>,
        title: Option<String>,
    ) -> Result<irori_core::GameId> {
        let meta = tokio::fs::metadata(path)
            .await
            .with_context(|| format!("{} was not found", path.display()))?;
        let system = match system {
            Some(id) => {
                systems::get(id).with_context(|| format!("Irori does not know the system {id}"))?
            }
            None if meta.is_dir() => bail!("Choose the system of the game in {}", path.display()),
            None => {
                let p = path.to_path_buf();
                tokio::task::spawn_blocking(move || systems::detect(&p, None))
                    .await
                    .context("detecting the system stopped")?
                    .with_context(|| {
                        format!("Irori can’t tell which system {} is for", path.display())
                    })?
            }
        };
        let main = if meta.is_dir() && system.id == "dos" {
            let dir = path.to_path_buf();
            tokio::task::spawn_blocking(move || dos_program(&dir))
                .await
                .context("looking for the program stopped")?
                .with_context(|| format!("{} holds no DOS program", path.display()))?
        } else if meta.is_dir() && !system.folder_main.is_empty() {
            // The program engines open (`PS3_GAME/USRDIR/EBOOT.BIN`).
            system
                .folder_main
                .iter()
                .map(|rel| path.join(rel))
                .find(|p| p.is_file())
                .with_context(|| format!("{} holds no {} game", path.display(), system.name))?
        } else {
            path.to_path_buf()
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = names::parse(&stem);
        // The title the game gives itself, as the scanner reads it.
        let own_title = {
            let (p, is_dir) = (path.to_path_buf(), meta.is_dir());
            tokio::task::spawn_blocking(move || {
                if is_dir {
                    systems::folder_title(system, &p)
                } else if system.takes_disc_image(&p) {
                    systems::image_title(system, &p)
                } else {
                    None
                }
            })
            .await
            .ok()
            .flatten()
        };
        let entry = RomEntry {
            app_name: scan::app_name_of(&system.id, path),
            system: system.id.clone(),
            tags: name.lone_tags(),
            title: title
                .filter(|t| !t.trim().is_empty())
                .or(own_title)
                .unwrap_or(name.title),
            path: main,
            discs: Vec::new(),
            size: if meta.is_file() { meta.len() } else { 0 },
            stem,
            root: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            exo: None,
        };
        let id = irori_core::GameId::new(Runner::Emulation, entry.app_name.as_str());
        let (entries, mut added, mut removed) = {
            let s = self.state.read();
            (s.entries.clone(), s.added.clone(), s.removed.clone())
        };
        removed.remove(&entry.path);
        if !entries
            .iter()
            .chain(&added)
            .any(|e| e.app_name == entry.app_name)
        {
            added.push(entry);
        }
        self.publish(entries, added, removed);
        self.save().await?;
        self.update_covers().await;
        self.launchbox_when_due();
        Ok(id)
    }

    /// The ROM folders, as the settings name them and where they are.
    fn configured_folders(&self) -> Vec<(String, PathBuf)> {
        (self.settings)()
            .rom_folders
            .iter()
            .filter(|f| !f.trim().is_empty())
            .map(|f| (f.clone(), irori_core::paths::expand_home(f)))
            .collect()
    }

    fn folders(&self) -> Vec<PathBuf> {
        let folders = self.configured_folders();
        folders.into_iter().map(|(_, path)| path).collect()
    }

    fn publish(&self, entries: Vec<RomEntry>, added: Vec<RomEntry>, removed: BTreeSet<PathBuf>) {
        let mut seen = std::collections::HashSet::new();
        let games = entries
            .iter()
            .chain(&added)
            .filter(|e| !removed.contains(&e.path) && seen.insert(e.app_name.clone()))
            .map(|e| Arc::new(game_info(e, self.launchbox.cover(e))))
            .collect();
        *self.state.write() = State {
            entries,
            added,
            removed,
            games,
        };
        self.bus.emit(Event::LibraryChanged(Runner::Emulation));
    }

    async fn save(&self) -> Result<()> {
        let file = {
            let s = self.state.read();
            LibraryFile {
                entries: s.entries.clone(),
                added: s.added.clone(),
                removed: s.removed.clone(),
            }
        };
        let path = self.library_file.clone();
        tokio::task::spawn_blocking(move || json_store::write(&path, &file))
            .await
            .context("saving the library stopped")?
            .context("Could not save the ROM library")
    }

    /// Scan the ROM folders again and publish the result.
    async fn rescan(&self) -> Result<()> {
        let _one = self.scan_lock.lock().await;
        self.scanning.store(true, Ordering::Relaxed);
        let (names, folders): (Vec<_>, Vec<_>) = self.configured_folders().into_iter().unzip();
        let cache_file = self.cache_file.clone();
        let playlists = self.playlists.clone();
        let result = tokio::task::spawn_blocking(move || {
            let previous: scan::ScanCache = json_store::read_or_default(&cache_file);
            let scanned = scan::scan(&folders, &previous, &playlists, &|_| {});
            if let Err(e) = json_store::write(&cache_file, &scanned.cache) {
                tracing::warn!("saving the ROM scan cache: {e:#}");
            }
            let home = irori_core::host::is_flatpak()
                .then(dirs::home_dir)
                .flatten();
            let statuses: BTreeMap<String, SourceState> = names
                .into_iter()
                .zip(folders.iter().zip(&scanned.reports))
                .map(|(name, (path, report))| (name, report.state(path, home.as_deref())))
                .collect();
            (scanned, statuses)
        })
        .await;
        self.scanning.store(false, Ordering::Relaxed);
        let (scanned, statuses) = result.context("scanning stopped")?;
        *self.folder_statuses.write() = statuses;
        tracing::info!(
            "ROM library: {} games, {} files not recognised",
            scanned.entries.len(),
            scanned.unrecognized
        );
        let (added, removed) = {
            let s = self.state.read();
            (s.added.clone(), s.removed.clone())
        };
        self.publish(scanned.entries, added, removed);
        self.save().await?;
        self.watch();
        self.update_covers().await;
        self.launchbox_when_due();
        Ok(())
    }

    /// The entries the library shows.
    fn shown_entries(&self) -> Vec<RomEntry> {
        let s = self.state.read();
        s.entries
            .iter()
            .chain(&s.added)
            .filter(|e| !s.removed.contains(&e.path))
            .cloned()
            .collect()
    }

    /// Look the games up in LaunchBox's index (only those not looked up
    /// yet) and publish the covers that changed.
    async fn update_covers(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let entries = self.shown_entries();
        let changed = tokio::task::spawn_blocking(move || me.launchbox.match_entries(&entries))
            .await
            .unwrap_or(false);
        if changed {
            let (entries, added, removed) = {
                let s = self.state.read();
                (s.entries.clone(), s.added.clone(), s.removed.clone())
            };
            self.publish(entries, added, removed);
        }
    }

    /// Download LaunchBox's database in the background when the user turned
    /// it on (`iroriLaunchBox`), the library has games and the index is due
    /// (weekly); never otherwise.
    fn launchbox_when_due(&self) {
        if !(self.settings)().launchbox || self.state.read().games.is_empty() {
            return;
        }
        let Some(runtime) = self.runtime.lock().clone() else {
            return;
        };
        let me = self.me.clone();
        runtime.spawn(async move {
            let Some(store) = me.upgrade() else { return };
            let due = {
                let store = store.clone();
                tokio::task::spawn_blocking(move || store.launchbox.is_due())
                    .await
                    .unwrap_or(false)
            };
            if !due {
                return;
            }
            match store.launchbox.refresh(false).await {
                Ok(launchbox::Refreshed::Updated { games }) => {
                    tracing::info!("LaunchBox's games database: {games} games with box art");
                    store.update_covers().await;
                }
                Ok(_) => store.update_covers().await,
                Err(e) => tracing::warn!("downloading LaunchBox's games database: {e:#}"),
            }
        });
    }

    /// Whether LaunchBox's box art can be looked up.
    pub fn launchbox_status(&self) -> LaunchBoxStatus {
        self.launchbox.status()
    }

    /// Download LaunchBox's games database now (the user asked), then look
    /// the library's games up in it.
    pub async fn download_launchbox(&self) -> Result<()> {
        self.launchbox.refresh(true).await?;
        self.update_covers().await;
        Ok(())
    }

    /// The bytes LaunchBox's stored game list takes, if there is one.
    pub async fn launchbox_stored(&self) -> Option<u64> {
        let me = self.me.upgrade()?;
        tokio::task::spawn_blocking(move || me.launchbox.stored())
            .await
            .ok()
            .flatten()
    }

    /// Delete LaunchBox's stored game list; covers go back to libretro's
    /// thumbnails.
    pub async fn remove_launchbox(&self) -> Result<()> {
        let app = (self.settings)();
        self.launchbox.remove(&app).await?;
        self.update_covers().await;
        Ok(())
    }

    /// The LaunchBox game `app_name` was matched to, its boxes in the order
    /// the game's region wants them.
    pub fn launchbox_game(&self, app_name: &str) -> Option<launchbox::LaunchBoxGame> {
        let entry = self.entry(app_name)?;
        let game = self.launchbox.game(&entry)?;
        Some(ranked(&game, &entry.tags))
    }

    /// LaunchBox's games of `app_name`'s system whose names hold `query`,
    /// each with its boxes in the order the game's region wants them.
    pub async fn search_launchbox(
        &self,
        app_name: &str,
        query: &str,
    ) -> Result<Vec<launchbox::LaunchBoxGame>> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        let me = self.me.upgrade().context("the store is shutting down")?;
        let query = query.to_string();
        let system = entry.system.clone();
        let found = tokio::task::spawn_blocking(move || {
            me.launchbox.search(&system, &query, LAUNCHBOX_RESULTS)
        })
        .await
        .context("searching LaunchBox's games stopped")?;
        Ok(found.iter().map(|g| ranked(g, &entry.tags)).collect())
    }

    /// Watch the ROM folders and rescan after changes settle. Re-armed when
    /// the folders change.
    fn watch(&self) {
        use notify::{RecursiveMode, Watcher as _};
        let folders = self.folders();
        let mut slot = self.watcher.lock();
        if slot.as_ref().is_some_and(|(f, _)| *f == folders) {
            return;
        }
        *slot = None;
        if folders.is_empty() {
            return;
        }
        let Some(runtime) = self.runtime.lock().clone() else {
            return;
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let mut watcher =
            match notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if event.is_ok_and(|e| !e.kind.is_access()) {
                    let _ = tx.send(());
                }
            }) {
                Ok(w) => w,
                Err(e) => {
                    tracing::warn!("watching ROM folders: {e}");
                    return;
                }
            };
        for folder in &folders {
            if exo::is_exo_root(folder) {
                for dir in exo::watch_dirs(folder) {
                    if let Err(e) = watcher.watch(&dir, RecursiveMode::NonRecursive) {
                        tracing::warn!("watching {}: {e}", dir.display());
                    }
                }
            } else if let Err(e) = watcher.watch(folder, RecursiveMode::Recursive) {
                tracing::warn!("watching {}: {e}", folder.display());
            }
        }
        let me = self.me.clone();
        runtime.spawn(async move {
            while rx.recv().await.is_some() {
                // Let a copy of a whole folder finish before rescanning.
                loop {
                    match tokio::time::timeout(SETTLE, rx.recv()).await {
                        Ok(Some(())) => continue,
                        Ok(None) => return,
                        Err(_) => break,
                    }
                }
                let Some(store) = me.upgrade() else { return };
                match store.rescan().await {
                    Ok(()) => store.bus.emit(Event::SourcesScanned(Runner::Emulation)),
                    Err(e) => tracing::warn!("rescanning ROM folders: {e:#}"),
                }
            }
        });
        *slot = Some((folders, watcher));
    }
}

/// `game` with its boxes in the order a ROM with `tags` wants them.
fn ranked(game: &launchbox::LaunchBoxGame, tags: &[String]) -> launchbox::LaunchBoxGame {
    launchbox::LaunchBoxGame {
        boxes: irori_extras::launchbox::rank(&game.boxes, tags)
            .into_iter()
            .cloned()
            .collect(),
        ..game.clone()
    }
}

/// Which art slot fits a ROM box's aspect ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverSlot {
    /// Tall portrait cover (`width / height < 0.85`).
    Cover,
    /// Square or near-square case (`0.85 <= width / height < 1.33`).
    Square,
    /// Landscape horizontal box (`width / height >= 1.33`, such as US SNES/N64).
    Wide,
}

/// Classify a box image's dimensions into a library art slot.
pub fn cover_slot_for_dimensions(width: u32, height: u32) -> CoverSlot {
    if height == 0 {
        return CoverSlot::Cover;
    }
    let ratio = width as f32 / height as f32;
    if ratio < 0.85 {
        CoverSlot::Cover
    } else if ratio < 1.33 {
        CoverSlot::Square
    } else {
        CoverSlot::Wide
    }
}

/// Read the cached original file's header (without network traffic) to
/// classify a ROM cover by its real dimensions.
fn cached_cover_slot(url: &str) -> Option<CoverSlot> {
    use std::io::Read as _;
    let path = Paths::get().art_original(url);
    let file = std::fs::File::open(path).ok()?;
    let mut head = Vec::new();
    file.take(irori_extras::image_size::HEADER_BYTES as u64)
        .read_to_end(&mut head)
        .ok()?;
    let (w, h) = irori_extras::image_size::from_header(&head)?;
    Some(cover_slot_for_dimensions(w, h))
}

/// What the library shows for an entry; `cover` is LaunchBox's box, when
/// its database has the game.
fn game_info(e: &RomEntry, cover: Option<String>) -> GameInfo {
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
    let box_art = local_cover.or(cover).or_else(|| {
        system
            .filter(|s| !s.libretro.is_empty())
            .and_then(|s| thumbnail_url(&s.libretro, &e.stem))
    });
    let slot = box_art
        .as_deref()
        .and_then(cached_cover_slot)
        .unwrap_or(CoverSlot::Cover);
    let (art_cover, art_square, art_wide) = match slot {
        CoverSlot::Cover => (box_art, None, None),
        CoverSlot::Square => (None, box_art, None),
        CoverSlot::Wide => (None, None, box_art),
    };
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
        art_logo: exo
            .and_then(|x| x.local_logo.as_deref())
            .map(exo::media::path_to_file_url),
        art_background: exo
            .and_then(|x| x.local_background.as_deref())
            .map(exo::media::path_to_file_url),
        is_installed,
        install: is_installed.then(|| InstalledInfo {
            install_path: install_dir.display().to_string(),
            executable: e.path.display().to_string(),
            install_size: String::new(),
            install_size_bytes: e.size,
            platform: native,
            ..Default::default()
        }),
        installable,
        can_run_offline: true,
        is_linux_native: native == InstallPlatform::Linux,
        is_mac_native: native == InstallPlatform::Mac,
        platforms: vec![native],
        system: Some(e.system.clone()),
        tags: e.tags.clone(),
        ..Default::default()
    }
    .finalize()
}

/// The libretro-thumbnails box art of a No-Intro/Redump named file. Fetched
/// on demand by the art pipeline, like any cover; a miss shows the
/// generated cover.
fn thumbnail_url(system: &str, stem: &str) -> Option<String> {
    let mut url = url::Url::parse("https://thumbnails.libretro.com/").ok()?;
    url.path_segments_mut()
        .ok()?
        .push(system)
        .push("Named_Boxarts")
        .push(&format!("{}.png", names::thumbnail_name(stem)));
    Some(url.to_string())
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
            tokio::task::spawn_blocking(move || json_store::read_or_default(&path))
                .await
                .context("loading the ROM library stopped")?;
        self.publish(file.entries, file.added, file.removed);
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
        let Some(entry) = self.entry(app_name) else {
            return Ok(Vec::new());
        };
        // Multi-disc games are known by their first disc.
        let file = entry.discs.first().unwrap_or(&entry.path);
        if file.is_dir() {
            return Ok(Vec::new());
        }
        self.retro.achievements(app_name, &entry.system, file).await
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
        Ok(ExtraInfo::default())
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
        let disk_size =
            tokio::task::spawn_blocking(move || exo::extract::archive_uncompressed_size(&zip_path))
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
        let outcome = tokio::task::spawn_blocking(move || {
            exo::extract::extract_local_archive(&exo_for_extract, &ctx)
        })
        .await
        .context("extracting eXo archive stopped")??;
        if outcome != Outcome::Done {
            return Ok(outcome);
        }
        let (mut entries, mut added, removed) = {
            let s = self.state.read();
            (s.entries.clone(), s.added.clone(), s.removed.clone())
        };
        for list in [&mut entries, &mut added] {
            for e in list.iter_mut().filter(|e| e.app_name == app_name) {
                if let Some(meta) = e.exo.as_mut() {
                    meta.installed = true;
                    if meta.collection == exo::ExoCollectionKind::ExoScummVm {
                        e.path = meta.game_dir.clone();
                    } else if let Some(conf) = &meta.conf_path {
                        e.path = conf.clone();
                    } else {
                        e.path = meta.game_dir.clone();
                    }
                }
            }
        }
        self.publish(entries, added, removed);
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
            tokio::task::spawn_blocking(move || {
                exo::extract::remove_extracted_game(&exo_clone, &app)
            })
            .await
            .context("removing extracted eXo game stopped")??;
            let (mut entries, mut added, removed) = {
                let s = self.state.read();
                (s.entries.clone(), s.added.clone(), s.removed.clone())
            };
            for list in [&mut entries, &mut added] {
                for e in list.iter_mut().filter(|e| e.app_name == app_name) {
                    if let Some(meta) = e.exo.as_mut() {
                        meta.installed = false;
                        if let Some(zip) = &meta.archive_path
                            && meta.collection == exo::ExoCollectionKind::ExoScummVm
                        {
                            e.path = zip.clone();
                        }
                    }
                }
            }
            self.publish(entries, added, removed);
            return self.save().await;
        }
        let (entries, mut added, mut removed) = {
            let s = self.state.read();
            (s.entries.clone(), s.added.clone(), s.removed.clone())
        };
        // A game added by hand is simply forgotten; a scanned one is
        // remembered as removed so the next scan doesn't bring it back.
        if added.iter().any(|e| e.app_name == app_name) {
            added.retain(|e| e.app_name != app_name);
        } else {
            removed.insert(entry.path);
        }
        self.publish(entries, added, removed);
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
        let game = GameFile {
            path: entry.path,
            system: entry.system,
            title: entry.title,
            content_dir: None,
            saves_key: None,
        };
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
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        let prepare = match entry.exo {
            Some(exo) => {
                if !exo.installed {
                    bail!(
                        "This eXo game archive has not been extracted yet. Choose Install to unpack the local archive."
                    );
                }
                if request.settings.exo_use_native_script {
                    let command =
                        tokio::task::spawn_blocking(move || exo::conf::native_script_command(&exo))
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
        };
        irori_engines::play::launch_plan(&self.bus, (self.settings)(), game, request, &ctx, prepare)
            .await
    }
}

/// Points the emulator at an eXo game's translated DOSBox configuration or
/// ScummVM folder, in the folder and Flatpak sandbox the collection needs.
fn exo_prepare(
    exo: exo::ExoEntryMeta,
    launch_dir: PathBuf,
    app_name: String,
) -> irori_engines::play::Prepare {
    Box::new(move |manifest, values, mut game, build| {
        let mut cwd = None;
        let mut scummvm_platform = None;
        match manifest.kind {
            EngineKind::Dosbox => {
                game.path = exo::conf::prepare_dosbox_conf(&exo, &launch_dir, &app_name, values)?;
                cwd = Some(exo::conf::exo_host_base(&exo));
            }
            EngineKind::Scummvm => {
                game.path = exo.game_dir.clone();
                scummvm_platform = exo::scummvm::detect_platform_code(&exo.config_dir);
            }
            _ => {}
        }
        let mut command = build(&game)?;
        if let Some(platform) = scummvm_platform {
            exo::scummvm::inject_platform_arg(&mut command, platform);
        }
        if cwd.is_some() {
            command.cwd = cwd;
        }
        inject_flatpak_filesystem(&mut command, &exo.exo_root);
        Ok(command)
    })
}

/// Grant a Flatpak emulator access to an extra host directory (such as an eXo
/// collection root referenced by a generated launch `.conf` under cache).
fn inject_flatpak_filesystem(command: &mut irori_core::process::CommandSpec, dir: &Path) {
    let is_flatpak = command
        .program
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "flatpak");
    let is_run = command
        .args
        .first()
        .and_then(|a| a.to_str())
        .is_some_and(|a| a == "run");
    if !is_flatpak || !is_run || dir.as_os_str().is_empty() {
        return;
    }
    let flag = std::ffi::OsString::from(format!("--filesystem={}", dir.display()));
    if !command.args.contains(&flag) {
        command.args.insert(1, flag);
    }
}

#[cfg(test)]
mod tests;
