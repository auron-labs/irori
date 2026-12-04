//! Playing from RomM's own library folder, when it is on this computer or
//! mounted here: a ROM whose files are all there, of RomM's size and hash,
//! counts as installed. Irori only reads the folder: uninstalling forgets the
//! game, and the folder is guarded against every write and deletion
//! ([`irori_core::fs_guard::ensure_writable`]).
//!
//! RomM's API doesn't name its library path, so the user chooses it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_core::fs_guard::{self, OtherLaunchers};
use irori_core::{AppSettings, Event, LibraryFolderProblem, OpContext, Outcome, Runner};
use irori_engines::saves::{Served, served_stat};
use irori_romm_api::{Rom, RomFile};

use crate::records::{self, Checked, InstalledRecord, LibraryFolder};
use crate::{Download, Main, RommStore, download_plan, install};

/// How long a library folder on a network share gets to answer.
pub(crate) const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

/// How often a long check publishes what it found so far.
const PUBLISH_EVERY: Duration = Duration::from_secs(2);

/// RomM hashes what an archive holds, not the archive, so these are checked
/// by size alone.
const ARCHIVES: &[&str] = &[
    "7z", "bz2", "gz", "rar", "tar", "tbz2", "tgz", "txz", "xz", "zip",
];

/// The library folder as RomM's settings show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryFolderStatus {
    /// `None` when the folder is off.
    pub path: Option<PathBuf>,
    /// The folder was set up by another account. Irori still only reads it.
    pub other_account: bool,
    pub found: bool,
    pub checking: bool,
    /// Games playing from the folder.
    pub games: usize,
}

/// A ROM found whole in the library folder, and the hash checks made on the
/// way (kept also when it wasn't).
#[derive(Default)]
struct Search {
    record: Option<InstalledRecord>,
    checked: Vec<(String, Checked)>,
}

/// Look for every file of `download` where RomM keeps it below `folder`.
/// `go_on` stops a long hash. Blocking.
fn search(
    folder: &Path,
    rom: &Rom,
    download: &Download,
    checked: &BTreeMap<String, Checked>,
    go_on: &dyn Fn() -> bool,
) -> Search {
    let mut search = Search::default();
    search.record = record_of(folder, rom, download, checked, go_on, &mut search.checked);
    search
}

fn record_of(
    folder: &Path,
    rom: &Rom,
    download: &Download,
    checked: &BTreeMap<String, Checked>,
    go_on: &dyn Fn() -> bool,
    made: &mut Vec<(String, Checked)>,
) -> Option<InstalledRecord> {
    // The server's paths stay below the folder.
    let places = download
        .files
        .iter()
        .map(|(_, file)| irori_depot::path::normalize(&file.full_path).ok())
        .collect::<Option<Vec<_>>>()?;
    // A ROM of one file sits among its platform's; others in their own folder.
    let single = matches!(download.files.as_slice(), [(_, f)] if f.full_path == rom.full_path);
    let root = if single {
        places
            .first()?
            .rsplit_once('/')
            .map_or("", |(dir, _)| dir)
            .to_string()
    } else {
        irori_depot::path::normalize(&rom.full_path).ok()?
    };
    let in_root = places
        .iter()
        .map(|place| match root.as_str() {
            "" => Some(place.clone()),
            root => Some(place.strip_prefix(root)?.strip_prefix('/')?.to_string()),
        })
        .collect::<Option<Vec<_>>>()?;
    let main = match &download.main {
        Main::File(main) => {
            let i = download.files.iter().position(|(p, _)| p == main)?;
            in_root.get(i)?.clone()
        }
        Main::Folder if !single => String::new(),
        // A platform's folder is no game, and DOS games write into theirs.
        Main::Folder | Main::DosProgram => return None,
    };
    let mut served = Served::new();
    for ((place, in_root), (_, file)) in places.iter().zip(&in_root).zip(&download.files) {
        let path = irori_depot::path::join(folder, place);
        let stat = served_stat(&path).ok().filter(|_| path.is_file())?;
        if stat.0 != file.file_size_bytes
            || !hash_matches(&path, place, file, stat, checked, go_on, made)
        {
            return None;
        }
        served.insert(in_root.clone(), stat);
    }
    let dir = match root.as_str() {
        "" => folder.to_path_buf(),
        root => irori_depot::path::join(folder, root),
    };
    Some(InstalledRecord {
        title: rom.title().to_string(),
        install_path: dir.to_string_lossy().into_owned(),
        file: main,
        files: in_root,
        system: download.system.id.clone(),
        revision: download.revision(),
        size: download.size(),
        pinned_version: false,
        content: download.content,
        served,
        library: true,
    })
}

fn hash_matches(
    path: &Path,
    place: &str,
    file: &RomFile,
    stat: (u64, u64),
    checked: &BTreeMap<String, Checked>,
    go_on: &dyn Fn() -> bool,
    made: &mut Vec<(String, Checked)>,
) -> bool {
    let Some(sha1) = install::sha1_of(file).filter(|_| !ARCHIVES.contains(&&*file.extension()))
    else {
        return true;
    };
    let revision = file.revision();
    if let Some(before) = checked
        .get(place)
        .filter(|c| c.stat == stat && c.revision == revision)
    {
        return before.matches;
    }
    match irori_depot::hash::hash_file(path, &sha1, |_| go_on()) {
        Ok(matches) => {
            made.push((
                place.to_string(),
                Checked {
                    stat,
                    revision,
                    matches,
                },
            ));
            matches
        }
        Err(e) => {
            tracing::warn!("checking {}: {e}", path.display());
            false
        }
    }
}

/// The emulator `engine` (empty: the system's) names, when it writes saves
/// beside a game of `system`. Blocking.
fn writes_beside(app: &AppSettings, system: &str, engine: &str) -> Option<String> {
    let choice = irori_engines::play::choice_for(app, system, engine)?;
    let manifest = irori_engines::engine(&choice.engine)?;
    irori_engines::saves::writes_beside_game(&manifest, choice.core.as_deref())
        .then(|| manifest.name.clone())
}

/// One look at a folder at a time.
pub(crate) type Probe = parking_lot::Mutex<Option<(PathBuf, Arc<tokio::sync::Mutex<()>>)>>;

/// Whether `folder` is there and holds something: an unmounted share often
/// leaves its mount point behind, empty. Blocking.
fn holds_files(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some())
}

/// `look`, given up on a share that stopped answering.
async fn within_timeout<T>(look: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(ANSWER_TIMEOUT, look)
        .await
        .map_err(|_| LibraryFolderProblem::NotAnswering)?
}

impl RommStore {
    /// `f`, reading `folder`, off the async threads. A share that stopped
    /// answering keeps one thread waiting, not one per caller.
    async fn on_folder<T: Send + 'static>(
        &self,
        folder: &Path,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T> {
        let turn = {
            let mut probe = self.folder_probe.lock();
            match &*probe {
                Some((of, turn)) if of == folder => turn.clone(),
                _ => {
                    let turn = Arc::new(tokio::sync::Mutex::new(()));
                    *probe = Some((folder.to_path_buf(), turn.clone()));
                    turn
                }
            }
        };
        within_timeout(async move {
            let turn = turn.lock_owned().await;
            Self::blocking(move || {
                let _turn = turn;
                f()
            })
            .await
        })
        .await
    }

    async fn folder_there(&self, folder: &Path) -> Result<bool> {
        let dir = folder.to_path_buf();
        self.on_folder(folder, move || holds_files(&dir)).await
    }

    /// The library folder of the signed-in account.
    fn library_path(&self) -> Option<PathBuf> {
        let state = self.state.read();
        let auth = state.auth.as_ref()?;
        let folder = &state.folder;
        (!folder.path.is_empty() && folder.server == auth.server && folder.user_id == auth.user.id)
            .then(|| PathBuf::from(&folder.path))
    }

    pub async fn library_folder_status(&self) -> LibraryFolderStatus {
        let (path, games) = {
            let state = self.state.read();
            let path = &state.folder.path;
            (
                (!path.is_empty()).then(|| PathBuf::from(path)),
                state.installed.values().filter(|r| r.library).count(),
            )
        };
        let other_account = path.is_some() && self.library_path().is_none();
        let found = match &path {
            Some(path) => self.folder_there(path).await.unwrap_or(false),
            None => false,
        };
        LibraryFolderStatus {
            found,
            checking: self.checking_folder.load(Ordering::Relaxed),
            games,
            path,
            other_account,
        }
    }

    /// Play from `path`, RomM's library folder on this computer, or turn the
    /// folder off with `None`. [`Self::check_library_folder`] then looks for
    /// the games.
    pub async fn set_library_folder(&self, path: Option<PathBuf>) -> Result<()> {
        let auth = self
            .state
            .read()
            .auth
            .clone()
            .context("Sign in to RomM first")?;
        let app = (self.settings)();
        let owner = format!("romm:{}", self.layout.config.display());
        let chosen = path.clone();
        // Turning it off reads nothing there, so a hung share can't block it.
        within_timeout(Self::blocking(move || -> Result<()> {
            if let Some(folder) = &chosen {
                if !folder.is_absolute() || !folder.is_dir() {
                    bail!(LibraryFolderProblem::NotAFolder {
                        folder: folder.clone()
                    });
                }
                let resolved = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.clone());
                let own = fs_guard::protected_dirs(&app)
                    .into_iter()
                    .chain([irori_engines::bios::folder(&app.bios_folder)])
                    .chain(
                        app.library_folders
                            .iter()
                            .filter(|f| !f.path.trim().is_empty())
                            .map(|f| irori_core::paths::expand_home(&f.path)),
                    )
                    .chain(std::env::home_dir());
                for dir in own {
                    // As named and resolved: a folder not made yet has no
                    // resolved path (`/var` is a link on macOS).
                    let linked = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
                    if dir.starts_with(folder) || linked.starts_with(&resolved) {
                        bail!(LibraryFolderProblem::HoldsOwnFolder {
                            folder: folder.clone(),
                            own: dir,
                        });
                    }
                }
            }
            OtherLaunchers::set_read_only(&owner, chosen.as_deref())
        }))
        .await??;
        self.stop_library_check();
        let folder = LibraryFolder {
            server: auth.server,
            user_id: auth.user.id,
            path: path
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            ..Default::default()
        };
        self.update_folder(|f| *f = folder).await?;
        self.update_installed(|m| m.retain(|_, r| !r.library)).await
    }

    /// A check running now publishes nothing more: its folder or account is
    /// not the current one.
    pub(crate) fn stop_library_check(&self) {
        self.folder_generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Look in the library folder for the games not downloaded, and again for
    /// the ones playing from it.
    pub async fn check_library_folder(&self) -> Result<()> {
        Self::check_folder(self.this.clone()).await
    }

    /// [`Self::check_library_folder`] without keeping the store alive while
    /// it waits: dropping the store stops it.
    pub(crate) async fn check_folder(this: Weak<Self>) -> Result<()> {
        let Some(turn) = this.upgrade().map(|s| s.folder_scan.clone()) else {
            return Ok(());
        };
        let _scan = turn.lock_owned().await;
        let Some(store) = this.upgrade() else {
            return Ok(());
        };
        if store.state.read().auth.is_none() {
            return Ok(());
        }
        let Some(folder) = store.library_path() else {
            // Another account's folder: its games aren't this one's.
            if store.state.read().installed.values().any(|r| r.library) {
                store
                    .update_installed(|m| m.retain(|_, r| !r.library))
                    .await?;
            }
            return Ok(());
        };
        store.checking_folder.store(true, Ordering::Relaxed);
        drop(store);
        let result = Self::search_folder(&this, folder).await;
        if let Some(store) = this.upgrade() {
            store.checking_folder.store(false, Ordering::Relaxed);
            store.bus.emit(Event::LibraryChanged(Runner::Romm));
        }
        result
    }

    async fn search_folder(this: &Weak<Self>, folder: PathBuf) -> Result<()> {
        let Some(store) = this.upgrade() else {
            return Ok(());
        };
        let generation = store.folder_generation.load(Ordering::SeqCst);
        // A drive that isn't there keeps what was found on it.
        if !store.folder_there(&folder).await? {
            return Ok(());
        }
        let (apps, checked) = {
            let state = store.state.read();
            let mut apps: Vec<String> = state.roms.keys().cloned().collect();
            apps.extend(
                state
                    .installed
                    .iter()
                    .filter(|(app, r)| r.library && !state.roms.contains_key(*app))
                    .map(|(app, _)| app.clone()),
            );
            apps.sort();
            (apps, Arc::new(state.folder.checked.clone()))
        };
        drop(store);
        let mut found = Vec::new();
        let mut published = Instant::now();
        for app in apps {
            let Some(store) = this.upgrade() else {
                return Ok(());
            };
            if store.folder_generation.load(Ordering::SeqCst) != generation {
                return Ok(());
            }
            let rom = {
                let state = store.state.read();
                let downloaded = state.installed.get(&app).is_some_and(|r| !r.library);
                if downloaded
                    || state.folder.forgotten.contains(&app)
                    || state.folder.copies.contains(&app)
                {
                    continue;
                }
                state.roms.get(&app).cloned()
            };
            let search = store.search_for(&folder, rom, checked.clone(), generation, None);
            drop(store);
            found.push((app, search.await?));
            if published.elapsed() >= PUBLISH_EVERY {
                let Some(store) = this.upgrade() else {
                    return Ok(());
                };
                store
                    .publish(&folder, generation, std::mem::take(&mut found))
                    .await?;
                published = Instant::now();
            }
        }
        let Some(store) = this.upgrade() else {
            return Ok(());
        };
        store.publish(&folder, generation, found).await
    }

    /// Search `folder` for `rom`'s files. The future doesn't borrow the
    /// store, so a long hash doesn't keep it alive.
    fn search_for(
        &self,
        folder: &Path,
        rom: Option<Rom>,
        checked: Arc<BTreeMap<String, Checked>>,
        generation: u64,
        ctx: Option<&OpContext>,
    ) -> impl Future<Output = Result<Search>> + use<> {
        let (folder, app) = (folder.to_path_buf(), (self.settings)());
        let current = self.folder_generation.clone();
        let cancel = ctx.map(|c| c.cancel.clone()).unwrap_or_default();
        Self::blocking(move || {
            let Some(rom) = rom else {
                return Search::default();
            };
            match download_plan(&rom) {
                Some(download) if writes_beside(&app, &download.system.id, "").is_none() => {
                    search(&folder, &rom, &download, &checked, &|| {
                        current.load(Ordering::SeqCst) == generation && !cancel.is_cancelled()
                    })
                }
                _ => Search::default(),
            }
        })
    }

    /// Record what a check of `folder` found.
    async fn publish(
        &self,
        folder: &Path,
        generation: u64,
        found: Vec<(String, Search)>,
    ) -> Result<()> {
        // A drive pulled during the check isn't a library that emptied.
        if !self.folder_there(folder).await? {
            return Ok(());
        }
        let current = || self.folder_generation.load(Ordering::SeqCst) == generation;
        let checked: Vec<_> = found
            .iter()
            .flat_map(|(_, s)| s.checked.iter().cloned())
            .collect();
        if !checked.is_empty() {
            self.update_folder(|f| {
                if current() {
                    f.checked.extend(checked);
                }
            })
            .await?;
        }
        let changed: Vec<_> = {
            let state = self.state.read();
            found
                .into_iter()
                .filter(|(app, s)| state.installed.get(app) != s.record.as_ref())
                .collect()
        };
        if changed.is_empty() {
            return Ok(());
        }
        self.update_installed(|m| {
            for (app, search) in changed {
                // Downloaded or uninstalled while the check ran.
                // One guard: a second read behind a waiting writer deadlocks.
                let signed_out_or_forgotten = {
                    let state = self.state.read();
                    state.auth.is_none() || state.folder.forgotten.contains(&app)
                };
                if !current() || signed_out_or_forgotten || m.get(&app).is_some_and(|r| !r.library)
                {
                    continue;
                }
                match search.record {
                    Some(record) => m.insert(app, record),
                    None => m.remove(&app),
                };
            }
        })
        .await
    }

    async fn update_folder(&self, change: impl FnOnce(&mut LibraryFolder)) -> Result<()> {
        let _guard = self.files_lock.lock().await;
        let mut folder = self.state.read().folder.clone();
        change(&mut folder);
        if folder == self.state.read().folder {
            return Ok(());
        }
        let (layout, saved) = (self.layout.clone(), folder.clone());
        Self::blocking(move || records::save_library_folder(&layout, &saved)).await??;
        self.state.write().folder = folder;
        Ok(())
    }

    /// Install `app` from the library folder, when its files are there.
    pub(crate) async fn install_from_library(&self, app: &str, ctx: &OpContext) -> Result<bool> {
        let Some(folder) = self.library_path() else {
            return Ok(false);
        };
        self.update_folder(|f| {
            f.forgotten.remove(app);
        })
        .await?;
        let (copy, checked) = {
            let state = self.state.read();
            let downloaded = state.installed.get(app).is_some_and(|r| !r.library);
            (
                downloaded || state.folder.copies.contains(app),
                Arc::new(state.folder.checked.clone()),
            )
        };
        // A share that stopped answering falls back to the download.
        if copy || !self.folder_there(&folder).await.unwrap_or(false) {
            return Ok(false);
        }
        (ctx.step)("Checking the library folder");
        let rom = self.rom(app)?;
        let generation = self.folder_generation.load(Ordering::SeqCst);
        let search = self
            .search_for(&folder, Some(rom.clone()), checked, generation, Some(ctx))
            .await?;
        let Some(system) = search.record.as_ref().map(|r| r.system.clone()) else {
            install::log_line(ctx, "not in the library folder as RomM has it; downloading");
            return Ok(false);
        };
        self.publish(&folder, generation, vec![(app.to_string(), search)])
            .await?;
        install::log_line(ctx, "playing from the library folder");
        if let Some(system) = irori_engines::systems::get(&system) {
            self.fetch_firmware(&rom, system, ctx).await;
        }
        Ok(true)
    }

    /// Verify and repair for a library folder game: hash its files again.
    pub(crate) async fn recheck_library_game(&self, app: &str, ctx: &OpContext) -> Result<Outcome> {
        let folder = self
            .library_path()
            .context("The RomM library folder is off")?;
        if !self.folder_there(&folder).await? {
            return Ok(Outcome::Error(LibraryFolderProblem::Missing.to_string()));
        }
        let generation = self.folder_generation.load(Ordering::SeqCst);
        let rom = self.state.read().roms.get(app).cloned();
        let search = self
            .search_for(&folder, rom, Default::default(), generation, Some(ctx))
            .await?;
        if ctx.cancel.is_cancelled() {
            return Ok(Outcome::Abort);
        }
        let matches = search.record.is_some();
        let title = self.require_record(app)?.title;
        self.publish(&folder, generation, vec![(app.to_string(), search)])
            .await?;
        Ok(if matches {
            Outcome::Done
        } else {
            Outcome::Error(LibraryFolderProblem::Changed { title }.to_string())
        })
    }

    /// Refuse to start a library folder game that isn't as it was checked, or
    /// with an emulator that would write into the folder.
    pub(crate) async fn check_before_launch(
        &self,
        app: &str,
        record: &InstalledRecord,
        engine: &str,
    ) -> Result<()> {
        // Games kept after signing out still play from their folder.
        let folder = PathBuf::from(&self.state.read().folder.path);
        let (settings, record_now, engine) =
            ((self.settings)(), record.clone(), engine.to_string());
        let dir = folder.clone();
        let (emulator, there, same) = self
            .on_folder(&folder, move || {
                let game = Path::new(&record_now.install_path);
                (
                    writes_beside(&settings, &record_now.system, &engine),
                    holds_files(&dir),
                    record_now.served.iter().all(|(place, stat)| {
                        served_stat(&irori_depot::path::join(game, place))
                            .is_ok_and(|now| now == *stat)
                    }),
                )
            })
            .await?;
        let title = record.title.clone();
        let refusal = if let Some(emulator) = emulator {
            self.update_folder(|f| {
                f.copies.insert(app.to_string());
            })
            .await?;
            LibraryFolderProblem::SavesBeside { title, emulator }
        } else if !there {
            // The record stays for when the drive comes back.
            bail!(LibraryFolderProblem::Missing);
        } else if !same {
            LibraryFolderProblem::Changed { title }
        } else {
            return Ok(());
        };
        self.update_installed(|m| {
            m.remove(app);
        })
        .await?;
        bail!(refusal)
    }

    /// An uninstalled game isn't picked up again on its own.
    pub(crate) async fn forget_in_library(&self, app: &str) -> Result<()> {
        if self.library_path().is_none() {
            return Ok(());
        }
        self.update_folder(|f| {
            f.forgotten.insert(app.to_string());
        })
        .await
    }
}
