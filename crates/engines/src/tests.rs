use super::*;

#[test]
fn engine_refs_parse_and_print() {
    let r = EngineRef::parse("retroarch:snes9x").unwrap();
    assert_eq!(r.engine, "retroarch");
    assert_eq!(r.core.as_deref(), Some("snes9x"));
    assert_eq!(r.to_string(), "retroarch:snes9x");
    assert_eq!(EngineRef::parse("duckstation").unwrap().core, None);
    assert!(EngineRef::parse(" ").is_none());
}

#[test]
fn every_system_engine_exists() {
    let _ = test_root("registry");
    for system in systems::all() {
        for e in &system.engines {
            let r = EngineRef::parse(e).unwrap();
            let m = engine(&r.engine).unwrap_or_else(|| panic!("{}: no {e}", system.id));
            assert!(
                m.systems.contains(&system.id),
                "{e} does not list {}",
                system.id
            );
            if let Some(core) = &r.core {
                let c = m.core(core).unwrap_or_else(|| panic!("no core {core}"));
                assert!(
                    c.systems.contains(&system.id),
                    "{core} does not play {}",
                    system.id
                );
            }
        }
    }
}

#[test]
fn choices_put_the_recommended_engine_first() {
    let _ = test_root("choices");
    let psx = choices_for("psx");
    assert_eq!(psx[0].to_string(), "duckstation");
    assert!(psx.iter().any(|r| r.to_string() == "retroarch:swanstation"));
    let gb: Vec<String> = choices_for("gb").iter().map(|r| r.to_string()).collect();
    assert_eq!(
        gb,
        [
            "retroarch:gambatte",
            "mgba",
            "sameboy",
            "retroarch:sameboy",
            "retroarch:mgba"
        ]
    );

    let n64: Vec<String> = choices_for("n64").iter().map(|r| r.to_string()).collect();
    assert_eq!(
        n64,
        ["retroarch:mupen64plus_next", "gopher64", "rmg", "ares"]
    );
    let arcade: Vec<String> = choices_for("arcade")
        .iter()
        .map(|r| r.to_string())
        .collect();
    assert_eq!(arcade, ["retroarch:fbneo", "retroarch:mame", "mame"]);
    let switch: Vec<String> = choices_for("switch")
        .iter()
        .map(|r| r.to_string())
        .collect();
    assert_eq!(switch, ["eden", "lichii"]);
    let switch2: Vec<String> = choices_for("switch2")
        .iter()
        .map(|r| r.to_string())
        .collect();
    assert_eq!(switch2, ["lichii"]);
}

#[test]
fn a_default_that_is_gone_falls_back_to_the_recommendation() {
    let _ = test_root("gone-default");
    let pick = |chosen| default_choice("psx", chosen, |_| true).map(|c| c.to_string());
    assert_eq!(
        pick(Some("retroarch:swanstation")).as_deref(),
        Some("retroarch:swanstation")
    );
    assert_eq!(pick(Some("custom-removed")).as_deref(), Some("duckstation"));
}

#[test]
fn a_removed_game_emulator_uses_the_system_default() {
    let _ = test_root("gone-game-engine");
    let mut app = irori_core::AppSettings::default();
    app.system_engines
        .insert("psx".into(), "retroarch:swanstation".into());

    let choice = play::choice_for(&app, "psx", "custom-removed");

    assert_eq!(choice.unwrap().to_string(), "retroarch:swanstation");
}

#[test]
fn curated_catalog_keeps_ordered_one_click_engines_per_system() {
    let _ = test_root("curated-catalog");
    for sys in systems::all() {
        assert!(
            !sys.engines.is_empty(),
            "{} must list at least one engine",
            sys.id
        );
        let choices: Vec<String> = choices_for(&sys.id).iter().map(|r| r.to_string()).collect();
        assert!(
            choices.starts_with(&sys.engines),
            "{} choices {:?} must start with curated order {:?}",
            sys.id,
            choices,
            sys.engines
        );
    }
    for &(id, _) in BUILT_IN.iter().filter(|(id, _)| *id != "mame") {
        let m = engine(id).unwrap_or_else(|| panic!("no {id}"));
        assert!(
            m.sources.iter().any(|s| s.is_managed()),
            "{id} must have at least one managed 1-click source"
        );
    }

    let gopher = engine("gopher64").unwrap();
    for (os, arch) in [
        (Os::Linux, "x86_64"),
        (Os::Linux, "aarch64"),
        (Os::Macos, "aarch64"),
        (Os::Windows, "x86_64"),
        (Os::Windows, "aarch64"),
    ] {
        let host = Host { os, arch };
        let pattern = gopher
            .sources
            .iter()
            .find_map(|s| s.asset_for(host))
            .unwrap_or_else(|| panic!("no gopher64 build for {os:?} {arch}"));
        // Gopher64's release assets, as published.
        let asset = match (os, arch) {
            (Os::Linux, a) => format!("gopher64-linux-{a}"),
            (Os::Macos, a) => format!("gopher64-macos-{a}.zip"),
            (Os::Windows, a) => format!("gopher64-windows-{a}.exe"),
        };
        assert!(
            regex::Regex::new(pattern).unwrap().is_match(&asset),
            "{asset}"
        );
    }

    let lichii_cases: &[(Os, &str, &str)] = &[
        (Os::Linux, "x86_64", "lichii-linux-x86_64-pgo.AppImage"),
        (Os::Linux, "aarch64", "lichii-linux-aarch64.AppImage"),
        (Os::Macos, "aarch64", "lichii-macos-arm64.zip"),
        (Os::Windows, "x86_64", "lichii-windows-x86_64-pgo.zip"),
    ];
    let lichii = engine("lichii").unwrap();
    for &(os, arch, asset) in lichii_cases {
        let host = Host { os, arch };
        let pattern = lichii
            .sources
            .iter()
            .find_map(|s| s.asset_for(host))
            .unwrap_or_else(|| panic!("no lichii build for {os:?} {arch}"));
        assert!(
            regex::Regex::new(pattern).unwrap().is_match(asset),
            "lichii pattern {pattern} did not match {asset}"
        );
    }

    let rpcs3_cases: &[(Os, &str, &str)] = &[
        (
            Os::Linux,
            "x86_64",
            "rpcs3-v0.0.37-18146-ffeb16fe_linux64.AppImage",
        ),
        (
            Os::Windows,
            "x86_64",
            "rpcs3-v0.0.37-18146-ffeb16fe_win64_msvc.7z",
        ),
        (
            Os::Macos,
            "aarch64",
            "rpcs3-v0.0.43-20291-ffba2bf0_macos.7z",
        ),
        (Os::Macos, "x86_64", "rpcs3-v0.0.43-20291-ffba2bf0_macos.7z"),
    ];
    let rpcs3 = engine("rpcs3").unwrap();
    for &(os, arch, asset) in rpcs3_cases {
        let host = Host { os, arch };
        let pattern = rpcs3
            .sources
            .iter()
            .find_map(|s| s.asset_for(host))
            .unwrap_or_else(|| panic!("no rpcs3 build for {os:?} {arch}"));
        assert!(
            regex::Regex::new(pattern).unwrap().is_match(asset),
            "rpcs3 pattern {pattern} did not match {asset}"
        );
    }
}

#[test]
fn exo_collection_engine_manifests_match_official_release_assets() {
    let _ = test_root("exo-manifests");
    let cases: &[(&str, Os, &str, &str)] = &[
        (
            "dosbox-x",
            Os::Macos,
            "aarch64",
            "dosbox-x-macosx-arm64-2026.12.01.zip",
        ),
        (
            "dosbox-x",
            Os::Windows,
            "x86_64",
            "dosbox-x-vsbuild-win64-2026.12.01-portable.zip",
        ),
        (
            "86box",
            Os::Linux,
            "x86_64",
            "86Box-Linux-x86_64-b9001.AppImage",
        ),
        (
            "86box",
            Os::Linux,
            "aarch64",
            "86Box-NDR-Linux-arm64-b9001.AppImage",
        ),
        (
            "86box",
            Os::Macos,
            "aarch64",
            "86Box-macOS-x86_64+arm64-b9001.zip",
        ),
        ("86box", Os::Windows, "x86_64", "86Box-Windows-64-b9001.zip"),
        (
            "gsplus",
            Os::Linux,
            "x86_64",
            "GSplus-1.38.0-Linux-x86_64.tar.gz",
        ),
        (
            "gsplus",
            Os::Macos,
            "aarch64",
            "GSplus-1.38.0-macOS-universal.dmg",
        ),
        ("gsplus", Os::Windows, "x86_64", "GSplus-1.38.0-win64.zip"),
        ("gargoyle", Os::Linux, "x86_64", "Gargoyle-x86_64.AppImage"),
        ("gargoyle", Os::Macos, "aarch64", "Gargoyle-2026.2.dmg"),
        (
            "gargoyle",
            Os::Windows,
            "x86_64",
            "gargoyle-2026.2-windows-x86_64.zip",
        ),
        (
            "dreamm",
            Os::Linux,
            "x86_64",
            r"releases\dreamm-4.0-linux-x64.tgz",
        ),
        (
            "dreamm",
            Os::Macos,
            "aarch64",
            r"releases\dreamm-4.0-macos.dmg",
        ),
        (
            "dreamm",
            Os::Windows,
            "x86_64",
            r"releases\dreamm-4.0-win32-x64.zip",
        ),
    ];
    for &(id, os, arch, asset) in cases {
        let m = engine(id).unwrap_or_else(|| panic!("missing manifest {id}"));
        let host = Host { os, arch };
        let pattern = m
            .sources
            .iter()
            .find_map(|s| s.asset_for(host))
            .unwrap_or_else(|| panic!("{id} missing asset pattern for {os:?} {arch}"));
        assert!(
            regex::Regex::new(pattern).unwrap().is_match(asset),
            "{id}: pattern {pattern} did not match {asset}"
        );
    }

    // DOSBox-X supports 1-click Flathub install on Linux when flatpak is present.
    let dosbox_x = engine("dosbox-x").unwrap();
    let linux_x64 = Host {
        os: Os::Linux,
        arch: "x86_64",
    };
    assert!(dosbox_x.installable_via_flatpak(linux_x64, true));
    assert!(!dosbox_x.installable_via_flatpak(linux_x64, false));
}
