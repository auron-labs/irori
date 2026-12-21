//! Turning a ROM into the [`LaunchPlan`] services run, for every store whose
//! games are ROMs (the ROM library, RomM).
//!
//! The order: the emulator (the game's own choice, else the system's default,
//! else the first recommended one installed), the BIOS files it needs for the
//! system (no emulator download helps without them), a missing RetroArch core
//! installed on the way, the installed version (a pinned one if the game
//! pins it), a converting engine's preparation, then the command.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::process::CommandSpec;
use irori_core::{
    AppSettings, Event, EventBus, GameSettings, LaunchPlan, LaunchRequest, Notice, NoticeLevel,
    OpContext, SaveState,
};

use serde_json::Value;

use crate::launch::{GameFile, LaunchInput};
use crate::{
    BiosMissing, EngineKind, EngineManifest, EngineMissing, EngineRef, EngineUnavailable, Host,
    bios,
};

/// The `/dev/udmabuf` warning is shown once per run.
static UDMABUF_WARNED: AtomicBool = AtomicBool::new(false);

/// The emulator a game of `system` plays with: `chosen` (the game's
/// `iroriEngine`) while Irori knows it, else the system's default in `app`. Blocking.
pub fn choice_for(app: &AppSettings, system: &str, chosen: &str) -> Option<EngineRef> {
    if let Some(c) = EngineRef::parse(chosen).filter(|c| crate::engine(&c.engine).is_some()) {
        return Some(c);
    }
    let state = crate::state::load();
    crate::default_choice(
        system,
        app.system_engines.get(system).map(String::as_str),
        |c| crate::plays_now(c, &state),
    )
}

/// The installation of `manifest` a game plays with: the version `pin`
/// names (an [`crate::Installation::id`]; empty for none), else the one
/// the user prefers, else the best found. Blocking.
pub fn installation_for(manifest: &EngineManifest, pin: &str) -> Result<crate::Installation> {
    let state = crate::state::load();
    let installs = crate::discovery::find(manifest, &state);
    let found = crate::launch::resolve(
        manifest,
        &installs,
        Some(pin),
        state.preferred.get(&manifest.id).map(String::as_str),
    );
    match found {
        Ok(installation) => Ok(installation.clone()),
        // Offering to install an engine Irori can't download here would
        // only fail: say why instead. A Flathub install stays a 1-click offer
        // where Flatpak is available.
        Err(missing) if missing.pinned.is_none() => {
            let host = Host::current();
            if manifest.installable_via_flatpak(host, crate::flatpak::is_available()) {
                Err(missing.into())
            } else {
                Err(match EngineUnavailable::no_build(manifest, host) {
                    Some(unavailable) => unavailable.into(),
                    None => missing.into(),
                })
            }
        }
        Err(missing) => Err(missing.into()),
    }
}

/// The save states Continue offers for `game`, newest first: those of the
/// RetroArch settings Irori manages, of the user's own RetroArch (read only)
/// with "own settings" on, or of an engine whose manifest describes its
/// states. States are hidden while RetroAchievements hardcore is on.
/// Blocking.
pub fn save_states(app: &AppSettings, game: &GameFile, settings: &GameSettings) -> Vec<SaveState> {
    let Some(choice) = choice_for(app, &game.system, &settings.engine) else {
        return Vec::new();
    };
    let Some(manifest) = crate::engine(&choice.engine) else {
        return Vec::new();
    };
    if manifest.kind != EngineKind::Retroarch {
        return standalone_states(&manifest, game, settings);
    }
    if settings.engine_own_settings {
        let config = crate::retroarch::user_config();
        if config
            .as_deref()
            .is_some_and(crate::retroarch::hardcore_enabled)
        {
            return Vec::new();
        }
        return crate::retroarch::list_user_states(
            &manifest,
            &game.system,
            &game.path,
            config.as_deref(),
        );
    }
    if crate::retroarch::hardcore_enabled(&crate::retroarch::home().join("retroarch.cfg")) {
        return Vec::new();
    }
    crate::retroarch::list_states(
        &manifest,
        &game.system,
        &game.path,
        &crate::retroarch::states_dir(),
        true,
    )
}

/// The states of an engine whose manifest describes them, found by the
/// disc's serial. Blocking.
fn standalone_states(
    manifest: &EngineManifest,
    game: &GameFile,
    settings: &GameSettings,
) -> Vec<SaveState> {
    let Some(spec) = &manifest.states else {
        return Vec::new();
    };
    let (Some(serial), Ok(installation)) = (
        crate::states::disc_serial(&game.path),
        installation_for(manifest, &settings.engine_version),
    ) else {
        return Vec::new();
    };
    if crate::cheevos::hardcore_enabled(
        &manifest.id,
        &installation,
        &crate::settings_files::Roots::current(),
    ) {
        return Vec::new();
    }
    let Some(data_dir) = crate::folders::folders(manifest, &installation).data else {
        return Vec::new();
    };
    let vars = crate::launch::Vars::new(manifest, &installation, Some(&data_dir));
    crate::states::list(spec, Path::new(&vars.expand(&spec.dir)), &serial)
}

/// The BIOS files found in `roots`, scanned again when the folders changed or
/// the last scan is old. With `check`, fails with [`BiosMissing`] when
/// `manifest` lacks a file it needs for the system. Blocking.
fn bios_index(
    system: &str,
    manifest: &EngineManifest,
    roots: &[PathBuf],
    preferred_root: Option<&Path>,
    check: bool,
) -> Result<bios::BiosIndex> {
    let mut index = bios::cached_index();
    // Prefer files inside the system's own BIOS folder when both a
    // per-system folder and the shared folder contain matching files.
    let prefer_own_folder = |index: &mut bios::BiosIndex| {
        if let Some(pref) = preferred_root {
            irori_core::util::sort_by_key(&mut index.files, |f| !f.path.starts_with(pref));
        }
    };
    let rescan = index.all_roots() != roots || index.is_stale();
    if rescan {
        index = bios::scan_roots(roots, &index)?;
    }
    prefer_own_folder(&mut index);
    if !check {
        return Ok(index);
    }
    let system = crate::systems::get(system).context("unknown system")?;
    if let Err(missing) = BiosMissing::check_for_engine(system, manifest, &index) {
        if rescan {
            return Err(missing.into());
        }
        // The file may have been added since the last scan.
        index = bios::scan_roots(roots, &index)?;
        prefer_own_folder(&mut index);
        BiosMissing::check_for_engine(system, manifest, &index)?;
    }
    Ok(index)
}

/// Builds the emulator's command for a game: the default passes `game` to
/// `build` unchanged. A store whose games need their own preparation (eXo
/// collections) may change the file the emulator opens and adjust the
/// command. Runs blocking.
pub type Prepare = Box<
    dyn FnOnce(
            &EngineManifest,
            &BTreeMap<String, Value>,
            GameFile,
            &dyn Fn(&GameFile) -> Result<CommandSpec>,
        ) -> Result<CommandSpec>
        + Send,
>;

/// The plan that plays `game` with the emulator its settings choose, the
/// command built through `prepare` when given. Installing a RetroArch core
/// emits [`Event::EnginesChanged`]; first-time hints go to `bus` as notices.
pub async fn launch_plan(
    bus: &EventBus,
    app: std::sync::Arc<AppSettings>,
    game: GameFile,
    request: &LaunchRequest,
    ctx: &OpContext,
    prepare: Option<Prepare>,
) -> Result<LaunchPlan> {
    let system = crate::systems::get(&game.system)
        .with_context(|| format!("Irori does not know the system {}", game.system))?;
    let settings = request.settings.clone();

    let (sys, chosen) = (game.system.clone(), settings.engine.clone());
    let choose_app = app.clone();
    let choice = irori_core::task::spawn_blocking(move || choice_for(&choose_app, &sys, &chosen))
        .await
        .context("choosing the emulator stopped")?;
    let choice = choice.with_context(|| format!("No emulator plays {} games", system.name))?;
    let manifest = crate::engine(&choice.engine)
        .with_context(|| format!("Irori does not know the emulator {}", choice.engine))?;

    let own_settings = settings.engine_own_settings;
    let bios_roots = bios::roots(&app);
    let preferred_root = app
        .system_bios_folders
        .get(&game.system)
        .filter(|s| !s.trim().is_empty())
        .map(|s| irori_core::paths::expand_home(s));
    let (m, pin) = (manifest.clone(), settings.engine_version.clone());
    let (sys_id, roots, preferred) = (
        game.system.clone(),
        bios_roots.clone(),
        preferred_root.clone(),
    );
    let installation = irori_core::task::spawn_blocking(move || -> Result<_> {
        installation_for(&m, &pin).map_err(|missing| {
            // Report missing BIOS files first when the emulator can simply be
            // installed, so the files are asked for once, before the install.
            let installable = missing
                .downcast_ref::<EngineMissing>()
                .is_some_and(|e| e.pinned.is_none());
            let needs_bios = !own_settings
                && !m.custom
                && (m.kind == EngineKind::Retroarch
                    || m.bios_dir.get(crate::Os::current()).is_some());
            if installable && needs_bios {
                match bios_index(&sys_id, &m, &roots, preferred.as_deref(), true) {
                    Err(e) if e.is::<BiosMissing>() => return e,
                    _ => {}
                }
            }
            missing
        })
    })
    .await
    .context("finding the emulator stopped")??;

    // Only gate on BIOS when Irori manages the emulator's BIOS folder:
    // external emulators and `own_settings` handle their own.
    let check_bios = crate::launch::should_check_bios(
        &manifest,
        &installation,
        own_settings,
        crate::Os::current(),
    );
    let (sys_id, manifest_for_bios) = (game.system.clone(), manifest.clone());
    let index = irori_core::task::spawn_blocking(move || {
        bios_index(
            &sys_id,
            &manifest_for_bios,
            &bios_roots,
            preferred_root.as_deref(),
            check_bios,
        )
    })
    .await
    .context("checking BIOS files stopped")??;

    // RetroArch cores are small: fetch a missing one on the way, unless the
    // RetroArch in use already has it in its own cores folder. A state only
    // loads in the core that made it.
    let core_choice =
        crate::launch::core_for(choice.core.as_deref(), request.state.as_ref()).map(str::to_string);
    if let Some(core) = &core_choice {
        let (name, used) = (core.clone(), installation.clone());
        let missing_core = irori_core::task::spawn_blocking(move || {
            crate::retroarch::core_for(&name, &used).is_none()
        })
        .await
        .context("checking emulator core stopped")?;
        if missing_core {
            (ctx.step)("Installing the emulator core");
            let installed = crate::retroarch::install_core(core, ctx).await;
            if !matches!(installed, Ok(Some(_))) {
                let missing = EngineMissing {
                    engine: manifest.id.clone(),
                    name: manifest.name.clone(),
                    core: Some(core.clone()),
                    pinned: None,
                };
                return Err(match installed {
                    Err(e) => anyhow::Error::new(missing).context(format!("{e:#}")),
                    _ => missing.into(),
                });
            }
            bus.emit(Event::EnginesChanged);
        }
    }

    let (m, values_set) = (
        manifest.clone(),
        settings
            .engine_options
            .get(&manifest.id)
            .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default(),
    );
    let (system_id, game_look) = (game.system.clone(), settings.look.clone());
    let state = request.state.clone();

    if manifest.kind == EngineKind::Relinker {
        if crate::relink::udmabuf_denied() && !UDMABUF_WARNED.swap(true, Ordering::Relaxed) {
            bus.notice(
                Notice::new(
                    NoticeLevel::Warning,
                    format!(
                        "{}: this account can't use /dev/udmabuf, so games may run slowly. Add yourself to the group that owns it (often kvm) and sign in again.",
                        manifest.name
                    ),
                )
                .keys(
                    "shell.notice.udmabuf",
                    None,
                    &[("engine", &manifest.name)],
                ),
            );
        }
        if crate::relink::prepare(&manifest, &installation, &game, ctx)
            .await?
            .is_none()
        {
            bail!("The game's conversion was stopped");
        }
    }

    let is_flatpak = installation.origin == crate::Origin::Flatpak;
    let (command, first_time) = irori_core::task::spawn_blocking(move || -> Result<_> {
        let values = launch_values(&m, &values_set, &app, &system_id, &game_look);
        let build = |game: &GameFile| {
            crate::launch::command(&LaunchInput {
                manifest: &m,
                installation: &installation,
                game,
                core: core_choice.as_deref(),
                values: &values,
                bios: &index,
                own_settings,
                state: state.as_ref(),
            })
        };
        let command = match prepare {
            Some(prepare) => prepare(&m, &values, game, &build)?,
            None => build(&game)?,
        };
        let first = crate::state::update(|s| s.hotkey_shown.insert(m.id.clone())).unwrap_or(false);
        Ok((command, first))
    })
    .await
    .context("preparing the emulator stopped")??;
    if first_time && !manifest.exit_hotkey.is_empty() {
        bus.notice(
            Notice::new(
                NoticeLevel::Info,
                format!(
                    "{}: to leave a game, {}",
                    manifest.name, manifest.exit_hotkey
                ),
            )
            .keys(
                "shell.notice.exit_hotkey",
                None,
                &[("engine", &manifest.name), ("keys", &manifest.exit_hotkey)],
            ),
        );
    }
    let env = &request.environment;
    let mut command = command
        .envs(env.env.clone())
        .env_removes(env.env_remove.clone())
        .args(request.extra_args.clone());
    let wrappers = if is_flatpak {
        apply_hud_to_flatpak_launch(&mut command, env)
    } else {
        env.wrappers.clone()
    };
    Ok(LaunchPlan {
        command: command.wrapped(&wrappers),
        track_wineserver: false,
        watch: None,
    })
}

/// The option values a launch of `manifest` reads: the options the user set
/// (`set`) over the defaults, plus the Look the game plays with (see
/// [`crate::look::look_for`] among those `manifest` offers; `game_look` is
/// empty when unset).
fn launch_values(
    manifest: &EngineManifest,
    set: &BTreeMap<String, Value>,
    app: &AppSettings,
    system: &str,
    game_look: &str,
) -> BTreeMap<String, Value> {
    let mut values = manifest.option_values(set);
    let offered = crate::look::offered(manifest, system);
    if let Some(look) = crate::look::look_for(app, system, &offered, game_look) {
        values.insert(crate::look::OPTION.into(), Value::from(look.as_str()));
    }
    values
}

fn is_flatpak_hud_var(key: &str) -> bool {
    key.starts_with("MANGOHUD") || key == "DISABLE_MANGOHUD"
}

fn is_mangohud_wrapper(wrapper: &[String]) -> bool {
    wrapper
        .first()
        .and_then(|bin| Path::new(bin).file_name())
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "mangohud")
}

/// Format a multi-line `MangoHud.conf` body for inline `MANGOHUD_CONFIG`
/// (`fps_value=30,60` -> `fps_value=30+60`).
fn format_inline_mangohud_config(conf: &str) -> String {
    conf.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.replace(',', "+"))
        .collect::<Vec<_>>()
        .join(",")
}

/// For `Origin::Flatpak` launches (`flatpak run ... <AppId>`), strip any outer
/// `mangohud` wrapper and inject `--filesystem=<mangohud_dir>:ro`,
/// `--unset-env=<K>`, and `--env=<K>=<V>` immediately after `"run"` and
/// strictly before the Flatpak App ID.
fn apply_hud_to_flatpak_launch(
    command: &mut irori_core::process::CommandSpec,
    env: &irori_core::LaunchEnvironment,
) -> Vec<Vec<String>> {
    let wrappers: Vec<Vec<String>> = env
        .wrappers
        .iter()
        .filter(|w| !is_mangohud_wrapper(w))
        .cloned()
        .collect();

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
    if !is_flatpak || !is_run {
        return wrappers;
    }

    let mut injected: Vec<std::ffi::OsString> = Vec::new();
    let mut ro_dirs: Vec<&Path> = Vec::new();
    for key in ["MANGOHUD_CONFIGFILE", "MANGOHUD_PRESETSFILE"] {
        if let Some(file) = env.env.get(key)
            && let Some(dir) = Path::new(file)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            && !ro_dirs.contains(&dir)
        {
            ro_dirs.push(dir);
            injected.push(format!("--filesystem={}:ro", dir.display()).into());
        }
    }
    if ro_dirs.is_empty() && env.env.get("MANGOHUD").is_some_and(|v| v == "1") {
        injected.push("--filesystem=xdg-config/MangoHud:ro".into());
    }
    for key in &env.env_remove {
        if is_flatpak_hud_var(key) {
            injected.push(format!("--unset-env={key}").into());
        }
    }
    for (key, val) in &env.env {
        if is_flatpak_hud_var(key) {
            let effective = if key == "MANGOHUD_CONFIG" && val.contains('\n') {
                format_inline_mangohud_config(val)
            } else {
                val.clone()
            };
            injected.push(format!("--env={key}={effective}").into());
        }
    }
    if !injected.is_empty() {
        command.args.splice(1..1, injected);
    }
    wrappers
}

#[cfg(test)]
mod flatpak_hud_tests {
    use std::path::PathBuf;

    use super::*;
    use irori_core::LaunchEnvironment;
    use irori_core::process::CommandSpec;

    #[test]
    fn flatpak_launch_injects_hud_flags_before_app_id_and_strips_outer_mangohud() {
        let mut env = LaunchEnvironment::default();
        env.env.insert("MANGOHUD".into(), "1".into());
        env.env.insert(
            "MANGOHUD_CONFIGFILE".into(),
            "/home/u/.local/state/irori/mangohud/emulation-snes.conf".into(),
        );
        env.env.insert(
            "MANGOHUD_PRESETSFILE".into(),
            "/home/u/.local/share/irori/mangohud/global_presets.conf".into(),
        );
        env.env_remove.push("MANGOHUD_CONFIG".into());
        env.env_remove.push("DISABLE_MANGOHUD".into());
        env.wrappers = vec![
            vec!["/usr/bin/mangohud".into(), "--dlsym".into()],
            vec!["/usr/bin/gamemoderun".into()],
        ];

        let mut spec = CommandSpec::new("flatpak").args([
            "run",
            "--filesystem=/roms",
            "org.libretro.RetroArch",
            "--fullscreen",
            "/roms/game.sfc",
        ]);

        let wrappers = apply_hud_to_flatpak_launch(&mut spec, &env);
        assert_eq!(wrappers, vec![vec!["/usr/bin/gamemoderun"]]);

        let wrapped = spec.wrapped(&wrappers);
        assert_eq!(wrapped.program, PathBuf::from("/usr/bin/gamemoderun"));

        let args: Vec<String> = wrapped
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let run_idx = args.iter().position(|a| a == "run").unwrap();
        let app_idx = args
            .iter()
            .position(|a| a == "org.libretro.RetroArch")
            .unwrap();
        let state_fs_idx = args
            .iter()
            .position(|a| a == "--filesystem=/home/u/.local/state/irori/mangohud:ro")
            .unwrap();
        let data_fs_idx = args
            .iter()
            .position(|a| a == "--filesystem=/home/u/.local/share/irori/mangohud:ro")
            .unwrap();
        let env_idx = args.iter().position(|a| a == "--env=MANGOHUD=1").unwrap();
        let cfg_idx = args
            .iter()
            .position(|a| {
                a == "--env=MANGOHUD_CONFIGFILE=/home/u/.local/state/irori/mangohud/emulation-snes.conf"
            })
            .unwrap();
        let presets_idx = args
            .iter()
            .position(|a| {
                a == "--env=MANGOHUD_PRESETSFILE=/home/u/.local/share/irori/mangohud/global_presets.conf"
            })
            .unwrap();
        let unset_idx = args
            .iter()
            .position(|a| a == "--unset-env=DISABLE_MANGOHUD")
            .unwrap();

        assert!(run_idx < state_fs_idx && state_fs_idx < app_idx);
        assert!(run_idx < data_fs_idx && data_fs_idx < app_idx);
        assert!(run_idx < env_idx && env_idx < app_idx);
        assert!(run_idx < cfg_idx && cfg_idx < app_idx);
        assert!(run_idx < presets_idx && presets_idx < app_idx);
        assert!(run_idx < unset_idx && unset_idx < app_idx);
    }

    #[test]
    fn flatpak_launch_mounts_user_mangohud_config_when_no_configfile_set() {
        let mut env = LaunchEnvironment::default();
        env.env.insert("MANGOHUD".into(), "1".into());
        env.env_remove.push("DISABLE_MANGOHUD".into());
        env.wrappers = vec![vec!["/usr/bin/mangohud".into(), "--dlsym".into()]];

        let mut spec = CommandSpec::new("flatpak").args(["run", "org.libretro.RetroArch"]);
        let remaining = apply_hud_to_flatpak_launch(&mut spec, &env);
        assert!(remaining.is_empty());

        let args: Vec<String> = spec
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let run_idx = args.iter().position(|a| a == "run").unwrap();
        let app_idx = args
            .iter()
            .position(|a| a == "org.libretro.RetroArch")
            .unwrap();
        let fs_idx = args
            .iter()
            .position(|a| a == "--filesystem=xdg-config/MangoHud:ro")
            .unwrap();
        let env_idx = args.iter().position(|a| a == "--env=MANGOHUD=1").unwrap();
        assert!(run_idx < fs_idx && fs_idx < app_idx);
        assert!(run_idx < env_idx && env_idx < app_idx);
        assert!(!args.iter().any(|a| a.contains("MANGOHUD_CONFIGFILE")));
    }
}

#[cfg(test)]
mod look_tests {
    use super::*;
    use crate::Installation;
    use crate::bios::BiosIndex;
    use crate::discovery::Origin;

    #[test]
    fn a_games_look_reaches_the_retroarch_config() {
        let _home = crate::retroarch_home_lock();
        let root = crate::test_root("play-look");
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
        let inst = Installation {
            engine: "retroarch".into(),
            origin: Origin::Flatpak,
            version: None,
            program: "flatpak".into(),
            flatpak: Some("org.example.retroarch".into()),
            dir: None,
            size: 0,
        };
        let mut app = AppSettings::default();
        let set = BTreeMap::new();
        // What RetroArch is told to load for a launch of `game_look`.
        let launch = |app: &AppSettings, game_look: &str| {
            let values = launch_values(&m, &set, app, "nes", game_look);
            let spec = crate::launch::command(&LaunchInput {
                manifest: &m,
                installation: &inst,
                game: &GameFile {
                    path: rom.clone(),
                    system: "nes".into(),
                    title: String::new(),
                    content_dir: None,
                    saves_key: None,
                    scummvm: None,
                },
                core: Some("nestopia"),
                values: &values,
                bios: &BiosIndex::default(),
                own_settings: false,
                state: None,
            })
            .unwrap();
            let shaded = spec.args.iter().any(|a| a == "--set-shader");
            let text = std::fs::read_to_string(&cfg).unwrap();
            (values, shaded, text)
        };

        // NES defaults to CRT: scanlines, no smoothing.
        let (values, shaded, text) = launch(&app, "");
        assert_eq!(values[crate::look::OPTION], "crt");
        assert!(shaded);
        assert!(text.contains("video_smooth = \"false\""), "{text}");

        // The system's own choice applies when the game has none.
        app.system_looks.insert("nes".into(), "sharp".into());
        assert_eq!(launch(&app, "").0[crate::look::OPTION], "sharp");

        // The game's Look beats both.
        let (values, shaded, text) = launch(&app, "smooth");
        assert_eq!(values[crate::look::OPTION], "smooth");
        assert!(!shaded);
        assert!(text.contains("video_smooth = \"true\""), "{text}");
    }

    #[test]
    fn only_an_engine_that_maps_the_look_gets_one() {
        let _root = crate::test_root("play-look-values");
        let app = AppSettings::default();
        let mut m = (*crate::engine("melonds").unwrap()).clone();
        let look = |m: &EngineManifest, game_look: &str| {
            launch_values(m, &BTreeMap::new(), &app, "psx", game_look)
                .get(crate::look::OPTION)
                .cloned()
        };
        assert_eq!(m.look, None);
        assert_eq!(look(&m, "smooth"), None);

        m.look = Some(crate::manifest::LookSpec {
            ini: "duckstation.ini".into(),
            sections: vec!["GPU".into()],
            presets: BTreeMap::from([(
                crate::Look::Smooth,
                BTreeMap::from([("Filter".into(), "Bilinear".into())]),
            )]),
        });
        // PlayStation offers Sharp first, but the engine maps only Smooth.
        assert_eq!(look(&m, ""), Some(Value::from("smooth")));
        assert_eq!(look(&m, "sharp"), Some(Value::from("smooth")));
    }
}
