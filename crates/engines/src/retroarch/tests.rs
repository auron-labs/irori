use super::*;

#[test]
fn only_cores_well_behind_are_outdated() {
    let index = parse_index(
        "2026-10-30 aaaa mgba_libretro.so.zip\n\
         2026-10-30 bbbb snes9x_libretro.so.zip\n\
         2026-10-30 cccc gambatte_libretro.so.zip\n",
    );
    let installed = [
        ("mgba".to_string(), "2026-10-25".to_string()),
        ("snes9x".to_string(), "2026-06-01".to_string()),
        ("gambatte".to_string(), String::new()),
        ("gone".to_string(), "2020-01-01".to_string()),
    ];
    let updates = outdated_cores(&index, &installed, "so").unwrap();
    assert_eq!(updates.cores, ["snes9x", "gambatte"]);
    assert_eq!(updates.newest, "2026-10-30");
    assert!(outdated_cores(&index, &installed[..1], "so").is_none());
}

fn chosen_retroarch(dir: &Path, origin: Origin) -> Installation {
    Installation {
        engine: "retroarch".into(),
        origin,
        version: None,
        program: dir.join("retroarch.exe"),
        flatpak: None,
        dir: None,
        size: 0,
    }
}

#[test]
fn a_chosen_retroarch_plays_with_the_cores_beside_it() {
    let Some(file) = core_file("swanstation") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let cores = dir.path().join("cores");
    std::fs::create_dir(&cores).unwrap();
    std::fs::write(cores.join(&file), b"core").unwrap();
    std::fs::write(cores.join("readme.txt"), b"").unwrap();

    let chosen = chosen_retroarch(dir.path(), Origin::Custom);
    assert_eq!(own_cores_dir(&chosen).unwrap(), cores);
    assert_eq!(
        own_cores(&chosen),
        [("swanstation".to_string(), cores.join(&file))]
    );
    assert_eq!(core_for("swanstation", &chosen).unwrap(), cores.join(&file));

    // Irori's own RetroArch never looks beside the program.
    let managed = chosen_retroarch(dir.path(), Origin::Managed);
    assert!(own_cores_dir(&managed).is_none());
    assert!(own_cores(&managed).is_empty());
}

#[test]
fn the_cores_folder_follows_retroarch_cfg() {
    let dir = tempfile::tempdir().unwrap();
    let chosen = chosen_retroarch(dir.path(), Origin::Custom);
    let elsewhere = dir.path().join("my-cores");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::create_dir(dir.path().join("cores")).unwrap();

    std::fs::write(
        dir.path().join("retroarch.cfg"),
        format!("libretro_directory = \"{}\"\n", elsewhere.display()),
    )
    .unwrap();
    assert_eq!(own_cores_dir(&chosen).unwrap(), elsewhere);

    // `:` is the program's folder.
    std::fs::write(
        dir.path().join("retroarch.cfg"),
        "libretro_directory = \":\\my-cores\"\n",
    )
    .unwrap();
    assert_eq!(own_cores_dir(&chosen).unwrap(), elsewhere);

    std::fs::write(
        dir.path().join("retroarch.cfg"),
        "libretro_directory = \"default\"\n",
    )
    .unwrap();
    assert_eq!(own_cores_dir(&chosen).unwrap(), dir.path().join("cores"));

    // Relative paths without `:` resolve against the program's folder.
    std::fs::write(
        dir.path().join("retroarch.cfg"),
        "libretro_directory = \"my-cores\"\n",
    )
    .unwrap();
    assert_eq!(own_cores_dir(&chosen).unwrap(), elsewhere);

    // `system_directory` follows the same rules.
    let bios = dir.path().join("system");
    std::fs::create_dir(&bios).unwrap();
    assert_eq!(own_system_dir(&chosen).unwrap(), bios);
}

#[tokio::test]
async fn check_core_updates_ignores_cores_outside_iroris_folder() {
    let _root = crate::test_root("cores-updates-external");
    let dir = tempfile::tempdir().unwrap();
    let own = vec![(
        "swanstation".to_string(),
        CoreInstall {
            path: dir.path().join("cores/swanstation_libretro.so"),
            date: String::new(),
            size: 0,
        },
    )];
    // Returns Ok(None) immediately without hitting the buildbot.
    assert_eq!(check_core_updates(&own).await.unwrap(), None);
}

#[test]
fn a_retroarch_without_a_cores_folder_has_no_own_cores() {
    let dir = tempfile::tempdir().unwrap();
    let chosen = chosen_retroarch(dir.path(), Origin::Custom);
    assert!(own_cores_dir(&chosen).is_none());
    assert!(own_cores(&chosen).is_empty());
}

#[test]
fn parses_the_buildbot_index() {
    let entries = parse_index("2025-10-01 0a1b2c3d mgba_libretro.so.zip\n\nbad\n");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].crc32, "0a1b2c3d");
    assert_eq!(entries[0].file, "mgba_libretro.so.zip");
}

#[test]
fn flycast_keeps_per_game_memory_units_beside_the_users_options() {
    crate::test_root("retroarch-core-options");
    let file = core_options_file();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "snes9x_overclock = \"10 MHz\"\n").unwrap();
    let manifest = crate::engine("retroarch").unwrap();
    write_core_options(manifest.core("flycast").unwrap()).unwrap();
    write_core_options(manifest.core("snes9x").unwrap()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "snes9x_overclock = \"10 MHz\"\nflycast_per_content_vmus = \"All VMUs\"\n"
    );
}

#[test]
fn config_keeps_the_users_lines() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("retroarch.cfg");
    std::fs::write(
        &cfg,
        "menu_driver = \"ozone\"\nvideo_fullscreen = \"false\"\n",
    )
    .unwrap();
    write_config(
        &cfg,
        &[
            ("video_fullscreen", "true".into()),
            ("fps_show", "false".into()),
        ],
    )
    .unwrap();
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert_eq!(
        text,
        "menu_driver = \"ozone\"\nvideo_fullscreen = \"true\"\nfps_show = \"false\"\n"
    );
}

#[tokio::test]
async fn installs_a_core_checked_against_its_crc() {
    let _root = crate::test_root("cores");
    let Some(name) = core_file("testcore") else {
        return;
    };
    let zip = {
        use std::io::Write as _;
        let mut out = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        z.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"core").unwrap();
        z.finish().unwrap();
        out.into_inner()
    };
    let crc = format!("{:08x}", crc32fast::hash(b"core"));
    let served = zip.clone();
    let server = irori_depot::test_server::TestServer::start(move |req| {
        irori_depot::test_server::serve_bytes(req, &served, true)
    });
    let entry = IndexEntry {
        date: "2025-10-01".into(),
        crc32: crc,
        file: format!("{name}.zip"),
    };
    let core = install_core_from(
        "testcore",
        &server.url("/core.zip"),
        &entry,
        &OpContext::detached(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(std::fs::read(&core.path).unwrap(), b"core");
    assert_eq!(installed_core("testcore").unwrap(), core.path);
    remove_core("testcore").await.unwrap();
    assert!(installed_core("testcore").is_none());

    // A damaged download fails instead of installing.
    let bad = IndexEntry {
        crc32: "00000000".into(),
        ..entry
    };
    assert!(
        install_core_from(
            "testcore",
            &server.url("/core.zip"),
            &bad,
            &OpContext::detached()
        )
        .await
        .is_err()
    );
}

#[test]
fn lists_a_games_states_newest_first_with_thumbnails() {
    let root = crate::test_root("retroarch-states");
    let m = crate::engine("retroarch").unwrap();
    let dir = root.join("states");
    let snes9x = dir.join("Snes9x");
    std::fs::create_dir_all(&snes9x).unwrap();
    let write = |name: &str, age: u64| {
        let path = snes9x.join(name);
        std::fs::write(&path, b"state").unwrap();
        let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(when)
            .unwrap();
    };
    write("Game.state", 300);
    write("Game.state2", 100);
    write("Game.state2.png", 100);
    write("Game.state.auto", 10);
    write("Other.state", 5);
    write("Game 2.state", 5);

    let states = list_states(&m, "snes", Path::new("/roms/Game.sfc"), &dir, true);
    let slots: Vec<u32> = states.iter().map(|s| s.slot).collect();
    assert_eq!(slots, [2, 0]);
    assert_eq!(states[0].core.as_deref(), Some("snes9x"));
    assert_eq!(states[0].thumbnail, Some(snes9x.join("Game.state2.png")));
    assert!(states[1].thumbnail.is_none());
    assert!(list_states(&m, "gba", Path::new("/roms/Game.gba"), &dir, true).is_empty());
}

#[test]
fn hardcore_is_read_from_the_settings_file() {
    let root = crate::test_root("retroarch-hardcore");
    let cfg = root.join("retroarch.cfg");
    assert!(!hardcore_enabled(&cfg));
    write_config(&cfg, &[("cheevos_hardcore_mode_enable", "true".into())]).unwrap();
    assert!(hardcore_enabled(&cfg));
    write_config(&cfg, &[("cheevos_hardcore_mode_enable", "false".into())]).unwrap();
    assert!(!hardcore_enabled(&cfg));
}

#[test]
fn own_settings_states_come_from_the_folder_the_user_configured() {
    let root = crate::test_root("retroarch-own-states");
    let m = crate::engine("retroarch").unwrap();
    let custom = root.join("my states");
    std::fs::create_dir_all(&custom).unwrap();
    std::fs::write(custom.join("Game.state3"), b"state").unwrap();
    let cfg = root.join("retroarch.cfg");
    std::fs::write(
        &cfg,
        format!("savestate_directory = \"{}\"\n", custom.display()),
    )
    .unwrap();
    let game = Path::new("/roms/Game.sfc");

    let states = list_user_states(&m, "snes", game, Some(&cfg));
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].slot, 3);
    assert_eq!(states[0].core, None);

    // Unset: RetroArch's default folder beside the settings file.
    let default = root.join("states");
    std::fs::create_dir_all(&default).unwrap();
    std::fs::write(default.join("Game.state"), b"state").unwrap();
    std::fs::write(&cfg, "sort_savestates_enable = \"false\"\n").unwrap();
    let states = list_user_states(&m, "snes", game, Some(&cfg));
    assert_eq!(states[0].path, default.join("Game.state"));

    // Sorted by core: the core's folder is searched.
    let sorted = default.join("Snes9x");
    std::fs::create_dir_all(&sorted).unwrap();
    std::fs::write(sorted.join("Game.state2"), b"state").unwrap();
    std::fs::write(&cfg, "sort_savestates_enable = \"true\"\n").unwrap();
    let states = list_user_states(&m, "snes", game, Some(&cfg));
    assert_eq!(states[0].core.as_deref(), Some("snes9x"));
}

#[test]
fn finds_cores_inside_portable_retroarch_folder() {
    let Some(name) = core_file("swanstation") else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let cores = tmp.path().join("cores");
    std::fs::create_dir_all(&cores).unwrap();
    let core_path = cores.join(&name);
    std::fs::write(&core_path, b"lib").unwrap();

    let inst = Installation {
        engine: "retroarch".into(),
        origin: Origin::ExternalPortable,
        version: Some("1.20.0".into()),
        program: tmp.path().join("retroarch.exe"),
        flatpak: None,
        dir: Some(tmp.path().to_path_buf()),
        size: 0,
    };
    assert_eq!(core_for("swanstation", &inst), Some(core_path.clone()));
    let scanned = own_cores(&inst);
    assert_eq!(scanned, vec![("swanstation".into(), core_path)]);
}
