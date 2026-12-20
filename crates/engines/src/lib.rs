//! Engines: the emulators and game engines that play games Irori has no
//! store for (RetroArch and its cores, DuckStation, PPSSPP, Dolphin,
//! ScummVM, DOSBox Staging, …). Wine and Proton stay in `irori-runtime`.
//!
//! An engine is data: a manifest (see [`manifest`]) names its sources per
//! OS, its launch template and its options. This crate owns:
//!
//! - the registry of manifests, built in and overridden by the user, and
//!   the emulators the user adds ([`custom`]);
//! - discovery of installs: Irori-managed versions, Flatpaks, programs on
//!   `PATH`, macOS app bundles, Windows locations and a custom path;
//! - managed installs with several versions side by side ([`install`]);
//! - RetroArch cores ([`retroarch`]);
//! - the BIOS index and per-system BIOS status ([`bios`]);
//! - the ROM folders EmuDeck, RetroDECK and users usually keep
//!   ([`rom_sources`]);
//! - reading titles and badges from ROM file names ([`rom_names`]), for every
//!   store of ROMs;
//! - converting games for engines that turn them into programs of this
//!   computer ([`relink`]);
//! - turning a game file into a command ([`launch`]), and starting an
//!   engine on its own, without a game ([`open`]);
//! - turning a ROM into the launch plan services run, for every store of
//!   ROMs ([`play`]);
//! - where each engine keeps a game's saves, for save sync ([`saves`]);
//! - reading the titles PlayStation games give themselves ([`sfo`]), also
//!   inside disc images ([`iso9660`]);
//! - reading CHD v5 disc images ([`chd`]) and identifying disc/archive
//!   containers by their contents ([`disc_detect`]).
//!
//! Nothing here has a UI or blocks a Tokio worker: discovery and hashing run
//! on the blocking pool.

pub mod archive;
pub mod bios;
pub mod catalog;
pub mod chd;
pub mod cheevos;
pub mod content;
pub mod custom;
pub mod disc_detect;
pub mod discovery;
pub mod firmware;
pub mod flatpak;
pub mod folders;
pub mod forges;
pub mod host;
pub mod install;
pub mod iso9660;
pub mod launch;
pub mod look;
pub mod manifest;
pub mod open;
mod pcsx2_defaults;
mod pcsx2_usb;
pub mod play;
pub mod portable;
pub mod releases;
pub mod relink;
pub mod retroarch;
pub mod rom_names;
pub mod rom_sources;
pub mod saves;
pub mod settings_files;
pub mod sfo;
pub mod state;
pub mod states;
pub mod systems;

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use anyhow::Context as _;
use irori_core::Paths;
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use serde_json::Value;

pub use discovery::{Installation, Origin};
pub use host::{Host, Os};
pub use launch::{
    BiosMissing, EngineMissing, EngineUnavailable, GameFile, ScummvmLaunch, Unavailable,
};
pub use look::Look;
pub use manifest::{
    BiosLayout, EngineKind, EngineManifest, EngineOption, OptionKind, ReleaseChannel,
};
pub use portable::PortableLayout;
pub use systems::{RecommendationReason, System};

const BUNDLE_MAGIC: &[u8; 4] = b"IRB1";

const ENGINES_BUNDLE_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/engines.zst"));

/// Decompress all built-in `(id, json)` engine manifests (entries `1..`) from
/// the solid Zstandard bundle into transient strings.
fn unpack_built_in_manifests() -> Vec<(String, String)> {
    let Some(entries) = unpack_zstd_bundle(ENGINES_BUNDLE_ZST) else {
        tracing::error!("could not decompress bundled engine manifests");
        return Vec::new();
    };
    entries
        .into_iter()
        .skip(1)
        .filter_map(|bytes| {
            let text = String::from_utf8(bytes).ok()?;
            let (id, json) = text.split_once('\0')?;
            Some((id.to_owned(), json.to_owned()))
        })
        .collect()
}

/// Decompress only `systems.json` (entry 0 of `ENGINES_BUNDLE_ZST`) into a
/// transient string so `systems::SYSTEMS` parses it and drops the raw JSON.
pub(crate) fn unpack_systems_json() -> Option<String> {
    let raw = zstd::stream::decode_all(ENGINES_BUNDLE_ZST).ok()?;
    let rest = raw.strip_prefix(BUNDLE_MAGIC)?;
    let count = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
    if count == 0 {
        return None;
    }
    let len = u32::from_le_bytes(rest.get(4..8)?.try_into().ok()?) as usize;
    let end = 8usize.checked_add(len)?;
    String::from_utf8(rest.get(8..end)?.to_vec()).ok()
}

fn unpack_zstd_bundle(compressed: &[u8]) -> Option<Vec<Vec<u8>>> {
    let raw = zstd::stream::decode_all(compressed).ok()?;
    let rest = raw.strip_prefix(BUNDLE_MAGIC)?;
    let count = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
    let mut out = Vec::with_capacity(count);
    let mut off = 4usize;
    for _ in 0..count {
        let len = u32::from_le_bytes(rest.get(off..off.checked_add(4)?)?.try_into().ok()?) as usize;
        off = off.checked_add(4)?;
        let end = off.checked_add(len)?;
        out.push(rest.get(off..end)?.to_vec());
        off = end;
    }
    Some(out)
}

/// Lazy view over the Zstandard-compressed built-in manifests preserving the
/// `&[(&'static str, &'static str)]` slice interface for tests and cold
/// catalog fallbacks without decompressing during normal startup.
#[derive(Copy, Clone)]
pub struct BuiltInManifests;

impl BuiltInManifests {
    fn as_slice(self) -> &'static [(&'static str, &'static str)] {
        static STORAGE: OnceLock<Vec<(String, String)>> = OnceLock::new();
        static SLICE: OnceLock<Vec<(&'static str, &'static str)>> = OnceLock::new();
        SLICE
            .get_or_init(|| {
                let backing = STORAGE.get_or_init(unpack_built_in_manifests);
                backing
                    .iter()
                    .map(|(id, json)| (id.as_str(), json.as_str()))
                    .collect()
            })
            .as_slice()
    }
}

impl Deref for BuiltInManifests {
    type Target = [(&'static str, &'static str)];

    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl IntoIterator for BuiltInManifests {
    type Item = &'static (&'static str, &'static str);
    type IntoIter = std::slice::Iter<'static, (&'static str, &'static str)>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

/// The manifests shipped with Irori, by id.
pub static BUILT_IN: BuiltInManifests = BuiltInManifests;

/// An engine choice as stored in settings: `duckstation`, or
/// `retroarch:<core>` for a libretro core.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EngineRef {
    pub engine: String,
    pub core: Option<String>,
}

impl EngineRef {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        Some(match s.split_once(':') {
            Some((engine, core)) if !core.is_empty() => Self {
                engine: engine.to_string(),
                core: Some(core.to_string()),
            },
            _ => Self {
                engine: s.trim_end_matches(':').to_string(),
                core: None,
            },
        })
    }
}

impl std::fmt::Display for EngineRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.core {
            Some(core) => write!(f, "{}:{core}", self.engine),
            None => f.write_str(&self.engine),
        }
    }
}

/// Where Irori keeps engine data.
pub mod dirs {
    use super::*;

    /// Managed installs: `<data>/engines/<id>/<version>/`.
    pub fn engine(id: &str) -> PathBuf {
        Paths::get().data.join("engines").join(id)
    }

    /// The folder Irori gives an engine for its settings and saves.
    pub fn home(id: &str) -> PathBuf {
        Paths::get().data.join("engines").join("home").join(id)
    }

    /// BIOS files linked for engines Irori configures (RetroArch's
    /// `system_directory`).
    pub fn system() -> PathBuf {
        Paths::get().data.join("engines").join("system")
    }

    /// BIOS files Irori keeps itself (RomM's firmware) while the user has
    /// chosen no BIOS folder.
    pub fn bios() -> PathBuf {
        Paths::get().data.join("bios")
    }

    /// Managed folder for BIOS files imported directly by the user for one
    /// console (`<data>/engines/bios/<system>/`).
    pub fn managed_bios(system: &str) -> PathBuf {
        Paths::get().data.join("engines").join("bios").join(system)
    }

    /// Release lists and partial downloads.
    pub fn cache() -> PathBuf {
        Paths::get().cache.join("engines")
    }

    /// User manifest overrides: `<config>/engines/<id>.json`.
    pub fn overrides() -> PathBuf {
        Paths::get().config.join("engines")
    }
}

static REGISTRY: Lazy<RwLock<Arc<Vec<Arc<EngineManifest>>>>> =
    Lazy::new(|| RwLock::new(Arc::new(load_manifests())));

/// Every engine, built-in ones first, with the user's overrides applied.
pub fn engines() -> Arc<Vec<Arc<EngineManifest>>> {
    REGISTRY.read().clone()
}

pub fn engine(id: &str) -> Option<Arc<EngineManifest>> {
    REGISTRY.read().iter().find(|m| m.id == id).cloned()
}

/// Read the override folder again (after the user edited a manifest).
pub fn reload() {
    *REGISTRY.write() = Arc::new(load_manifests());
}

/// Engines that play `system`, as choices: RetroArch counts once per core.
/// The system's own recommendation order comes first.
pub fn choices_for(system: &str) -> Vec<EngineRef> {
    let mut out: Vec<EngineRef> = systems::get(system)
        .map(|s| {
            s.engines
                .iter()
                .filter_map(|e| EngineRef::parse(e))
                .collect()
        })
        .unwrap_or_default();
    for m in engines().iter() {
        if !m.systems.iter().any(|s| s == system) {
            continue;
        }
        let refs: Vec<EngineRef> = if m.kind == EngineKind::Retroarch {
            m.cores_for(system)
                .into_iter()
                .map(|c| EngineRef {
                    engine: m.id.clone(),
                    core: Some(c.id.clone()),
                })
                .collect()
        } else {
            vec![EngineRef {
                engine: m.id.clone(),
                core: None,
            }]
        };
        for r in refs {
            if !out.contains(&r) {
                out.push(r);
            }
        }
    }
    out.retain(|r| engine(&r.engine).is_some());
    out
}

/// The emulator a game of `system` plays with when it names none:
/// `chosen` (the user's default for the system) while Irori knows it, else
/// the first recommended choice that `plays` accepts, else the first
/// recommended choice Irori can install on this host (managed download or
/// Flathub), else the first recommended; experimental engines only when
/// nothing else is offered.
pub fn default_choice(
    system: &str,
    chosen: Option<&str>,
    plays: impl Fn(&EngineRef) -> bool,
) -> Option<EngineRef> {
    default_choice_for_host(
        system,
        chosen,
        Host::current(),
        flatpak::is_available(),
        plays,
    )
}

/// Deterministic host-aware version of [`default_choice`].
pub fn default_choice_for_host(
    system: &str,
    chosen: Option<&str>,
    host: Host,
    has_flatpak: bool,
    plays: impl Fn(&EngineRef) -> bool,
) -> Option<EngineRef> {
    let choices = choices_for(system);
    if let Some(chosen) = chosen
        .and_then(EngineRef::parse)
        .filter(|c| engine(&c.engine).is_some())
        && (plays(&chosen) || !choices.iter().any(&plays))
    {
        return Some(chosen);
    }
    pick_default_choice(&choices, host, has_flatpak, plays, engine)
}

/// Primary catalog recommendation among `choices` for `host` (ignoring
/// installation state): prefers the first non-experimental choice that Irori
/// can install on `host`, falling back to the first non-experimental choice.
pub(crate) fn pick_recommended(
    choices: &[EngineRef],
    host: Host,
    has_flatpak: bool,
) -> Option<EngineRef> {
    pick_default_choice(choices, host, has_flatpak, |_| false, engine)
}

pub(crate) fn pick_default_choice(
    choices: &[EngineRef],
    host: Host,
    has_flatpak: bool,
    plays: impl Fn(&EngineRef) -> bool,
    lookup: impl Fn(&str) -> Option<Arc<EngineManifest>>,
) -> Option<EngineRef> {
    let experimental = |c: &EngineRef| lookup(&c.engine).is_some_and(|m| m.experimental);
    let installable =
        |c: &EngineRef| lookup(&c.engine).is_some_and(|m| m.installable_on(host, has_flatpak));
    // Experimental engines are a last resort, never the pick while an
    // established one plays the system. Among uninstalled choices, prefer one
    // Irori can install on this host so new users aren't stuck on a
    // Flatpak/Path/Windows-only lead engine that cannot be installed here.
    choices
        .iter()
        .find(|c| plays(c) && !experimental(c))
        .or_else(|| choices.iter().find(|c| installable(c) && !experimental(c)))
        .or_else(|| choices.iter().find(|c| !experimental(c)))
        .or_else(|| choices.iter().find(|c| plays(c)))
        .or_else(|| choices.iter().find(|c| installable(c)))
        .or_else(|| choices.first())
        .cloned()
}

/// Whether `choice` can play right now: its engine has an installation and,
/// for RetroArch, the core is installed. Blocking (reads the disk).
pub fn plays_now(choice: &EngineRef, state: &state::EngineState) -> bool {
    let Some(m) = engine(&choice.engine) else {
        return false;
    };
    let installs = discovery::find(&m, state);
    let preferred = state.preferred.get(&m.id).map(String::as_str);
    let Ok(installation) = launch::resolve(&m, &installs, None, preferred) else {
        return false;
    };
    choice
        .core
        .as_deref()
        .is_none_or(|c| retroarch::core_for(c, installation).is_some())
}

fn load_manifests() -> Vec<Arc<EngineManifest>> {
    let built_in = unpack_built_in_manifests();
    let mut out = Vec::with_capacity(built_in.len());
    let overrides = read_overrides();
    for (id, json) in &built_in {
        let Some(patch) = overrides.iter().find(|(o, _)| o == id).map(|(_, p)| p) else {
            // Unmodified built-in manifests are validated in unit tests; decode
            // directly from bytes without Value round-tripping or regex DFAs.
            match irori_core::json_store::from_str::<EngineManifest>(json) {
                Ok(m) => out.push(Arc::new(m)),
                Err(e) => tracing::error!("built-in engine {id} does not parse: {e}"),
            }
            continue;
        };
        let mut value: Value = match irori_core::json_store::from_str(json) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!("built-in engine {id} does not parse: {e}");
                continue;
            }
        };
        manifest::merge_patch(&mut value, patch);
        match serde_json::from_value::<EngineManifest>(value)
            .context("invalid manifest")
            .and_then(|m| m.validate().map(|()| m))
        {
            Ok(m) => out.push(Arc::new(m)),
            Err(e) => {
                tracing::warn!("engine {id}: {e:#}; using the built-in manifest");
                if let Ok(m) = irori_core::json_store::from_str::<EngineManifest>(json) {
                    out.push(Arc::new(m));
                }
            }
        }
    }
    // Overrides for ids Irori does not ship are whole manifests of their own.
    for (id, value) in overrides {
        if built_in.iter().any(|(b, _)| b == &id) {
            continue;
        }
        match serde_json::from_value::<EngineManifest>(value)
            .context("invalid manifest")
            .and_then(|m| m.validate().map(|()| m))
        {
            Ok(m) if m.id == id => out.push(Arc::new(m)),
            Ok(m) => tracing::warn!("engines/{id}.json declares id {}; ignored", m.id),
            Err(e) => tracing::warn!("engines/{id}.json: {e:#}"),
        }
    }
    out
}

fn read_overrides() -> Vec<(String, Value)> {
    let Ok(entries) = std::fs::read_dir(dirs::overrides()) else {
        return Vec::new();
    };
    let mut out: Vec<(String, Value)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension()? != "json" || path.file_name()? == "state.json" {
                return None;
            }
            let id = path.file_stem()?.to_str()?.to_string();
            let text = std::fs::read_to_string(&path).ok()?;
            match irori_core::json_store::from_str(&text) {
                Ok(v) => Some((id, v)),
                Err(e) => {
                    tracing::warn!("{}: {e}", path.display());
                    None
                }
            }
        })
        .collect();
    irori_core::util::sort_by(&mut out, |a, b| a.0.cmp(&b.0));
    out
}

/// Initialise [`Paths`] once for this crate's tests, each test getting its
/// own subfolder of one temporary root.
#[cfg(test)]
pub(crate) fn test_root(name: &str) -> PathBuf {
    static ROOT: Lazy<tempfile::TempDir> = Lazy::new(|| {
        let dir = tempfile::tempdir().expect("temp dir");
        Paths::init(Paths::under(dir.path()));
        dir
    });
    let root = ROOT.path();
    assert!(
        Paths::get().config.starts_with(root),
        "a test touched Paths before test_root"
    );
    let dir = root.join("tests").join(name);
    std::fs::create_dir_all(&dir).expect("test dir");
    dir
}

/// Held by the tests that write RetroArch's settings file, which they share.
#[cfg(test)]
pub(crate) fn retroarch_home_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests;
