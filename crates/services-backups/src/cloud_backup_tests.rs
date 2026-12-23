//! Keeping the cloud saves a forced upload replaces, over a store whose cloud
//! is a map of files, wrapped in the account layer the app puts around it.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use irori_core::{
    CloudSaveLocation, EventBus, ExtraInfo, GameId, GameInfo, InstallInfo, InstallInfoQuery,
    InstallPlatform, InstallRequest, LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome,
    RemoveArgs, Runner, SaveBackupFailed, Store, SyncDirection, UpdateRequest, UserInfo,
    async_trait,
};
use parking_lot::Mutex;

use crate::BackupsServiceExt as _;
use crate::save_snapshots::{SaveSnapshot, SnapshotOrigin};
use crate::tests::isolate_paths;
use irori_services::{Backend, MultiAccountStore, SlotDirs};

/// A store whose cloud saves are the files in `cloud` (by path), and whose
/// forced upload makes the cloud hold the folder's files.
struct CloudStore {
    game: Arc<GameInfo>,
    cloud: Mutex<BTreeMap<String, Vec<u8>>>,
    /// Why the copy fails, when it does.
    failure: Mutex<Option<fn() -> anyhow::Error>>,
    syncs: Mutex<Vec<SyncDirection>>,
}

#[async_trait]
impl Store for CloudStore {
    fn runner(&self) -> Runner {
        Runner::Gog
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        None
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("no accounts")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        vec![self.game.clone()]
    }
    fn game(&self, app: &str) -> Option<Arc<GameInfo>> {
        (*self.game.app_name == *app).then(|| self.game.clone())
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("not installable")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not installable")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not installable")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not installable")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        Ok(())
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        Ok(())
    }
    fn supports_cloud_saves(&self) -> bool {
        true
    }
    async fn sync_saves(
        &self,
        _: &str,
        direction: SyncDirection,
        saves: &str,
        _: OpContext,
    ) -> Result<String> {
        self.syncs.lock().push(direction);
        if direction == SyncDirection::ForceUpload {
            let mut cloud = self.cloud.lock();
            cloud.clear();
            for entry in std::fs::read_dir(saves)?.flatten() {
                cloud.insert(
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read(entry.path())?,
                );
            }
        }
        Ok("Saves synced".into())
    }
    async fn download_cloud_saves(
        &self,
        _: &str,
        save_path: &str,
        dest: &Path,
        _: OpContext,
    ) -> Result<Option<Vec<CloudSaveLocation>>> {
        if let Some(failure) = *self.failure.lock() {
            return Err(failure());
        }
        std::fs::create_dir_all(dest.join("0"))?;
        for (name, bytes) in &*self.cloud.lock() {
            std::fs::write(dest.join("0").join(name), bytes)?;
        }
        Ok(Some(vec![CloudSaveLocation {
            name: String::new(),
            location: save_path.into(),
        }]))
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not launchable")
    }
}

/// A game, as the app holds it: the store inside a [`MultiAccountStore`],
/// with local saves `slot1.sav` ("local") and cloud saves `slot1.sav`
/// ("cloud one") and `cloud only.sav`.
struct Game {
    b: Backend,
    id: GameId,
    store: Arc<CloudStore>,
    saves: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

fn game(app: &str) -> Game {
    isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let info = Arc::new(
        GameInfo {
            runner: Some(Runner::Gog),
            app_name: app.into(),
            title: app.into(),
            is_installed: true,
            install: Some(irori_core::InstalledInfo {
                install_path: dir.path().display().to_string(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            cloud_save_enabled: true,
            ..Default::default()
        }
        .finalize(),
    );
    let id = info.id();
    let store = Arc::new(CloudStore {
        game: info,
        cloud: Mutex::new(BTreeMap::from([
            ("slot1.sav".to_string(), b"cloud one".to_vec()),
            ("cloud only.sav".to_string(), b"cloud two".to_vec()),
        ])),
        failure: Mutex::default(),
        syncs: Mutex::default(),
    });
    let accounts: irori_core::DynStore = MultiAccountStore::with_roots(
        store.clone(),
        EventBus::new(),
        Arc::new(|_: &SlotDirs| -> Arc<CloudStore> { unreachable!("one account") }),
        dir.path().join("config"),
        dir.path().join("cache"),
    );
    let b = Backend::start_headless(move |_, _| vec![accounts]).unwrap();
    crate::register(&b);
    let saves = dir.path().join("saves");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot1.sav"), b"local").unwrap();
    b.settings.set_game_value(
        &id,
        "savesPath",
        Some(serde_json::Value::String(saves.display().to_string())),
    );
    Game {
        b,
        id,
        store,
        saves,
        _dir: dir,
    }
}

impl Game {
    fn sync(&self, direction: SyncDirection) -> Result<String> {
        self.b
            .runtime()
            .block_on(self.b.sync_saves(&self.id, direction))
    }

    fn snapshots(&self) -> Vec<SaveSnapshot> {
        self.b.runtime().block_on(self.b.save_snapshots(&self.id))
    }

    fn cloud_copies(&self) -> Vec<SaveSnapshot> {
        let mut copies = self.snapshots();
        copies.retain(|s| s.origin == SnapshotOrigin::Cloud);
        copies
    }

    fn cloud_names(&self) -> Vec<String> {
        self.store.cloud.lock().keys().cloned().collect()
    }
}

#[test]
fn a_forced_upload_keeps_the_cloud_saves_it_replaces() {
    let g = game("keeps-the-cloud-saves");

    g.sync(SyncDirection::ForceUpload).unwrap();

    assert_eq!(g.cloud_names(), ["slot1.sav"], "the upload replaced them");
    let kept = g.cloud_copies();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].reason, "before-forced-upload");
    assert_eq!(kept[0].files, 2);

    // The cloud now holds what this device holds: nothing more to keep.
    g.sync(SyncDirection::ForceUpload).unwrap();
    assert_eq!(g.cloud_copies().len(), 1);
}

#[test]
fn a_forced_upload_waits_for_a_cloud_copy_it_cannot_make() {
    let g = game("waits-for-the-cloud-copy");
    *g.store.failure.lock() = Some(|| anyhow::anyhow!("the cloud can't be reached"));
    let before = g.store.cloud.lock().clone();

    let e = g.sync(SyncDirection::ForceUpload).unwrap_err();

    assert!(SaveBackupFailed::of(&e).is_some(), "{e:#}");
    assert!(g.store.syncs.lock().is_empty(), "nothing was uploaded");
    assert_eq!(*g.store.cloud.lock(), before);
    assert!(g.cloud_copies().is_empty());
}

#[test]
fn a_forced_upload_can_skip_keeping_the_cloud_copy() {
    let g = game("skips-the-cloud-copy");
    *g.store.failure.lock() = Some(|| anyhow::anyhow!("the cloud can't be reached"));

    g.b.runtime()
        .block_on(g.b.sync_saves_with(&g.id, SyncDirection::ForceUpload, true))
        .unwrap();

    assert_eq!(g.cloud_names(), ["slot1.sav"], "the upload went ahead");
    assert!(g.cloud_copies().is_empty());
}

#[test]
fn a_forced_upload_keeps_one_cloud_copy_with_earlier_saves_off() {
    let g = game("keeps-one-copy-with-saves-off");
    g.b.settings.update_app(|s| s.save_snapshots = 0);

    g.sync(SyncDirection::ForceUpload).unwrap();
    assert_eq!(g.cloud_copies().len(), 1, "the upload deleted a cloud file");
    assert_eq!(g.snapshots().len(), 1, "and nothing else is kept");

    // Nothing in the cloud is missing here now, so nothing is deleted.
    std::fs::write(g.saves.join("slot2.sav"), b"two").unwrap();
    g.sync(SyncDirection::ForceUpload).unwrap();
    assert_eq!(g.snapshots().len(), 1);
}

#[test]
fn restoring_a_cloud_copy_keeps_the_saves_it_replaces() {
    let g = game("restores-the-cloud-copy");
    g.sync(SyncDirection::ForceUpload).unwrap();
    let copy = g.cloud_copies().remove(0);
    std::fs::write(g.saves.join("slot1.sav"), b"played since").unwrap();

    g.b.runtime()
        .block_on(g.b.restore_save_snapshot(&g.id, &copy.id))
        .unwrap();

    assert_eq!(
        std::fs::read(g.saves.join("slot1.sav")).unwrap(),
        b"cloud one"
    );
    assert_eq!(
        std::fs::read(g.saves.join("cloud only.sav")).unwrap(),
        b"cloud two"
    );
    let undo = &g.snapshots()[0];
    assert_eq!(undo.reason, "restore");
    assert_eq!(undo.origin, SnapshotOrigin::Device);
    let held = crate::save_snapshots::folder(&g.id).join(&undo.id);
    assert_eq!(
        std::fs::read(held.join("0/slot1.sav")).unwrap(),
        b"played since",
        "what was there is kept first"
    );
}

#[test]
fn a_cloud_copy_that_fails_says_why() {
    use irori_core::SaveBackupCause::{Other, TooLarge, Unreachable};
    let cause = |name: &str, failure: fn() -> anyhow::Error| {
        let g = game(name);
        *g.store.failure.lock() = Some(failure);
        let e = g.sync(SyncDirection::ForceUpload).unwrap_err();
        SaveBackupFailed::of(&e).expect("a failed copy").cause
    };

    assert_eq!(
        cause("cause-too-large", || {
            anyhow::Error::new(irori_depot::TooLarge).context("slot1.sav")
        }),
        TooLarge
    );
    assert_eq!(
        cause("cause-offline", || irori_core::net::WorkingOffline.into()),
        Unreachable
    );
    assert_eq!(cause("cause-other", || anyhow::anyhow!("500")), Other);
}
