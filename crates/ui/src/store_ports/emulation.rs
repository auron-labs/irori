//! Narrow emulation capability port (ROM scanning, LaunchBox art/metadata,
//! ScummVM imports, and RetroAchievements emulator sign-in).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_core::GameId;
use irori_engines::cheevos;
pub use irori_extras::launchbox::LaunchBoxGame;
use serde::{Deserialize, Serialize};

/// Account slot identifier for RetroAchievements inside `EmulationStore`.
pub const RETRO_SLOT: &str = "retroachievements";

/// Status of the local LaunchBox metadata database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchBoxStatus {
    Ready,
    Downloading,
    Missing,
}

/// Summary of one scanned ROM folder (or subfolder) for ROM Setup diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderScanSummary {
    pub path: PathBuf,
    pub root: PathBuf,
    pub resolved_system: Option<String>,
    pub overridden: bool,
    pub games: usize,
    pub unrecognized_no_folder_system: usize,
    pub unrecognized_ambiguous: usize,
}

impl FolderScanSummary {
    pub fn unrecognized(&self) -> usize {
        self.unrecognized_no_folder_system + self.unrecognized_ambiguous
    }
}

/// Preview entry for one ROM discovered when scanning a dropped or picked folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomEntry {
    pub app_name: String,
    pub system: String,
    pub title: String,
    pub tags: Vec<String>,
    pub path: PathBuf,
    pub discs: Vec<PathBuf>,
    pub size: u64,
    pub stem: String,
    pub root: PathBuf,
}

/// ScummVM metadata attached to an imported ScummVM target.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScummvmMeta {
    pub target: String,
    #[serde(default)]
    pub from_config: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<PathBuf>,
}

/// Input item for upserting ScummVM targets into the emulation library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScummvmUpsertItem {
    pub title: String,
    pub tags: Vec<String>,
    pub stem: String,
    pub path: PathBuf,
    pub meta: ScummvmMeta,
}

/// Summary returned by upserting ScummVM entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScummvmUpsertReport {
    pub imported: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub ids: Vec<GameId>,
}

/// Outcome of signing one installed emulator into RetroAchievements.
#[derive(Debug, Clone)]
pub struct EmulatorSignIn {
    pub engine: String,
    pub name: String,
    pub result: std::result::Result<cheevos::Outcome, String>,
}

/// Capability trait exposing ROM scanning, LaunchBox, ScummVM, and
/// RetroAchievements operations without depending on `irori-emulation`.
#[irori_core::async_trait]
pub trait EmulationPort: Send + Sync {
    fn has_games(&self) -> bool;
    fn scan_report(&self) -> Vec<FolderScanSummary>;
    fn scan_folder_preview(&self, folder: &Path) -> Vec<RomEntry>;
    fn scan_folder_preview_report(
        &self,
        folder: &Path,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        self.scan_folder_preview_report_for_system(folder, None)
    }
    fn preview_for_system(
        &self,
        folder: &Path,
        _system: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        self.scan_folder_preview_report(folder)
    }
    fn scan_folder_preview_report_for_system(
        &self,
        folder: &Path,
        system_override: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize);
    fn scan_files_preview_report_for_system(
        &self,
        files: &[PathBuf],
        system_override: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize);
    fn parse_rom_title(&self, raw: &str) -> String;
    fn has_dos_program(&self, folder: &Path) -> bool;

    async fn add_game(
        &self,
        path: &Path,
        system: Option<&str>,
        title: Option<String>,
    ) -> Result<GameId>;
    async fn add_games_batch(&self, entries: Vec<RomEntry>) -> Result<Vec<GameId>>;

    fn scummvm_targets(&self) -> HashMap<String, PathBuf>;
    async fn upsert_scummvm_entries(
        &self,
        items: Vec<ScummvmUpsertItem>,
    ) -> Result<ScummvmUpsertReport>;

    fn launchbox_status(&self) -> LaunchBoxStatus;
    async fn download_launchbox(&self) -> Result<()>;
    fn launchbox_game(&self, app_name: &str) -> Option<LaunchBoxGame>;
    async fn search_launchbox(&self, app_name: &str, query: &str) -> Result<Vec<LaunchBoxGame>>;
    async fn search_launchbox_system(
        &self,
        system: &str,
        query: &str,
    ) -> Result<Vec<LaunchBoxGame>>;

    fn retro_login_input(&self, username: &str, api_key: &str) -> String;
    async fn retro_sign_in_emulators(
        &self,
        username: &str,
        password: &str,
        hardcore: bool,
        options: cheevos::SignInOptions,
    ) -> Result<Vec<EmulatorSignIn>>;
}
