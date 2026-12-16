//! Turning a game file into the command that plays it: pick the engine's
//! installation, link the system's BIOS files where the engine looks, write
//! RetroArch's settings, and expand the manifest's launch template.
//!
//! The result is a plain [`CommandSpec`]; the services layer spawns and
//! tracks it like any other game, so wrappers, playtime, logs and the
//! failed-start sheet all apply.

mod flatpak;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::SaveState;
use irori_core::process::CommandSpec;
use serde_json::Value;

use crate::bios::BiosIndex;
use crate::discovery::{Installation, Origin};
use crate::folders::Folders;
use crate::host::{Host, Os};
use crate::manifest::{Arg, EngineKind, EngineManifest, Source};
use flatpak::{append_flatpak_filesystems, flatpak_sandbox_dirs, resolve_bios_dir};

/// The engine (or the core, or the pinned version) a game needs is not
/// installed. The UI offers to install it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct EngineMissing {
    pub engine: String,
    pub name: String,
    pub core: Option<String>,
    /// The version the game is pinned to, when that is what is missing.
    pub pinned: Option<String>,
}

impl fmt::Display for EngineMissing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.core, &self.pinned) {
            (Some(core), _) => write!(f, "The {core} core of {} is not installed", self.name),
            (None, Some(v)) => write!(
                f,
                "This game is set to use {} {v}, which is not installed any more",
                self.name
            ),
            (None, None) => write!(f, "{} is not installed", self.name),
        }
    }
}

impl EngineMissing {
    pub fn of(error: &anyhow::Error) -> Option<&EngineMissing> {
        error.downcast_ref()
    }
}

/// The engine a game needs cannot run on this computer, so installing it
/// would not help. The UI explains why instead of offering an install.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct EngineUnavailable {
    pub engine: String,
    pub name: String,
    pub reason: Unavailable,
}

/// Why an engine can't run here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// Irori has no build of it for this computer. `hosts` are the
    /// computers it has builds for (`linux-x86_64`, …).
    NoBuild { hosts: Vec<String> },
    /// The processor lacks features the engine's games use (`avx2`, …).
    Processor { missing: Vec<String> },
}

impl fmt::Display for EngineUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.reason {
            Unavailable::NoBuild { hosts } if hosts.is_empty() => {
                write!(f, "Irori can't download {} for this computer", self.name)
            }
            Unavailable::NoBuild { hosts } => write!(
                f,
                "{} is not available for this computer; it runs on {}",
                self.name,
                hosts.join(", ")
            ),
            Unavailable::Processor { missing } => write!(
                f,
                "{} games need a processor with {}, which this one lacks",
                self.name,
                missing.join(", ")
            ),
        }
    }
}

impl EngineUnavailable {
    pub fn of(error: &anyhow::Error) -> Option<&EngineUnavailable> {
        error.downcast_ref()
    }

    /// The error for `manifest` when Irori can't download it for `host`.
    pub fn no_build(manifest: &EngineManifest, host: Host) -> Option<Self> {
        if manifest.downloadable_on(host) {
            return None;
        }
        let mut hosts: Vec<String> = manifest
            .sources
            .iter()
            .filter_map(|s| match s {
                Source::Github { assets, .. }
                | Source::Gitlab { assets, .. }
                | Source::Forgejo { assets, .. }
                | Source::Buildbot { assets, .. }
                | Source::Page { assets, .. } => Some(assets.keys().cloned()),
                _ => None,
            })
            .flatten()
            .collect();
        hosts.sort();
        hosts.dedup();
        Some(Self {
            engine: manifest.id.clone(),
            name: manifest.name.clone(),
            reason: Unavailable::NoBuild { hosts },
        })
    }
}

/// A system's games need BIOS files the user hasn't provided. The UI
/// offers to choose the BIOS folder and shows what is needed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{name} games need a startup file from your console (BIOS): {}", files.join(", "))]
pub struct BiosMissing {
    pub system: String,
    pub name: String,
    /// The file names that would do.
    pub files: Vec<String>,
}

impl BiosMissing {
    pub fn of(error: &anyhow::Error) -> Option<&BiosMissing> {
        error.downcast_ref()
    }

    /// The error for `system` when its required BIOS is missing from
    /// `index`.
    pub fn check(system: &crate::System, index: &BiosIndex) -> Result<(), BiosMissing> {
        let status = crate::bios::status(system, index);
        if status.state != crate::bios::SystemState::Missing {
            return Ok(());
        }
        Err(BiosMissing {
            system: system.id.clone(),
            name: system.name.clone(),
            files: status.files.into_iter().map(|f| f.name).collect(),
        })
    }

    /// The error for `system` when the required BIOS for `manifest` is
    /// missing from `index` (respecting any per-engine
    /// [`crate::BiosLayout::system_bios`]).
    pub fn check_for_engine(
        system: &crate::System,
        manifest: &EngineManifest,
        index: &BiosIndex,
    ) -> Result<(), BiosMissing> {
        let status = crate::bios::status_for_engine(system, manifest, index, None);
        if status.state != crate::bios::SystemState::Missing {
            return Ok(());
        }
        Err(BiosMissing {
            system: system.id.clone(),
            name: system.name.clone(),
            files: status.files.into_iter().map(|f| f.name).collect(),
        })
    }
}

/// Whether Irori manages BIOS files for this launch and should gate startup on
/// [`BiosMissing`].
///
/// External/custom installations (`Origin::Custom`, `Origin::Windows`,
/// `Origin::System`, `Origin::App`, `Origin::Flatpak`), user-added custom
/// manifests, `"Use the emulator's own settings"`, and engines without a
/// managed BIOS directory handle their own BIOS/firmware.
pub fn should_check_bios(
    manifest: &EngineManifest,
    installation: &Installation,
    own_settings: bool,
    os: Os,
) -> bool {
    if own_settings || manifest.custom || installation.origin != Origin::Managed {
        return false;
    }
    manifest.kind == EngineKind::Retroarch || manifest.bios_dir.get(os).is_some()
}

/// The installation to use: the game's pin when set, else the engine's
/// default, else the best one found.
pub fn resolve<'a>(
    manifest: &EngineManifest,
    installs: &'a [Installation],
    pin: Option<&str>,
    preferred: Option<&str>,
) -> Result<&'a Installation, EngineMissing> {
    let missing = |pinned: Option<String>| EngineMissing {
        engine: manifest.id.clone(),
        name: manifest.name.clone(),
        core: None,
        pinned,
    };
    if let Some(pin) = pin.filter(|p| !p.is_empty()) {
        return installs.iter().find(|i| i.id() == pin).ok_or_else(|| {
            missing(Some(
                pin.strip_prefix("managed:").unwrap_or(pin).to_string(),
            ))
        });
    }
    preferred
        .and_then(|p| installs.iter().find(|i| i.id() == p))
        .or_else(|| installs.first())
        .ok_or_else(|| missing(None))
}

/// A game an engine plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameFile {
    /// The file to open (a ROM, a disc's `.cue`/`.m3u`, a DOS program) or,
    /// for folder games, the game's folder.
    pub path: PathBuf,
    pub system: String,
    /// The game's name in the library.
    pub title: String,
    /// A folder holding this game's updates and DLC, for an engine that reads
    /// them from a folder it is told about (Eden).
    pub content_dir: Option<PathBuf>,
    /// The name of the game's own save folder, for engines that take one on
    /// their command line ([`crate::saves::SaveSpec::LaunchArg`]). Only
    /// stores that sync saves set it; other games keep the engine's default.
    pub saves_key: Option<String>,
}

/// Everything [`command`] needs.
pub struct LaunchInput<'a> {
    pub manifest: &'a EngineManifest,
    pub installation: &'a Installation,
    pub game: &'a GameFile,
    /// The libretro core, for RetroArch.
    pub core: Option<&'a str>,
    /// Option values (see [`EngineManifest::option_values`]).
    pub values: &'a BTreeMap<String, Value>,
    pub bios: &'a BiosIndex,
    /// Use the engine's own settings instead of the ones Irori manages.
    pub own_settings: bool,
    /// A save state to start from.
    pub state: Option<&'a SaveState>,
}

/// The core a launch runs: the one that made `state` (a state only loads in
/// its own core), else `chosen`.
pub(crate) fn core_for<'a>(
    chosen: Option<&'a str>,
    state: Option<&'a SaveState>,
) -> Option<&'a str> {
    state.and_then(|s| s.core.as_deref()).or(chosen)
}

const HARDCORE_NO_STATES: &str = "Save states are off while RetroAchievements hardcore mode is on, so this game can't continue from one";

/// A state deleted since it was listed fails before launch, naming the game.
fn ensure_state_exists(game: &GameFile, state: &SaveState) -> Result<()> {
    if !state.path.is_file() {
        bail!(
            "The save state of {} is gone, so it can't continue from it",
            game.path
                .file_stem()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        );
    }
    Ok(())
}

/// Build the command. Blocking: links files and writes settings.
pub fn command(input: &LaunchInput) -> Result<CommandSpec> {
    command_in(input, &crate::settings_files::Roots::current())
}

/// [`command`] with the folders emulators keep their settings in.
fn command_in(input: &LaunchInput, roots: &crate::settings_files::Roots) -> Result<CommandSpec> {
    let LaunchInput {
        manifest,
        installation,
        game,
        core,
        values,
        bios,
        own_settings,
        state,
    } = *input;
    let core = core_for(core, state);
    let os = Os::current();
    let rom_dir = if game.path.is_dir() {
        game.path.clone()
    } else {
        game.path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    };
    let home = crate::dirs::home(&manifest.id);
    let engine_dir = crate::folders::engine_dir(installation);
    let Folders {
        data: data_dir,
        config: config_dir,
    } = crate::folders::folders(manifest, installation);
    let (flatpak_app_root, ..) = flatpak_sandbox_dirs(installation, &user_home());
    let vars =
        Vars::new(manifest, installation, data_dir.as_deref()).with_game(&game.path, &rom_dir);

    // Folders the Flatpak sandbox must see (read-write and read-only).
    let mut shared_rw: Vec<PathBuf> = vec![rom_dir.clone()];
    let mut shared_ro: Vec<PathBuf> = Vec::new();
    let system = crate::systems::get(&game.system)
        .with_context(|| format!("Irori does not know the system {}", game.system))?;

    let mut args: Vec<OsString> = Vec::new();
    match manifest.kind {
        EngineKind::Retroarch => {
            let core = core.context("RetroArch needs a core for this system")?;
            let core_path =
                crate::retroarch::installed_core(core).ok_or_else(|| EngineMissing {
                    engine: manifest.id.clone(),
                    name: manifest.name.clone(),
                    core: Some(core.to_string()),
                    pinned: None,
                })?;
            let report = crate::bios::link_with_layout(
                system,
                bios,
                &crate::dirs::system(),
                &manifest.bios_layout,
            )?;
            let config = home.join("retroarch.cfg");
            let settings = crate::retroarch::managed_settings(values);
            if own_settings {
                // Only what Irori must decide: where BIOS files and cores are.
                let essentials: Vec<_> = settings
                    .into_iter()
                    .filter(|(k, _)| matches!(*k, "system_directory" | "libretro_directory"))
                    .collect();
                let append = home.join("irori-append.cfg");
                crate::retroarch::write_config(&append, &essentials)?;
                args.extend(["--appendconfig".into(), append.into_os_string()]);
            } else {
                let mut settings = settings;
                let look = crate::look::chosen(values).map(|look| {
                    crate::retroarch::look::for_launch(look, installation, values, &config)
                });
                if let Some(look) = &look {
                    settings.extend(look.settings.iter().cloned());
                }
                crate::retroarch::write_config(&config, &settings)?;
                if let Some(core) = manifest.core(core) {
                    crate::retroarch::write_core_options(core)?;
                }
                args.extend(["--config".into(), config.clone().into_os_string()]);
                if let Some(shader) = look.and_then(|look| look.shader) {
                    args.extend(["--set-shader".into(), shader.into_os_string()]);
                }
            }
            args.extend(["-L".into(), core_path.clone().into_os_string()]);
            if let Some(state) = state {
                let settings_file = if own_settings {
                    crate::retroarch::user_config()
                } else {
                    Some(config.clone())
                };
                if settings_file
                    .as_deref()
                    .is_some_and(crate::retroarch::hardcore_enabled)
                {
                    bail!(HARDCORE_NO_STATES);
                }
                ensure_state_exists(game, state)?;
                args.extend(["--entryslot".into(), state.slot.to_string().into()]);
            }
            shared_rw.extend([
                home.clone(),
                crate::dirs::system(),
                crate::retroarch::cores_dir(),
            ]);
            shared_ro.extend(report.source_dirs);
        }
        _ => {
            let portable_args = crate::portable::prepare(
                manifest,
                installation,
                &engine_dir,
                &home,
                own_settings,
                os,
            )?;
            args.extend(portable_args);
            if let Some(dir) = resolve_bios_dir(manifest, installation, os, &vars) {
                let report =
                    crate::bios::link_with_layout(system, bios, &dir, &manifest.bios_layout)?;
                if installation.origin == Origin::Flatpak && report.linked > 0 {
                    if flatpak_app_root
                        .as_deref()
                        .is_none_or(|root| !dir.starts_with(root))
                    {
                        shared_rw.push(dir);
                    }
                    shared_ro.extend(report.source_dirs);
                }
            }
            if !own_settings && manifest.id == "pcsx2" {
                let pcsx2 = match installation.origin {
                    Origin::Flatpak => CommandSpec::new("flatpak").arg("run").arg(
                        installation
                            .flatpak
                            .clone()
                            .context("the Flatpak has no application id")?,
                    ),
                    _ => CommandSpec::new(program_of(&installation.program)?),
                };
                let ini =
                    crate::settings_files::pcsx2_root(installation, roots).join("inis/PCSX2.ini");
                // Before anything else writes there. Without it the game
                // still starts, after PCSX2's setup wizard.
                if let Err(e) = crate::pcsx2_defaults::prepare(pcsx2, &ini) {
                    tracing::warn!("PCSX2 default settings: {e:#}");
                }
            }
            // Kept in place while the user wants it: the engine may have
            // rewritten its settings since.
            if !own_settings && crate::saves::setup_decision(manifest) == Some(true) {
                crate::saves::apply_setup(manifest, installation)?;
            }
            if let (Some(spec), Some(dir)) = (&manifest.content_folder, &config_dir) {
                let marker = crate::dirs::home(&manifest.id).join("content-folder");
                if let Err(e) =
                    crate::content::sync(spec, dir, &marker, game.content_dir.as_deref())
                {
                    tracing::warn!("{} updates and DLC folder: {e:#}", manifest.name);
                }
            }
            if let (Some(spec), Some(dir)) = (&manifest.firmware, &data_dir)
                && let Err(e) = crate::firmware::install(spec, &bios.root, dir)
            {
                // The game may still start (the emulator has its own
                // firmware install); the log says why Irori's didn't.
                tracing::warn!("{} firmware: {e:#}", manifest.name);
            }
            if !own_settings
                && let (Some(spec), Some(look)) = (&manifest.look, crate::look::chosen(values))
                && let Some(keys) = spec.presets.get(&look)
                && let Some(dir) =
                    crate::settings_files::settings_dir(&manifest.id, installation, roots)
            {
                let ini = dir.join(&spec.ini);
                let pairs: Vec<(&str, String)> =
                    keys.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
                // The engine's folder may not be writable (Program Files);
                // the game still starts, just not with the Look.
                for section in &spec.sections {
                    if let Err(e) = crate::cheevos::update_ini(&ini, section, &pairs) {
                        tracing::warn!("{} look: {e:#}", manifest.name);
                    }
                }
            }
            if !own_settings && manifest.id == "pcsx2" {
                let ini =
                    crate::settings_files::pcsx2_root(installation, roots).join("inis/PCSX2.ini");
                // Like the Look: the game still starts without them.
                if let Err(e) = crate::pcsx2_usb::configure(&ini, &game.title) {
                    tracing::warn!("PCSX2 USB accessories: {e:#}");
                }
            }
        }
    }

    // An option limited to other hosts doesn't apply here: neither branch of
    // its condition is taken (DeSmuME's full-screen flag exists on Windows
    // only, and its Linux build refuses unknown flags).
    let applicable: BTreeMap<String, Value> = values
        .iter()
        .filter(|(id, _)| {
            manifest.option(id).is_none_or(|o| {
                o.visible_when.hosts.is_empty() || o.visible_when.hosts.contains(&os)
            })
        })
        .map(|(id, v)| (id.clone(), v.clone()))
        .collect();
    if let (Some(crate::saves::SaveSpec::LaunchArg { args: save_args }), Some(key)) =
        (&manifest.saves, &game.saves_key)
    {
        let dir = crate::saves::game_dir(&manifest.id, key);
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let save_dir = dir.display().to_string();
        for arg in save_args {
            let arg = vars.expand(arg).replace("{save_dir}", &save_dir);
            // The engine may not make the folders it is told to use.
            if let Some(folder) = arg
                .strip_prefix(save_dir.as_str())
                .map(|rest| dir.join(rest.trim_start_matches(['/', '\\'])))
            {
                std::fs::create_dir_all(&folder)
                    .with_context(|| format!("creating {}", folder.display()))?;
            }
            args.push(arg.into());
        }
        shared_rw.push(dir);
    }
    if let (Some(spec), Some(state)) = (&manifest.states, state) {
        if crate::cheevos::hardcore_enabled(&manifest.id, installation, roots) {
            bail!(HARDCORE_NO_STATES);
        }
        ensure_state_exists(game, state)?;
        let path = state.path.display().to_string();
        args.extend(
            spec.load
                .iter()
                .map(|a| vars.expand(a).replace("{state}", &path).into()),
        );
    }
    expand_args(&manifest.launch.args, &applicable, &vars, &mut args);
    // Vita3K opens installed games by title ID. RomM can also supply a Vita archive.
    if manifest.id == "vita3k"
        && game
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("vpk") || ext.eq_ignore_ascii_case("zip"))
        && let Some(index) = args
            .windows(2)
            .position(|args| args[0] == "--installed-path")
    {
        args.splice(index..index + 2, [game.path.clone().into_os_string()]);
    }
    let has_rom = manifest
        .launch
        .args
        .iter()
        .any(|a| matches!(a, Arg::Plain(s) if s.contains("{rom")));
    match manifest.kind {
        EngineKind::Dosbox => {
            let ext = game
                .path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase());
            if ext.as_deref() == Some("conf") {
                let conf_flag = if manifest.id == "dosbox-x" {
                    "-conf"
                } else {
                    "--conf"
                };
                args.extend([conf_flag.into(), game.path.clone().into_os_string()]);
            } else {
                args.push(game.path.clone().into_os_string());
                if flag(values, "exit_on_quit") && !game.path.is_dir() {
                    args.push("-exit".into());
                }
            }
        }
        EngineKind::Scummvm => {
            args.push(format!("--path={}", rom_dir.display()).into());
            args.push("--auto-detect".into());
        }
        EngineKind::Mame => {
            let machine = game
                .path
                .file_stem()
                .context("the game file has no name")?
                .to_os_string();
            args.extend(["-rompath".into(), rom_dir.clone().into_os_string(), machine]);
        }
        EngineKind::Retroarch | EngineKind::Standalone => {
            if !has_rom {
                args.push(game.path.clone().into_os_string());
            }
        }
        // The converted program is the game; it takes no game file.
        EngineKind::Relinker => {}
    }

    if manifest.kind == EngineKind::Relinker {
        let out = crate::relink::output(&manifest.id, game);
        if !out.program.is_file() {
            bail!("{} has not converted this game yet", manifest.name);
        }
        let mut spec = CommandSpec::new(&out.program).args(args);
        for (k, v) in &manifest.launch.env {
            spec = spec.env(k.clone(), vars.expand(v));
        }
        spec.cwd = Some(out.dir);
        return Ok(spec);
    }

    let mut spec = match installation.origin {
        Origin::Flatpak => {
            let id = installation
                .flatpak
                .clone()
                .context("the Flatpak has no application id")?;
            anyhow::ensure!(
                crate::flatpak::is_valid_app_id(&id),
                "invalid Flatpak application id: {id}"
            );
            let spec = append_flatpak_filesystems(
                CommandSpec::new("flatpak").arg("run"),
                flatpak_app_root.as_deref(),
                &mut shared_rw,
                &mut shared_ro,
            );
            spec.arg(id).args(args)
        }
        _ => CommandSpec::new(program_of(&installation.program)?).args(args),
    };
    for (k, v) in &manifest.launch.env {
        spec = spec.env(k.clone(), vars.expand(v));
    }
    std::fs::create_dir_all(&home).with_context(|| format!("creating {}", home.display()))?;
    spec.cwd = Some(if game.path.is_dir() {
        game.path.clone()
    } else {
        rom_dir
    });
    Ok(spec)
}

fn user_home() -> PathBuf {
    dirs::home_dir().unwrap_or_default()
}

/// The executable of `program`: itself, or the binary of an app bundle.
pub(crate) fn program_of(program: &Path) -> Result<PathBuf> {
    if program.extension().is_some_and(|e| e == "app") {
        if cfg!(target_os = "macos") {
            return irori_core::platform::bundle_executable(program);
        }
        bail!("{} is a macOS app", program.display());
    }
    Ok(program.to_path_buf())
}

fn flag(values: &BTreeMap<String, Value>, id: &str) -> bool {
    values.get(id).and_then(Value::as_bool).unwrap_or(false)
}

/// The placeholders manifest templates expand: `{rom}`, `{rom_dir}`, `{rom_dir_name}`, `{home}`,
/// `{engine_home}`, `{engine_dir}`, `{data_dir}`, `{app_data}`, `{xdg_data}`,
/// `{xdg_config}`, `{flatpak_data}` and `{flatpak_config}`.
pub struct Vars {
    rom: String,
    rom_dir: String,
    rom_dir_name: String,
    home: String,
    engine_home: String,
    engine_dir: String,
    data_dir: String,
    app_data: String,
    xdg_data: String,
    xdg_config: String,
    flatpak_data: String,
    flatpak_config: String,
}

impl Vars {
    /// The placeholders of `installation`, with no game: `{rom}` and
    /// `{rom_dir}` expand to nothing until [`Vars::with_game`]. `data_dir` is
    /// the installation's data folder (see [`crate::folders::folders`]), which
    /// is itself expanded without it, so pass `None` there.
    pub fn new(
        manifest: &EngineManifest,
        installation: &Installation,
        data_dir: Option<&Path>,
    ) -> Self {
        let home = user_home();
        let (_, flatpak_data, flatpak_config) = flatpak_sandbox_dirs(installation, &home);
        let xdg = |var: &str, fallback: &str| {
            std::env::var(var)
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| home.join(fallback).display().to_string())
        };
        Self {
            rom: String::new(),
            rom_dir: String::new(),
            rom_dir_name: String::new(),
            home: home.display().to_string(),
            engine_home: crate::dirs::home(&manifest.id).display().to_string(),
            engine_dir: crate::folders::engine_dir(installation)
                .display()
                .to_string(),
            data_dir: data_dir
                .map(|d| d.display().to_string())
                .unwrap_or_default(),
            app_data: dirs::data_dir().unwrap_or_default().display().to_string(),
            xdg_config: xdg("XDG_CONFIG_HOME", ".config"),
            xdg_data: xdg("XDG_DATA_HOME", ".local/share"),
            flatpak_data,
            flatpak_config,
        }
    }

    /// These placeholders for the game at `rom`, whose folder is `rom_dir`.
    pub fn with_game(mut self, rom: &Path, rom_dir: &Path) -> Self {
        self.rom = rom.display().to_string();
        self.rom_dir = rom_dir.display().to_string();
        self.rom_dir_name = rom_dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self
    }

    /// `s` with every placeholder replaced.
    pub fn expand(&self, s: &str) -> String {
        s.replace("{rom_dir_name}", &self.rom_dir_name)
            .replace("{rom_dir}", &self.rom_dir)
            .replace("{rom}", &self.rom)
            .replace("{engine_home}", &self.engine_home)
            .replace("{engine_dir}", &self.engine_dir)
            .replace("{data_dir}", &self.data_dir)
            .replace("{app_data}", &self.app_data)
            .replace("{flatpak_data}", &self.flatpak_data)
            .replace("{flatpak_config}", &self.flatpak_config)
            .replace("{xdg_data}", &self.xdg_data)
            .replace("{xdg_config}", &self.xdg_config)
            .replace("{home}", &self.home)
    }
}

fn expand_args(
    template: &[Arg],
    values: &BTreeMap<String, Value>,
    vars: &Vars,
    out: &mut Vec<OsString>,
) {
    for arg in template {
        match arg {
            Arg::Plain(s) => {
                let mut text = vars.expand(s);
                for (id, value) in values {
                    let key = format!("{{opt.{id}}}");
                    if text.contains(&key) {
                        let v = match value {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        text = text.replace(&key, &v);
                    }
                }
                out.push(text.into());
            }
            Arg::When { when, args } if flag(values, when) => expand_args(args, values, vars, out),
            Arg::Unless { unless, args }
                if values.contains_key(unless) && !flag(values, unless) =>
            {
                expand_args(args, values, vars, out)
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
