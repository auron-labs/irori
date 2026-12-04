use irori_core::PlayStatus;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::*;

fn time_of(session: &serde_json::Value, key: &str) -> OffsetDateTime {
    OffsetDateTime::parse(session[key].as_str().unwrap(), &Rfc3339).unwrap()
}

#[tokio::test]
async fn sends_a_sessions_playtime_when_the_game_exits() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    let before = OffsetDateTime::now_utc().replace_nanosecond(0).unwrap();
    s.after_exit("7", 90).await.unwrap();
    // A cancelled launch played nothing.
    s.after_exit("7", 0).await.unwrap();

    let plays = state.plays.lock();
    assert_eq!(plays.len(), 1);
    assert_eq!(plays[0]["device_id"], "dev-1");
    let sessions = plays[0]["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["rom_id"], 7);
    assert_eq!(sessions[0]["duration_ms"], 90_000);
    let (start, end) = (
        time_of(&sessions[0], "start_time"),
        time_of(&sessions[0], "end_time"),
    );
    assert_eq!((end - start).whole_seconds(), 90);
    assert!(end >= before && end <= OffsetDateTime::now_utc());
}

/// The durations of every session in `upload`, in seconds.
fn seconds_in(upload: &serde_json::Value) -> Vec<u64> {
    upload["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["duration_ms"].as_u64().unwrap() / 1000)
        .collect()
}

/// How many playtime notices arrived since the last count.
fn notices(events: &mut tokio::sync::broadcast::Receiver<Event>) -> usize {
    let mut told = 0;
    while let Ok(event) = events.try_recv() {
        if matches!(event, Event::Notice(n) if n.title_key == Some("shell.notice.romm_playtime_denied"))
        {
            told += 1;
        }
    }
    told
}

#[tokio::test]
async fn a_session_romm_did_not_take_is_sent_on_a_later_refresh() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    *state.play_status.lock() = 503;
    assert!(s.after_exit("7", 30).await.is_err());
    // A refresh that can't send it still refreshes.
    s.refresh(false).await.unwrap();

    // Irori restarts; RomM answers again but refuses the session.
    let s = store(dir.path());
    s.init().await.unwrap();
    *state.play_status.lock() = 201;
    *state.refuse_plays.lock() = true;
    s.refresh(false).await.unwrap();
    *state.refuse_plays.lock() = false;
    s.refresh(false).await.unwrap();
    s.refresh(false).await.unwrap();

    let plays = state.plays.lock();
    assert_eq!(plays.len(), 2, "refused once, then taken once");
    assert_eq!(seconds_in(&plays[1]), [30]);
}

#[tokio::test]
async fn keeps_only_the_newest_hundred_unsent_sessions() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    *state.play_status.lock() = 503;
    for seconds in 1..=101 {
        assert!(s.after_exit("7", seconds).await.is_err());
    }
    *state.play_status.lock() = 201;
    s.refresh(false).await.unwrap();

    let plays = state.plays.lock();
    assert_eq!(seconds_in(&plays[0]), (2..=101).collect::<Vec<_>>());
}

#[tokio::test]
async fn unsent_sessions_never_go_to_another_server() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    *state.play_status.lock() = 503;
    assert!(s.after_exit("7", 30).await.is_err());

    let (other, other_state) = start_server();
    s.logout().await.unwrap();
    s.login(&login_input(&other)).await.unwrap();
    s.refresh(false).await.unwrap();

    assert!(other_state.plays.lock().is_empty());
}

#[tokio::test]
async fn waits_for_a_server_version_that_records_playtime() {
    let (server, state) = start_server();
    *state.version.lock() = "4.9.2".into();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    s.after_exit("7", 30).await.unwrap();
    assert!(state.plays.lock().is_empty());

    // The server is upgraded.
    *state.version.lock() = "5.0.0".into();
    s.refresh(false).await.unwrap();
    assert_eq!(seconds_in(&state.plays.lock()[0]), [30]);
}

/// A sign-in without the scope playtime needs, as `login` takes it.
fn without_playtime_scope(server: &TestServer) -> signin::SignedIn {
    let mut input: signin::SignedIn = serde_json::from_str(&login_input(server)).unwrap();
    input
        .scopes
        .retain(|s| s != irori_romm_api::ROM_USER_WRITE_SCOPE);
    input
}

/// A store signed in as before playtime was sent: never asked for the scope.
async fn older_sign_in(dir: &Path, server: &TestServer) -> Arc<RommStore> {
    // `auth.json` as that sign-in left it.
    let old = without_playtime_scope(server);
    let auth = json!({
        "server": irori_romm_api::server_url(&server.base()).unwrap().as_str(),
        "token": old.token, "device_id": old.device_id,
        "scopes": old.scopes, "user": {"id": 1, "username": "samus"},
    });
    std::sync::LazyLock::force(&ROOT);
    irori_secrets::write_json(&dir.join("config/auth.json"), &auth).unwrap();
    let s = store(dir);
    s.init().await.unwrap();
    s.refresh(false).await.unwrap();
    s
}

#[tokio::test]
async fn the_session_that_asked_is_sent_once_approved() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = older_sign_in(dir.path(), &server).await;
    s.after_exit("7", 30).await.unwrap();
    s.after_exit("7", 45).await.unwrap();

    s.login(&login_input(&server)).await.unwrap();
    s.refresh(false).await.unwrap();

    // Sessions after the unanswered notice count as declined.
    assert_eq!(seconds_in(&state.plays.lock()[0]), [30]);
}

#[tokio::test]
async fn a_server_too_old_for_playtime_is_not_asked_about() {
    let (server, state) = start_server();
    *state.version.lock() = "4.9.2".into();
    let dir = test_dir();
    let s = older_sign_in(dir.path(), &server).await;
    let mut events = s.bus.subscribe();

    s.after_exit("7", 30).await.unwrap();
    s.set_play_status("7", Some(PlayStatus::Beaten))
        .await
        .unwrap();

    assert_eq!(notices(&mut events), 0);
}

#[tokio::test]
async fn a_sign_in_without_a_device_id_sends_none() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = store(dir.path());
    s.init().await.unwrap();
    let mut input: signin::SignedIn = serde_json::from_str(&login_input(&server)).unwrap();
    input.device_id.clear();
    s.login(&serde_json::to_string(&input).unwrap())
        .await
        .unwrap();
    s.refresh(false).await.unwrap();

    s.after_exit("7", 30).await.unwrap();

    assert!(state.plays.lock()[0].get("device_id").is_none());
}

#[tokio::test]
async fn an_older_sign_in_is_asked_for_the_playtime_scope_once_ever() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = older_sign_in(dir.path(), &server).await;
    let mut events = s.bus.subscribe();

    s.after_exit("7", 30).await.unwrap();
    s.after_exit("7", 30).await.unwrap();
    assert_eq!(notices(&mut events), 1);
    assert!(s.user().is_some(), "the sign-in stands");

    let s = store(dir.path());
    s.init().await.unwrap();
    s.refresh(false).await.unwrap();
    let mut events = s.bus.subscribe();
    s.after_exit("7", 30).await.unwrap();
    assert_eq!(notices(&mut events), 0, "not asked again after a restart");
    assert!(state.plays.lock().is_empty());
}

#[tokio::test]
async fn a_declined_playtime_scope_is_respected_silently() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = store(dir.path());
    s.init().await.unwrap();
    // The user unticked the scope on RomM's approval page.
    let declined = serde_json::to_string(&without_playtime_scope(&server)).unwrap();
    s.login(&declined).await.unwrap();
    s.refresh(false).await.unwrap();
    let mut events = s.bus.subscribe();

    s.after_exit("7", 30).await.unwrap();
    s.refresh(false).await.unwrap();

    assert_eq!(notices(&mut events), 0);
    assert!(state.plays.lock().is_empty());
}

#[tokio::test]
async fn a_forbidden_upload_asks_to_sign_in_again_without_signing_out() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let mut events = s.bus.subscribe();
    *state.play_status.lock() = 403;

    for _ in 0..2 {
        let e = s.after_exit("7", 30).await.unwrap_err();
        assert!(SessionExpired::of(&e).is_none(), "{e:#}");
    }

    assert_eq!(notices(&mut events), 1);
    assert!(s.user().is_some());
}

#[tokio::test]
async fn writes_each_play_status_to_romm() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    // RomM's backlog and playing flags, and its status.
    let cases = [
        (Some(PlayStatus::NotPlayed), false, false, json!(null)),
        (Some(PlayStatus::PlanToPlay), true, false, json!(null)),
        (Some(PlayStatus::Playing), false, true, json!(null)),
        (Some(PlayStatus::OnHold), false, false, json!("incomplete")),
        (Some(PlayStatus::Beaten), false, false, json!("finished")),
        (Some(PlayStatus::Abandoned), false, false, json!("retired")),
        (None, false, false, json!(null)),
    ];
    for (status, ..) in &cases {
        s.set_play_status("7", *status).await.unwrap();
    }

    let props = state.props.lock();
    assert_eq!(props.len(), cases.len());
    for ((path, body), (status, backlogged, now_playing, romm)) in props.iter().zip(cases) {
        assert_eq!(path, "/api/roms/7/props");
        let expected =
            json!({"backlogged": backlogged, "now_playing": now_playing, "status": romm});
        assert_eq!(body, &expected, "{status:?}");
    }
}

#[tokio::test]
async fn a_declined_scope_writes_no_play_status() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = store(dir.path());
    s.init().await.unwrap();
    let declined = serde_json::to_string(&without_playtime_scope(&server)).unwrap();
    s.login(&declined).await.unwrap();
    s.refresh(false).await.unwrap();
    let mut events = s.bus.subscribe();

    s.set_play_status("7", Some(PlayStatus::Beaten))
        .await
        .unwrap();

    assert_eq!(notices(&mut events), 0);
    assert!(state.props.lock().is_empty());
}

#[tokio::test]
async fn a_forbidden_play_status_asks_to_sign_in_again_without_signing_out() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let mut events = s.bus.subscribe();
    *state.play_status.lock() = 403;

    for _ in 0..2 {
        let e = s
            .set_play_status("7", Some(PlayStatus::Beaten))
            .await
            .unwrap_err();
        assert!(SessionExpired::of(&e).is_none(), "{e:#}");
    }

    assert_eq!(notices(&mut events), 1);
    assert!(s.user().is_some());
}

#[tokio::test]
async fn keeps_play_status_from_a_server_too_old_to_take_it() {
    let (server, state) = start_server();
    *state.version.lock() = "4.9.2".into();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    s.set_play_status("7", Some(PlayStatus::Beaten))
        .await
        .unwrap();

    assert!(state.props.lock().is_empty());
}
