//! Save sync with RomM (5.0+): the saves RomM keeps per ROM, slot and
//! emulator, and the device-tracked sync around them.
//!
//! A sync asks [`Client::negotiate`] what to do with this device's saves,
//! then uploads ([`Client::upload_save`]) or downloads
//! ([`Client::save_content`], confirmed with [`Client::confirm_download`]
//! once the files are written) and closes the session
//! ([`Client::complete_session`]). Every call names this device: RomM's
//! `/api/saves` calls don't fall back to the token's device.

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::api::{ApiError, Client};

/// A save RomM keeps (`SaveSchema`), reduced to the fields Irori reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Save {
    pub id: u64,
    pub rom_id: u64,
    /// The stored name, with RomM's time tag for slotted saves
    /// (`Game [2026-04-18_09-42-01].srm`; see [`strip_time_tag`]).
    pub file_name: String,
    pub file_size_bytes: u64,
    pub content_hash: Option<String>,
    pub slot: Option<String>,
    pub emulator: Option<String>,
    pub updated_at: String,
}

/// A save on this device, as negotiate compares it.
#[derive(Debug, Clone, Serialize)]
pub struct ClientSave {
    pub rom_id: u64,
    pub file_name: String,
    pub slot: String,
    pub emulator: String,
    /// See [`crate::content_hash`].
    pub content_hash: String,
    /// The local file's modified time, RFC 3339 in UTC.
    pub updated_at: String,
    pub file_size_bytes: u64,
}

/// What negotiate asks this device to do.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Negotiation {
    pub session_id: Option<u64>,
    pub operations: Vec<Operation>,
}

/// One operation of a [`Negotiation`].
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Operation {
    pub action: Action,
    pub rom_id: u64,
    pub save_id: Option<u64>,
    pub file_name: String,
    pub slot: Option<String>,
    pub emulator: Option<String>,
    pub server_updated_at: Option<String>,
    pub server_content_hash: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Upload,
    Download,
    Conflict,
    #[default]
    NoOp,
    /// An action this version doesn't know (5.4's `delete`): nothing is done.
    #[serde(other)]
    Unknown,
}

/// A save to upload with [`Client::upload_save`].
#[derive(Debug, Clone)]
pub struct NewSave {
    pub rom_id: u64,
    pub file_name: String,
    pub slot: String,
    pub emulator: String,
    pub content_hash: String,
    pub session_id: Option<u64>,
    /// Store it even though the slot moved on since this device's last
    /// sync, and even when the slot already holds these bytes.
    pub overwrite: bool,
    pub bytes: Vec<u8>,
}

/// RomM refused an upload because the slot holds a save this device hasn't
/// synced: saves changed on both sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The save on the RomM server changed since this computer last synced")]
pub struct SlotMovedOn;

/// `name` without the time tag RomM adds to every slotted upload
/// (` [YYYY-MM-DD_HH-MM-SS]`, RomM's own `DATETIME_TAG_PATTERN`).
pub fn strip_time_tag(name: &str) -> String {
    const SHAPE: &[u8] = b" [dddd-dd-dd_dd-dd-dd]";
    let bytes = name.as_bytes();
    let tagged_at = |i: usize| {
        bytes.len() >= i + SHAPE.len()
            && SHAPE.iter().enumerate().all(|(k, &s)| {
                let b = bytes[i + k];
                if s == b'd' {
                    b.is_ascii_digit()
                } else {
                    b == s
                }
            })
    };
    match (0..bytes.len()).find(|&i| tagged_at(i)) {
        Some(i) => format!("{}{}", &name[..i], &name[i + SHAPE.len()..]),
        None => name.to_string(),
    }
}

impl Client {
    fn saves_url(&self, path: &str, query: &[(&str, String)]) -> Url {
        let mut url = Url::parse(&crate::join(self.base(), path)).expect("valid base");
        if !query.is_empty() {
            url.query_pairs_mut()
                .extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        url
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let resp = request
            .header(reqwest::header::AUTHORIZATION, self.auth_header())
            .send()
            .await
            .context("Could not reach the RomM server")?;
        if resp.status().is_success() {
            return Ok(resp);
        }
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        Err(ApiError::from_answer(status, &text).into())
    }

    /// Ask RomM what to do with `saves`, this device's saves of ROM `rom_id`
    /// made by `emulator`. Only the operations for that ROM, slot and
    /// emulator matter to the caller: before 5.3 RomM answers for the whole
    /// account, and before 5.4 for every emulator.
    pub async fn negotiate(
        &self,
        device_id: &str,
        rom_id: u64,
        emulator: &str,
        saves: &[ClientSave],
    ) -> Result<Negotiation> {
        let body = serde_json::json!({
            "device_id": device_id,
            "saves": saves,
            "rom_ids": [rom_id],
            "emulators": [emulator],
        });
        let url = self.saves_url("/api/sync/negotiate", &[]);
        let resp = self.send(self.http().post(url).json(&body)).await?;
        let text = resp.text().await.unwrap_or_default();
        serde_json::from_str(&text).context("unexpected answer from RomM's save sync")
    }

    /// Close a negotiated session. A session RomM already closed (a later
    /// negotiate cancels it before 5.4) is fine.
    pub async fn complete_session(
        &self,
        session_id: u64,
        completed: u32,
        failed: u32,
    ) -> Result<()> {
        let url = self.saves_url(&format!("/api/sync/sessions/{session_id}/complete"), &[]);
        let body = serde_json::json!({
            "operations_completed": completed,
            "operations_failed": failed,
        });
        match self.send(self.http().post(url).json(&body)).await {
            Ok(_) => Ok(()),
            Err(e)
                if e.downcast_ref::<ApiError>()
                    .is_some_and(|a| matches!(a.status, 400 | 404)) =>
            {
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// The saves of ROM `rom_id` in `slot`, as this device sees them.
    pub async fn saves(&self, device_id: &str, rom_id: u64, slot: &str) -> Result<Vec<Save>> {
        let url = self.saves_url(
            "/api/saves",
            &[
                ("rom_id", rom_id.to_string()),
                ("device_id", device_id.to_string()),
                ("slot", slot.to_string()),
            ],
        );
        let resp = self.send(self.http().get(url)).await?;
        let text = resp.text().await.unwrap_or_default();
        serde_json::from_str(&text).context("unexpected answer from RomM for its saves")
    }

    /// Upload `save` as a new version of its slot. A slot that moved on
    /// since this device's last sync is [`SlotMovedOn`], unless
    /// [`NewSave::overwrite`].
    pub async fn upload_save(&self, device_id: &str, save: NewSave) -> Result<Save> {
        let mut query = vec![
            ("rom_id", save.rom_id.to_string()),
            ("emulator", save.emulator.clone()),
            ("slot", save.slot.clone()),
            ("device_id", device_id.to_string()),
            ("content_hash", save.content_hash.clone()),
            ("overwrite", save.overwrite.to_string()),
        ];
        if let Some(session) = save.session_id {
            query.push(("session_id", session.to_string()));
        }
        let url = self.saves_url("/api/saves", &query);
        let part = reqwest::multipart::Part::bytes(save.bytes)
            .file_name(save.file_name)
            .mime_str("application/octet-stream")?;
        let form = reqwest::multipart::Form::new().part("saveFile", part);
        let resp = match self.send(self.http().post(url).multipart(form)).await {
            Ok(resp) => resp,
            Err(e)
                if e.downcast_ref::<ApiError>()
                    .is_some_and(|a| a.status == 409) =>
            {
                return Err(e.context(SlotMovedOn));
            }
            Err(e) => return Err(e),
        };
        let text = resp.text().await.unwrap_or_default();
        serde_json::from_str(&text).context("unexpected answer from RomM for an uploaded save")
    }

    /// The bytes of save `save_id`. This device isn't marked as synced to it
    /// until [`Client::confirm_download`].
    pub async fn save_content(
        &self,
        device_id: &str,
        save_id: u64,
        session_id: Option<u64>,
    ) -> Result<Vec<u8>> {
        let mut query = vec![
            ("device_id", device_id.to_string()),
            ("optimistic", "false".to_string()),
        ];
        if let Some(session) = session_id {
            query.push(("session_id", session.to_string()));
        }
        let url = self.saves_url(&format!("/api/saves/{save_id}/content"), &query);
        let resp = self.send(self.http().get(url)).await?;
        Ok(resp
            .bytes()
            .await
            .context("downloading the save from RomM")?
            .to_vec())
    }

    /// Tell RomM this device now holds save `save_id`, written with
    /// `content_hash`.
    pub async fn confirm_download(
        &self,
        device_id: &str,
        save_id: u64,
        content_hash: &str,
    ) -> Result<()> {
        let url = self.saves_url(&format!("/api/saves/{save_id}/downloaded"), &[]);
        let body = serde_json::json!({ "device_id": device_id, "content_hash": content_hash });
        self.send(self.http().post(url).json(&body)).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_depot::test_server::{Resp, TestServer};
    use serde_json::json;
    use std::sync::Arc;

    fn client(server: &TestServer) -> Client {
        Client::new(crate::server_url(&server.base()).unwrap(), "rmm_TOKEN").unwrap()
    }

    #[test]
    fn strips_the_time_tag_romm_adds() {
        assert_eq!(strip_time_tag("Game [2026-04-18_09-42-01].srm"), "Game.srm");
        assert_eq!(strip_time_tag("Game [USA].srm"), "Game [USA].srm");
        assert_eq!(
            strip_time_tag("Game (USA) [2026-04-18_09-42-01]"),
            "Game (USA)"
        );
    }

    #[tokio::test]
    async fn negotiates_for_one_rom_and_emulator() {
        let seen = Arc::new(recorded::Seen::default());
        let s = seen.clone();
        let server = TestServer::start(move |req| {
            s.push(req.method.clone(), req.path.clone(), req.body.clone());
            match req.path.as_str() {
                "/api/sync/negotiate" => Resp::json(json!({
                    "session_id": 4,
                    "operations": [
                        {"action": "download", "rom_id": 7, "save_id": 9,
                         "file_name": "Game [2026-04-18_09-42-01].srm", "slot": "autosave"},
                        {"action": "delete", "rom_id": 7, "save_id": null, "file_name": "x"}
                    ],
                    "total_download": 1
                })),
                "/api/sync/sessions/4/complete" => Resp::json(json!({})),
                "/api/sync/sessions/5/complete" => Resp::status(400),
                _ => Resp::status(404),
            }
        });
        let api = client(&server);
        let local = ClientSave {
            rom_id: 7,
            file_name: "Game.srm".into(),
            slot: "autosave".into(),
            emulator: "snes9x".into(),
            content_hash: "abc".into(),
            updated_at: "2026-04-18T09:42:01Z".into(),
            file_size_bytes: 8,
        };
        let answer = api.negotiate("dev-1", 7, "snes9x", &[local]).await.unwrap();
        assert_eq!(answer.session_id, Some(4));
        assert_eq!(answer.operations[0].action, Action::Download);
        assert_eq!(answer.operations[0].save_id, Some(9));
        assert_eq!(answer.operations[1].action, Action::Unknown);
        api.complete_session(4, 1, 0).await.unwrap();
        api.complete_session(5, 1, 0).await.unwrap();

        let calls = seen.take();
        let body: serde_json::Value = serde_json::from_slice(&calls[0].2).unwrap();
        assert_eq!(calls[0].0, "POST");
        assert_eq!(body["device_id"], "dev-1");
        assert_eq!(body["rom_ids"], json!([7]));
        assert_eq!(body["emulators"], json!(["snes9x"]));
        assert_eq!(body["saves"][0]["content_hash"], "abc");
        assert_eq!(body["saves"][0]["slot"], "autosave");
        let done: serde_json::Value = serde_json::from_slice(&calls[1].2).unwrap();
        assert_eq!(done["operations_completed"], 1);
    }

    #[tokio::test]
    async fn uploads_downloads_and_confirms_with_this_device() {
        let seen = Arc::new(recorded::Seen::default());
        let s = seen.clone();
        let server = TestServer::start(move |req| {
            s.push(req.method.clone(), req.path.clone(), req.body.clone());
            let path = req.path.as_str();
            if path.starts_with("/api/saves?rom_id=7&emulator=snes9x&slot=autosave") {
                if path.contains("overwrite=false") && req.body.windows(4).any(|w| w == b"OLD!") {
                    return Resp {
                        body: br#"{"detail":"Slot has a newer save since your last sync"}"#
                            .to_vec(),
                        ..Resp::status(409)
                    };
                }
                Resp::json(
                    json!({"id": 12, "rom_id": 7, "file_name": "Game [2026-04-18_09-42-01].srm"}),
                )
            } else if path == "/api/saves?rom_id=7&device_id=dev-1&slot=autosave" {
                Resp::json(
                    json!([{"id": 12, "rom_id": 7, "file_name": "Game.srm", "slot": "autosave"}]),
                )
            } else if path == "/api/saves/12/content?device_id=dev-1&optimistic=false&session_id=3"
            {
                Resp {
                    body: b"SAVE".to_vec(),
                    ..Resp::status(200)
                }
            } else if path == "/api/saves/12/downloaded" {
                Resp::json(json!({}))
            } else {
                Resp::status(404)
            }
        });
        let api = client(&server);
        let save = |bytes: &[u8], overwrite| NewSave {
            rom_id: 7,
            file_name: "Game.srm".into(),
            slot: "autosave".into(),
            emulator: "snes9x".into(),
            content_hash: "abc".into(),
            session_id: Some(3),
            overwrite,
            bytes: bytes.to_vec(),
        };
        let stored = api
            .upload_save("dev-1", save(b"NEW!", false))
            .await
            .unwrap();
        assert_eq!(stored.id, 12);
        let refused = api
            .upload_save("dev-1", save(b"OLD!", false))
            .await
            .unwrap_err();
        assert!(
            refused.downcast_ref::<SlotMovedOn>().is_some(),
            "{refused:#}"
        );
        api.upload_save("dev-1", save(b"OLD!", true)).await.unwrap();

        let listed = api.saves("dev-1", 7, "autosave").await.unwrap();
        assert_eq!(listed[0].id, 12);
        assert_eq!(
            api.save_content("dev-1", 12, Some(3)).await.unwrap(),
            b"SAVE"
        );
        api.confirm_download("dev-1", 12, "def").await.unwrap();

        let calls = seen.take();
        let upload = &calls[0];
        assert!(upload.1.contains("device_id=dev-1"), "{}", upload.1);
        assert!(upload.1.contains("content_hash=abc"), "{}", upload.1);
        assert!(upload.1.contains("session_id=3"), "{}", upload.1);
        let body = String::from_utf8_lossy(&upload.2);
        assert!(
            body.contains("name=\"saveFile\"; filename=\"Game.srm\""),
            "{body}"
        );
        let confirm: serde_json::Value = serde_json::from_slice(&calls.last().unwrap().2).unwrap();
        assert_eq!(
            confirm,
            json!({"device_id": "dev-1", "content_hash": "def"})
        );
    }

    /// The requests a test server saw.
    mod recorded {
        #[derive(Default)]
        pub struct Seen(std::sync::Mutex<Vec<(String, String, Vec<u8>)>>);

        impl Seen {
            pub fn push(&self, method: String, path: String, body: Vec<u8>) {
                self.0.lock().unwrap().push((method, path, body));
            }

            pub fn take(&self) -> Vec<(String, String, Vec<u8>)> {
                std::mem::take(&mut self.0.lock().unwrap())
            }
        }
    }
}
