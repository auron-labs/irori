use irori_core::GameSettings;

use super::*;

const METROID: &str = "roms/snes/Super Metroid (Japan, USA).sfc";

/// RomM's library folder on this computer, holding Super Metroid as the
/// server serves it.
fn library(dir: &Path, bytes: &[u8]) -> PathBuf {
    let library = dir.join("romm/library");
    put(&library, METROID, bytes);
    library
}

fn put(library: &Path, place: &str, bytes: &[u8]) {
    let file = library.join(place);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

async fn use_folder(s: &RommStore, folder: &Path) {
    s.set_library_folder(Some(folder.to_path_buf()))
        .await
        .unwrap();
    s.check_library_folder().await.unwrap();
}

/// A launch with the emulator `engine` (empty: the system's).
fn request(engine: &str) -> LaunchRequest {
    LaunchRequest {
        settings: GameSettings {
            engine: engine.into(),
            ..Default::default()
        },
        environment: Default::default(),
        option: None,
        extra_args: Vec::new(),
        offline: false,
        skip_version_check: false,
        log_file: PathBuf::new(),
        state: None,
    }
}

fn installed(s: &RommStore, app: &str) -> bool {
    s.game(app).unwrap().is_installed
}

#[tokio::test]
async fn a_matching_file_plays_from_the_library_folder_without_a_download() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let library = library(dir.path(), b"SNES ROM v1");
    let file = library.join(METROID);
    use_folder(&s, &library).await;

    let game = s.game("7").unwrap();
    assert!(game.is_installed);
    assert_eq!(Path::new(&game.install.as_ref().unwrap().executable), file);
    assert!(s.is_available("7").await);
    assert!(s.keeps_files("7"));
    assert!(!installed(&s, "8"), "its file isn't in the folder");
    assert!(!dir.path().join("Games").exists());
    // Waits out the check the sign-in's refresh started.
    s.check_library_folder().await.unwrap();
    let status = s.library_folder_status().await;
    assert_eq!(status.path.as_deref(), Some(library.as_path()));
    assert!(status.found && !status.checking);
    assert_eq!(status.games, 1);

    // Irori restarts: the folder and its games are kept.
    let s = store(dir.path());
    s.init().await.unwrap();
    assert!(installed(&s, "7"));

    // Uninstalling only forgets the game.
    s.uninstall(
        "7",
        RemoveArgs {
            delete_files: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"SNES ROM v1");
    s.refresh(false).await.unwrap();
    s.check_library_folder().await.unwrap();
    assert!(!installed(&s, "7"), "not picked up again on its own");

    // Installing it again uses the file.
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    assert!(s.keeps_files("7"));
    assert!(!dir.path().join("Games").exists());
}

#[tokio::test]
async fn a_missing_or_different_file_is_downloaded_instead() {
    let (server, _) = start_server();
    for bytes in [Some(&b"SNES ROM v0"[..]), Some(b"short"), None] {
        let dir = test_dir();
        let s = signed_in(dir.path(), &server).await;
        let library = dir.path().join("romm/library");
        std::fs::create_dir_all(&library).unwrap();
        if let Some(bytes) = bytes {
            put(&library, METROID, bytes);
        }
        use_folder(&s, &library).await;
        assert!(!installed(&s, "7"), "{bytes:?}");

        assert!(matches!(install(&s, "7").await, Outcome::Done));
        assert!(!s.keeps_files("7"));
        let downloaded = dir
            .path()
            .join("Games/Super Metroid (Japan, USA)/Super Metroid (Japan, USA).sfc");
        assert_eq!(std::fs::read(downloaded).unwrap(), b"SNES ROM v1");
        assert_eq!(std::fs::read(library.join(METROID)).ok().as_deref(), bytes);
    }
}

#[tokio::test]
async fn every_file_of_a_disc_game_must_be_there() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let library = dir.path().join("romm/library");
    let folder = "roms/psx/Final Fantasy VII (USA)";
    put(&library, &format!("{folder}/FF7.cue"), &file_bytes(100));
    use_folder(&s, &library).await;
    assert!(!installed(&s, "10"));

    put(
        &library,
        &format!("{folder}/FF7 (Track 1).bin"),
        &file_bytes(101),
    );
    s.check_library_folder().await.unwrap();
    let install = s.game("10").unwrap().install.clone().unwrap();
    assert_eq!(Path::new(&install.install_path), library.join(folder));
    assert_eq!(
        Path::new(&install.executable),
        library.join(folder).join("FF7.cue")
    );
}

#[tokio::test]
async fn a_refresh_checks_the_library_folder() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let library = dir.path().join("romm/library");
    std::fs::create_dir_all(&library).unwrap();
    use_folder(&s, &library).await;

    put(&library, METROID, b"SNES ROM v1");
    s.refresh(false).await.unwrap();
    for _ in 0..500 {
        if installed(&s, "7") {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the refresh did not pick the file up");
}

#[tokio::test]
async fn a_file_changed_since_it_was_checked_is_not_launched() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let library = library(dir.path(), b"SNES ROM v1");
    use_folder(&s, &library).await;

    put(&library, METROID, b"partial");
    let error = s
        .launch("7", &request(""), OpContext::detached())
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("Install it again"),
        "{error:#}"
    );
    assert!(!installed(&s, "7"));
}

#[tokio::test]
async fn nothing_inside_the_library_folder_can_be_deleted() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let library = library(dir.path(), b"SNES ROM v1");
    let app = (s.settings)();
    let inside = library.join("roms/snes");
    irori_core::fs_guard::ensure_deletable(&inside, &app).unwrap();

    use_folder(&s, &library).await;
    for path in [&inside, &library, &dir.path().join("romm")] {
        assert!(
            irori_core::fs_guard::ensure_deletable(path, &app).is_err(),
            "{}",
            path.display()
        );
    }
    // Nor does Irori install into it.
    let request = InstallRequest {
        path: library.clone(),
        ..Default::default()
    };
    let outcome = s.install("8", &request, OpContext::detached()).await;
    assert!(matches!(outcome, Ok(Outcome::Error(_))), "{outcome:?}");

    // Turned off, its games are downloads to make again and the guard goes.
    s.set_library_folder(None).await.unwrap();
    assert!(!installed(&s, "7"));
    irori_core::fs_guard::ensure_deletable(&inside, &app).unwrap();
    assert!(library.join(METROID).is_file());
}

#[tokio::test]
async fn a_folder_holding_irori_folders_is_refused() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    // Downloads go to `<dir>/Games`.
    assert!(
        s.set_library_folder(Some(dir.path().to_path_buf()))
            .await
            .is_err()
    );
    assert_eq!(s.library_folder_status().await.path, None);
}

#[tokio::test]
async fn games_whose_emulator_saves_beside_them_are_not_played_from_the_folder() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let library = library(dir.path(), b"SNES ROM v1");
    use_folder(&s, &library).await;

    // mGBA keeps the save next to the ROM.
    let error = s
        .launch("7", &request("mgba"), OpContext::detached())
        .await
        .unwrap_err();
    assert!(format!("{error:#}").contains("mGBA"), "{error:#}");
    assert!(!installed(&s, "7"));
    s.check_library_folder().await.unwrap();
    assert!(!installed(&s, "7"));
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    assert!(!s.keeps_files("7"), "it gets its own copy");
}

#[tokio::test]
async fn signed_out_its_games_are_still_checked_where_they_are() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let library = library(dir.path(), b"SNES ROM v1");
    use_folder(&s, &library).await;
    s.logout().await.unwrap();
    assert!(installed(&s, "7"));

    // Stops at the folder's own checks, which must find the folder.
    put(&library, METROID, b"partial");
    let error = s
        .launch("7", &request(""), OpContext::detached())
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("changed or is gone"),
        "{error:#}"
    );
}
