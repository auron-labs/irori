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
    // A detected-only user manifest has no managed download anywhere.
    let detected_only = EngineManifest::parse(
        r#"{
            "id": "custom-detected",
            "name": "Custom",
            "license": "MIT",
            "kind": "standalone",
            "systems": ["nes"],
            "sources": [{ "type": "path", "names": ["custom"] }],
            "binaries": { "linux": ["custom"] },
            "launch": { "args": ["{rom}"] }
        }"#,
    )
    .unwrap();
    let e = EngineUnavailable::no_build(&detected_only, linux).unwrap();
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
    let mut zip =
        zip::ZipWriter::new(std::fs::File::create(bios.join("RomM/Firmware 19.0.1.zip")).unwrap());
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
        version: crate::bios::BIOS_INDEX_VERSION,
        root: bios.clone(),
        roots: vec![bios.clone()],
        files: vec![crate::bios::IndexedFile {
            detected_system: None,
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
            scummvm: None,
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
            scummvm: None,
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
            scummvm: None,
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
                    scummvm: None,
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
                scummvm: None,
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
                    scummvm: None,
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
        scummvm: None,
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
                scummvm: None,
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
        scummvm: None,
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
            scummvm: None,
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
fn a_chosen_retroarch_launches_with_its_own_core_and_settings() {
    let root = crate::test_root("launch-retroarch-own-core");
    let rom = root.join("roms/psx/Game.cue");
    std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
    std::fs::write(&rom, b"x").unwrap();
    let Some(file) = crate::retroarch::core_file("swanstation") else {
        return;
    };
    let portable = root.join("RetroArch");
    std::fs::create_dir_all(portable.join("cores")).unwrap();
    std::fs::create_dir_all(portable.join("system")).unwrap();
    std::fs::write(portable.join("cores").join(&file), b"core").unwrap();
    let m = crate::engine("retroarch").unwrap();
    let inst = installation("retroarch", Origin::Custom, &portable.join("retroarch.exe"));
    let values = m.option_values(&BTreeMap::new());
    let game = GameFile {
        path: rom,
        system: "psx".into(),
        title: String::new(),
        content_dir: None,
        saves_key: None,
        scummvm: None,
    };
    let args_with = |inst: &Installation, own_settings: bool| -> Vec<String> {
        let spec = command(&LaunchInput {
            manifest: &m,
            installation: inst,
            game: &game,
            core: Some("swanstation"),
            values: &values,
            bios: &BiosIndex::default(),
            own_settings,
            state: None,
        })
        .unwrap();
        spec.args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };

    // Irori's settings: its config, with the core and BIOS folder from the user's folder.
    let args = args_with(&inst, false);
    assert!(args.contains(&"--config".to_string()));
    let cfg = std::fs::read_to_string(crate::retroarch::home().join("retroarch.cfg")).unwrap();
    assert!(cfg.contains(&format!(
        "system_directory = \"{}\"",
        portable.join("system").display()
    )));
    assert!(cfg.contains(&format!(
        "libretro_directory = \"{}\"",
        portable.join("cores").display()
    )));
    let core = args.iter().position(|a| a == "-L").unwrap() + 1;
    assert_eq!(
        PathBuf::from(&args[core]),
        portable.join("cores").join(&file)
    );

    // Its own settings: RetroArch keeps its whole config (BIOS folder too).
    let args = args_with(&inst, true);
    assert!(!args.contains(&"--config".to_string()));
    assert!(!args.contains(&"--appendconfig".to_string()));
    assert!(args.contains(&"-L".to_string()));

    // Irori's own RetroArch still gets the BIOS and cores folders it needs.
    let irori_cores = crate::retroarch::cores_dir();
    std::fs::create_dir_all(&irori_cores).unwrap();
    std::fs::write(irori_cores.join(&file), b"core").unwrap();
    let managed = installation(
        "retroarch",
        Origin::Managed,
        &portable.join("retroarch.exe"),
    );
    assert!(args_with(&managed, true).contains(&"--appendconfig".to_string()));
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
            scummvm: None,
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
            scummvm: None,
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
    let _ = crate::test_root("args-of");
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
                scummvm: None,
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
        args_of("lichii", "switch", &nsp, &[]),
        ["-f", "-g", nsp.to_str().unwrap()]
    );
    assert_eq!(
        args_of(
            "lichii",
            "switch2",
            &nsp,
            &[("fullscreen", Value::Bool(false))]
        ),
        ["-g", nsp.to_str().unwrap()]
    );
}

#[test]
fn gopher64_follows_its_option_templates() {
    let root = crate::test_root("launch-more-engines");
    let n64 = root.join("n64/Game (USA).z64");
    std::fs::create_dir_all(n64.parent().unwrap()).unwrap();
    std::fs::write(&n64, b"x").unwrap();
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
    for (engine, system, game) in [("scummvm", "scummvm", &monkey), ("mame", "arcade", &pacman)] {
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
        flatpak_data: String::new(),
        flatpak_config: String::new(),
    };
    let mut out = Vec::new();
    expand_args(&template, &BTreeMap::new(), &vars, &mut out);
    assert_eq!(out, [OsString::from("r")]);
}

#[test]
fn resolves_flatpak_bios_dir_from_explicit_field_and_xdg_remapping() {
    let dir = tempfile::tempdir().unwrap();
    let fake_home = dir.path();
    let inst = installation("flycast", Origin::Flatpak, Path::new("flatpak"));
    let (app_root, flatpak_data, flatpak_config) = flatpak_sandbox_dirs(&inst, fake_home);
    assert_eq!(
        app_root,
        Some(fake_home.join(".var/app/org.example.flycast"))
    );
    let vars = Vars {
        rom: String::new(),
        rom_dir: String::new(),
        rom_dir_name: String::new(),
        home: fake_home.display().to_string(),
        engine_home: String::new(),
        engine_dir: "/opt/engine".into(),
        data_dir: String::new(),
        app_data: String::new(),
        xdg_data: fake_home.join(".local/share").display().to_string(),
        xdg_config: fake_home.join(".config").display().to_string(),
        flatpak_data,
        flatpak_config,
    };

    // 1. Explicit `flatpakBiosDir` wins over `biosDir.linux`.
    let explicit = EngineManifest::parse(
        r#"{
            "id": "flycast",
            "name": "Flycast",
            "license": "GPL-2.0-only",
            "systems": ["naomi"],
            "sources": [{"type": "flatpak", "id": "org.example.flycast"}],
            "biosDir": {"linux": "{xdg_data}/flycast/data"},
            "flatpakBiosDir": "{flatpak_data}/custom/data"
        }"#,
    )
    .unwrap();
    assert_eq!(
        resolve_bios_dir(&explicit, &inst, Os::Linux, &vars),
        Some(fake_home.join(".var/app/org.example.flycast/data/custom/data"))
    );

    // 2. Without `flatpakBiosDir`, `{xdg_data}` and `{home}/.config` remap into sandbox.
    let duck = crate::engine("duckstation").unwrap();
    assert_eq!(
        resolve_bios_dir(&duck, &inst, Os::Linux, &vars),
        Some(fake_home.join(".var/app/org.example.flycast/data/duckstation/bios"))
    );
    let pcsx2 = crate::engine("pcsx2").unwrap();
    assert_eq!(
        resolve_bios_dir(&pcsx2, &inst, Os::Linux, &vars),
        Some(fake_home.join(".var/app/org.example.flycast/config/PCSX2/bios"))
    );

    // 3. Non-Flatpak still resolves to host XDG path.
    let sys_inst = installation("duckstation", Origin::System, Path::new("/usr/bin/ds"));
    assert_eq!(
        resolve_bios_dir(&duck, &sys_inst, Os::Linux, &vars),
        Some(fake_home.join(".local/share/duckstation/bios"))
    );
}

#[test]
fn flatpak_filesystem_grants_stay_minimal_and_preserve_rw_over_ro() {
    let dir = tempfile::tempdir().unwrap();
    let app_root = dir.path().join(".var/app/org.example.Emu");
    let rom_dir = dir.path().join("roms");
    let bios_dir = dir.path().join("bios/psx");
    let sandbox_bios = app_root.join("data/emu/bios");
    for d in [&rom_dir, &bios_dir, &sandbox_bios] {
        std::fs::create_dir_all(d).unwrap();
    }

    let mut rw = vec![rom_dir.clone(), sandbox_bios.clone()];
    // Duplicate rom_dir in RO must NOT downgrade RW to RO; sandbox dir is skipped.
    let mut ro = vec![
        rom_dir.clone(),
        bios_dir.clone(),
        bios_dir.clone(),
        sandbox_bios,
    ];
    let spec = append_flatpak_filesystems(
        CommandSpec::new("flatpak").arg("run"),
        Some(&app_root),
        &mut rw,
        &mut ro,
    );
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        vec![
            "run".to_string(),
            format!("--filesystem={}", rom_dir.display()),
            format!("--filesystem={}:ro", bios_dir.display()),
        ]
    );
}

#[test]
fn flatpak_launch_links_bios_with_layout_and_grants_only_used_source_dir_ro() {
    let root = crate::test_root("launch-flatpak-bios");
    let rom = root.join("roms/naomi/mvc2.zip");
    let bios_used = root.join("bios/naomi");
    let bios_unused = root.join("bios/unused");
    let target_bios = root.join("sandbox-bios");
    for d in [rom.parent().unwrap(), &bios_used, &bios_unused] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&rom, b"PK").unwrap();
    let naomi_bios = bios_used.join("naomi.zip");
    std::fs::write(&naomi_bios, b"PKnaomi").unwrap();
    let index = BiosIndex {
        version: crate::bios::BIOS_INDEX_VERSION,
        root: bios_used.clone(),
        roots: vec![bios_used.clone(), bios_unused.clone()],
        files: vec![crate::bios::IndexedFile {
            path: naomi_bios,
            size: 7,
            mtime: 0,
            md5: "00".into(),
            detected_system: None,
        }],
    };
    let manifest = EngineManifest::parse(
        &serde_json::json!({
            "id": "flycast-test",
            "name": "Flycast Test",
            "license": "GPL-2.0-only",
            "systems": ["naomi"],
            "sources": [{"type": "flatpak", "id": "org.flycast.Flycast"}],
            "flatpakBiosDir": target_bios.display().to_string(),
            "biosLayout": { "ignoreSystemSubdir": true },
            "launch": { "args": ["{rom}"] }
        })
        .to_string(),
    )
    .unwrap();
    let inst = Installation {
        engine: "flycast-test".into(),
        origin: Origin::Flatpak,
        version: None,
        program: PathBuf::from("flatpak"),
        flatpak: Some("org.flycast.Flycast".into()),
        dir: None,
        size: 0,
    };
    let spec = command(&LaunchInput {
        manifest: &manifest,
        installation: &inst,
        game: &GameFile {
            path: rom.clone(),
            system: "naomi".into(),
            title: "mvc2".into(),
            content_dir: None,
            saves_key: None,
            scummvm: None,
        },
        core: None,
        values: &BTreeMap::new(),
        bios: &index,
        own_settings: false,
        state: None,
    })
    .unwrap();
    // Linked directly in target_bios (ignoring RetroArch's `dc` subdir).
    assert!(target_bios.join("naomi.zip").exists());
    assert!(!target_bios.join("dc/naomi.zip").exists());

    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let canon_used = std::fs::canonicalize(&bios_used).unwrap();
    let canon_unused = std::fs::canonicalize(&bios_unused).unwrap();
    assert!(args.contains(&format!("--filesystem={}", rom.parent().unwrap().display())));
    assert!(args.contains(&format!("--filesystem={}", target_bios.display())));
    assert!(args.contains(&format!("--filesystem={}:ro", canon_used.display())));
    assert!(
        !args
            .iter()
            .any(|a| a.contains(&canon_unused.display().to_string())),
        "unused BIOS root must not be shared: {args:?}"
    );
}

#[test]
fn managed_dolphin_passes_isolated_user_dir_arg() {
    let root = crate::test_root("launch-dolphin-portable");
    let rom = root.join("gc/Metroid.iso");
    std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
    std::fs::write(&rom, b"x").unwrap();
    let m = crate::engine("dolphin").unwrap();
    let dir = root.join("managed/dolphin/2509");
    std::fs::create_dir_all(&dir).unwrap();
    let inst = Installation {
        engine: "dolphin".into(),
        origin: Origin::Managed,
        version: Some("2509".into()),
        program: dir.join("dolphin-emu"),
        flatpak: None,
        dir: Some(dir),
        size: 0,
    };
    let values = m.option_values(&BTreeMap::new());
    let spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: rom.clone(),
            system: "gamecube".into(),
            title: String::new(),
            content_dir: None,
            saves_key: None,
            scummvm: None,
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
    let expected_u = format!("--user={}", crate::dirs::home("dolphin").display());
    assert_eq!(args.first().map(String::as_str), Some(expected_u.as_str()));

    // With `own_settings: true`, `--user=` is omitted.
    let own_spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: rom,
            system: "gamecube".into(),
            title: String::new(),
            content_dir: None,
            saves_key: None,
            scummvm: None,
        },
        core: None,
        values: &values,
        bios: &BiosIndex::default(),
        own_settings: true,
        state: None,
    })
    .unwrap();
    assert!(
        !own_spec
            .args
            .iter()
            .any(|a| a.to_string_lossy().starts_with("--user="))
    );
}

#[test]
fn should_check_bios_gates_only_managed_engines_with_managed_bios() {
    let _ = crate::test_root("should-check-bios");
    let pcsx2 = crate::engine("pcsx2").unwrap();
    let rpcs3 = crate::engine("rpcs3").unwrap();
    let retroarch = crate::engine("retroarch").unwrap();
    let managed_pcsx2 = installation("pcsx2", Origin::Managed, Path::new("/opt/pcsx2-qt.exe"));
    let custom_pcsx2 = installation(
        "pcsx2",
        Origin::Custom,
        Path::new("C:\\PCSX2\\pcsx2-qt.exe"),
    );
    let win_pcsx2 = installation(
        "pcsx2",
        Origin::Windows,
        Path::new("C:\\PCSX2\\pcsx2-qt.exe"),
    );
    let sys_pcsx2 = installation("pcsx2", Origin::System, Path::new("/usr/bin/pcsx2-qt"));
    let fp_pcsx2 = installation("pcsx2", Origin::Flatpak, Path::new("flatpak"));
    let managed_rpcs3 = installation("rpcs3", Origin::Managed, Path::new("/opt/rpcs3.exe"));
    let managed_ra = installation("retroarch", Origin::Managed, Path::new("/opt/retroarch"));

    assert!(should_check_bios(
        &pcsx2,
        &managed_pcsx2,
        false,
        Os::Windows
    ));
    assert!(should_check_bios(&pcsx2, &managed_pcsx2, false, Os::Linux));
    assert!(should_check_bios(
        &retroarch,
        &managed_ra,
        false,
        Os::Windows
    ));

    // External/custom installations and `own_settings` manage their own BIOS.
    assert!(!should_check_bios(
        &pcsx2,
        &custom_pcsx2,
        false,
        Os::Windows
    ));
    assert!(!should_check_bios(&pcsx2, &win_pcsx2, false, Os::Windows));
    assert!(!should_check_bios(&pcsx2, &sys_pcsx2, false, Os::Linux));
    assert!(!should_check_bios(&pcsx2, &fp_pcsx2, false, Os::Linux));
    assert!(!should_check_bios(
        &pcsx2,
        &managed_pcsx2,
        true,
        Os::Windows
    ));

    // Engines without a managed `biosDir` (e.g. RPCS3) never gate on BIOS.
    assert!(!should_check_bios(
        &rpcs3,
        &managed_rpcs3,
        false,
        Os::Windows
    ));

    // User-added custom manifests never gate on BIOS.
    let mut custom_manifest = (*pcsx2).clone();
    custom_manifest.custom = true;
    assert!(!should_check_bios(
        &custom_manifest,
        &managed_pcsx2,
        false,
        Os::Windows
    ));
}

#[test]
fn scummvm_config_target_omits_path_and_auto_detect_and_preserves_options() {
    let root = crate::test_root("launch-scummvm-target");
    let data = root.join("scummvm/Blade Runner");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("STARTUP.MIX"), b"data").unwrap();

    let m = crate::engine("scummvm").unwrap();
    let inst = installation("scummvm", Origin::System, Path::new("/usr/bin/scummvm"));
    let values = m.option_values(&BTreeMap::new());
    let spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: data.clone(),
            system: "scummvm".into(),
            scummvm: Some(ScummvmLaunch {
                target: "bladerunner-final-win".into(),
                use_config_target: true,
                config_path: None,
            }),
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
    assert_eq!(
        args,
        ["--fullscreen", "--aspect-ratio", "bladerunner-final-win"]
    );
    assert!(
        !args
            .iter()
            .any(|a| a.starts_with("--path=") || a == "--auto-detect")
    );
}

#[test]
fn scummvm_flatpak_forwards_mismatched_config_and_grants_filesystem() {
    let root = crate::test_root("launch-scummvm-flatpak-config");
    let data = root.join("games/iceman");
    let cfg_dir = root.join("native-scummvm-cfg");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cfg_dir).unwrap();
    let cfg = cfg_dir.join("scummvm.ini");
    std::fs::write(&cfg, "[iceman]\npath=/tmp\n").unwrap();

    let m = crate::engine("scummvm").unwrap();
    let inst = Installation {
        engine: "scummvm".into(),
        origin: Origin::Flatpak,
        version: None,
        program: PathBuf::from("flatpak"),
        flatpak: Some("org.scummvm.ScummVM".into()),
        dir: None,
        size: 0,
    };
    let values = m.option_values(&BTreeMap::new());
    let spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: data.clone(),
            system: "scummvm".into(),
            scummvm: Some(ScummvmLaunch {
                target: "iceman".into(),
                use_config_target: true,
                config_path: Some(cfg.clone()),
            }),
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
    assert!(args.contains(&format!("--filesystem={}", data.display())));
    assert!(args.contains(&format!("--filesystem={}", cfg_dir.display())));
    assert!(args.contains(&format!("--config={}", cfg.display())));
    assert_eq!(args.last().map(String::as_str), Some("iceman"));
}

#[test]
fn scummvm_lutris_game_id_passes_path_and_target() {
    let root = crate::test_root("launch-scummvm-lutris");
    let data = root.join("scummvm/atlantis");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("ATLANTIS.000"), b"data").unwrap();

    let m = crate::engine("scummvm").unwrap();
    let inst = installation("scummvm", Origin::System, Path::new("/usr/bin/scummvm"));
    let values = m.option_values(&BTreeMap::new());
    let spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: data.clone(),
            system: "scummvm".into(),
            scummvm: Some(ScummvmLaunch {
                target: "atlantis".into(),
                use_config_target: false,
                config_path: None,
            }),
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
    assert_eq!(
        args,
        [
            "--fullscreen",
            "--aspect-ratio",
            &format!("--path={}", data.display()),
            "atlantis"
        ]
    );

    // When a Lutris entry carries a game_id with no path, omit --path=.
    let no_path = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: PathBuf::new(),
            system: "scummvm".into(),
            scummvm: Some(ScummvmLaunch {
                target: "atlantis".into(),
                use_config_target: false,
                config_path: None,
            }),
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
    let no_path_args: Vec<String> = no_path
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(no_path_args, ["--fullscreen", "--aspect-ratio", "atlantis"]);
}

#[test]
fn scummvm_single_subfolder_fallback_resolves_legacy_folder() {
    let root = crate::test_root("launch-scummvm-fallback");
    let parent = root.join("scummvm/Indiana Jones (Multi-Platform)");
    let nested = parent.join("Indiana Jones (DOS CD)");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(parent.join(".DS_Store"), b"ignored").unwrap();
    std::fs::write(nested.join("ATLANTIS.000"), b"data").unwrap();

    let m = crate::engine("scummvm").unwrap();
    let inst = installation("scummvm", Origin::System, Path::new("/usr/bin/scummvm"));
    let values = m.option_values(&BTreeMap::new());
    let spec = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: parent.clone(),
            system: "scummvm".into(),
            scummvm: None,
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
    assert_eq!(args[args.len() - 2], format!("--path={}", nested.display()));
    assert_eq!(args.last().map(String::as_str), Some("--auto-detect"));
    assert_eq!(spec.cwd.as_deref(), Some(nested.as_path()));

    // Adding a second sibling subfolder makes the parent ambiguous: keep parent as-is.
    let sibling = parent.join("Indiana Jones (Amiga)");
    std::fs::create_dir_all(&sibling).unwrap();
    std::fs::write(sibling.join("ATLANTIS.000"), b"amiga").unwrap();
    let ambiguous = command(&LaunchInput {
        manifest: &m,
        installation: &inst,
        game: &GameFile {
            path: parent.clone(),
            system: "scummvm".into(),
            scummvm: None,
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
    let amb_args: Vec<String> = ambiguous
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        amb_args[amb_args.len() - 2],
        format!("--path={}", parent.display())
    );
}

#[test]
fn retroarch_external_portable_reuses_local_cores_and_keeps_own_system_dir() {
    let root = crate::test_root("launch-ra-portable");
    let ra_dir = root.join("RetroArch");
    let cores_dir = ra_dir.join("cores");
    std::fs::create_dir_all(&cores_dir).unwrap();
    let ra_exe = ra_dir.join("retroarch.exe");
    std::fs::write(&ra_exe, b"MZ").unwrap();
    let core_file = cores_dir.join(crate::retroarch::core_file("snes9x").unwrap());
    std::fs::write(&core_file, b"core").unwrap();
    let rom = root.join("roms/snes/Super Metroid.sfc");
    std::fs::create_dir_all(rom.parent().unwrap()).unwrap();
    std::fs::write(&rom, b"ROM").unwrap();

    let ra = crate::engine("retroarch").unwrap();
    let inst = Installation {
        engine: "retroarch".into(),
        origin: Origin::ExternalPortable,
        version: Some("1.19.1".into()),
        program: ra_exe,
        flatpak: None,
        dir: Some(ra_dir),
        size: 0,
    };
    let spec = command(&LaunchInput {
        manifest: &ra,
        installation: &inst,
        game: &GameFile {
            path: rom,
            system: "snes".into(),
            title: "Super Metroid".into(),
            content_dir: None,
            saves_key: None,
            scummvm: None,
        },
        core: Some("snes9x"),
        values: &BTreeMap::new(),
        bios: &BiosIndex::default(),
        own_settings: true,
        state: None,
    })
    .unwrap();

    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(
        args.iter().any(|a| a == &core_file.display().to_string()),
        "expected portable core path in launch args, got: {args:?}"
    );
    assert!(
        !args
            .iter()
            .any(|a| a == "--config" || a == "--appendconfig"),
        "external portable RetroArch with own_settings must keep its own config & system folder: {args:?}"
    );
}
