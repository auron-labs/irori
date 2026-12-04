//! What the RomM store keeps on disk: the server and its token
//! (`auth.json`, through `irori_secrets`), this installation's device id
//! (`device-id`), the library last fetched (`library.json` in the cache),
//! the downloaded ROMs (`installed.json`), what each ROM's saves last
//! synced as (`saves.json`, per computer), the play sessions RomM hasn't
//! taken yet (`playtime.json`), the installs RomM queued for this device
//! (`installs.json`) and RomM's library folder on this computer
//! (`library-folder.json`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::util::format_bytes;
use irori_core::{HostPlatform, InstalledInfo, json_store};
use irori_romm_api::installs::PushedEnd;
use irori_romm_api::{Rom, User};
use serde::{Deserialize, Serialize};

/// Where the store's files live.
#[derive(Debug, Clone)]
pub struct Layout {
    pub config: PathBuf,
    pub cache: PathBuf,
}

impl Layout {
    pub fn auth_file(&self) -> PathBuf {
        self.config.join("auth.json")
    }

    pub fn device_file(&self) -> PathBuf {
        self.config.join("device-id")
    }

    pub fn installed_file(&self) -> PathBuf {
        self.config.join("installed.json")
    }

    pub fn saves_file(&self) -> PathBuf {
        self.config.join("saves.json")
    }

    pub fn playtime_file(&self) -> PathBuf {
        self.config.join("playtime.json")
    }

    pub fn installs_file(&self) -> PathBuf {
        self.config.join("installs.json")
    }

    pub fn library_folder_file(&self) -> PathBuf {
        self.config.join("library-folder.json")
    }

    pub fn library_file(&self) -> PathBuf {
        self.cache.join("library.json")
    }
}

/// The saved sign-in. The token is a secret: it never goes to logs.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Auth {
    /// The server's base URL ([`irori_romm_api::server_url`]).
    pub server: String,
    pub token: String,
    pub user: User,
    /// RomM's id of this device; empty in sign-ins saved before save sync.
    pub device_id: String,
    /// What the user allowed; empty in sign-ins saved before save sync.
    pub scopes: Vec<String>,
    /// The user was asked for [`irori_romm_api::ROM_USER_WRITE_SCOPE`]: by
    /// this sign-in, or by the one notice an older sign-in gets. Without the
    /// scope after that, they declined.
    pub rom_user_write_asked: bool,
}

impl Auth {
    /// Whether the sign-in allows writing playtime and play status.
    pub fn can_write_rom_user(&self) -> bool {
        self.scopes
            .iter()
            .any(|s| s == irori_romm_api::ROM_USER_WRITE_SCOPE)
    }

    /// Whether the sign-in allows save sync: RomM named this device and
    /// granted every scope it needs.
    pub fn can_sync_saves(&self) -> bool {
        !self.device_id.is_empty()
            && irori_romm_api::SAVE_SCOPES
                .iter()
                .all(|s| self.scopes.iter().any(|g| g == s))
    }
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auth")
            .field("server", &self.server)
            .field("user", &self.user.username)
            .finish_non_exhaustive()
    }
}

/// The library as last fetched, with the server it came from.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryCache {
    pub server: String,
    /// The server's RomM version; empty when it couldn't be read.
    pub version: String,
    pub roms: Vec<Rom>,
}

/// RomM's library folder as one account's user pointed Irori at it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryFolder {
    pub server: String,
    pub user_id: u64,
    /// Empty when the folder is off.
    pub path: String,
    /// What hashing each file found, by its place below `path`.
    pub checked: BTreeMap<String, Checked>,
    /// Games uninstalled here: not picked up again until installed.
    pub forgotten: BTreeSet<String>,
    /// Games that need a downloaded copy, as their emulator writes beside
    /// them.
    pub copies: BTreeSet<String>,
}

/// A file's hash check, which stands while its size, modified time and
/// RomM revision do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checked {
    pub stat: (u64, u64),
    pub revision: String,
    pub matches: bool,
}

pub fn load_library_folder(layout: &Layout) -> LibraryFolder {
    json_store::read_or_default(&layout.library_folder_file())
}

pub fn save_library_folder(layout: &Layout, folder: &LibraryFolder) -> Result<()> {
    json_store::write(&layout.library_folder_file(), folder)
        .context("Could not save the RomM library folder")
}

/// A ROM on this computer: downloaded, or in RomM's library folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstalledRecord {
    pub title: String,
    /// The folder holding the game's files.
    pub install_path: String,
    /// The place in that folder (`/`-separated) of the file the emulator
    /// opens; empty when it opens the folder.
    pub file: String,
    /// Every file downloaded, by place. Empty in records written when a
    /// download was only `file`.
    pub files: Vec<String>,
    /// Irori's system id (`snes`).
    pub system: String,
    /// [`crate::Download::revision`] of the downloaded files.
    pub revision: String,
    pub size: u64,
    /// The user keeps this version: no update checks.
    pub pinned_version: bool,
    /// The folder also holds the game's updates and DLC.
    pub content: bool,
    /// Size and modified time of each file as downloaded, by place, so the
    /// files a game changed or added in its folder can be told apart.
    pub served: irori_engines::saves::Served,
    /// The files are RomM's own, in its library folder: Irori only reads
    /// them.
    pub library: bool,
}

impl InstalledRecord {
    pub fn path(&self) -> PathBuf {
        let dir = Path::new(&self.install_path);
        if self.file.is_empty() {
            dir.to_path_buf()
        } else {
            irori_depot::path::join(dir, &self.file)
        }
    }

    /// The downloaded files, by place.
    pub fn files(&self) -> Vec<String> {
        if self.files.is_empty() && !self.file.is_empty() {
            vec![self.file.clone()]
        } else {
            self.files.clone()
        }
    }

    pub fn to_installed_info(&self) -> InstalledInfo {
        InstalledInfo {
            install_path: self.install_path.clone(),
            executable: self.path().to_string_lossy().into_owned(),
            install_size: format_bytes(self.size),
            install_size_bytes: self.size,
            platform: HostPlatform::current().native(),
            pinned_version: self.pinned_version,
            ..Default::default()
        }
    }
}

pub fn load_auth(layout: &Layout) -> Option<Auth> {
    irori_secrets::load::<Auth>(&layout.auth_file()).filter(|a| !a.token.is_empty())
}

pub fn save_auth(layout: &Layout, auth: &Auth) -> Result<()> {
    irori_secrets::write_json(&layout.auth_file(), auth).context("Could not save the RomM sign-in")
}

/// This installation's id in RomM's device list, made on first use so
/// signing in again replaces the device instead of adding another.
pub fn device_id(layout: &Layout) -> Result<String> {
    let file = layout.device_file();
    if let Ok(id) = std::fs::read_to_string(&file)
        && !id.trim().is_empty()
    {
        return Ok(id.trim().to_string());
    }
    let id = uuid::Uuid::new_v4().to_string();
    json_store::write_bytes(&file, id.as_bytes())
        .with_context(|| format!("saving {}", file.display()))?;
    Ok(id)
}

/// What one ROM's saves with one emulator last synced as, on this computer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveRecord {
    /// The server this record is of; a record of another server is ignored.
    pub server: String,
    /// The engine whose saves these are.
    pub engine: String,
    /// RomM's id of the save last uploaded or downloaded.
    pub save_id: u64,
    /// The content hash last written or uploaded.
    pub hash: String,
    /// Unix time of that sync.
    pub synced_at: u64,
    /// The game's entries a learned layout found, by their names in its
    /// archives.
    pub learned: Vec<String>,
}

/// The key of a ROM's [`SaveRecord`]: the app name, the emulator and slot.
pub fn save_key(app: &str, emulator: &str, slot: &str) -> String {
    format!("{app}/{emulator}/{slot}")
}

pub fn load_saves(layout: &Layout) -> BTreeMap<String, SaveRecord> {
    json_store::read_or_default(&layout.saves_file())
}

pub fn save_saves(layout: &Layout, saves: &BTreeMap<String, SaveRecord>) -> Result<()> {
    json_store::write(&layout.saves_file(), saves).context("Could not save the save sync records")
}

/// A play session waiting for RomM, with the account it was played on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PendingPlay {
    pub server: String,
    pub user_id: u64,
    pub rom_id: u64,
    /// Unix time the session ended.
    pub ended: u64,
    pub seconds: u64,
}

pub fn load_playtime(layout: &Layout) -> Vec<PendingPlay> {
    json_store::read_or_default(&layout.playtime_file())
}

pub fn save_playtime(layout: &Layout, pending: &Vec<PendingPlay>) -> Result<()> {
    json_store::write(&layout.playtime_file(), pending)
        .context("Could not save the RomM playtime waiting to be sent")
}

/// An install RomM queued for this device, with the account it is of, kept
/// until RomM has its outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pushed {
    pub server: String,
    pub user_id: u64,
    pub request_id: String,
    pub rom_id: u64,
    /// `None` while the install is still to do.
    pub end: Option<PushedEnd>,
}

pub fn load_installs(layout: &Layout) -> Vec<Pushed> {
    json_store::read_or_default(&layout.installs_file())
}

pub fn save_installs(layout: &Layout, installs: &Vec<Pushed>) -> Result<()> {
    json_store::write(&layout.installs_file(), installs)
        .context("Could not save the installs RomM queued")
}

pub fn load_installed(layout: &Layout) -> BTreeMap<String, InstalledRecord> {
    json_store::read_or_default(&layout.installed_file())
}

pub fn save_installed(
    layout: &Layout,
    installed: &BTreeMap<String, InstalledRecord>,
) -> Result<()> {
    json_store::write(&layout.installed_file(), installed)
        .context("Could not save the list of downloaded RomM games")
}

pub fn load_library(layout: &Layout) -> LibraryCache {
    json_store::read_or_default(&layout.library_file())
}

pub fn save_library(layout: &Layout, library: &LibraryCache) -> Result<()> {
    json_store::write(&layout.library_file(), library)
}
