//! Save sync with the RomM server ([`irori_core::Store::sync_saves`]).
//!
//! A ROM's saves are those of the emulator it plays with, resolved as a
//! launch resolves it (the game's choice, else the system's default), found
//! through the engine's save layout ([`irori_engines::saves`]). RomM's
//! negotiate compares them with the server's and says what to do; Irori
//! carries out only the operations for this ROM, slot and emulator.
//! Downloads are confirmed to RomM only after the files are written.
//!
//! What each ROM's saves last synced as is kept per computer in
//! `saves.json` ([`SaveRecord`]), never in Irori's own sync or backups.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use std::sync::atomic::Ordering;

use irori_core::{
    GameId, Notice, NoticeLevel, OpContext, Paths, Runner, SaveConflict, SyncDirection,
};
use irori_engines::saves::{GameSaves, NotSynced};
use irori_romm_api::saves::{Action, ClientSave, NewSave, SlotMovedOn, strip_time_tag};
use irori_romm_api::{ApiError, Client, content_hash};

use crate::RommStore;
use crate::records::{self, Auth, SaveRecord};

/// What one sync did, for the message it returns.
#[derive(Default)]
struct Done {
    uploaded: Option<String>,
    downloaded: Option<String>,
}

/// Why a RomM game's saves aren't synced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavesOff {
    /// The sign-in predates save sync: its token lacks the scopes, or RomM
    /// didn't name this device.
    SignInAgain,
    /// The server has no save sync (older than RomM 5.0).
    ServerTooOld,
    /// The emulator (named) keeps no saves Irori knows how to find.
    NoLayout(String),
    /// The emulator (named) isn't installed, so it has no saves here.
    NotInstalled(String),
    /// RetroArch (named) runs on the user's own settings.
    OwnSettings(String),
    /// The emulator (named) keeps saves per game only once the user agrees
    /// to a change of its settings (PCSX2's memory card); `declined` when
    /// they said no.
    SetupNeeded { engine: String, declined: bool },
}

impl SavesOff {
    /// What a sync says instead of syncing.
    fn message(&self) -> String {
        match self {
            SavesOff::SignInAgain => "Sign in to RomM again to allow save sync".into(),
            SavesOff::ServerTooOld => "Save sync needs RomM 5.0 or later".into(),
            SavesOff::NoLayout(engine) => {
                format!(
                    "Irori doesn’t know where {engine} keeps each game’s saves, so they aren’t synced"
                )
            }
            SavesOff::NotInstalled(engine) => {
                format!("{engine} isn’t installed, so there are no saves to sync")
            }
            SavesOff::SetupNeeded { engine, .. } => format!(
                "{engine} keeps every game’s saves on shared memory cards, so they aren’t synced"
            ),
            SavesOff::OwnSettings(engine) => format!(
                "{engine} uses its own settings, so Irori doesn’t know where it keeps saves"
            ),
        }
    }
}

/// A RomM game's save sync as the saves panel shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveStatus {
    /// The emulator whose saves are synced (`RetroArch (Snes9x)`).
    pub engine: Option<String>,
    /// Why they aren't, when they aren't.
    pub off: Option<SavesOff>,
    /// Unix time of the last sync on this computer.
    pub last_synced: Option<u64>,
}

/// The emulator's name, with the core for a RetroArch core.
fn engine_name(manifest: &irori_engines::EngineManifest, core: Option<&str>) -> String {
    match core.and_then(|c| manifest.core(c)) {
        Some(core) => format!("{} ({})", manifest.name, core.name),
        None => manifest.name.clone(),
    }
}

impl RommStore {
    /// The saves `app` syncs with the emulator its settings choose, or why
    /// none are.
    async fn game_saves(
        &self,
        app: &str,
        settings: std::sync::Arc<irori_core::GameSettings>,
    ) -> Result<(Option<String>, Result<GameSaves, SavesOff>)> {
        let record = self.require_record(app)?;
        let app_settings = (self.settings)();
        let (system, game) = (record.system.clone(), crate::game_file(app, &record));
        let record = record.clone();
        let library = record.library;
        let found = Self::blocking(move || -> Result<_> {
            let choice = irori_engines::play::choice_for(&app_settings, &system, &settings.engine)
                .with_context(|| format!("No emulator plays {system} games"))?;
            let manifest = irori_engines::engine(&choice.engine)
                .with_context(|| format!("Irori does not know the emulator {}", choice.engine))?;
            let name = engine_name(&manifest, choice.core.as_deref());
            // Saves beside a game of RomM's library folder would be written
            // into it; the launch refuses such an emulator.
            let core = choice.core.as_deref();
            if irori_engines::saves::spec_for(&manifest, core).is_none()
                || (library && irori_engines::saves::writes_beside_game(&manifest, core))
            {
                return Ok((Some(name.clone()), Err(SavesOff::NoLayout(name))));
            }
            let Ok(installation) =
                irori_engines::play::installation_for(&manifest, &settings.engine_version)
            else {
                return Ok((Some(name.clone()), Err(SavesOff::NotInstalled(name))));
            };
            let saves = irori_engines::saves::for_game(
                &manifest,
                choice.core.as_deref(),
                &installation,
                &game,
                settings.engine_own_settings,
            )
            .map_err(|e| match e {
                NotSynced::NoLayout { .. } => SavesOff::NoLayout(name.clone()),
                NotSynced::OwnSettings { .. } => SavesOff::OwnSettings(name.clone()),
                NotSynced::SetupNeeded { declined, .. } => SavesOff::SetupNeeded {
                    engine: name.clone(),
                    declined,
                },
            });
            Ok((Some(name), saves))
        })
        .await??;
        let (name, mut saves) = found;
        if let Ok(own) = &mut saves
            && own.in_game_folder()
        {
            *own = own
                .clone()
                .with_game_folder(PathBuf::from(&record.install_path), record.served.clone());
        }
        if let Ok(learned) = &mut saves
            && learned.is_learned()
        {
            let entries = self.record_of(app, learned).await?.learned;
            *learned = learned.clone().with_learned(entries);
        }
        Ok((name, saves))
    }

    /// What `app`'s `saves` last synced as on this computer, with this server.
    async fn record_of(&self, app: &str, saves: &GameSaves) -> Result<SaveRecord> {
        let key = records::save_key(app, &saves.emulator, &saves.slot);
        let server = self.state.read().auth.as_ref().map(|a| a.server.clone());
        let layout = self.layout.clone();
        Self::blocking(move || {
            records::load_saves(&layout)
                .remove(&key)
                .filter(|r| Some(&r.server) == server.as_ref())
                .unwrap_or_default()
        })
        .await
    }

    /// Change what `app`'s `saves` last synced as.
    async fn update_record(
        &self,
        app: &str,
        saves: &GameSaves,
        change: impl FnOnce(&mut SaveRecord) + Send + 'static,
    ) -> Result<()> {
        let key = records::save_key(app, &saves.emulator, &saves.slot);
        let server = self
            .state
            .read()
            .auth
            .as_ref()
            .map(|a| a.server.clone())
            .unwrap_or_default();
        let engine = saves.engine.clone();
        let layout = self.layout.clone();
        let _guard = self.files_lock.lock().await;
        Self::blocking(move || {
            let mut all = records::load_saves(&layout);
            let record = all.entry(key).or_default();
            // A record of another server starts over.
            if record.server != server {
                *record = SaveRecord::default();
            }
            record.server = server;
            record.engine = engine;
            change(record);
            records::save_saves(&layout, &all)
        })
        .await?
    }

    /// Record what a learned layout's roots hold before `app` starts, so
    /// the session's changes can be told apart afterwards. Never stops a
    /// launch.
    pub(crate) async fn start_session(&self, app: &str, settings: &irori_core::GameSettings) {
        let saves = match self.game_saves(app, settings.clone().into()).await {
            Ok((_, Ok(saves))) if saves.is_learned() => saves,
            Ok(_) => return,
            Err(e) => {
                tracing::warn!("save layout of RomM game {app}: {e:#}");
                return;
            }
        };
        let snapshot = {
            let saves = saves.clone();
            match Self::blocking(move || saves.snapshot()).await {
                Ok(Ok(snapshot)) => snapshot,
                Ok(Err(e)) | Err(e) => {
                    tracing::warn!("recording the saves of RomM game {app}: {e:#}");
                    return;
                }
            }
        };
        let mut sessions = self.sessions.lock();
        // Two games of one engine at once: neither session's changes can
        // be told apart.
        let mut overlapped = false;
        for other in sessions
            .values_mut()
            .filter(|s| s.saves.engine == saves.engine)
        {
            other.overlapped = true;
            overlapped = true;
        }
        sessions.insert(
            app.to_string(),
            Session {
                saves,
                before: snapshot,
                overlapped,
            },
        );
    }

    /// Learn which entries `app`'s session created or changed.
    pub(crate) async fn end_session(&self, app: &str) -> Result<()> {
        let Some(session) = self.sessions.lock().remove(app) else {
            return Ok(());
        };
        if session.overlapped {
            tracing::info!(
                "RomM game {app} ran beside another game of its emulator; its saves weren't learned"
            );
            return Ok(());
        }
        let saves = session.saves.clone();
        let entries = Self::blocking(move || saves.learn(&session.before)).await??;
        if entries.is_empty() {
            return Ok(());
        }
        self.update_record(app, &session.saves, move |record| {
            merge(&mut record.learned, entries)
        })
        .await
    }

    /// Remember whether the user agreed to change how `app`'s emulator
    /// stores saves so they sync (PCSX2's per-game memory card), and make
    /// the change when they did. `settings` are the game's effective
    /// settings.
    pub async fn decide_saves_setup(
        &self,
        app: &str,
        settings: irori_core::GameSettings,
        agreed: bool,
    ) -> Result<()> {
        let record = self.require_record(app)?;
        let app_settings = (self.settings)();
        Self::blocking(move || -> Result<()> {
            let choice =
                irori_engines::play::choice_for(&app_settings, &record.system, &settings.engine)
                    .context("No emulator plays this game")?;
            let manifest = irori_engines::engine(&choice.engine)
                .with_context(|| format!("Irori does not know the emulator {}", choice.engine))?;
            let installation =
                irori_engines::play::installation_for(&manifest, &settings.engine_version).ok();
            irori_engines::saves::decide_setup(&manifest, installation.as_ref(), agreed)
        })
        .await?
    }

    /// Whether `app`'s saves sync, with which emulator, and when they last
    /// did. `settings` are the game's effective settings.
    pub async fn save_status(
        &self,
        app: &str,
        settings: irori_core::GameSettings,
    ) -> Result<SaveStatus> {
        let auth = self.state.read().auth.clone();
        let (engine, saves) = self.game_saves(app, settings.into()).await?;
        let off = match (&auth, &saves) {
            (Some(auth), _) if !auth.can_sync_saves() => Some(SavesOff::SignInAgain),
            _ if self.saves_unsupported.load(Ordering::Relaxed) => Some(SavesOff::ServerTooOld),
            (_, Err(off)) => Some(off.clone()),
            _ => None,
        };
        let last_synced = match (&auth, &saves) {
            (Some(auth), Ok(saves)) => {
                let key = records::save_key(app, &saves.emulator, &saves.slot);
                let layout = self.layout.clone();
                let server = auth.server.clone();
                Self::blocking(move || {
                    records::load_saves(&layout)
                        .remove(&key)
                        .filter(|r| r.server == server)
                        .map(|r| r.synced_at)
                })
                .await?
            }
            _ => None,
        };
        Ok(SaveStatus {
            engine,
            off,
            last_synced,
        })
    }

    /// Tell the user once per run that the sign-in doesn't allow save sync.
    fn tell_sign_in_again(&self) {
        if self.saves_denied_told.swap(true, Ordering::Relaxed) {
            return;
        }
        self.bus.notice(
            Notice::new(
                NoticeLevel::Warning,
                "RomM didn’t let Irori sync saves. Sign in to RomM again to allow it.",
            )
            .keys("shell.notice.romm_saves_denied", None, &[])
            .account(irori_core::Runner::Romm),
        );
    }

    pub(crate) async fn sync_rom_saves(
        &self,
        app: &str,
        direction: SyncDirection,
        ctx: &OpContext,
    ) -> Result<String> {
        let rom_id: u64 = app
            .parse()
            .with_context(|| format!("{app} is not a RomM game"))?;
        let auth = self
            .state
            .read()
            .auth
            .clone()
            .context("Sign in to RomM first")?;
        // Nothing to do isn't a failure: a launch goes ahead.
        if !auth.can_sync_saves() {
            self.tell_sign_in_again();
            return Ok(SavesOff::SignInAgain.message());
        }
        if self.saves_unsupported.load(Ordering::Relaxed) {
            return Ok(SavesOff::ServerTooOld.message());
        }
        let settings = ctx.settings.clone().unwrap_or_default();
        let saves = match self.game_saves(app, settings).await?.1 {
            Ok(saves) => saves,
            Err(off) => return Ok(off.message()),
        };

        let api = self.api()?;
        let local = {
            let saves = saves.clone();
            Self::blocking(move || saves.read()).await??
        };
        let local_hash = local.as_ref().map(|l| content_hash(&l.bytes));
        let mut done = Done::default();
        let mut sync = Sync {
            store: self,
            api: &api,
            auth: &auth,
            app,
            rom_id,
            saves: &saves,
        };

        match direction {
            SyncDirection::ForceUpload => {
                let local = local.context("This computer has no saves of the game to upload")?;
                let hash = local_hash.unwrap_or_default();
                done.uploaded = Some(
                    sync.upload(local.file_name, local.bytes, hash, None, true)
                        .await?,
                );
            }
            SyncDirection::ForceDownload => {
                let mut on_server: Vec<_> = api
                    .saves(&auth.device_id, rom_id, &saves.slot)
                    .await
                    .map_err(crate::session_error)?
                    .into_iter()
                    .filter(|s| s.emulator.as_deref().is_none_or(|e| e == saves.emulator))
                    .filter(|s| saves.takes(&strip_time_tag(&s.file_name)))
                    .collect();
                on_server.sort_by(|a, b| a.updated_at.cmp(&b.updated_at));
                let newest = on_server
                    .pop()
                    .context("The RomM server has no saves of the game to download")?;
                done.downloaded = Some(sync.download(newest.id, &newest.file_name, None).await?);
            }
            SyncDirection::Auto | SyncDirection::Download | SyncDirection::Upload => {
                let client: Vec<ClientSave> = local
                    .iter()
                    .map(|l| ClientSave {
                        rom_id,
                        file_name: l.file_name.clone(),
                        slot: saves.slot.clone(),
                        emulator: saves.emulator.clone(),
                        content_hash: local_hash.clone().unwrap_or_default(),
                        updated_at: rfc3339(l.modified),
                        file_size_bytes: l.bytes.len() as u64,
                    })
                    .collect();
                let negotiation = match api
                    .negotiate(&auth.device_id, rom_id, &saves.emulator, &client)
                    .await
                {
                    Ok(n) => n,
                    Err(e) if lacks_save_sync(&e) => {
                        self.saves_unsupported.store(true, Ordering::Relaxed);
                        return Ok(SavesOff::ServerTooOld.message());
                    }
                    Err(e) => {
                        return Err(crate::session_error(e)
                            .context("Could not compare the saves with RomM"));
                    }
                };
                let session = negotiation.session_id;
                let ours = negotiation.operations.into_iter().filter(|op| {
                    op.rom_id == rom_id
                        && op.slot.as_deref() == Some(saves.slot.as_str())
                        && op.emulator.as_deref().is_none_or(|e| e == saves.emulator)
                });
                let (mut completed, mut failed) = (0, 0);
                let mut outcome = Ok(());
                for op in ours {
                    let step = match op.action {
                        Action::Upload => match &local {
                            Some(l) => sync
                                .upload(
                                    l.file_name.clone(),
                                    l.bytes.clone(),
                                    local_hash.clone().unwrap_or_default(),
                                    session,
                                    false,
                                )
                                .await
                                .map(|name| done.uploaded = Some(name)),
                            None => continue,
                        },
                        Action::Download => match op.save_id {
                            Some(id) => sync
                                .download(id, &op.file_name, session)
                                .await
                                .map(|name| done.downloaded = Some(name)),
                            None => continue,
                        },
                        Action::Conflict => Err(conflict(local.as_ref(), &op.server_updated_at)),
                        Action::NoOp | Action::Unknown => continue,
                    };
                    match step {
                        Ok(()) => completed += 1,
                        Err(e) => {
                            failed += 1;
                            outcome = Err(e);
                            break;
                        }
                    }
                }
                if let Some(session) = session
                    && let Err(e) = api.complete_session(session, completed, failed).await
                {
                    tracing::warn!("closing the RomM sync session of {app}: {e:#}");
                }
                outcome?;
            }
        }
        Ok(match (done.uploaded, done.downloaded) {
            (Some(name), _) => format!("Uploaded {name} to RomM"),
            (None, Some(name)) => format!("Downloaded {name} from RomM"),
            (None, None) => String::new(),
        })
    }
}

/// One sync's context.
struct Sync<'a> {
    store: &'a RommStore,
    api: &'a Client,
    auth: &'a Auth,
    app: &'a str,
    rom_id: u64,
    saves: &'a GameSaves,
}

impl Sync<'_> {
    /// Upload the saves; the name they went up under.
    async fn upload(
        &mut self,
        file_name: String,
        bytes: Vec<u8>,
        hash: String,
        session_id: Option<u64>,
        overwrite: bool,
    ) -> Result<String> {
        let save = NewSave {
            rom_id: self.rom_id,
            file_name: file_name.clone(),
            slot: self.saves.slot.clone(),
            emulator: self.saves.emulator.clone(),
            content_hash: hash.clone(),
            session_id,
            overwrite,
            bytes,
        };
        let stored = match self.api.upload_save(&self.auth.device_id, save).await {
            Ok(stored) => stored,
            Err(e) if e.downcast_ref::<SlotMovedOn>().is_some() => {
                return Err(e.context(SaveConflict {
                    local: None,
                    cloud: None,
                }));
            }
            Err(e) => {
                return Err(crate::session_error(e).context("Could not upload the saves to RomM"));
            }
        };
        self.remember(stored.id, hash, Vec::new()).await?;
        Ok(file_name)
    }

    /// Download save `save_id` (named `file_name` on the server) into the
    /// engine's save folder; the name it was written under.
    async fn download(
        &mut self,
        save_id: u64,
        file_name: &str,
        session_id: Option<u64>,
    ) -> Result<String> {
        let name = strip_time_tag(file_name);
        if !self.saves.takes(&name) {
            bail!(
                "The RomM server's save {name} isn't in the format {} keeps, so it wasn't downloaded",
                self.saves.engine
            );
        }
        let bytes = self
            .api
            .save_content(&self.auth.device_id, save_id, session_id)
            .await
            .map_err(crate::session_error)
            .context("Could not download the saves from RomM")?;
        let hash = content_hash(&bytes);
        let saves = self.saves.clone();
        let kept = Paths::get().game_replaced_saves_dir(&GameId::new(Runner::Romm, self.app));
        let app = (self.store.settings)();
        let restored = RommStore::blocking(move || -> Result<Vec<String>> {
            // A copy that fails stops the download: saves are never
            // replaced without one.
            keep_replaced(&saves, &kept, &app)
                .context("Could not keep a copy of the saves the download replaces")?;
            saves
                .write(&bytes)
                .context("Could not write the downloaded saves")
        })
        .await??;
        self.api
            .confirm_download(&self.auth.device_id, save_id, &hash)
            .await
            .map_err(crate::session_error)
            .context("Could not tell RomM the saves were downloaded")?;
        self.remember(save_id, hash, restored).await?;
        Ok(self.saves.upload_name())
    }

    /// Note a sync of server save `save_id`, and the entries it restored.
    async fn remember(&self, save_id: u64, hash: String, restored: Vec<String>) -> Result<()> {
        self.store
            .update_record(self.app, self.saves, move |record| {
                record.save_id = save_id;
                record.hash = hash;
                record.synced_at = unix_now();
                merge(&mut record.learned, restored);
            })
            .await
    }
}

/// Add `more` entries to `learned`, keeping it sorted and without repeats.
fn merge(learned: &mut Vec<String>, more: Vec<String>) {
    learned.extend(more);
    learned.sort();
    learned.dedup();
}

/// A RomM game running with a learned save layout.
pub(crate) struct Session {
    saves: GameSaves,
    before: irori_engines::saves::Snapshot,
    /// Another game of the same engine ran at the same time.
    overlapped: bool,
}

/// Generations of replaced saves kept per game.
const KEEP_REPLACED: usize = 5;

/// Copy the saves a download is about to replace into a new folder of
/// `kept` named by the time, and drop the oldest copies beyond
/// [`KEEP_REPLACED`].
fn keep_replaced(
    saves: &GameSaves,
    kept: &std::path::Path,
    app: &irori_core::AppSettings,
) -> Result<()> {
    let stamp = time::OffsetDateTime::now_utc()
        .format(time::macros::format_description!(
            "[year]-[month]-[day]_[hour]-[minute]-[second].[subsecond digits:6]"
        ))
        .unwrap_or_default();
    // Names sort by time, so the oldest copies go first.
    let dest = kept.join(stamp);
    if !saves.copy_to(&dest)? {
        return Ok(());
    }
    let mut generations: Vec<_> = std::fs::read_dir(kept)?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.path())
        .collect();
    generations.sort();
    let surplus = generations.len().saturating_sub(KEEP_REPLACED);
    for old in &generations[..surplus] {
        irori_core::fs_guard::ensure_deletable(old, app)?;
        irori_core::fs_guard::remove_dir_all(old)
            .with_context(|| format!("removing {}", old.display()))?;
    }
    Ok(())
}

/// Whether RomM answered as a server without save sync does: the route
/// doesn't exist (FastAPI's own 404 or 405), not a device it doesn't know.
fn lacks_save_sync(e: &anyhow::Error) -> bool {
    e.downcast_ref::<ApiError>().is_some_and(|a| {
        matches!(
            (a.status, a.message.as_str()),
            (404, "Not Found") | (405, "Method Not Allowed")
        )
    })
}

/// The conflict negotiate found, with the times both sides changed.
fn conflict(
    local: Option<&irori_engines::saves::LocalSave>,
    server: &Option<String>,
) -> anyhow::Error {
    let local = local.and_then(|l| l.modified.duration_since(UNIX_EPOCH).ok());
    let cloud = server.as_deref().and_then(|t| {
        time::OffsetDateTime::parse(t, &time::format_description::well_known::Rfc3339).ok()
    });
    SaveConflict {
        local: local.map(|d| d.as_secs()),
        cloud: cloud.map(|t| t.unix_timestamp().max(0) as u64),
    }
    .into()
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// `t` as RFC 3339 in UTC, as RomM compares times.
pub(crate) fn rfc3339(t: SystemTime) -> String {
    time::OffsetDateTime::from(t)
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}
