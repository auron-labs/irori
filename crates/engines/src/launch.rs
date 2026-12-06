//! Turning a game file into the command that plays it: pick the engine's
//! installation, link the system's BIOS files where the engine looks, write
//! RetroArch's settings, and expand the manifest's launch template.
//!
//! The result is a plain [`CommandSpec`]; the services layer spawns and
//! tracks it like any other game, so wrappers, playtime, logs and the
//! failed-start sheet all apply.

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
    let vars =
        Vars::new(manifest, installation, data_dir.as_deref()).with_game(&game.path, &rom_dir);

    // Folders the Flatpak sandbox must see.
    let mut shared: Vec<PathBuf> = vec![rom_dir.clone()];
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
            crate::bios::link_into(system, bios, &crate::dirs::system())?;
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
            shared.extend([
                home.clone(),
                crate::dirs::system(),
                crate::retroarch::cores_dir(),
            ]);
            if let Ok(target) = std::fs::canonicalize(bios.root.as_path()) {
                shared.push(target);
            }
        }
        _ => {
            if let Some(template) = manifest.bios_dir.get(os) {
                let dir = PathBuf::from(vars.expand(template));
                if !dir.as_os_str().is_empty()
                    && (installation.origin == Origin::Managed
                        || !template.contains("{engine_dir}"))
                {
                    crate::bios::link_into(system, bios, &dir)?;
                    shared.push(bios.root.clone());
                }
            }
            // PCSX2 must know where its settings go before it writes them.
            sync_portable_marker(manifest, installation, &engine_dir, own_settings)?;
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
        shared.push(dir);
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
                args.extend(["--conf".into(), game.path.clone().into_os_string()]);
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
            let mut spec = CommandSpec::new("flatpak").arg("run");
            shared.sort();
            shared.dedup();
            for dir in shared.iter().filter(|d| !d.as_os_str().is_empty()) {
                spec = spec.arg(format!("--filesystem={}", dir.display()));
            }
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

/// A managed version keeps its settings beside itself (the manifest's
/// portable marker) while Irori manages them, and in the engine's usual
/// place when the user keeps their own.
pub(crate) fn sync_portable_marker(
    manifest: &EngineManifest,
    installation: &Installation,
    engine_dir: &Path,
    own_settings: bool,
) -> Result<()> {
    if installation.origin == Origin::Managed
        && let Some(marker) = manifest.portable_marker.get(Os::current())
    {
        let marker = engine_dir.join(marker);
        if !own_settings && !marker.exists() {
            std::fs::write(&marker, b"")
                .with_context(|| format!("creating {}", marker.display()))?;
        } else if own_settings && marker.exists() {
            let _ = std::fs::remove_file(&marker);
        }
    }
    Ok(())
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
/// `{engine_home}`, `{engine_dir}`, `{data_dir}`, `{app_data}`, `{xdg_data}`
/// and `{xdg_config}`.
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
        let home = dirs::home_dir().unwrap_or_default();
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
mod tests {
    use super::*;

    #[test]
    fn engines_without_a_build_here_say_where_they_run() {
        let _root = crate::test_root("no-build");
        let anyps5 = crate::engine("anyps5").unwrap();
        let mac = Host {
            os: Os::Macos,
            arch: "aarch64",
        };
        let e = EngineUnavailable::no_build(&anyps5, mac).unwrap();
        assert_eq!(
            e.reason,
            Unavailable::NoBuild {
                hosts: vec!["linux-x86_64".into(), "windows-x86_64".into()]
            }
        );
        assert!(e.to_string().contains("runs on linux-x86_64"));
        let linux = Host {
            os: Os::Linux,
            arch: "x86_64",
        };
        assert!(EngineUnavailable::no_build(&anyps5, linux).is_none());
        // MAME is only detected: Irori downloads it nowhere.
        let mame = crate::engine("mame").unwrap();
        let e = EngineUnavailable::no_build(&mame, linux).unwrap();
        assert_eq!(e.reason, Unavailable::NoBuild { hosts: Vec::new() });
    }

    fn installation(engine: &str, origin: Origin, program: &Path) -> Installation {
        Installation {
            engine: engine.into(),
            origin,
            version: (origin == Origin::Managed).then(|| "1.0".to_string()),
            program: program.to_path_buf(),
            flatpak: (origin == Origin::Flatpak).then(|| format!("org.example.{engine}")),
            dir: None,
            size: 0,
        }
    }

    #[test]
    fn eden_gets_keys_and_firmware_from_the_bios_folder() {
        use std::io::Write as _;

        let root = crate::test_root("eden-firmware");
        let bios = root.join("bios");
        std::fs::create_dir_all(bios.join("RomM")).unwrap();
        let keys = bios.join("RomM/prod.keys");
        std::fs::write(&keys, b"master_key_00 = 00").unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        let mut zip = zip::ZipWriter::new(
            std::fs::File::create(bios.join("RomM/Firmware 19.0.1.zip")).unwrap(),
        );
        zip.start_file(
            format!("{id}.nca"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"nca").unwrap();
        zip.finish().unwrap();

        // A `user` folder beside the program is Eden's portable storage.
        let install = root.join("eden-install");
        std::fs::create_dir_all(install.join("user")).unwrap();
        let rom = root.join("Game.nsp");
        std::fs::write(&rom, b"x").unwrap();
        let m = crate::engine("eden").unwrap();
        let mut inst = installation("eden", Origin::Managed, &install.join("Eden.AppImage"));
        inst.dir = Some(install.clone());
        let values = m.option_values(&BTreeMap::new());
        let index = BiosIndex {
            root: bios.clone(),
            files: vec![crate::bios::IndexedFile {
                path: keys.clone(),
                size: 18,
                mtime: 0,
                md5: "00".into(),
            }],
        };
        let zelda = root.join("Zelda");
        command(&LaunchInput {
            manifest: &m,
            installation: &inst,
            game: &GameFile {
                path: rom.clone(),
                system: "switch".into(),
                title: String::new(),
                content_dir: Some(zelda.clone()),
                saves_key: None,
            },
            core: None,
            values: &values,
            bios: &index,
            own_settings: false,
            state: None,
        })
        .unwrap();
        let user = install.join("user");
        // The game's folder of updates and DLC is in Eden's config for this launch.
        let config = std::fs::read_to_string(user.join("config/qt-config.ini")).unwrap();
        assert!(config.contains(&format!(
            "Paths\\external_content_dirs\\1\\path={}",
            zelda.display().to_string().replace('\\', "/")
        )));
        assert_eq!(
            std::fs::read(user.join("keys/prod.keys")).unwrap(),
            b"master_key_00 = 00"
        );
        assert_eq!(
            std::fs::read(user.join(format!("nand/system/Contents/registered/{id}.nca"))).unwrap(),
            b"nca"
        );
    }

    #[test]
    fn resolves_pins_defaults_and_reports_missing_versions() {
        let _ = crate::test_root("resolve");
        let m = crate::engine("duckstation").unwrap();
        let a = installation("duckstation", Origin::Managed, Path::new("/a"));
        let b = installation("duckstation", Origin::System, Path::new("/b"));
        let installs = vec![a, b];
        assert_eq!(
            resolve(&m, &installs, None, None).unwrap().id(),
            "managed:1.0"
        );
        assert_eq!(
            resolve(&m, &installs, None, Some("system")).unwrap().id(),
            "system"
        );
        assert_eq!(
            resolve(&m, &installs, Some("system"), Some("managed:1.0"))
                .unwrap()
                .id(),
            "system"
        );
        let e = resolve(&m, &installs, Some("managed:0.9"), None).unwrap_err();
        assert_eq!(e.pinned.as_deref(), Some("0.9"));
        assert!(e.to_string().contains("DuckStation 0.9"));
        assert!(resolve(&m, &[], None, None).is_err());
    }

    #[test]
    fn standalone_command_follows_the_template() {
        let root = crate::test_root("launch-standalone");
        let rom = root.join("psx/Game (USA).cue");
        std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
        std::fs::write(&rom, b"FILE").unwrap();
        let m = crate::engine("duckstation").unwrap();
        let program = root.join("duckstation");
        let inst = installation("duckstation", Origin::System, &program);
        let values = m.option_values(&BTreeMap::new());
        let spec = command(&LaunchInput {
            manifest: &m,
            installation: &inst,
            game: &GameFile {
                path: rom.clone(),
                system: "psx".into(),
                title: String::new(),
                content_dir: None,
                saves_key: None,
            },
            core: None,
            values: &values,
            bios: &BiosIndex::default(),
            own_settings: false,
            state: None,
        })
        .unwrap();
        assert_eq!(spec.program, program);
        let args: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["-batch", "-fullscreen", "--", rom.to_str().unwrap()]);
        assert_eq!(spec.cwd.as_deref(), rom.parent());

        let mut off = values.clone();
        off.insert("fullscreen".into(), Value::Bool(false));
        let spec = command(&LaunchInput {
            manifest: &m,
            installation: &inst,
            game: &GameFile {
                path: rom.clone(),
                system: "psx".into(),
                title: String::new(),
                content_dir: None,
                saves_key: None,
            },
            core: None,
            values: &off,
            bios: &BiosIndex::default(),
            own_settings: false,
            state: None,
        })
        .unwrap();
        assert!(!spec.args.iter().any(|a| a == "-fullscreen"));
    }

    #[test]
    fn a_standalone_engine_gets_only_the_keys_of_the_looks_preset() {
        let root = crate::test_root("launch-standalone-look");
        let rom = root.join("psx/Game.cue");
        std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
        std::fs::write(&rom, b"FILE").unwrap();
        let mut m = (*crate::engine("duckstation").unwrap()).clone();
        let roots = crate::settings_files::Roots::under(&root, Os::Linux);
        let inst = installation("duckstation", Origin::System, &root.join("bin/duck"));
        let ini = crate::settings_files::settings_dir("duckstation", &inst, &roots)
            .unwrap()
            .join("look.ini");
        std::fs::create_dir_all(ini.parent().unwrap()).unwrap();
        m.look = Some(crate::manifest::LookSpec {
            ini: "look.ini".into(),
            sections: vec!["GPU".into(), "Display".into()],
            presets: BTreeMap::from([
                (
                    crate::Look::Sharp,
                    BTreeMap::from([("Filter".into(), "Nearest".into())]),
                ),
                (
                    crate::Look::Smooth,
                    BTreeMap::from([("Filter".into(), "Bilinear".into())]),
                ),
            ]),
        });
        let launch = |look: Option<&str>, own_settings: bool| {
            let mut values = m.option_values(&BTreeMap::new());
            if let Some(look) = look {
                values.insert(crate::look::OPTION.into(), Value::from(look));
            }
            command_in(
                &LaunchInput {
                    manifest: &m,
                    installation: &inst,
                    game: &GameFile {
                        path: rom.clone(),
                        system: "psx".into(),
                        title: String::new(),
                        content_dir: None,
                        saves_key: None,
                    },
                    core: None,
                    values: &values,
                    bios: &BiosIndex::default(),
                    own_settings,
                    state: None,
                },
                &roots,
            )
            .unwrap();
            std::fs::read_to_string(&ini).unwrap_or_default()
        };

        std::fs::write(&ini, "[Main]\nTheme = dark\n[GPU]\nResolution = 2\n").unwrap();
        // Every section the engine's versions read gets the keys.
        let text = launch(Some("smooth"), false);
        assert_eq!(text.matches("Filter = Bilinear").count(), 2, "{text}");
        assert!(text.contains("[Display]\nFilter = Bilinear"), "{text}");
        assert!(text.contains("Theme = dark"), "{text}");
        assert!(text.contains("Resolution = 2"), "{text}");
        let text = launch(Some("sharp"), false);
        assert_eq!(text.matches("Filter = Nearest").count(), 2, "{text}");
        assert!(!text.contains("Bilinear"), "{text}");

        // Neither the user's own settings, a Look the engine doesn't map, nor
        // no Look at all touch the file.
        for (look, own_settings) in [(Some("smooth"), true), (Some("crt"), false), (None, false)] {
            std::fs::write(&ini, "[GPU]\nFilter = Custom\n").unwrap();
            assert_eq!(
                launch(look, own_settings),
                "[GPU]\nFilter = Custom\n",
                "{look:?} {own_settings}"
            );
        }

        // A settings file that can't be written doesn't stop the game.
        let blocker = root.join("blocker");
        std::fs::write(&blocker, b"file").unwrap();
        let mut blocked = roots.clone();
        blocked.home = blocker.clone();
        let mut values = m.option_values(&BTreeMap::new());
        values.insert(crate::look::OPTION.into(), Value::from("smooth"));
        let spec = command_in(
            &LaunchInput {
                manifest: &m,
                installation: &inst,
                game: &GameFile {
                    path: rom.clone(),
                    system: "psx".into(),
                    title: String::new(),
                    content_dir: None,
                    saves_key: None,
                },
                core: None,
                values: &values,
                bios: &BiosIndex::default(),
                own_settings: false,
                state: None,
            },
            &blocked,
        )
        .unwrap();
        assert!(spec.args.iter().any(|a| a == &rom.as_os_str().to_owned()));
        assert!(blocker.is_file());
    }

    #[test]
    fn a_duckstation_look_lands_in_the_file_retroachievements_sign_in_uses() {
        let root = crate::test_root("launch-duckstation-look-file");
        let rom = root.join("psx/Game.cue");
        std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
        std::fs::write(&rom, b"FILE").unwrap();
        let m = crate::engine("duckstation").unwrap();
        let inst = installation("duckstation", Origin::System, &root.join("bin/duck"));
        let mut values = m.option_values(&BTreeMap::new());
        values.insert(crate::look::OPTION.into(), Value::from("sharp"));
        let mut roots = crate::settings_files::Roots::under(&root, Os::Linux);
        let login = crate::cheevos::Login {
            username: "player".into(),
            token: "TOKEN".into(),
            hardcore: false,
        };
        // The XDG folder is where DuckStation reads when it is set, the
        // Linux data folder otherwise.
        for (xdg_config_set, folder) in [(false, "home/.local/share"), (true, "home/.config")] {
            roots.xdg_config_set = xdg_config_set;
            let file = root.join(folder).join("duckstation/settings.ini");
            command_in(
                &LaunchInput {
                    manifest: &m,
                    installation: &inst,
                    game: &GameFile {
                        path: rom.clone(),
                        system: "psx".into(),
                        title: String::new(),
                        content_dir: None,
                        saves_key: None,
                    },
                    core: None,
                    values: &values,
                    bios: &BiosIndex::default(),
                    own_settings: false,
                    state: None,
                },
                &roots,
            )
            .unwrap();
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(text.contains("Scaling = NearestInteger"), "{text}");

            let crate::cheevos::Outcome::Enabled(signed_in) =
                crate::cheevos::sign_in("duckstation", &inst, &login, &roots).unwrap()
            else {
                panic!("DuckStation is only enabled");
            };
            assert_eq!(signed_in, file);
        }
    }

    #[test]
    fn retroarch_needs_its_core_and_flatpaks_see_the_rom_folder() {
        let _home = crate::retroarch_home_lock();
        let root = crate::test_root("launch-retroarch");
        let rom = root.join("roms/snes/Game.sfc");
        std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
        std::fs::write(&rom, b"x").unwrap();
        let m = crate::engine("retroarch").unwrap();
        let inst = installation("retroarch", Origin::Flatpak, Path::new("flatpak"));
        let values = m.option_values(&BTreeMap::new());
        let game = GameFile {
            path: rom.clone(),
            system: "snes".into(),
            title: String::new(),
            content_dir: None,
            saves_key: None,
        };
        let input = LaunchInput {
            manifest: &m,
            installation: &inst,
            game: &game,
            core: Some("snes9x"),
            values: &values,
            bios: &BiosIndex::default(),
            own_settings: false,
            state: None,
        };
        let err = command(&input).unwrap_err();
        let missing = EngineMissing::of(&err).expect("typed");
        assert_eq!(missing.core.as_deref(), Some("snes9x"));

        let Some(file) = crate::retroarch::core_file("snes9x") else {
            return;
        };
        let cores = crate::retroarch::cores_dir();
        std::fs::create_dir_all(&cores).unwrap();
        std::fs::write(cores.join(file), b"core").unwrap();
        let spec = command(&input).unwrap();
        assert_eq!(spec.program, PathBuf::from("flatpak"));
        let args: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args[0], "run");
        assert!(args.contains(&format!("--filesystem={}", rom.parent().unwrap().display())));
        let id = args
            .iter()
            .position(|a| a == "org.example.retroarch")
            .unwrap();
        assert_eq!(args[id + 1], "--config");
        assert!(args.contains(&"-L".to_string()));
        assert!(args.contains(&"--fullscreen".to_string()));
        assert_eq!(args.last().unwrap(), rom.to_str().unwrap());
        let cfg = std::fs::read_to_string(crate::retroarch::home().join("retroarch.cfg")).unwrap();
        assert!(cfg.contains("system_directory = "));
    }

    #[test]
    fn retroarch_plays_with_the_systems_look_unless_the_user_keeps_their_own_settings() {
        let _home = crate::retroarch_home_lock();
        let root = crate::test_root("launch-retroarch-look");
        let rom = root.join("roms/nes/Game.nes");
        std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
        std::fs::write(&rom, b"x").unwrap();
        let Some(file) = crate::retroarch::core_file("nestopia") else {
            return;
        };
        let cores = crate::retroarch::cores_dir();
        std::fs::create_dir_all(&cores).unwrap();
        std::fs::write(cores.join(file), b"core").unwrap();
        let home = crate::retroarch::home();
        std::fs::create_dir_all(&home).unwrap();
        let cfg = home.join("retroarch.cfg");

        let m = crate::engine("retroarch").unwrap();
        // A Flatpak's shaders are in its sandbox, so the preset is trusted.
        let inst = installation("retroarch", Origin::Flatpak, Path::new("flatpak"));
        let launch = |look: Option<&str>, own_settings: bool| {
            let mut values = m.option_values(
                &[("video_driver".to_string(), Value::from("vulkan"))]
                    .into_iter()
                    .collect(),
            );
            if let Some(look) = look {
                values.insert(crate::look::OPTION.into(), Value::from(look));
            }
            let spec = command(&LaunchInput {
                manifest: &m,
                installation: &inst,
                game: &GameFile {
                    path: rom.clone(),
                    system: "nes".into(),
                    title: String::new(),
                    content_dir: None,
                    saves_key: None,
                },
                core: Some("nestopia"),
                values: &values,
                bios: &BiosIndex::default(),
                own_settings,
                state: None,
            })
            .unwrap();
            spec.args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        let shader_of = |args: &[String]| {
            args.iter()
                .position(|a| a == "--set-shader")
                .map(|i| args[i + 1].clone())
        };
        let cfg_text = || std::fs::read_to_string(&cfg).unwrap();

        // The preset loads, and what the user set in RetroArch survives.
        std::fs::write(&cfg, "menu_driver = \"ozone\"\n").unwrap();
        let args = launch(Some("crt"), false);
        assert_eq!(
            shader_of(&args).as_deref(),
            Some("/app/share/libretro/shaders/shaders_slang/crt/zfast-crt.slangp")
        );
        let id = args
            .iter()
            .position(|a| a == "org.example.retroarch")
            .unwrap();
        assert!(id < args.iter().position(|a| a == "--set-shader").unwrap());
        let text = cfg_text();
        assert!(text.contains("menu_driver = \"ozone\""), "{text}");
        assert!(text.contains("video_shader_enable = \"true\""), "{text}");
        assert!(text.contains("auto_shaders_enable = \"false\""), "{text}");

        // A Look without a shader turns the one left behind off.
        let args = launch(Some("sharp"), false);
        assert_eq!(shader_of(&args), None);
        let text = cfg_text();
        assert!(text.contains("video_shader_enable = \"false\""), "{text}");
        assert!(text.contains("video_scale_integer = \"true\""), "{text}");

        // A system without a Look leaves the settings to RetroArch.
        std::fs::write(&cfg, "video_shader_enable = \"true\"\n").unwrap();
        assert_eq!(shader_of(&launch(None, false)), None);
        let text = cfg_text();
        assert!(text.contains("video_shader_enable = \"true\""), "{text}");
        assert!(!text.contains("video_scale_integer"), "{text}");

        // The user's own settings are theirs: no Look keys, no shader.
        let before = cfg_text();
        let args = launch(Some("crt"), true);
        assert_eq!(shader_of(&args), None);
        assert_eq!(cfg_text(), before);
        let append = std::fs::read_to_string(home.join("irori-append.cfg")).unwrap();
        for key in ["shader", "video_scale_integer", "video_smooth"] {
            assert!(!append.contains(key), "{append}");
        }
    }

    #[test]
    fn retroarch_continues_from_a_state_in_the_core_that_made_it() {
        let _home = crate::retroarch_home_lock();
        let root = crate::test_root("launch-retroarch-state");
        let rom = root.join("roms/gb/Game.gb");
        std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
        std::fs::write(&rom, b"x").unwrap();
        let (Some(gambatte), Some(mgba)) = (
            crate::retroarch::core_file("gambatte"),
            crate::retroarch::core_file("mgba"),
        ) else {
            return;
        };
        let cores = crate::retroarch::cores_dir();
        std::fs::create_dir_all(&cores).unwrap();
        std::fs::write(cores.join(gambatte), b"core").unwrap();
        std::fs::write(cores.join(&mgba), b"core").unwrap();
        let file = root.join("Game.state3");
        std::fs::write(&file, b"state").unwrap();
        let state = SaveState {
            path: file.clone(),
            modified: 1,
            slot: 3,
            thumbnail: None,
            core: Some("mgba".into()),
        };

        let m = crate::engine("retroarch").unwrap();
        let inst = installation("retroarch", Origin::System, Path::new("/usr/bin/retroarch"));
        let values = m.option_values(&BTreeMap::new());
        let game = GameFile {
            path: rom,
            system: "gb".into(),
            title: String::new(),
            content_dir: None,
            saves_key: None,
        };
        let build = |state: Option<&SaveState>| {
            command(&LaunchInput {
                manifest: &m,
                installation: &inst,
                game: &game,
                core: Some("gambatte"),
                values: &values,
                bios: &BiosIndex::default(),
                own_settings: false,
                state,
            })
        };
        let args = |spec: CommandSpec| -> Vec<String> {
            spec.args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };

        let plain = args(build(None).unwrap());
        assert!(!plain.contains(&"--entryslot".to_string()));

        let with_state = args(build(Some(&state)).unwrap());
        let slot = with_state.iter().position(|a| a == "--entryslot").unwrap();
        assert_eq!(with_state[slot + 1], "3");
        let core = with_state.iter().position(|a| a == "-L").unwrap();
        assert!(with_state[core + 1].ends_with(&mgba), "{with_state:?}");

        // A state deleted since it was listed fails before launch, naming the game.
        std::fs::remove_file(&file).unwrap();
        let err = format!("{:#}", build(Some(&state)).unwrap_err());
        assert!(err.contains("Game") && err.contains("gone"), "{err}");

        // Hardcore forbids states, whatever the page showed.
        std::fs::write(&file, b"state").unwrap();
        let cfg = crate::retroarch::home().join("retroarch.cfg");
        crate::retroarch::write_config(&cfg, &[("cheevos_hardcore_mode_enable", "true".into())])
            .unwrap();
        let err = format!("{:#}", build(Some(&state)).unwrap_err());
        assert!(err.contains("hardcore"), "{err}");
        assert!(build(None).is_ok());
    }

    #[test]
    fn duckstation_and_pcsx2_load_the_chosen_state() {
        let root = crate::test_root("launch-standalone-state");
        let state_file = root.join("SLUS-00001_2.sav");
        std::fs::write(&state_file, b"state").unwrap();
        let state = SaveState {
            path: state_file.clone(),
            modified: 1,
            slot: 2,
            thumbnail: None,
            core: None,
        };
        let roots = crate::settings_files::Roots::under(&root, Os::Linux);
        for (engine, system, ext) in [("duckstation", "psx", "cue"), ("pcsx2", "ps2", "iso")] {
            let m = crate::engine(engine).unwrap();
            let inst = installation(engine, Origin::System, &root.join("bin/emu"));
            let values = m.option_values(&BTreeMap::new());
            let rom = root.join(format!("{engine}/Game.{ext}"));
            let game = GameFile {
                path: rom.clone(),
                system: system.into(),
                title: String::new(),
                content_dir: None,
                saves_key: None,
            };
            let build = |state: Option<&SaveState>| {
                command_in(
                    &LaunchInput {
                        manifest: &m,
                        installation: &inst,
                        game: &game,
                        core: None,
                        values: &values,
                        bios: &BiosIndex::default(),
                        own_settings: false,
                        state,
                    },
                    &roots,
                )
                .map(|c| {
                    c.args
                        .iter()
                        .map(|a| a.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                })
            };

            let plain = build(None).unwrap();
            assert!(!plain.contains(&"-statefile".to_string()), "{engine}");

            let with = build(Some(&state)).unwrap();
            let at = with.iter().position(|a| a == "-statefile").unwrap();
            assert_eq!(with[at + 1], state_file.to_str().unwrap(), "{engine}");
            // Options come before `--`, which ends them.
            let end = with.iter().position(|a| a == "--").unwrap();
            assert!(at < end, "{engine}: {with:?}");
            assert_eq!(with[end + 1], rom.to_str().unwrap());

            std::fs::remove_file(&state_file).unwrap();
            let err = format!("{:#}", build(Some(&state)).unwrap_err());
            assert!(
                err.contains("Game") && err.contains("gone"),
                "{engine}: {err}"
            );
            std::fs::write(&state_file, b"state").unwrap();

            // Hardcore in the engine's own settings forbids states.
            let login = crate::cheevos::Login {
                username: "player".into(),
                token: "T".into(),
                hardcore: true,
            };
            crate::cheevos::sign_in(engine, &inst, &login, &roots).unwrap();
            let err = format!("{:#}", build(Some(&state)).unwrap_err());
            assert!(err.contains("hardcore"), "{engine}: {err}");
            assert!(build(None).is_ok(), "{engine}");
        }
    }

    #[test]
    fn dosbox_runs_the_program_and_scummvm_detects_the_folder() {
        let root = crate::test_root("launch-folders");
        let game = root.join("dos/KEEN");
        std::fs::create_dir_all(&game).unwrap();
        let exe = game.join("KEEN1.EXE");
        std::fs::write(&exe, b"MZ").unwrap();
        let m = crate::engine("dosbox-staging").unwrap();
        let inst = installation(
            "dosbox-staging",
            Origin::System,
            Path::new("/usr/bin/dosbox"),
        );
        let values = m.option_values(&BTreeMap::new());
        let spec = command(&LaunchInput {
            manifest: &m,
            installation: &inst,
            game: &GameFile {
                path: exe.clone(),
                system: "dos".into(),
                title: String::new(),
                content_dir: None,
                saves_key: None,
            },
            core: None,
            values: &values,
            bios: &BiosIndex::default(),
            own_settings: false,
            state: None,
        })
        .unwrap();
        let args: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["--fullscreen", exe.to_str().unwrap(), "-exit"]);

        let m = crate::engine("scummvm").unwrap();
        let inst = installation("scummvm", Origin::System, Path::new("/usr/bin/scummvm"));
        let values = m.option_values(&BTreeMap::new());
        let spec = command(&LaunchInput {
            manifest: &m,
            installation: &inst,
            game: &GameFile {
                path: game.clone(),
                system: "scummvm".into(),
                title: String::new(),
                content_dir: None,
                saves_key: None,
            },
            core: None,
            values: &values,
            bios: &BiosIndex::default(),
            own_settings: false,
            state: None,
        })
        .unwrap();
        let args: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args.last().unwrap(), "--auto-detect");
        assert_eq!(args[args.len() - 2], format!("--path={}", game.display()));
        assert_eq!(spec.cwd.as_deref(), Some(game.as_path()));
    }

    #[test]
    fn doom_source_ports_pass_iwad_and_fullscreen_cvar() {
        let wad = Path::new("/roms/doom/DOOM2.WAD");
        for engine in ["uzdoom", "gzdoom"] {
            assert_eq!(
                args_of(engine, "doom", wad, &[]),
                ["+fullscreen", "1", "-iwad", "/roms/doom/DOOM2.WAD"]
            );
            assert_eq!(
                args_of(engine, "doom", wad, &[("fullscreen", Value::Bool(false))]),
                ["+fullscreen", "0", "-iwad", "/roms/doom/DOOM2.WAD"]
            );
        }
    }

    /// The arguments `engine` gets for `rom` with the options in `set`.
    fn args_of(engine: &str, system: &str, rom: &Path, set: &[(&str, Value)]) -> Vec<String> {
        args_with_saves(engine, system, rom, set, None)
    }

    /// [`args_of`] for a game whose store names its save folder `saves_key`.
    fn args_with_saves(
        engine: &str,
        system: &str,
        rom: &Path,
        set: &[(&str, Value)],
        saves_key: Option<&str>,
    ) -> Vec<String> {
        let m = crate::engine(engine).unwrap();
        let root = crate::test_root(&format!(
            "launch-args-{engine}-{system}-{}",
            saves_key.unwrap_or_default()
        ));
        let inst = installation(engine, Origin::System, &root.join("bin/emu"));
        let set: BTreeMap<String, Value> = set
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let values = m.option_values(&set);
        command_in(
            &LaunchInput {
                manifest: &m,
                installation: &inst,
                game: &GameFile {
                    path: rom.to_path_buf(),
                    system: system.into(),
                    title: String::new(),
                    content_dir: None,
                    saves_key: saves_key.map(str::to_string),
                },
                core: None,
                values: &values,
                bios: &BiosIndex::default(),
                own_settings: false,
                state: None,
            },
            &crate::settings_files::Roots::under(&root, Os::Linux),
        )
        .unwrap()
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
    }

    #[test]
    fn dreamcast_vita_and_switch_engines_follow_their_templates() {
        let root = crate::test_root("launch-dc-vita-switch");
        let gdi = root.join("dreamcast/Shenmue (USA)/Shenmue.gdi");
        let vita = root.join("ux0/app/PCSE00000/eboot.bin");
        let vpk = root.join("psvita/Game.vpk");
        let nsp = root.join("switch/Game [0100000000010000].nsp");
        for file in [&gdi, &vita, &vpk, &nsp] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"x").unwrap();
        }
        assert_eq!(
            args_of("flycast", "dreamcast", &gdi, &[]),
            ["-config", "window:fullscreen=yes", gdi.to_str().unwrap()]
        );
        // Vita3K runs an installed game by its title id, the folder's name;
        // the game is never passed as a path, which would install it again.
        assert_eq!(
            args_of(
                "vita3k",
                "psvita",
                &vita,
                &[("fullscreen", Value::Bool(false))]
            ),
            ["--installed-path", "PCSE00000"]
        );
        assert_eq!(
            args_of(
                "vita3k",
                "psvita",
                &vpk,
                &[("fullscreen", Value::Bool(false))]
            ),
            [vpk.to_str().unwrap()]
        );
        assert_eq!(
            args_of("ryujinx", "switch", &nsp, &[]),
            ["--fullscreen", nsp.to_str().unwrap()]
        );
    }

    #[test]
    fn n64_ds_and_ps1_engines_follow_their_templates() {
        let root = crate::test_root("launch-more-engines");
        let n64 = root.join("n64/Game (USA).z64");
        let nds = root.join("nds/Game.nds");
        let psx = root.join("psx/Game.cue");
        for rom in [&n64, &nds, &psx] {
            std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
            std::fs::write(rom, b"x").unwrap();
        }
        let n64s = n64.to_str().unwrap();

        assert_eq!(
            args_of("gopher64", "n64", &n64, &[]),
            ["--fullscreen", n64s]
        );
        assert_eq!(
            args_of(
                "gopher64",
                "n64",
                &n64,
                &[
                    ("fullscreen", Value::Bool(false)),
                    ("widescreen", Value::Bool(true))
                ]
            ),
            ["--widescreen", n64s]
        );

        assert_eq!(
            args_of("mupen64plus", "n64", &n64, &[]),
            ["--fullscreen", "--noosd", n64s]
        );
        assert_eq!(
            args_of(
                "mupen64plus",
                "n64",
                &n64,
                &[
                    ("fullscreen", Value::Bool(false)),
                    ("onscreen_messages", Value::Bool(true))
                ]
            ),
            ["--windowed", "--osd", n64s]
        );

        assert_eq!(args_of("m64py", "n64", &n64, &[]), [n64s]);

        assert_eq!(
            args_of("epsxe", "psx", &psx, &[]),
            ["-nogui", "-loadbin", psx.to_str().unwrap()]
        );
        assert_eq!(
            args_of("epsxe", "psx", &psx, &[("boot_logo", Value::Bool(true))]),
            ["-nogui", "-slowboot", "-loadbin", psx.to_str().unwrap()]
        );
    }

    #[test]
    fn scummvm_and_mame_get_a_save_folder_of_the_games_own_when_it_syncs() {
        let root = crate::test_root("launch-save-folders");
        let monkey = root.join("scummvm/monkey");
        let pacman = root.join("arcade/pacman.zip");
        std::fs::create_dir_all(&monkey).unwrap();
        std::fs::create_dir_all(pacman.parent().unwrap()).unwrap();
        std::fs::write(&pacman, b"x").unwrap();

        let scummvm = crate::saves::game_dir("scummvm", "romm-16");
        let args = args_with_saves("scummvm", "scummvm", &monkey, &[], Some("romm-16"));
        assert!(
            args.contains(&format!("--savepath={}", scummvm.display())),
            "{args:?}"
        );
        assert!(scummvm.is_dir());
        let mame = crate::saves::game_dir("mame", "romm-17");
        let args = args_with_saves("mame", "arcade", &pacman, &[], Some("romm-17"));
        let at = args.iter().position(|a| a == "-nvram_directory").unwrap();
        assert_eq!(args[at + 1], mame.join("nvram").display().to_string());
        assert!(args.contains(&"-diff_directory".to_string()), "{args:?}");
        assert!(mame.join("diff").is_dir());

        // A game of the ROM library keeps the engine's own folders.
        for (engine, system, game) in [("scummvm", "scummvm", &monkey), ("mame", "arcade", &pacman)]
        {
            let args = args_of(engine, system, game, &[]);
            assert!(
                !args
                    .iter()
                    .any(|a| a.contains("savepath") || a == "-nvram_directory"),
                "{args:?}"
            );
        }
    }

    #[test]
    fn options_of_other_hosts_add_nothing() {
        let root = crate::test_root("launch-host-options");
        let nds = root.join("nds/Game.nds");
        std::fs::create_dir_all(nds.parent().unwrap()).unwrap();
        std::fs::write(&nds, b"x").unwrap();
        let ndss = nds.to_str().unwrap().to_string();
        // DeSmuME's full-screen flag exists only in its Windows build; the
        // Linux build refuses flags it doesn't know.
        let expected: Vec<String> = if Os::current() == Os::Windows {
            vec!["--windowed-fullscreen".into(), ndss]
        } else {
            vec![ndss]
        };
        assert_eq!(args_of("desmume", "nds", &nds, &[]), expected);

        // Neither branch of a condition on an option that doesn't apply.
        let template: Vec<Arg> = serde_json::from_str(
            r#"[{"if": "x", "args": ["--on"]}, {"unless": "x", "args": ["--off"]}, "{rom}"]"#,
        )
        .unwrap();
        let vars = Vars {
            rom: "r".into(),
            rom_dir: String::new(),
            rom_dir_name: String::new(),
            home: String::new(),
            engine_home: String::new(),
            engine_dir: String::new(),
            data_dir: String::new(),
            app_data: String::new(),
            xdg_data: String::new(),
            xdg_config: String::new(),
        };
        let mut out = Vec::new();
        expand_args(&template, &BTreeMap::new(), &vars, &mut out);
        assert_eq!(out, [OsString::from("r")]);
    }
}
