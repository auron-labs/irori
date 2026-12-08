use super::*;

fn write_manifest_with_flags(lib: &Path, id: &str, name: &str, flags: u32) {
    std::fs::create_dir_all(lib.join("steamapps/common").join(name)).unwrap();
    std::fs::write(
        lib.join(format!("steamapps/appmanifest_{id}.acf")),
        format!(
            "\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"{name}\" \"StateFlags\" \"{flags}\" \"installdir\" \"{name}\" \"SizeOnDisk\" \"2048\" \"buildid\" \"7\" }}"
        ),
    )
    .unwrap();
}

async fn recv_steam_library_changed(
    events: &mut tokio::sync::broadcast::Receiver<Event>,
    timeout: Duration,
) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let Some(remaining) = deadline.checked_duration_since(tokio::time::Instant::now()) else {
            return false;
        };
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(Event::LibraryChanged(Runner::Steam))) => return true,
            Ok(Ok(_)) => continue,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            Ok(Err(_)) | Err(_) => return false,
        }
    }
}

#[tokio::test]
async fn watcher_detects_live_install_transition_from_downloading_to_installed() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    std::fs::create_dir_all(steam.join("config")).unwrap();

    let s = store(&steam, AppSettings::default());
    s.set_watch_settle(Duration::from_millis(120));
    s.init().await.unwrap();
    assert!(s.game("400").is_none());

    let mut events = s.bus.subscribe();
    // Downloading (StateFlags = 1026): manifest is written, game is not yet installed.
    write_manifest_with_flags(&steam, "400", "Portal", 1026);
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(
        s.game("400").is_none(),
        "downloading app (StateFlags 1026) must not appear as installed"
    );

    // Finish install (StateFlags = 4): watcher detects the update and emits LibraryChanged.
    write_manifest_with_flags(&steam, "400", "Portal", 4);
    assert!(
        recv_steam_library_changed(&mut events, Duration::from_secs(10)).await,
        "expected Event::LibraryChanged(Runner::Steam) after StateFlags became 4"
    );
    let portal = s.game("400").expect("Portal should be in library");
    assert!(portal.is_installed);
}

#[tokio::test]
async fn watcher_rearms_when_libraryfolders_vdf_adds_a_new_library() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    let second = dir.path().join("SecondDrive");
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::create_dir_all(second.join("steamapps")).unwrap();

    let s = store(&steam, AppSettings::default());
    s.set_watch_settle(Duration::from_millis(120));
    s.init().await.unwrap();

    let second_steamapps = std::fs::canonicalize(second.join("steamapps"))
        .unwrap_or_else(|_| second.join("steamapps"));
    assert!(
        !s.watched_folders().iter().any(|p| {
            std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == second_steamapps
        }),
        "second library is not watched before libraryfolders.vdf lists it"
    );

    // Update config/libraryfolders.vdf while the watcher is running.
    let escaped = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        steam.join("config/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
            escaped(&steam),
            escaped(&second)
        ),
    )
    .unwrap();

    // Wait for the watcher to re-arm onto the newly added library folder.
    let rearmed = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if s.watched_folders()
                .iter()
                .any(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == second_steamapps)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .is_ok();
    assert!(
        rearmed,
        "watcher should re-arm when config/libraryfolders.vdf adds a library"
    );

    // Writing a manifest into the newly added library is detected live.
    let mut events = s.bus.subscribe();
    write_manifest_with_flags(&second, "440", "Team Fortress 2", 4);
    assert!(
        recv_steam_library_changed(&mut events, Duration::from_secs(10)).await,
        "expected Event::LibraryChanged(Runner::Steam) for game in newly added library"
    );
    let tf2 = s.game("440").expect("TF2 should be detected live");
    assert!(tf2.is_installed);
}

#[tokio::test]
async fn signed_in_account_scans_and_watches_local_installs_even_when_steam_local_is_false() {
    use irori_depot::test_server::{Resp, TestServer};

    let steamid = 76_561_197_960_265_729u64;
    let key = "0123456789ABCDEF0123456789ABCDEF";
    let server = TestServer::start(move |req| {
        let path = req.path.as_str();
        if path.starts_with("/IPlayerService/GetOwnedGames/") {
            Resp::json(serde_json::json!({"response": {"game_count": 2, "games": [
                {"appid": 620, "name": "Portal 2", "playtime_forever": 10},
                {"appid": 400, "name": "Portal", "playtime_forever": 0}
            ]}}))
        } else if path.starts_with("/ISteamUser/GetPlayerSummaries/v2/") {
            Resp::json(serde_json::json!({"response": {"players": [{
                "steamid": steamid.to_string(),
                "personaname": "FreshUser",
                "personastate": 1
            }]}}))
        } else {
            Resp::status(404)
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    write_manifest_with_flags(&steam, "620", "Portal 2", 4);
    std::fs::create_dir_all(steam.join("config")).unwrap();

    let endpoints = Endpoints {
        api: server.base(),
        store: server.base(),
        login: server.base(),
        assets: server.base(),
    };
    let s = store_at(
        &steam,
        AppSettings {
            steam_local: false,
            ..Default::default()
        },
        endpoints,
    );
    s.set_watch_settle(Duration::from_millis(120));
    s.init().await.unwrap();
    assert!(
        s.games().is_empty(),
        "nothing scanned before login when steam_local is false"
    );

    // Sign in with steam_local still false (the fresh-install default).
    let input = account::api_key_login_input(steamid, key);
    s.login(&input).await.unwrap();
    assert!(
        s.game("620").expect("Portal 2 present").is_installed,
        "local manifest must be scanned when signed in even with steam_local = false"
    );
    assert!(
        !s.game("400").expect("Portal owned").is_installed,
        "Portal is not installed yet"
    );

    // Installing Portal in Steam is picked up live by the watcher armed during login.
    let mut events = s.bus.subscribe();
    write_manifest_with_flags(&steam, "400", "Portal", 4);
    assert!(
        recv_steam_library_changed(&mut events, Duration::from_secs(10)).await,
        "watcher should detect live installs when signed in even with steam_local = false"
    );
    assert!(s.game("400").expect("Portal present").is_installed);
}

#[tokio::test]
async fn client_action_rearms_watcher_and_rescan_local_detects_manifests_offline() {
    let dir = tempfile::tempdir().unwrap();
    let steam = dir.path().join("Steam");
    // Steam directory does not exist yet at init().
    let s = store(&steam, AppSettings::default());
    s.set_watch_settle(Duration::from_millis(120));
    s.init().await.unwrap();
    assert!(s.watched_folders().is_empty());

    // Steam gets installed/configured after Irori started, then user clicks Install.
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    s.client_action("400", ClientAction::Install).await.unwrap();
    assert!(
        !s.watched_folders().is_empty(),
        "client_action(Install) must re-arm watch_libraries"
    );

    // rescan_local detects newly installed manifests without touching the network.
    write_manifest_with_flags(&steam, "400", "Portal", 4);
    let mut events = s.bus.subscribe();
    let changed = s.rescan_local().await.unwrap();
    assert!(changed);
    assert!(s.game("400").expect("Portal detected").is_installed);
    assert!(matches!(
        events.try_recv(),
        Ok(Event::AccountChanged(Runner::Steam) | Event::LibraryChanged(Runner::Steam))
    ));
}
