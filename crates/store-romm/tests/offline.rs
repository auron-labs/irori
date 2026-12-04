//! "Work offline" is process-wide, so it is tested in a process of its own.

use std::sync::Arc;

use irori_core::net::{self, NetworkMode};
use irori_core::{AppSettings, EventBus, Paths, PlayStatus, Store};
use irori_depot::test_server::{Resp, TestServer};
use irori_romm::{Layout, RommStore};
use parking_lot::Mutex;
use serde_json::json;

#[tokio::test]
async fn working_offline_sends_nothing_and_keeps_the_playtime() {
    let dir = tempfile::tempdir().unwrap();
    Paths::init(Paths::under(dir.path()));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let server = TestServer::start(move |req| {
        seen.lock().push(req.path.clone());
        match req.path.as_str() {
            "/api/users/me" => Resp::json(json!({"id": 1, "username": "samus"})),
            "/api/heartbeat" => Resp::json(json!({"SYSTEM": {"VERSION": "5.4.1"}})),
            "/api/play-sessions" => Resp::json(json!({"results": []})),
            _ => Resp::json(json!({})),
        }
    });
    let app = Arc::new(AppSettings::default());
    let store = RommStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        Layout {
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
        },
    );
    store.init().await.unwrap();
    let input = json!({
        "server": server.base(), "token": "rmm_test", "device_id": "dev-1",
        "scopes": irori_romm_api::SCOPES,
    });
    store.login(&input.to_string()).await.unwrap();
    calls.lock().clear();

    net::configure(NetworkMode::Offline, 0);
    assert!(store.after_exit("7", 30).await.is_err());
    assert!(
        store
            .set_play_status("7", Some(PlayStatus::Beaten))
            .await
            .is_err()
    );
    assert!(calls.lock().is_empty(), "{:?}", calls.lock());

    net::configure(NetworkMode::Auto, 0);
    store.after_exit("7", 40).await.unwrap();
    assert_eq!(*calls.lock(), ["/api/play-sessions"]);
    let kept = std::fs::read_to_string(dir.path().join("config/playtime.json")).unwrap();
    assert_eq!(kept.trim(), "[]", "both sessions went");
}
