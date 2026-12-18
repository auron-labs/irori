use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{
    AppSettings, InstallInfoQuery, InstallRequest, LaunchRequest, OpContext, Outcome, RemoveArgs,
    SessionExpired, Store, UpdateRequest,
};
use irori_depot::test_server::{Resp, TestServer, serve_bytes};
use parking_lot::Mutex;
use serde_json::json;

use super::*;

mod installs;
mod library_folder;
mod playtime;

const TOKEN: &str = "rmm_test";

/// The firmware RomM keeps for the PlayStation platform.
const BIOS_BYTES: &[u8] = b"a PlayStation BIOS";

/// Paths for the BIOS index, once per run.
static ROOT: std::sync::LazyLock<tempfile::TempDir> = std::sync::LazyLock::new(|| {
    let dir = tempfile::tempdir().expect("temp dir");
    Paths::init(Paths::under(dir.path()));
    dir
});

/// RomM's answers; tests change `rom_bytes` and `revoked` as they go.
struct Server {
    rom_bytes: Mutex<Vec<u8>>,
    revoked: Mutex<bool>,
    /// The status of the firmware list.
    firmware_status: Mutex<u16>,
    saves: Mutex<SaveServer>,
    /// The server predates save sync.
    no_save_sync: Mutex<bool>,
    version: Mutex<String>,
    /// The status of the play session upload.
    play_status: Mutex<u16>,
    /// The play session uploads RomM stored.
    plays: Mutex<Vec<serde_json::Value>>,
    /// RomM answers each uploaded session with an error.
    refuse_plays: Mutex<bool>,
    /// The ROM property writes RomM stored, with their path.
    props: Mutex<Vec<(String, serde_json::Value)>>,
    devices: Mutex<installs::DeviceServer>,
}

/// RomM's saves of one device, with the rules of its negotiate and upload
/// reduced to what the tests reach.
#[derive(Default)]
struct SaveServer {
    stored: Vec<StoredSave>,
    /// The save this device last synced, and its hash.
    synced: Option<(u64, String)>,
    /// Uploads RomM stored, with their query.
    uploads: Vec<String>,
    /// Downloads this device confirmed, with their body.
    confirmed: Vec<serde_json::Value>,
    next_id: u64,
    /// Negotiate answers "upload" without comparing, as a server whose
    /// slot moves on between negotiate and upload would.
    stale_negotiate: bool,
}

struct StoredSave {
    id: u64,
    rom_id: u64,
    slot: String,
    emulator: String,
    file_name: String,
    bytes: Vec<u8>,
}

impl SaveServer {
    /// Another device uploads `bytes` to `slot`.
    fn upload_elsewhere(&mut self, slot: &str, emulator: &str, file_name: &str, bytes: &[u8]) {
        self.upload_for(7, slot, emulator, file_name, bytes);
    }

    fn upload_for(
        &mut self,
        rom_id: u64,
        slot: &str,
        emulator: &str,
        file_name: &str,
        bytes: &[u8],
    ) {
        self.next_id += 1;
        self.stored.push(StoredSave {
            id: self.next_id,
            rom_id,
            slot: slot.into(),
            emulator: emulator.into(),
            file_name: file_name.into(),
            bytes: bytes.to_vec(),
        });
    }

    fn newest(&self, rom_id: u64, slot: &str) -> Option<&StoredSave> {
        self.stored
            .iter()
            .rev()
            .find(|s| s.rom_id == rom_id && s.slot == slot)
    }

    fn json(save: &StoredSave) -> serde_json::Value {
        json!({
            "id": save.id, "rom_id": save.rom_id, "file_name": save.file_name,
            "slot": save.slot, "emulator": save.emulator,
            "content_hash": irori_romm_api::content_hash(&save.bytes),
            "updated_at": format!("2026-01-01T00:00:{:02}+00:00", save.id),
        })
    }

    fn negotiate(&self, body: &serde_json::Value) -> Resp {
        let mut operations = Vec::new();
        let client = body["saves"].as_array().and_then(|s| s.first());
        let rom_id = body["rom_ids"][0].as_u64().unwrap();
        // A server save the client didn't list is offered too.
        let slot = match client {
            Some(c) => c["slot"].as_str().unwrap().to_string(),
            None => match self.stored.iter().rev().find(|s| s.rom_id == rom_id) {
                Some(save) => save.slot.clone(),
                None => irori_engines::saves::AUTOSAVE_SLOT.to_string(),
            },
        };
        let slot = slot.as_str();
        let newest = self.newest(rom_id, slot);
        let synced = self.synced.as_ref();
        let action = match (client, newest) {
            (Some(_), _) if self.stale_negotiate => Some("upload"),
            (None, None) => None,
            (Some(_), None) => Some("upload"),
            (None, Some(n)) => (synced.map(|s| s.0) != Some(n.id)).then_some("download"),
            (Some(c), Some(n)) => {
                let hash = c["content_hash"].as_str().unwrap_or_default();
                let server_hash = irori_romm_api::content_hash(&n.bytes);
                let client_changed = synced.is_none_or(|s| s.1 != hash);
                let server_changed = synced.is_none_or(|s| s.0 != n.id);
                if hash == server_hash {
                    None
                } else {
                    match (client_changed, server_changed) {
                        (true, true) => Some("conflict"),
                        (true, false) => Some("upload"),
                        (false, true) => Some("download"),
                        (false, false) => None,
                    }
                }
            }
        };
        if let Some(action) = action {
            let mut op = json!({
                "action": action, "rom_id": rom_id, "slot": slot,
                "emulator": client.map_or("snes9x", |c| c["emulator"].as_str().unwrap()),
                "file_name": client.map_or("", |c| c["file_name"].as_str().unwrap()),
            });
            if let Some(n) = newest.filter(|_| action != "upload") {
                op["save_id"] = json!(n.id);
                op["emulator"] = json!(n.emulator);
                op["file_name"] = json!(n.file_name);
                op["server_updated_at"] = Self::json(n)["updated_at"].clone();
            }
            operations.push(op);
        }
        // An operation of another ROM, which a server before 5.3 sends.
        operations.push(json!({"action": "download", "rom_id": 99, "save_id": 1000, "file_name": "x.srm", "slot": slot}));
        Resp::json(json!({"session_id": 1, "operations": operations}))
    }

    fn upload(&mut self, query: &str, body: &[u8]) -> Resp {
        let param = |key: &str| {
            query
                .split('&')
                .find_map(|kv| kv.strip_prefix(&format!("{key}=")))
                .unwrap_or_default()
                .to_string()
        };
        let slot = param("slot");
        let rom_id: u64 = param("rom_id").parse().unwrap();
        let overwrite = param("overwrite") == "true";
        let moved_on = self
            .newest(rom_id, &slot)
            .is_some_and(|n| self.synced.as_ref().map(|s| s.0) != Some(n.id));
        if moved_on && !overwrite {
            return Resp {
                body: br#"{"detail":"Slot has a newer save since your last sync"}"#.to_vec(),
                ..Resp::status(409)
            };
        }
        let text = String::from_utf8_lossy(body);
        let name = text
            .split("filename=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .unwrap_or_default()
            .to_string();
        // The part's bytes sit between the blank line after its headers and
        // the closing boundary.
        let start = body.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let end = body.len() - body.iter().rev().skip(2).position(|&b| b == b'\n').unwrap() - 4;
        let bytes = &body[start..end];
        let tagged = name.replacen(
            '.',
            &format!(" [2026-01-01_00-00-{:02}].", self.next_id + 1),
            1,
        );
        self.upload_for(rom_id, &slot, &param("emulator"), &tagged, bytes);
        let stored = self.stored.last().unwrap();
        self.synced = Some((stored.id, irori_romm_api::content_hash(bytes)));
        self.uploads.push(query.to_string());
        Resp::json(Self::json(stored))
    }
}

fn rom_json(server: &Server) -> serde_json::Value {
    let bytes = server.rom_bytes.lock();
    json!([
        {
            "id": 7,
            "name": "Super Metroid",
            "fs_name_no_ext": "Super Metroid (Japan, USA)",
            "platform_slug": "snes",
            "platform_display_name": "Super Nintendo",
            "summary": "Samus returns.",
            "full_path": "roms/snes/Super Metroid (Japan, USA).sfc",
            "path_cover_large": "/assets/romm/resources/roms/1/7/cover/big.png?ts=1",
            "regions": ["USA"],
            "files": [
                {"id": 70, "file_name": "manual.pdf", "file_size_bytes": 3, "category": "manual"},
                {
                    "id": 71,
                    "file_name": "Super Metroid (Japan, USA).sfc",
                    "full_path": "roms/snes/Super Metroid (Japan, USA).sfc",
                    "file_size_bytes": bytes.len(),
                    "sha1_hash": hex::encode(<sha1::Sha1 as sha1::Digest>::digest(&*bytes)),
                }
            ]
        },
        {
            "id": 8,
            "name": "Super Mario 64",
            "fs_name_no_ext": "Super Mario 64 (USA)",
            "platform_slug": "n64",
            "platform_display_name": "Nintendo 64",
            "files": [{"id": 80, "file_name": "Super Mario 64 (USA).z64", "file_size_bytes": 8}]
        },
        {
            "id": 9,
            "name": "3D Monster Maze",
            "fs_name_no_ext": "3D Monster Maze (Europe)",
            "platform_slug": "zx81",
            "platform_display_name": "Sinclair ZX81",
            "files": [{"id": 90, "file_name": "3D Monster Maze (Europe).p", "file_size_bytes": 8}]
        },
        {
            "id": 10,
            "platform_id": 5,
            "name": "Final Fantasy VII",
            "fs_name_no_ext": "Final Fantasy VII (USA)",
            "full_path": "roms/psx/Final Fantasy VII (USA)",
            "platform_slug": "psx",
            "platform_display_name": "PlayStation",
            "files": [
                file_json(100, "roms/psx/Final Fantasy VII (USA)", "FF7.cue", None),
                file_json(101, "roms/psx/Final Fantasy VII (USA)", "FF7 (Track 1).bin", None),
                file_json(102, "roms/psx/Final Fantasy VII (USA)/manual", "Manual.pdf", Some("manual")),
            ]
        },
        {
            "id": 12,
            "name": "Zelda",
            "fs_name_no_ext": "Zelda",
            "full_path": "roms/switch/Zelda",
            "platform_slug": "switch",
            "platform_display_name": "Nintendo Switch",
            "files": [
                file_json(120, "roms/switch/Zelda", "Zelda [base].nsp", None),
                file_json(121, "roms/switch/Zelda/update", "Zelda [v65536].nsp", Some("update")),
                file_json(122, "roms/switch/Zelda/dlc", "Zelda DLC.nsp", Some("dlc")),
                file_json(123, "roms/switch/Zelda/manual", "Manual.pdf", Some("manual")),
            ]
        },
        {
            "id": 13,
            "name": "Pokémon Gold",
            "fs_name_no_ext": "Pokemon Gold (USA)",
            "platform_slug": "gbc",
            "platform_display_name": "Game Boy Color",
            "files": [file_json(130, "roms/gbc", "Pokemon Gold (USA).gbc", None)]
        },
        {
            "id": 14,
            "name": "Patapon",
            "fs_name_no_ext": "Patapon (USA)",
            "full_path": "roms/psp/Patapon (USA).iso",
            "platform_slug": "psp",
            "platform_display_name": "PlayStation Portable",
            "files": [file_json(140, "roms/psp", "Patapon (USA).iso", None)]
        },
        {
            "id": 15,
            "name": "Lumines",
            "fs_name_no_ext": "Lumines (USA)",
            "platform_slug": "psp",
            "platform_display_name": "PlayStation Portable",
            "files": [file_json(150, "roms/psp", "Lumines (USA).iso", None)]
        },
        {
            "id": 16,
            "name": "The Secret of Monkey Island",
            "fs_name_no_ext": "monkey",
            "full_path": "roms/scummvm/monkey",
            "platform_slug": "scummvm",
            "platform_display_name": "ScummVM",
            "files": [
                file_json(160, "roms/scummvm/monkey", "MONKEY.000", None),
                file_json(161, "roms/scummvm/monkey", "MONKEY.001", None),
            ]
        },
        {
            "id": 18,
            "name": "Crazy Taxi",
            "fs_name_no_ext": "Crazy Taxi (USA)",
            "platform_slug": "dc",
            "platform_display_name": "Dreamcast",
            "files": [file_json(180, "roms/dc", "Crazy Taxi (USA).chd", None)]
        },
        {
            "id": 11,
            "name": "Doom",
            "fs_name_no_ext": "Doom",
            "full_path": "roms/dos/Doom",
            "platform_slug": "dos",
            "platform_display_name": "DOS",
            "files": [
                file_json(110, "roms/dos/Doom", "INSTALL.EXE", Some("game")),
                file_json(111, "roms/dos/Doom", "DOOM.EXE", Some("game")),
                file_json(112, "roms/dos/Doom/DATA", "DOOM1.WAD", None),
            ]
        }
    ])
}

/// The bytes RomM serves for the file with `id` of the disc and folder
/// games.
fn file_bytes(id: u64) -> Vec<u8> {
    format!("file {id}").into_bytes()
}

fn file_json(id: u64, folder: &str, name: &str, category: Option<&str>) -> serde_json::Value {
    json!({
        "id": id,
        "file_name": name,
        "full_path": format!("{folder}/{name}"),
        "file_size_bytes": file_bytes(id).len(),
        "category": category,
    })
}

fn start_server() -> (TestServer, Arc<Server>) {
    let state = Arc::new(Server {
        rom_bytes: Mutex::new(b"SNES ROM v1".to_vec()),
        revoked: Mutex::new(false),
        firmware_status: Mutex::new(200),
        saves: Mutex::new(SaveServer::default()),
        no_save_sync: Mutex::new(false),
        version: Mutex::new("5.4.1".into()),
        play_status: Mutex::new(201),
        plays: Default::default(),
        refuse_plays: Default::default(),
        props: Default::default(),
        devices: Default::default(),
    });
    let s = state.clone();
    let server = TestServer::start(move |req| {
        let authorized =
            req.header("authorization") == Some(&format!("Bearer {TOKEN}")) && !*s.revoked.lock();
        if !authorized {
            return Resp {
                body: br#"{"detail":"Invalid token"}"#.to_vec(),
                ..Resp::status(401)
            };
        }
        let path = req.path.as_str();
        if path == "/api/users/me" {
            Resp::json(json!({"id": 1, "username": "samus"}))
        } else if path.starts_with("/api/devices/") {
            s.devices.lock().answer(req)
        } else if path == "/api/heartbeat" {
            Resp::json(json!({"SYSTEM": {"VERSION": *s.version.lock()}}))
        } else if path == "/api/play-sessions" {
            match *s.play_status.lock() {
                201 => {
                    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                    let results: Vec<_> = (0..body["sessions"].as_array().unwrap().len())
                        .map(|index| {
                            let status = if *s.refuse_plays.lock() {
                                "error"
                            } else {
                                "created"
                            };
                            json!({"index": index, "status": status})
                        })
                        .collect();
                    s.plays.lock().push(body);
                    Resp {
                        status: 201,
                        ..Resp::json(json!({"results": results}))
                    }
                }
                status => Resp {
                    body: br#"{"detail":"Forbidden"}"#.to_vec(),
                    ..Resp::status(status)
                },
            }
        } else if req.method == "PUT" && path.ends_with("/props") {
            // The same permission as play sessions.
            match *s.play_status.lock() {
                201 => {
                    let body = serde_json::from_slice(&req.body).unwrap();
                    s.props.lock().push((path.to_string(), body));
                    Resp::json(json!({}))
                }
                status => Resp {
                    body: br#"{"detail":"Forbidden"}"#.to_vec(),
                    ..Resp::status(status)
                },
            }
        } else if path.starts_with("/api/roms?") {
            Resp::json(json!({"items": rom_json(&s)}))
        } else if path == "/api/firmware?platform_id=5" {
            match *s.firmware_status.lock() {
                200 => Resp::json(json!([
                    {"id": 50, "platform_id": 5, "file_name": "scph5501.bin",
                     "file_size_bytes": BIOS_BYTES.len(), "md5_hash": "", "sha1_hash": ""},
                    {"id": 51, "platform_id": 5, "file_name": "other.bin",
                     "file_size_bytes": 3, "md5_hash": "", "sha1_hash": ""},
                ])),
                status => Resp {
                    body: br#"{"detail":"Insufficient scope"}"#.to_vec(),
                    ..Resp::status(status)
                },
            }
        } else if path == "/api/sync/negotiate" && *s.no_save_sync.lock() {
            Resp {
                body: br#"{"detail":"Not Found"}"#.to_vec(),
                ..Resp::status(404)
            }
        } else if path == "/api/sync/negotiate" {
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["device_id"], "dev-1");
            s.saves.lock().negotiate(&body)
        } else if path == "/api/sync/sessions/1/complete" {
            Resp::json(json!({}))
        } else if let Some((rom, slot)) = path
            .strip_prefix("/api/saves?rom_id=")
            .and_then(|q| q.split_once("&device_id=dev-1&slot="))
        {
            let rom: u64 = rom.parse().unwrap();
            let saves = s.saves.lock();
            let listed: Vec<_> = saves
                .stored
                .iter()
                .filter(|save| save.rom_id == rom && save.slot == slot)
                .map(SaveServer::json)
                .collect();
            Resp::json(json!(listed))
        } else if let Some(query) = path.strip_prefix("/api/saves?") {
            assert!(query.contains("device_id=dev-1"), "{query}");
            s.saves.lock().upload(query, &req.body)
        } else if let Some(rest) = path.strip_prefix("/api/saves/") {
            let (id, rest) = rest.split_once('/').unwrap();
            let id: u64 = id.parse().unwrap();
            let mut saves = s.saves.lock();
            if rest == "downloaded" {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                saves.synced = Some((id, body["content_hash"].as_str().unwrap().into()));
                saves.confirmed.push(body);
                Resp::json(json!({}))
            } else {
                assert!(rest.contains("optimistic=false"), "{rest}");
                let save = saves.stored.iter().find(|s| s.id == id).unwrap();
                Resp {
                    body: save.bytes.clone(),
                    ..Resp::status(200)
                }
            }
        } else if path == "/api/firmware/50/content/scph5501.bin" {
            serve_bytes(req, BIOS_BYTES, true)
        } else if path.starts_with("/api/roms/7/content/") && path.ends_with("?file_ids=71") {
            serve_bytes(req, &s.rom_bytes.lock(), true)
        } else if let Some((_, id)) = path
            .split_once("/content/")
            .and_then(|(_, rest)| rest.split_once("?file_ids="))
        {
            serve_bytes(req, &file_bytes(id.parse().unwrap()), true)
        } else {
            Resp::status(404)
        }
    });
    (server, state)
}

fn test_dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn store(dir: &Path) -> Arc<RommStore> {
    std::sync::LazyLock::force(&ROOT);
    let app = Arc::new(AppSettings {
        default_install_path: dir.join("Games").display().to_string(),
        bios_folder: dir.join("bios").display().to_string(),
        ..Default::default()
    });
    RommStore::with_layout(
        EventBus::new(),
        Arc::new(move || app.clone()),
        Layout {
            config: dir.join("config"),
            cache: dir.join("cache"),
        },
    )
}

fn login_input(server: &TestServer) -> String {
    serde_json::to_string(&signin::SignedIn {
        server: server.base(),
        token: TOKEN.into(),
        device_id: "dev-1".into(),
        scopes: irori_romm_api::SCOPES
            .iter()
            .map(|s| s.to_string())
            .collect(),
    })
    .unwrap()
}

async fn signed_in(dir: &Path, server: &TestServer) -> Arc<RommStore> {
    let s = store(dir);
    s.init().await.unwrap();
    let user = s.login(&login_input(server)).await.unwrap();
    assert_eq!(user.display_name, "samus (127.0.0.1)");
    s.refresh(false).await.unwrap();
    s
}

async fn install(s: &RommStore, app: &str) -> Outcome {
    s.install(app, &InstallRequest::default(), OpContext::detached())
        .await
        .unwrap()
}

#[tokio::test]
async fn lists_the_roms_of_systems_irori_plays() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    let games = s.games();
    assert_eq!(games.len(), 10);
    assert!(s.game("9").is_none(), "ZX81 games aren't playable");
    let metroid = s.game("7").unwrap();
    assert_eq!(metroid.title, "Super Metroid");
    assert_eq!(metroid.system.as_deref(), Some("snes"));
    assert!(metroid.installable && !metroid.is_installed);
    assert_eq!(
        metroid.art_cover.as_deref(),
        Some(
            format!(
                "{}/assets/romm/resources/roms/1/7/cover/big.png?ts=1",
                server.base()
            )
            .as_str()
        )
    );
    assert_eq!(
        metroid.store_url.as_deref(),
        Some(format!("{}/rom/7", server.base()).as_str())
    );
    let mario = s.game("8").unwrap();
    assert_eq!(mario.system.as_deref(), Some("n64"));
    assert!(mario.installable);

    let info = s
        .install_info("7", InstallPlatform::Linux, &InstallInfoQuery::default())
        .await
        .unwrap();
    assert_eq!(info.download_size, 11);
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    let file: PathBuf = dir
        .path()
        .join("Games/Super Metroid (Japan, USA)/Super Metroid (Japan, USA).sfc");
    assert_eq!(std::fs::read(&file).unwrap(), b"SNES ROM v1");
    let game = s.game("7").unwrap();
    assert!(game.is_installed);
    assert_eq!(
        game.install.as_ref().unwrap().executable,
        file.display().to_string()
    );
    assert!(s.is_available("7").await);
    assert!(!dir.path().join("Games/.romm-download/7").exists());

    // Signed out, the library is gone but the download stays playable.
    s.logout().await.unwrap();
    assert!(s.user().is_none());
    assert_eq!(s.games().len(), 1);
    assert!(s.game("7").unwrap().is_installed);
}

#[tokio::test]
async fn offers_and_applies_updates_when_the_file_changes() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    assert!(s.updatable_games().await.unwrap().is_empty());

    *state.rom_bytes.lock() = b"SNES ROM v2, patched".to_vec();
    s.refresh(false).await.unwrap();
    assert_eq!(s.updatable_games().await.unwrap(), vec!["7".to_string()]);

    // A pinned version is left alone.
    s.set_version_pinned("7", true).await.unwrap();
    assert!(s.updatable_games().await.unwrap().is_empty());
    s.set_version_pinned("7", false).await.unwrap();

    let outcome = s
        .update("7", &UpdateRequest::default(), OpContext::detached())
        .await
        .unwrap();
    assert!(matches!(outcome, Outcome::Done));
    let record = s.record("7").unwrap();
    assert_eq!(
        std::fs::read(record.path()).unwrap(),
        b"SNES ROM v2, patched"
    );
    assert!(s.updatable_games().await.unwrap().is_empty());

    // Everything survives a restart.
    let again = store(dir.path());
    again.init().await.unwrap();
    assert_eq!(again.games().len(), 10);
    assert!(again.game("7").unwrap().is_installed);

    let install_dir = PathBuf::from(&record.install_path);
    s.uninstall(
        "7",
        RemoveArgs {
            delete_files: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(!install_dir.exists());
    assert!(!s.game("7").unwrap().is_installed);
}

#[tokio::test]
async fn a_revoked_token_asks_to_sign_in_again() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    *state.revoked.lock() = true;
    let err = s.refresh(false).await.unwrap_err();
    assert!(SessionExpired::of(&err).is_some());

    let fresh = store(&dir.path().join("other"));
    fresh.init().await.unwrap();
    let err = fresh.login(&login_input(&server)).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        "RomM did not accept the sign-in. Try again."
    );
}

#[tokio::test]
async fn downloads_every_file_of_disc_and_folder_games() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    let info = s
        .install_info("10", InstallPlatform::Linux, &InstallInfoQuery::default())
        .await
        .unwrap();
    assert_eq!(info.download_size, 2 * file_bytes(100).len() as u64);
    assert!(matches!(install(&s, "10").await, Outcome::Done));
    let ff7 = dir.path().join("Games/Final Fantasy VII (USA)");
    assert_eq!(
        std::fs::read(ff7.join("FF7 (Track 1).bin")).unwrap(),
        file_bytes(101)
    );
    assert!(!ff7.join("manual").exists(), "extras stay on the server");
    assert_eq!(
        s.game("10").unwrap().install.as_ref().unwrap().executable,
        ff7.join("FF7.cue").display().to_string()
    );

    assert!(matches!(install(&s, "11").await, Outcome::Done));
    let doom = dir.path().join("Games/Doom");
    assert_eq!(
        std::fs::read(doom.join("DATA/DOOM1.WAD")).unwrap(),
        file_bytes(112)
    );
    let record = s.record("11").unwrap();
    assert_eq!(record.path(), doom.join("DOOM.EXE"));
    assert_eq!(record.files, ["DATA/DOOM1.WAD", "DOOM.EXE", "INSTALL.EXE"]);
    assert!(s.updatable_games().await.unwrap().is_empty());
}

#[tokio::test]
async fn fetches_the_bios_a_system_lacks_from_romms_firmware() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;

    assert!(matches!(install(&s, "10").await, Outcome::Done));
    let romm = dir.path().join("bios/RomM");
    assert_eq!(
        std::fs::read(romm.join("scph5501.bin")).unwrap(),
        BIOS_BYTES
    );
    assert!(
        !romm.join("other.bin").exists(),
        "only what the system's emulator looks for is fetched"
    );
    let index = irori_engines::bios::cached_index();
    assert!(
        index
            .files
            .iter()
            .any(|f| f.path == romm.join("scph5501.bin"))
    );
}

#[tokio::test]
async fn a_game_installs_when_romm_refuses_its_firmware() {
    let (server, state) = start_server();
    *state.firmware_status.lock() = 403;
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let mut events = s.bus.subscribe();

    assert!(matches!(install(&s, "10").await, Outcome::Done));
    assert!(!dir.path().join("bios/RomM").exists());
    assert!(s.user().is_some(), "the sign-in stands");
    let mut told = 0;
    while let Ok(event) = events.try_recv() {
        if matches!(event, Event::Notice(n) if n.title_key == Some("shell.notice.romm_firmware_denied"))
        {
            told += 1;
        }
    }
    assert_eq!(told, 1);
}

#[tokio::test]
async fn downloads_a_switch_games_updates_and_dlc_with_it() {
    let (server, _) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "12").await, Outcome::Done));

    let zelda = dir.path().join("Games/Zelda");
    for place in [
        "Zelda [base].nsp",
        "update/Zelda [v65536].nsp",
        "dlc/Zelda DLC.nsp",
    ] {
        assert!(zelda.join(place).is_file(), "{place}");
    }
    assert!(!zelda.join("manual").exists(), "extras stay on the server");
    let record = s.record("12").unwrap();
    assert!(record.content);
    assert_eq!(
        record.path(),
        zelda.join("Zelda [base].nsp"),
        "the emulator opens the game, not an update"
    );
    // A game with nothing but its own files has no content folder.
    assert!(matches!(install(&s, "10").await, Outcome::Done));
    assert!(!s.record("10").unwrap().content);
}

#[test]
fn picks_the_file_an_emulator_plays() {
    let file = |id, name: &str| RomFile {
        id,
        file_name: name.into(),
        ..Default::default()
    };
    let rom = |slug: &str, files| Rom {
        platform_slug: slug.into(),
        files,
        ..Default::default()
    };
    let main = |rom: &Rom| match download_plan(rom)?.main {
        Main::File(place) => Some(place),
        _ => None,
    };
    let snes = rom(
        "snes",
        vec![
            file(1, "Game.zip"),
            file(2, "Game.SMC"),
            file(3, "readme.txt"),
        ],
    );
    assert_eq!(main(&snes).as_deref(), Some("Game.SMC"));
    // RetroArch opens zipped cartridges; DuckStation doesn't open zips.
    let zipped = rom("sfam", vec![file(1, "readme.txt"), file(2, "Game.zip")]);
    assert_eq!(main(&zipped).as_deref(), Some("Game.zip"));
    assert!(download_plan(&rom("psx", vec![file(1, "Game.zip")])).is_none());
    for slug in ["msx", "jaguar"] {
        let zipped = rom(slug, vec![file(1, "Game.zip")]);
        assert_eq!(main(&zipped).as_deref(), Some("Game.zip"), "{slug}");
    }
    // A playlist opens before any of its discs.
    let discs = rom(
        "psx",
        vec![
            file(1, "Disc 1.cue"),
            file(2, "Disc 2.cue"),
            file(3, "Game.m3u"),
        ],
    );
    assert_eq!(main(&discs).as_deref(), Some("Game.m3u"));
    assert!(download_plan(&rom("snes", vec![file(1, "readme.txt")])).is_none());
    assert_eq!(system_of("genesis"), Some("genesis"));
    assert_eq!(system_of("dc"), Some("dreamcast"));
    assert_eq!(system_of("neo-geo-cd"), Some("neogeocd"));
    assert_eq!(system_of("switch-2"), Some("switch2"));
    assert_eq!(system_of("psvita"), Some("psvita"));
    assert_eq!(system_of("saturn"), Some("saturn"));
    assert_eq!(system_of("turbografx-cd"), Some("pcecd"));
    assert_eq!(system_of("sega32"), Some("32x"));
    for (slug, system) in [
        ("pc-fx", "pcfx"),
        ("intellivision", "intellivision"),
        ("odyssey-2", "odyssey2"),
        ("pokemon-mini", "pokemini"),
        ("atari8bit", "atari800"),
        ("amiga", "amiga"),
        ("c64", "c64"),
        ("atari-st", "atarist"),
    ] {
        assert_eq!(system_of(slug), Some(system), "{slug}");
    }
    assert_eq!(system_of("zx81"), None);
}

/// RetroArch, as if Irori had installed it, so sync finds its saves.
fn install_retroarch() {
    install_engine("retroarch");
}

/// The emulator `engine`, as if Irori had installed it.
fn install_engine(engine: &str) {
    let dir = irori_engines::dirs::engine(engine).join("1.0");
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join(engine);
    std::fs::write(&program, b"").unwrap();
    irori_engines::state::update(|state| {
        let managed = state.managed.entry(engine.into()).or_default();
        if managed.is_empty() {
            managed.push(irori_engines::state::ManagedInstall {
                version: "1.0".into(),
                dir: dir.clone(),
                program: program.clone(),
                size: 0,
                installed_at: String::new(),
                url: String::new(),
            });
        }
    })
    .unwrap();
}

/// Held by tests that use RetroArch's save folder, which every store in
/// this process shares.
static RETROARCH_SAVES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Super Metroid's battery save in RetroArch's folder.
fn metroid_srm() -> PathBuf {
    let srm = irori_engines::retroarch::home().join("saves/Snes9x/Super Metroid (Japan, USA).srm");
    std::fs::create_dir_all(srm.parent().unwrap()).unwrap();
    srm
}

async fn sync(s: &RommStore, direction: irori_core::SyncDirection) -> anyhow::Result<String> {
    s.sync_saves("7", direction, "", OpContext::detached())
        .await
}

#[tokio::test]
async fn syncs_a_retroarch_battery_save_with_romm() {
    use irori_core::SyncDirection::Auto;

    let _saves = RETROARCH_SAVES.lock().await;
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    install_retroarch();
    assert!(s.game("7").unwrap().cloud_save_enabled);
    let srm = metroid_srm();

    // Saves made before sync go up as they are, under their own name.
    std::fs::write(&srm, b"SRAM 1").unwrap();
    let said = sync(&s, Auto).await.unwrap();
    assert!(said.contains("Uploaded"), "{said}");
    {
        let saves = state.saves.lock();
        assert_eq!(saves.uploads.len(), 1);
        let query = &saves.uploads[0];
        assert!(query.contains("slot=autosave"), "{query}");
        assert!(query.contains("&emulator=snes9x&"), "{query}");
        assert!(query.contains("overwrite=false"), "{query}");
        assert_eq!(saves.stored[0].bytes, b"SRAM 1");
        assert_eq!(
            saves.stored[0].file_name,
            "Super Metroid (Japan, USA) [2026-01-01_00-00-01].srm"
        );
    }

    // Nothing changed on either side: nothing moves.
    assert_eq!(sync(&s, Auto).await.unwrap(), "");
    assert_eq!(state.saves.lock().uploads.len(), 1);

    // Another device saved since: its save comes down under the name the
    // core reads, and RomM hears of it only once it is written.
    state.saves.lock().upload_elsewhere(
        "autosave",
        "snes9x",
        "Super Metroid (Japan, USA) [2026-01-02_00-00-00].srm",
        b"SRAM 2",
    );
    let said = sync(&s, Auto).await.unwrap();
    assert!(said.contains("Downloaded"), "{said}");
    assert_eq!(std::fs::read(&srm).unwrap(), b"SRAM 2");
    {
        let saves = state.saves.lock();
        assert_eq!(saves.confirmed.len(), 1);
        assert_eq!(
            saves.confirmed[0]["content_hash"],
            irori_romm_api::content_hash(b"SRAM 2")
        );
    }
    assert!(
        !dir.path().join("Games/x.srm").exists(),
        "other ROMs' operations are skipped"
    );
    let records = records::load_saves(&s.layout);
    let record = &records["7/snes9x/autosave"];
    assert_eq!(record.server, server.base() + "/");
    assert_eq!(record.hash, irori_romm_api::content_hash(b"SRAM 2"));
    assert_eq!(record.engine, "retroarch");

    assert_eq!(sync(&s, Auto).await.unwrap(), "");
    assert_eq!(state.saves.lock().uploads.len(), 1);
}

#[tokio::test]
async fn saves_changed_on_both_sides_wait_for_the_users_choice() {
    use irori_core::SaveConflict;
    use irori_core::SyncDirection::{Auto, Download, ForceDownload, ForceUpload};

    let _saves = RETROARCH_SAVES.lock().await;
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    install_retroarch();
    let srm = metroid_srm();
    std::fs::write(&srm, b"ours 1").unwrap();
    sync(&s, Auto).await.unwrap();
    let other_device = |bytes: &[u8]| {
        state.saves.lock().upload_elsewhere(
            "autosave",
            "snes9x",
            "Super Metroid (Japan, USA) [2026-02-01_00-00-00].srm",
            bytes,
        )
    };

    // Both sides moved on: nothing is overwritten, whichever direction.
    other_device(b"theirs 2");
    std::fs::write(&srm, b"ours 2").unwrap();
    for direction in [Auto, Download] {
        let e = sync(&s, direction).await.unwrap_err();
        assert!(SaveConflict::of(&e).is_some(), "{e:#}");
    }
    assert_eq!(std::fs::read(&srm).unwrap(), b"ours 2");
    assert_eq!(state.saves.lock().uploads.len(), 1);

    // An upload RomM refuses because the slot moved on is a conflict too.
    state.saves.lock().stale_negotiate = true;
    let e = sync(&s, Auto).await.unwrap_err();
    assert!(SaveConflict::of(&e).is_some(), "{e:#}");
    state.saves.lock().stale_negotiate = false;
    assert_eq!(state.saves.lock().uploads.len(), 1);

    // Keeping this computer's saves puts them over the server's.
    sync(&s, ForceUpload).await.unwrap();
    {
        let saves = state.saves.lock();
        assert!(saves.uploads.last().unwrap().contains("overwrite=true"));
        assert_eq!(saves.newest(7, "autosave").unwrap().bytes, b"ours 2");
    }
    assert_eq!(sync(&s, Auto).await.unwrap(), "");

    // Keeping the server's brings them down over this computer's.
    other_device(b"theirs 3");
    std::fs::write(&srm, b"ours 3").unwrap();
    assert!(SaveConflict::of(&sync(&s, Auto).await.unwrap_err()).is_some());
    sync(&s, ForceDownload).await.unwrap();
    assert_eq!(std::fs::read(&srm).unwrap(), b"theirs 3");
    assert_eq!(sync(&s, Auto).await.unwrap(), "");
    assert_eq!(state.saves.lock().uploads.len(), 2);
}

/// A sync of game 7 with these game settings.
async fn sync_with(s: &RommStore, settings: irori_core::GameSettings) -> anyhow::Result<String> {
    let ctx = OpContext {
        settings: Some(Arc::new(settings)),
        ..OpContext::detached()
    };
    s.sync_saves("7", irori_core::SyncDirection::Download, "", ctx)
        .await
}

#[tokio::test]
async fn says_why_saves_arent_synced_without_failing_the_sync() {
    let _saves = RETROARCH_SAVES.lock().await;
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    install_retroarch();
    let status = |settings| async { s.save_status("7", settings).await.unwrap() };

    let synced = status(Default::default()).await;
    assert_eq!(synced.engine.as_deref(), Some("RetroArch (Snes9x)"));
    assert_eq!(synced.off, None);

    // An emulator Irori knows no save layout of.
    let xemu = irori_core::GameSettings {
        engine: "xemu".into(),
        ..Default::default()
    };
    let said = sync_with(&s, xemu.clone()).await.unwrap();
    assert!(said.contains("xemu"), "{said}");
    assert_eq!(
        status(xemu).await.off,
        Some(SavesOff::NoLayout("xemu".into()))
    );

    // RetroArch on the user's own settings.
    let own = irori_core::GameSettings {
        engine_own_settings: true,
        ..Default::default()
    };
    let said = sync_with(&s, own.clone()).await.unwrap();
    assert!(said.contains("own settings"), "{said}");
    assert!(matches!(
        status(own).await.off,
        Some(SavesOff::OwnSettings(_))
    ));

    // A server without save sync.
    *state.no_save_sync.lock() = true;
    let said = sync_with(&s, Default::default()).await.unwrap();
    assert!(said.contains("RomM 5.0"), "{said}");
    assert_eq!(
        status(Default::default()).await.off,
        Some(SavesOff::ServerTooOld)
    );
    assert!(state.saves.lock().uploads.is_empty());
}

#[tokio::test]
async fn a_sign_in_without_the_save_scopes_asks_once_and_stays_signed_in() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = store(dir.path());
    s.init().await.unwrap();
    let old_sign_in = serde_json::to_string(&signin::SignedIn {
        server: server.base(),
        token: TOKEN.into(),
        device_id: String::new(),
        scopes: Vec::new(),
    })
    .unwrap();
    s.login(&old_sign_in).await.unwrap();
    s.refresh(false).await.unwrap();
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    let mut events = s.bus.subscribe();

    for _ in 0..2 {
        let said = sync(&s, irori_core::SyncDirection::Download).await.unwrap();
        assert!(said.contains("Sign in to RomM again"), "{said}");
    }
    let mut told = 0;
    while let Ok(event) = events.try_recv() {
        if matches!(event, Event::Notice(n) if n.title_key == Some("shell.notice.romm_saves_denied"))
        {
            told += 1;
        }
    }
    assert_eq!(told, 1);
    assert!(s.user().is_some(), "the sign-in stands");
    s.refresh(false).await.unwrap();
    assert_eq!(
        s.save_status("7", Default::default()).await.unwrap().off,
        Some(SavesOff::SignInAgain)
    );
    assert!(state.saves.lock().uploads.is_empty());
}

#[tokio::test]
async fn a_revoked_token_during_save_sync_asks_to_sign_in_again() {
    let _saves = RETROARCH_SAVES.lock().await;
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    install_retroarch();
    *state.revoked.lock() = true;
    let e = sync(&s, irori_core::SyncDirection::Auto).await.unwrap_err();
    assert!(SessionExpired::of(&e).is_some(), "{e:#}");
}

#[tokio::test]
async fn keeps_the_saves_a_download_replaced() {
    use irori_core::SyncDirection::ForceDownload;

    let _saves = RETROARCH_SAVES.lock().await;
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "7").await, Outcome::Done));
    install_retroarch();
    let srm = metroid_srm();
    let kept = Paths::get().game_replaced_saves_dir(&irori_core::GameId::new(Runner::Romm, "7"));
    let _ = irori_core::fs_guard::remove_dir_all(&kept);
    let _ = std::fs::remove_file(&srm);
    let on_server = |bytes: &[u8]| {
        state.saves.lock().upload_elsewhere(
            "autosave",
            "snes9x",
            "Super Metroid (Japan, USA) [2026-03-01_00-00-00].srm",
            bytes,
        )
    };
    let generations = || -> Vec<Vec<u8>> {
        let mut dirs: Vec<_> = std::fs::read_dir(&kept)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        dirs.sort();
        dirs.iter()
            .map(|d| std::fs::read(d.join("Super Metroid (Japan, USA).srm")).unwrap())
            .collect()
    };

    // Nothing was replaced, so nothing is kept.
    on_server(b"server 0");
    sync(&s, ForceDownload).await.unwrap();
    assert!(generations().is_empty());

    // Each download keeps what it replaced, the newest few only.
    for n in 1..=7 {
        std::fs::write(&srm, format!("local {n}")).unwrap();
        on_server(format!("server {n}").as_bytes());
        sync(&s, ForceDownload).await.unwrap();
        assert_eq!(
            std::fs::read(&srm).unwrap(),
            format!("server {n}").as_bytes()
        );
    }
    let kept_bytes = generations();
    assert_eq!(kept_bytes.len(), 5);
    assert_eq!(kept_bytes.last().unwrap(), b"local 7");
    assert_eq!(kept_bytes.first().unwrap(), b"local 3");

    // A copy that can't be made leaves the saves as they were.
    irori_core::fs_guard::remove_dir_all(&kept).unwrap();
    std::fs::write(&kept, b"not a folder").unwrap();
    std::fs::write(&srm, b"precious").unwrap();
    on_server(b"server 8");
    let e = sync(&s, ForceDownload).await.unwrap_err();
    assert!(format!("{e:#}").contains("keep a copy"), "{e:#}");
    assert_eq!(std::fs::read(&srm).unwrap(), b"precious");
    std::fs::remove_file(&kept).unwrap();
}

#[tokio::test]
async fn a_save_of_several_files_syncs_as_one_zip() {
    let _saves = RETROARCH_SAVES.lock().await;
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "13").await, Outcome::Done));
    install_retroarch();
    let folder = irori_engines::retroarch::home().join("saves/Gambatte");
    std::fs::create_dir_all(&folder).unwrap();
    let srm = folder.join("Pokemon Gold (USA).srm");
    let rtc = folder.join("Pokemon Gold (USA).rtc");
    let _ = std::fs::remove_file(&rtc);
    let newest_zip = || {
        let saves = state.saves.lock();
        let save = saves.newest(13, "irori-retroarch-gambatte").unwrap();
        assert!(save.file_name.ends_with(".zip"), "{}", save.file_name);
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(save.bytes.clone())).unwrap();
        (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
            .collect::<Vec<_>>()
    };

    // A cartridge without a clock saves one file; it still goes up as the
    // core's zip, so adding the clock later is no change of format.
    std::fs::write(&srm, b"battery 1").unwrap();
    sync_game(&s, "13").await.unwrap();
    assert_eq!(newest_zip(), ["Pokemon Gold (USA).srm"]);
    std::fs::write(&srm, b"battery 2").unwrap();
    std::fs::write(&rtc, b"clock 2").unwrap();
    let said = sync_game(&s, "13").await.unwrap();
    assert!(said.contains("Uploaded Pokemon Gold (USA).zip"), "{said}");
    assert_eq!(
        newest_zip(),
        ["Pokemon Gold (USA).rtc", "Pokemon Gold (USA).srm"]
    );
    std::fs::remove_file(&rtc).unwrap();
    sync_game(&s, "13").await.unwrap();
    assert_eq!(newest_zip(), ["Pokemon Gold (USA).srm"]);
    std::fs::write(&rtc, b"clock 3").unwrap();
    sync_game(&s, "13").await.unwrap();
    assert_eq!(state.saves.lock().uploads.len(), 4);

    // A computer that has neither file gets both back.
    std::fs::remove_file(&srm).unwrap();
    std::fs::remove_file(&rtc).unwrap();
    state.saves.lock().synced = None;
    let said = sync_game(&s, "13").await.unwrap();
    assert!(said.contains("Downloaded"), "{said}");
    assert_eq!(std::fs::read(&srm).unwrap(), b"battery 2");
    assert_eq!(std::fs::read(&rtc).unwrap(), b"clock 3");
}

/// A sync of game `app` with RetroArch's Gambatte core, whatever else the
/// tests installed.
async fn sync_game(s: &RommStore, app: &str) -> anyhow::Result<String> {
    let ctx = OpContext {
        settings: Some(Arc::new(irori_core::GameSettings {
            engine: "retroarch:gambatte".into(),
            ..Default::default()
        })),
        ..OpContext::detached()
    };
    s.sync_saves(app, irori_core::SyncDirection::Auto, "", ctx)
        .await
}

#[tokio::test]
async fn mgba_syncs_the_save_beside_the_rom() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "13").await, Outcome::Done));
    install_engine("mgba");
    let ctx = || OpContext {
        settings: Some(Arc::new(irori_core::GameSettings {
            engine: "mgba".into(),
            ..Default::default()
        })),
        ..OpContext::detached()
    };
    let sav = dir
        .path()
        .join("Games/Pokemon Gold (USA)/Pokemon Gold (USA).sav");

    std::fs::write(&sav, b"cartridge").unwrap();
    let said = s
        .sync_saves("13", irori_core::SyncDirection::Auto, "", ctx())
        .await
        .unwrap();
    assert!(said.contains("Uploaded Pokemon Gold (USA).sav"), "{said}");
    {
        let saves = state.saves.lock();
        let query = saves.uploads.last().unwrap();
        assert!(query.contains("&emulator=mgba&slot=autosave"), "{query}");
    }
    // The save is no game file: the ROM has no update to offer.
    assert!(s.updatable_games().await.unwrap().is_empty());

    state.saves.lock().upload_for(
        13,
        "autosave",
        "mgba",
        "Pokemon Gold (USA) [2026-04-01_00-00-00].sav",
        b"cartridge 2",
    );
    s.sync_saves("13", irori_core::SyncDirection::Auto, "", ctx())
        .await
        .unwrap();
    assert_eq!(std::fs::read(&sav).unwrap(), b"cartridge 2");
}

/// PPSSPP as a portable install, so its memory stick is inside the test's
/// folders rather than the user's own.
fn ppsspp_memory_stick() -> PathBuf {
    install_engine("ppsspp");
    let user = irori_engines::dirs::engine("ppsspp").join("1.0/user");
    std::fs::create_dir_all(&user).unwrap();
    user.join("PSP/SAVEDATA")
}

fn ppsspp_settings() -> irori_core::GameSettings {
    irori_core::GameSettings {
        engine: "ppsspp".into(),
        ..Default::default()
    }
}

/// Start `app` as services do, let `play` write saves, then end it.
async fn play(s: &RommStore, apps: &[&str], play: impl FnOnce()) {
    for app in apps {
        let request = irori_core::LaunchRequest {
            state: None,
            settings: ppsspp_settings(),
            environment: Default::default(),
            option: None,
            extra_args: Vec::new(),
            offline: false,
            skip_version_check: false,
            log_file: PathBuf::new(),
        };
        s.launch(app, &request, OpContext::detached())
            .await
            .unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    play();
    for app in apps {
        s.after_exit(app, 60).await.unwrap();
    }
}

async fn sync_psp(s: &RommStore, app: &str) -> anyhow::Result<String> {
    let ctx = OpContext {
        settings: Some(Arc::new(ppsspp_settings())),
        ..OpContext::detached()
    };
    s.sync_saves(app, irori_core::SyncDirection::Auto, "", ctx)
        .await
}

#[tokio::test]
async fn ppsspp_learns_a_games_save_folders_and_restores_them_elsewhere() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "14").await, Outcome::Done));
    assert!(matches!(install(&s, "15").await, Outcome::Done));
    let stick = ppsspp_memory_stick();
    let write = |rel: &str, bytes: &[u8]| {
        let path = stick.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    write("ULUS10000OTHER/DATA.BIN", b"another game");

    // Not played yet and nothing on the server: nothing to do.
    assert_eq!(sync_psp(&s, "14").await.unwrap(), "");

    // Two games of the emulator at once: their changes can't be told apart.
    play(&s, &["14", "15"], || {
        write("UCUS98711DATA/DATA.BIN", b"whose?")
    })
    .await;
    assert_eq!(sync_psp(&s, "14").await.unwrap(), "");

    play(&s, &["14"], || write("UCUS98711DATA/DATA.BIN", b"level 2")).await;
    let said = sync_psp(&s, "14").await.unwrap();
    assert!(said.contains("Uploaded Patapon (USA).zip"), "{said}");
    let uploaded = {
        let saves = state.saves.lock();
        assert!(saves.uploads.last().unwrap().contains("slot=irori-ppsspp"));
        saves.newest(14, "irori-ppsspp").unwrap().bytes.clone()
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(uploaded)).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
        .collect();
    assert_eq!(names, ["0/UCUS98711DATA/DATA.BIN"]);

    // A fresh computer restores the folders before the game first runs,
    // and knows them as the game's from then on.
    irori_core::fs_guard::remove_dir_all(stick.join("UCUS98711DATA")).unwrap();
    std::fs::remove_file(s.layout.saves_file()).unwrap();
    state.saves.lock().synced = None;
    let said = sync_psp(&s, "14").await.unwrap();
    assert!(said.contains("Downloaded"), "{said}");
    assert_eq!(
        std::fs::read(stick.join("UCUS98711DATA/DATA.BIN")).unwrap(),
        b"level 2"
    );
    assert_eq!(
        std::fs::read(stick.join("ULUS10000OTHER/DATA.BIN")).unwrap(),
        b"another game"
    );
    let records = records::load_saves(&s.layout);
    assert_eq!(
        records["14/ppsspp/irori-ppsspp"].learned,
        ["0/UCUS98711DATA"]
    );
    assert_eq!(sync_psp(&s, "14").await.unwrap(), "");
}

#[tokio::test]
async fn scummvm_syncs_the_games_own_save_folder() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "16").await, Outcome::Done));
    install_engine("scummvm");
    let ctx = || OpContext {
        settings: Some(Arc::new(irori_core::GameSettings {
            engine: "scummvm".into(),
            ..Default::default()
        })),
        ..OpContext::detached()
    };
    let folder = irori_engines::saves::game_dir("scummvm", "romm-16");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("monkey.s01"), b"on the ship").unwrap();

    let said = s
        .sync_saves("16", irori_core::SyncDirection::Auto, "", ctx())
        .await
        .unwrap();
    assert!(said.contains("Uploaded monkey.zip"), "{said}");
    assert!(state.saves.lock().uploads[0].contains("slot=irori-scummvm"));

    // A fresh computer gets the folder back before the game first starts.
    irori_core::fs_guard::remove_dir_all(&folder).unwrap();
    state.saves.lock().synced = None;
    s.sync_saves("16", irori_core::SyncDirection::Download, "", ctx())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(folder.join("monkey.s01")).unwrap(),
        b"on the ship"
    );
}

#[tokio::test]
async fn a_dos_games_saves_are_the_files_it_wrote_in_its_folder() {
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "11").await, Outcome::Done));
    install_engine("dosbox-staging");
    let ctx = || OpContext {
        settings: Some(Arc::new(irori_core::GameSettings {
            engine: "dosbox-staging".into(),
            ..Default::default()
        })),
        ..OpContext::detached()
    };
    let doom = dir.path().join("Games/Doom");
    let zip_names = |state: &Server| {
        let saves = state.saves.lock();
        let save = saves.newest(11, "irori-dosbox-staging").unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(save.bytes.clone())).unwrap();
        (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
            .collect::<Vec<_>>()
    };

    // Nothing written yet: the served files are no saves.
    assert_eq!(
        s.sync_saves("11", irori_core::SyncDirection::Auto, "", ctx())
            .await
            .unwrap(),
        ""
    );

    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(doom.join("DOOMSAV0.DSG"), b"E1M3").unwrap();
    std::fs::write(doom.join("DATA/DOOM1.WAD"), b"patched by the game").unwrap();
    s.sync_saves("11", irori_core::SyncDirection::Auto, "", ctx())
        .await
        .unwrap();
    assert_eq!(zip_names(&state), ["DATA/DOOM1.WAD", "DOOMSAV0.DSG"]);

    // An update from RomM keeps what the game wrote.
    s.update("11", &UpdateRequest::default(), OpContext::detached())
        .await
        .unwrap();
    assert_eq!(std::fs::read(doom.join("DOOMSAV0.DSG")).unwrap(), b"E1M3");
    assert_eq!(
        std::fs::read(doom.join("DATA/DOOM1.WAD")).unwrap(),
        b"patched by the game"
    );
    assert_eq!(
        std::fs::read(doom.join("DOOM.EXE")).unwrap(),
        file_bytes(111),
        "files the game left alone are updated"
    );

    // A fresh install gets the saves laid over the served files.
    s.uninstall(
        "11",
        RemoveArgs {
            delete_files: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(matches!(install(&s, "11").await, Outcome::Done));
    assert_eq!(
        std::fs::read(doom.join("DATA/DOOM1.WAD")).unwrap(),
        file_bytes(112)
    );
    state.saves.lock().synced = None;
    s.sync_saves("11", irori_core::SyncDirection::Download, "", ctx())
        .await
        .unwrap();
    assert_eq!(std::fs::read(doom.join("DOOMSAV0.DSG")).unwrap(), b"E1M3");
    assert_eq!(
        std::fs::read(doom.join("DATA/DOOM1.WAD")).unwrap(),
        b"patched by the game"
    );
    assert!(doom.join("DOOM.EXE").is_file(), "no served file is removed");

    // Repair puts the server's files back.
    s.repair("11", OpContext::detached()).await.unwrap();
    assert_eq!(
        std::fs::read(doom.join("DATA/DOOM1.WAD")).unwrap(),
        file_bytes(112)
    );
}

#[tokio::test]
async fn the_flycast_core_restores_and_uploads_the_games_memory_units() {
    use std::io::Write as _;
    let _saves = RETROARCH_SAVES.lock().await;
    let (server, state) = start_server();
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    assert!(matches!(install(&s, "18").await, Outcome::Done));
    install_retroarch();
    let ctx = || OpContext {
        settings: Some(Arc::new(irori_core::GameSettings {
            engine: "retroarch:flycast".into(),
            ..Default::default()
        })),
        ..OpContext::detached()
    };
    let folder = irori_engines::retroarch::home().join("saves/Flycast");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Shared.A1.bin"), b"another game").unwrap();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file(
        "0/Crazy Taxi (USA).A1.bin",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(b"crazy box").unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    state.saves.lock().upload_for(
        18,
        "irori-retroarch-flycast",
        "flycast",
        "Crazy Taxi (USA) [2026-05-01_00-00-00].zip",
        &bytes,
    );

    s.sync_saves("18", irori_core::SyncDirection::Download, "", ctx())
        .await
        .unwrap();
    let unit = folder.join("Crazy Taxi (USA).A1.bin");
    assert_eq!(std::fs::read(&unit).unwrap(), b"crazy box");

    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&unit, b"crazy box, new record").unwrap();
    let said = s
        .sync_saves("18", irori_core::SyncDirection::Auto, "", ctx())
        .await
        .unwrap();
    assert!(said.contains("Uploaded"), "{said}");
    let uploaded = state
        .saves
        .lock()
        .newest(18, "irori-retroarch-flycast")
        .unwrap()
        .bytes
        .clone();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(uploaded)).unwrap();
    assert_eq!(zip.len(), 1);
    assert_eq!(
        zip.by_index(0).unwrap().name().unwrap(),
        "0/Crazy Taxi (USA).A1.bin"
    );
    assert_eq!(
        std::fs::read(folder.join("Shared.A1.bin")).unwrap(),
        b"another game"
    );
}

#[tokio::test]
async fn badges_the_release_kind_and_disc_a_rom_is_named_for() {
    let rom = |id: u64, slug: &str, name: &str, regions: &[&str], files: &[&str]| {
        let files: Vec<_> = (id * 10..)
            .zip(files)
            .map(|(file, name)| file_json(file, "roms", name, None))
            .collect();
        json!({"id": id, "fs_name_no_ext": name, "platform_slug": slug,
               "regions": regions, "files": files})
    };
    let disc = "Game (USA) (Disc 2)";
    let update = "Game [0100ABCD12340800][v131072]";
    let beta = "Game (USA) (Beta)";
    let roms = json!([
        rom(1, "ps2", disc, &["USA"], &["Game (USA) (Disc 2).chd"]),
        rom(
            2,
            "switch",
            update,
            &[],
            &["Game [0100ABCD12340800][v131072].nsp"]
        ),
        rom(
            3,
            "snes",
            beta,
            &["USA", "Beta"],
            &["Game (USA) (Beta).sfc"]
        ),
        // One disc kept as a cue sheet and its track.
        rom(4, "psx", "Saga (Disc 1)", &[], &["Saga.cue", "Saga.bin"]),
        rom(
            5,
            "snes",
            "Game (USA) [h1]",
            &["USA"],
            &["Game (USA) [h1].sfc"]
        ),
    ]);
    let server = TestServer::start(move |req| match req.path.as_str() {
        "/api/users/me" => Resp::json(json!({"id": 1, "username": "samus"})),
        path if path.starts_with("/api/roms?") => Resp::json(json!({"items": roms})),
        _ => Resp::status(404),
    });
    let dir = test_dir();
    let s = signed_in(dir.path(), &server).await;
    let tags = |app: &str| s.game(app).unwrap().tags.clone();
    assert_eq!(tags("1"), ["USA", "Disc 2"]);
    assert_eq!(tags("2"), ["Update"]);
    assert_eq!(tags("3"), ["USA", "Beta"], "badged once");
    assert_eq!(tags("4"), ["Disc 1"]);
    assert_eq!(tags("5"), ["USA", "Hack"]);

    // Signed out, a download's file or folder name still says what it is.
    for (app, folder, files) in [
        ("1", "1", &["Game (USA) (Disc 2).chd"][..]),
        ("2", "2", &["Game [0100ABCD12340800][v131072].nsp"]),
        ("3", "3", &["Game (USA) (Beta).sfc"]),
        ("4", "Saga (Disc 1)", &["Saga.cue", "Saga.bin"]),
        ("5", "5", &["Game (USA) [h1].sfc"]),
    ] {
        let folder = dir.path().join("imported").join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        for file in files {
            std::fs::write(folder.join(file), b"x").unwrap();
        }
        s.import(app, &folder, InstallPlatform::Linux)
            .await
            .unwrap();
    }
    s.logout().await.unwrap();
    let tags = |app: &str| s.game(app).unwrap().tags.clone();
    assert_eq!(tags("1"), ["Disc 2"]);
    assert_eq!(tags("2"), ["Update"]);
    assert_eq!(tags("3"), ["Beta"]);
    assert_eq!(tags("4"), ["Disc 1"]);
    assert_eq!(tags("5"), ["Hack"]);
}
