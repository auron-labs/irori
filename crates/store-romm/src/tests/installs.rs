use irori_depot::test_server::Req;

use super::*;

/// RomM's install requests for the device `dev-1`, reduced from 5.4's
/// `endpoints/device/install.py`.
#[derive(Default)]
pub(super) struct DeviceServer {
    /// The live requests: their id and ROM. A report ends one.
    queued: Vec<(&'static str, u64)>,
    /// The outcomes reported, by request id.
    reports: Vec<(String, String)>,
    /// Every call, as `METHOD path`.
    calls: Vec<String>,
    /// The device's capabilities, as last written.
    capabilities: serde_json::Value,
    /// The status a report is refused with.
    report_error: Option<u16>,
    /// The admin turned installing on devices off.
    disabled: bool,
}

impl DeviceServer {
    pub(super) fn answer(&mut self, req: &Req) -> Resp {
        let path = req.path.as_str();
        self.calls.push(format!("{} {path}", req.method));
        let body = || serde_json::from_slice::<serde_json::Value>(&req.body).unwrap();
        if req.method == "PUT" && path == "/api/devices/dev-1" {
            self.capabilities = body()["capabilities"].clone();
            Resp::json(json!({}))
        } else if self.disabled {
            Resp::status(404)
        } else if req.method == "POST" && path == "/api/devices/dev-1/installs/claim" {
            let taken: Vec<_> = self
                .queued
                .iter()
                .map(|(id, rom)| json!({"id": id, "rom_id": rom, "status": "taken"}))
                .collect();
            Resp::json(json!(taken))
        } else if let Some(id) = path.strip_prefix("/api/devices/dev-1/installs/") {
            if let Some(status) = self.report_error {
                return Resp::status(status);
            }
            let status = body()["status"].as_str().unwrap().to_string();
            self.queued.retain(|(queued, _)| *queued != id);
            self.reports.push((id.to_string(), status));
            Resp::json(json!({}))
        } else {
            Resp::status(404)
        }
    }
}

fn reports(state: &Server) -> Vec<(String, String)> {
    state.devices.lock().reports.clone()
}

fn reported(id: &str, status: &str) -> (String, String) {
    (id.into(), status.into())
}

#[tokio::test]
async fn installs_what_romm_queued_for_this_device_and_reports_it() {
    let (server, state) = start_server();
    state.devices.lock().queued = vec![("req-1", 7)];
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    // RomM offers "Install on device" only for devices that accept it.
    assert_eq!(
        state.devices.lock().capabilities,
        json!({"remote_install": true})
    );

    assert_eq!(s.requested_installs().await.unwrap(), ["7"]);
    assert!(reports(&state).is_empty());
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    s.install_ended("7", true).await.unwrap();

    assert_eq!(reports(&state), [reported("req-1", "done")]);
    assert!(s.requested_installs().await.unwrap().is_empty());
}

#[tokio::test]
async fn acknowledges_a_queued_game_that_is_already_installed() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    // Saturn games aren't playable, so this one can't be installed.
    state.devices.lock().queued = vec![("req-1", 7), ("req-2", 9)];

    assert!(s.requested_installs().await.unwrap().is_empty());

    assert_eq!(
        reports(&state),
        [
            reported("req-1", "already_installed"),
            reported("req-2", "failed"),
        ]
    );
}

#[tokio::test]
async fn an_outcome_romm_did_not_take_is_sent_again_without_reinstalling() {
    let (server, state) = start_server();
    state.devices.lock().queued = vec![("req-1", 7)];
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert_eq!(s.requested_installs().await.unwrap(), ["7"]);

    state.devices.lock().report_error = Some(503);
    assert!(s.install_ended("7", false).await.is_err());
    // Irori restarts before RomM answers again.
    let s = store(dir.path());
    s.init().await.unwrap();
    assert!(s.requested_installs().await.unwrap().is_empty());
    state.devices.lock().report_error = None;
    assert!(s.requested_installs().await.unwrap().is_empty());

    assert_eq!(reports(&state), [reported("req-1", "failed")]);
}

#[tokio::test]
async fn a_server_before_5_4_is_never_asked_for_installs() {
    let (server, state) = start_server();
    *state.version.lock() = "5.3.1".into();
    state.devices.lock().queued = vec![("req-1", 7)];
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    assert!(s.requested_installs().await.unwrap().is_empty());
    s.install_ended("7", true).await.unwrap();

    assert_eq!(state.devices.lock().calls, Vec::<String>::new());
}

#[tokio::test]
async fn a_server_with_installs_turned_off_has_none() {
    let (server, state) = start_server();
    state.devices.lock().disabled = true;
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    assert!(s.requested_installs().await.unwrap().is_empty());
}
