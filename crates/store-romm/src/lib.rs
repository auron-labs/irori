//! RomM store backend ([`Runner::Romm`]): the ROMs on the user's RomM
//! server.
//!
//! * Sign-in ([`signin`]): RomM's device flow. The user names the server,
//!   approves Irori on RomM's page in the browser, and the client API token
//!   RomM issues is kept with `irori_secrets` in `auth.json`.
//! * Library: every ROM the account sees, cached in `library.json` so the
//!   library shows offline. ROMs of platforms Irori doesn't play
//!   ([`system_of`]) aren't listed.
//! * Install, update and repair: the ROM's game files (not its manuals,
//!   patches or other extras) download through [`irori_depot`] (resumable,
//!   speed-limited) into a folder of their own, laid out as on the server.
//!   An update is offered when RomM's files change (others, size or hash).
//! * Firmware ([`firmware`](mod@firmware)): the BIOS files and system software
//!   the game's emulator needs come from the firmware RomM keeps for its
//!   platform, when the user lacks them.
//! * Library folder ([`library`](mod@library)): ROMs found in RomM's own
//!   library folder on this computer play from there, with no download.
//! * Launch: the file with its emulator, as the ROM library plays its games
//!   ([`irori_engines::play`]).
//! * Saves ([`saves`](mod@saves)): the emulator's saves of a ROM, synced
//!   with the saves RomM keeps for it.
//! * Playtime and play status ([`playtime`](mod@playtime)): each session's
//!   seconds, sent when the game exits, and the status the user sets.
//! * Installs pushed from RomM ([`installs`](mod@installs)): what the user
//!   queued for this device in RomM's web interface.

mod firmware;
mod install;
mod installs;
mod library;
mod playtime;
mod records;
mod saves;
pub mod signin;
mod store_impl;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{
    Event, EventBus, GameInfo, HostPlatform, InstallPlatform, InstallRequest, Paths, Runner,
    SessionExpired, SettingsFn,
};
use irori_engines::GameFile;
use irori_engines::rom_names;
use irori_engines::systems::{self, System};
use irori_romm_api::{ApiError, Client, Rom, RomFile};
use parking_lot::RwLock;
use url::Url;

pub use library::LibraryFolderStatus;
pub use records::Layout;
use records::{Auth, InstalledRecord};
pub use saves::{SaveStatus, SavesOff};

/// Heroic has no RomM library, so there is nothing to import.
pub fn import_from_heroic(_heroic_config_dir: &Path) -> Result<()> {
    Ok(())
}

/// Irori's system for a RomM platform slug (RomM's universal slugs), when
/// Irori plays that platform's games. ROMs of other platforms aren't listed.
pub fn system_of(platform_slug: &str) -> Option<&'static str> {
    Some(match platform_slug {
        "nes" | "famicom" | "fds" => "nes",
        "snes" | "sfam" | "satellaview" => "snes",
        "n64" => "n64",
        "gb" => "gb",
        "gbc" => "gbc",
        "gba" => "gba",
        "nds" | "nintendo-dsi" => "nds",
        "3ds" | "new-nintendo-3ds" => "3ds",
        "ngc" => "gamecube",
        "wii" => "wii",
        "wiiu" => "wiiu",
        "switch" => "switch",
        "switch-2" => "switch2",
        "sms" => "sms",
        "genesis" => "genesis",
        "gamegear" => "gamegear",
        "segacd" => "segacd",
        "sega32" => "32x",
        "sg1000" => "sg1000",
        "saturn" => "saturn",
        "tg16" | "supergrafx" => "pce",
        "turbografx-cd" => "pcecd",
        "psx" => "psx",
        "psp" => "psp",
        "ps2" => "ps2",
        "ps3" => "ps3",
        "ps4" => "ps4",
        "ps5" => "ps5",
        "psvita" => "psvita",
        "dc" => "dreamcast",
        "neo-geo-cd" => "neogeocd",
        "neo-geo-pocket" | "neo-geo-pocket-color" => "ngp",
        "atari2600" => "atari2600",
        "atari7800" => "atari7800",
        "lynx" => "lynx",
        "jaguar" => "jaguar",
        "virtualboy" => "virtualboy",
        "pokemon-mini" => "pokemini",
        "wonderswan" | "wonderswan-color" => "wonderswan",
        "msx" | "msx2" => "msx",
        "colecovision" => "coleco",
        "pc-fx" => "pcfx",
        "intellivision" => "intellivision",
        "odyssey-2" => "odyssey2",
        "atari800" | "atari8bit" | "atari-xegs" => "atari800",
        "amiga" | "amiga-cd32" => "amiga",
        "c64" | "c128" => "c64",
        "atari-st" => "atarist",
        "3do" => "3do",
        "philips-cd-i" => "cdi",
        "xbox" => "xbox",
        "dos" => "dos",
        "scummvm" => "scummvm",
        "arcade" | "mame" => "arcade",
        _ => return None,
    })
}

/// What downloading a ROM fetches, and what its emulator opens.
pub(crate) struct Download {
    pub system: &'static System,
    /// The game's files with their place in its folder (`/`-separated,
    /// sorted).
    pub files: Vec<(String, RomFile)>,
    pub main: Main,
    /// Some of the files are updates or DLC.
    pub content: bool,
}

pub(crate) enum Main {
    /// This file of the game's folder.
    File(String),
    /// The game's folder itself (ScummVM finds the game there).
    Folder,
    /// The DOS program, picked once the files are on disk
    /// ([`systems::dos_program`]).
    DosProgram,
}

impl Download {
    /// Changes whenever RomM serves different files for the game. A ROM of
    /// one file keeps that file's own revision.
    pub fn revision(&self) -> String {
        let parts: Vec<String> = self.files.iter().map(|(_, f)| f.revision()).collect();
        parts.join(";")
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|(_, f)| f.file_size_bytes).sum()
    }
}

/// The download of `rom`, when Irori can play its system and finds the
/// file to open among its game files.
pub(crate) fn download_plan(rom: &Rom) -> Option<Download> {
    let system = systems::get(system_of(&rom.platform_slug)?)?;
    // Names are sanitized per folder, as the ROM library's folders would
    // hold them; anything that still leaves the folder drops the ROM.
    let place_of = |file: &RomFile| -> Option<(String, RomFile)> {
        let place: Vec<String> = rom
            .path_in_rom(file)
            .split(['/', '\\'])
            .filter(|part| !part.is_empty())
            .map(irori_core::paths::sanitize)
            .collect();
        let place = irori_depot::path::normalize(&place.join("/")).ok()?;
        Some((place, file.clone()))
    };
    let mut files = rom.game_files().map(place_of).collect::<Option<Vec<_>>>()?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    // The file the emulator opens is a game file, never an update.
    let main = main_file(system, &files)?;
    let mut extras = rom
        .files_of(&system.content_categories)
        .map(place_of)
        .collect::<Option<Vec<_>>>()?;
    let content = !extras.is_empty();
    files.append(&mut extras);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Some(Download {
        system,
        files,
        main,
        content,
    })
}

fn main_file(system: &System, files: &[(String, RomFile)]) -> Option<Main> {
    let ext = |place: &str| {
        Path::new(place)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    };
    let with = |wanted: &str| {
        files
            .iter()
            .find(|(place, _)| ext(place) == wanted)
            .map(|(place, _)| Main::File(place.clone()))
    };
    if system.id == "dos" {
        let runnable = files
            .iter()
            .any(|(place, _)| ext(place) == "conf" || systems::is_dos_program(Path::new(place)));
        return runnable.then_some(Main::DosProgram);
    }
    // PlayStation 3, 4 and 5 folders open at their program.
    let program = files.iter().find(|(place, _)| {
        let place = place.to_ascii_lowercase();
        system.folder_main.iter().any(|rel| {
            let rel = rel.to_ascii_lowercase();
            place == rel || place.ends_with(&format!("/{rel}"))
        })
    });
    if let Some((place, _)) = program {
        return Some(Main::File(place.clone()));
    }
    // A playlist holds every disc, so it opens before any one of them.
    let order = std::iter::once("m3u").chain(system.extensions.iter().map(String::as_str));
    if let Some(main) = order.filter(|e| system.has_extension(e)).find_map(with) {
        return Some(main);
    }
    if system.folder_games {
        return (!files.is_empty()).then_some(Main::Folder);
    }
    // RetroArch reads zipped cartridges itself; other emulators mostly don't.
    // MSX and Jaguar lead with a standalone emulator but their RetroArch cores
    // still open the zips.
    let opens_zip = matches!(system.id.as_str(), "msx" | "jaguar")
        || system
            .engines
            .first()
            .is_some_and(|e| e.starts_with("retroarch:"));
    opens_zip.then(|| with("zip")).flatten()
}

fn nonempty(s: &str) -> Option<&str> {
    let s = s.trim();
    (!s.is_empty()).then_some(s)
}

#[derive(Default)]
struct State {
    auth: Option<Auth>,
    /// The server's RomM version, as last read; empty when unknown.
    version: String,
    roms: HashMap<String, Rom>,
    installed: BTreeMap<String, InstalledRecord>,
    games: Vec<Arc<GameInfo>>,
    by_app: HashMap<String, Arc<GameInfo>>,
    folder: records::LibraryFolder,
}

impl State {
    fn recompose(&mut self) {
        let server = self.auth.as_ref().and_then(|a| Url::parse(&a.server).ok());
        let mut roms: Vec<&Rom> = self.roms.values().collect();
        roms.sort_by_key(|r| r.id);
        let mut games: Vec<Arc<GameInfo>> = roms
            .into_iter()
            .map(|rom| {
                let app = rom.id.to_string();
                Arc::new(game_info(rom, server.as_ref(), self.installed.get(&app)))
            })
            .collect();
        // Downloaded ROMs RomM no longer lists (signed out, removed from
        // the server) stay playable and removable.
        for (app, record) in &self.installed {
            if !self.roms.contains_key(app) {
                games.push(Arc::new(orphan_info(app, record)));
            }
        }
        self.by_app = games
            .iter()
            .map(|g| (g.app_name.clone(), g.clone()))
            .collect();
        self.games = games;
    }
}

fn game_info(rom: &Rom, server: Option<&Url>, installed: Option<&InstalledRecord>) -> GameInfo {
    let native = HostPlatform::current().native();
    let download = download_plan(rom);
    let on_server =
        |path: &str| server.map(|s| format!("{}{path}", s.as_str().trim_end_matches('/')));
    let cover = rom
        .path_cover_large
        .as_deref()
        .and_then(nonempty)
        .and_then(on_server)
        .or_else(|| {
            rom.url_cover
                .as_deref()
                .and_then(nonempty)
                .map(str::to_string)
        });
    GameInfo {
        runner: Some(Runner::Romm),
        app_name: rom.id.to_string(),
        title: rom.title().to_string(),
        description: rom
            .summary
            .as_deref()
            .and_then(nonempty)
            .map(str::to_string),
        store_url: on_server(&format!("/rom/{}", rom.id)),
        art_cover: cover,
        is_installed: installed.is_some(),
        install: installed.map(InstalledRecord::to_installed_info),
        installable: download.is_some(),
        // Saves sync while signed in; the store says when an emulator's
        // can't.
        cloud_save_enabled: installed.is_some() && server.is_some(),
        can_run_offline: true,
        is_linux_native: native == InstallPlatform::Linux,
        is_mac_native: native == InstallPlatform::Mac,
        platforms: vec![native],
        system: system_of(&rom.platform_slug).map(str::to_string),
        tags: badges(
            rom.regions
                .iter()
                .cloned()
                .chain(rom.revision.clone().filter(|r| !r.trim().is_empty()))
                .collect(),
            &rom.fs_name_no_ext,
        ),
        ..Default::default()
    }
    .finalize()
}

/// `tags` with the release kinds and disc a ROM's file or folder `name` gives
/// it.
fn badges(mut tags: Vec<String>, name: &str) -> Vec<String> {
    let name = rom_names::parse(name);
    for badge in name.kinds().map(str::to_string).chain(name.disc_tag()) {
        if !tags.contains(&badge) {
            tags.push(badge);
        }
    }
    tags
}

/// The badges a download's own names give it: the record keeps no regions or
/// revision. One file names itself; several sit in a folder named for the ROM.
fn downloaded_badges(record: &InstalledRecord) -> Vec<String> {
    let files = record.files();
    let name = match files.as_slice() {
        [file] => Path::new(file).file_stem(),
        _ => Path::new(&record.install_path).file_name(),
    };
    name.map(|n| badges(Vec::new(), &n.to_string_lossy()))
        .unwrap_or_default()
}

fn orphan_info(app: &str, record: &InstalledRecord) -> GameInfo {
    let native = HostPlatform::current().native();
    GameInfo {
        runner: Some(Runner::Romm),
        app_name: app.to_string(),
        title: record.title.clone(),
        is_installed: true,
        install: Some(record.to_installed_info()),
        can_run_offline: true,
        platforms: vec![native],
        system: Some(record.system.clone()),
        tags: downloaded_badges(record),
        ..Default::default()
    }
    .finalize()
}

/// A refused token becomes [`SessionExpired`], so Irori asks to sign in again.
fn session_error(e: anyhow::Error) -> anyhow::Error {
    match e.downcast_ref::<ApiError>() {
        Some(api) if api.unauthorized => {
            let reason = api.message.clone();
            e.context(SessionExpired::new(Runner::Romm, reason))
        }
        _ => e,
    }
}

/// The RomM store.
pub struct RommStore {
    bus: EventBus,
    settings: SettingsFn,
    layout: Layout,
    state: RwLock<State>,
    /// Serialises changes of `installed.json`.
    files_lock: tokio::sync::Mutex<()>,
    /// Held while `playtime.json` is changed or sent.
    playtime_lock: tokio::sync::Mutex<()>,
    /// Held while `installs.json` is changed or sent.
    installs_lock: tokio::sync::Mutex<()>,
    /// RomM was told this run that this device takes pushed installs.
    installs_accepted: std::sync::atomic::AtomicBool,
    /// The notice about RomM refusing writes was shown this run.
    writes_refused_told: std::sync::atomic::AtomicBool,
    /// Systems whose firmware was looked for this run.
    firmware_checked: parking_lot::Mutex<std::collections::HashSet<String>>,
    /// The notice about RomM refusing firmware was shown this run.
    firmware_denied_told: std::sync::atomic::AtomicBool,
    /// The notice asking to sign in again for save sync was shown this run.
    saves_denied_told: std::sync::atomic::AtomicBool,
    /// The server answered as one without save sync.
    saves_unsupported: std::sync::atomic::AtomicBool,
    /// Running games whose saves are learned, by app name.
    sessions: parking_lot::Mutex<HashMap<String, saves::Session>>,
    /// Held while the library folder is checked.
    folder_scan: Arc<tokio::sync::Mutex<()>>,
    /// Held while the library folder is looked at.
    folder_probe: library::Probe,
    /// Games are being looked for in the library folder.
    checking_folder: std::sync::atomic::AtomicBool,
    /// Grows with every change of the library folder, which stops a check of
    /// the one before.
    folder_generation: Arc<std::sync::atomic::AtomicU64>,
    this: std::sync::Weak<Self>,
}

impl RommStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        Self::with_layout(
            bus,
            settings,
            Layout {
                config: paths.store_config_dir(&Runner::Romm),
                cache: paths.store_cache_dir(&Runner::Romm),
            },
        )
    }

    /// A store keeping its files in `layout`.
    pub fn with_layout(bus: EventBus, settings: SettingsFn, layout: Layout) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            folder_scan: Default::default(),
            folder_probe: Default::default(),
            checking_folder: Default::default(),
            folder_generation: Default::default(),
            bus,
            settings,
            layout,
            state: RwLock::new(State::default()),
            files_lock: tokio::sync::Mutex::new(()),
            playtime_lock: tokio::sync::Mutex::new(()),
            installs_lock: tokio::sync::Mutex::new(()),
            installs_accepted: Default::default(),
            writes_refused_told: Default::default(),
            firmware_checked: Default::default(),
            firmware_denied_told: Default::default(),
            saves_denied_told: Default::default(),
            saves_unsupported: Default::default(),
            sessions: Default::default(),
        })
    }

    fn api(&self) -> Result<Client> {
        let state = self.state.read();
        let auth = state.auth.as_ref().context("Sign in to RomM first")?;
        Client::new(Url::parse(&auth.server)?, &auth.token)
    }

    fn rom(&self, app: &str) -> Result<Rom> {
        self.state
            .read()
            .roms
            .get(app)
            .cloned()
            .with_context(|| format!("{app} is not in your RomM library"))
    }

    fn record(&self, app: &str) -> Option<InstalledRecord> {
        self.state.read().installed.get(app).cloned()
    }

    fn require_record(&self, app: &str) -> Result<InstalledRecord> {
        self.record(app)
            .with_context(|| format!("{app} is not downloaded"))
    }

    /// The ROM and its download, or why there is none.
    fn download_of(&self, app: &str) -> Result<(Rom, Download)> {
        let rom = self.rom(app)?;
        match download_plan(&rom) {
            Some(download) => Ok((rom, download)),
            None => bail!("{} has no files Irori can play", rom.title()),
        }
    }

    async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        tokio::task::spawn_blocking(f)
            .await
            .context("a background task failed")
    }

    /// Change the download records, save them and publish the library.
    async fn update_installed(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, InstalledRecord>),
    ) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        let mut installed = self.state.read().installed.clone();
        change(&mut installed);
        let layout = self.layout.clone();
        let snapshot = installed.clone();
        Self::blocking(move || records::save_installed(&layout, &snapshot)).await??;
        {
            let mut state = self.state.write();
            state.installed = installed;
            state.recompose();
        }
        self.bus.emit(Event::LibraryChanged(Runner::Romm));
        Ok(())
    }

    fn base_dir(&self, request: &InstallRequest) -> PathBuf {
        let path = if request.path.as_os_str().is_empty() {
            (self.settings)().default_install_path.clone()
        } else {
            request.path.to_string_lossy().into_owned()
        };
        irori_core::paths::expand_home(&path)
    }
}

/// [`irori_core::fs_guard::ensure_writable`] off the async threads: it reads
/// and resolves folders that may be on a share.
async fn ensure_writable(paths: Vec<PathBuf>) -> Result<()> {
    RommStore::blocking(move || {
        paths
            .iter()
            .try_for_each(|p| irori_core::fs_guard::ensure_writable(p))
    })
    .await?
}

/// What an emulator plays of the downloaded ROM `app`.
pub(crate) fn game_file(app: &str, record: &InstalledRecord) -> GameFile {
    GameFile {
        path: record.path(),
        system: record.system.clone(),
        title: record.title.clone(),
        content_dir: record.content.then(|| PathBuf::from(&record.install_path)),
        // Engines that take a save folder on their command line keep this
        // game's saves apart, so they sync.
        saves_key: Some(format!("romm-{app}")),
        scummvm: None,
    }
}

/// The server's RomM version. What it can't be read for waits.
async fn read_version(api: &Client) -> Option<String> {
    api.server_version()
        .await
        .inspect_err(|e| tracing::warn!("reading the RomM server's version: {e:#}"))
        .ok()
}

/// The ROMs Irori lists, by app name.
fn by_app(roms: Vec<Rom>) -> HashMap<String, Rom> {
    roms.into_iter()
        .filter(|r| system_of(&r.platform_slug).is_some())
        .map(|r| (r.id.to_string(), r))
        .collect()
}

/// The place of the file the emulator opens in `dir`, a folder holding the
/// game's files; empty for the folder itself.
async fn main_on_disk(main: &Main, dir: &Path) -> Result<String> {
    match main {
        Main::File(place) => Ok(place.clone()),
        Main::Folder => Ok(String::new()),
        Main::DosProgram => {
            let folder = dir.to_path_buf();
            let program = tokio::task::spawn_blocking(move || systems::dos_program(&folder))
                .await
                .context("looking for the program stopped")?
                .with_context(|| format!("{} holds no DOS program", dir.display()))?;
            let place = program.strip_prefix(dir).unwrap_or(&program);
            Ok(place
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"))
        }
    }
}
