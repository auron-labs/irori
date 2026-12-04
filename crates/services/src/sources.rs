//! How each source's last read went (stores, ROM folders and imports from
//! other launchers), kept in memory, and the one notice raised when a source
//! starts failing.

use std::collections::{BTreeMap, BTreeSet};

use irori_core::{
    DynStore, Event, ImportSource, Notice, NoticeLevel, Runner, SessionExpired, SourceReason,
    SourceState, SourceStatus,
};
use parking_lot::RwLock;

use crate::Backend;

#[derive(Default)]
pub(crate) struct Sources(RwLock<BTreeMap<Key, Source>>);

/// A store, one of the folders it scans, or a launcher imported from.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Store(Runner),
    Folder(Runner, String),
    Import(ImportSource),
}

#[derive(Clone, Copy)]
struct Source {
    status: SourceStatus,
    /// The failure was told and the source hasn't read cleanly since.
    failing: bool,
}

/// A source's state before and after a read, and whether it was already
/// told as failing.
struct Change {
    before: SourceState,
    was_failing: bool,
}

impl Sources {
    fn keep(&self, key: Key, state: SourceState) -> Change {
        let mut sources = self.0.write();
        let old = sources.get(&key).copied();
        let was_failing = old.is_some_and(|s| s.failing);
        let failing = match state {
            SourceState::Complete => false,
            SourceState::NotChecked => was_failing,
            SourceState::Partial { .. } | SourceState::Failed(_) => true,
        };
        let status = SourceStatus {
            state,
            checked_at: irori_core::util::unix_now(),
        };
        sources.insert(key, Source { status, failing });
        Change {
            before: old.map_or(SourceState::Complete, |s| s.status.state),
            was_failing,
        }
    }
}

/// Whether the Stores page has a card for `runner`.
fn has_store_card(runner: Runner) -> bool {
    matches!(runner, Runner::Steam | Runner::Launchers)
        || (runner.has_account() && runner != Runner::Romm)
}

impl Backend {
    /// How each store's last refresh went. A store not read this session, or
    /// signed in to or out of since, has no entry.
    pub fn source_statuses(&self) -> BTreeMap<Runner, SourceStatus> {
        let sources = self.sources.0.read();
        sources
            .iter()
            .filter_map(|(key, s)| match key {
                Key::Store(runner) => Some((*runner, s.status)),
                Key::Folder(..) | Key::Import(_) => None,
            })
            .collect()
    }

    /// How the last scan read each ROM folder or eXo collection, keyed as the
    /// settings name it.
    pub fn folder_statuses(&self) -> BTreeMap<String, SourceStatus> {
        let sources = self.sources.0.read();
        sources
            .iter()
            .filter_map(|(key, s)| match key {
                Key::Folder(_, folder) => Some((folder.clone(), s.status)),
                Key::Store(_) | Key::Import(_) => None,
            })
            .collect()
    }

    /// How the last import or sync from each launcher went.
    pub fn import_statuses(&self) -> BTreeMap<ImportSource, SourceStatus> {
        let sources = self.sources.0.read();
        sources
            .iter()
            .filter_map(|(key, s)| match key {
                Key::Import(source) => Some((*source, s.status)),
                Key::Store(_) | Key::Folder(..) => None,
            })
            .collect()
    }

    /// Record how an import or sync from `source` ended: what it couldn't
    /// bring over, or why it couldn't be read at all.
    pub fn note_import(&self, source: ImportSource, result: Result<&[String], &anyhow::Error>) {
        let launcher = source.name();
        let (state, title) = match result {
            Ok([]) => (SourceState::Complete, None),
            Ok(warnings) => {
                // A shared file is read, and warned about, once per game.
                let warnings: BTreeSet<&String> = warnings.iter().collect();
                for warning in &warnings {
                    tracing::warn!("importing from {launcher}: {warning}");
                }
                let state = SourceState::Partial {
                    skipped: warnings.len(),
                    reason: SourceReason::Unreadable,
                };
                (state, Some("shell.notice.import_partial"))
            }
            Err(e) => {
                tracing::warn!("importing from {launcher}: {e:#}");
                let state = SourceState::Failed(SourceReason::Unreadable);
                (state, Some("shell.notice.import_failed"))
            }
        };
        let change = self.sources.keep(Key::Import(source), state);
        if state != change.before || state != SourceState::Complete {
            self.bus.emit(Event::ImportsChanged);
        }
        let Some(title) = title.filter(|_| !change.was_failing) else {
            return;
        };
        self.bus.notice(
            Notice::new(
                NoticeLevel::Warning,
                format!("Couldn't import everything from {launcher}"),
            )
            .keys(
                title,
                Some("shell.notice.import_message"),
                &[("launcher", launcher)],
            )
            .imports(),
        );
    }

    /// Record the scans stores run by themselves (watched folders).
    pub(crate) fn follow_store_scans(&self) {
        let mut rx = self.subscribe();
        let b = self.clone();
        self.spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                match rx.recv().await {
                    Ok(Event::SourcesScanned(runner)) => b.note_scan(runner),
                    Err(RecvError::Closed) => break,
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                }
            }
        });
    }

    /// Stores whose saved login was refused and needs logging in again, with
    /// the store's reason.
    pub fn expired_logins(&self) -> BTreeMap<Runner, String> {
        self.expired_logins.read().clone()
    }

    /// Forget how a store's login and last refresh went (the user logged in
    /// again, logged out or disconnected it).
    pub fn forget_expired_login(&self, runner: Runner) {
        let expired = self.expired_logins.write().remove(&runner).is_some();
        let status = self.sources.0.write().remove(&Key::Store(runner)).is_some();
        if expired || status {
            self.bus.emit(Event::AccountChanged(runner));
        }
    }

    /// Record how a scan a store ran by itself left it.
    pub fn note_scan(&self, runner: Runner) {
        if let Some(store) = self.store(runner) {
            self.note_refresh(&store, &Ok(()));
        }
    }

    /// Record how a refresh of `store` ended.
    pub(crate) fn note_refresh(&self, store: &DynStore, result: &anyhow::Result<()>) {
        let runner = store.runner();
        let newly_expired = match result {
            Ok(()) => {
                if self.expired_logins.write().remove(&runner).is_some() {
                    self.bus.emit(Event::AccountChanged(runner));
                }
                false
            }
            Err(e) => {
                tracing::warn!("refreshing {}: {e:#}", runner.store_name());
                SessionExpired::of(e).is_some_and(|expired| {
                    self.expired_logins
                        .write()
                        .insert(runner, expired.reason.clone())
                        .is_none()
                })
            }
        };
        let mut state = store.refresh_status(result);
        // A dropped connection is being offline, not this source failing.
        if state == SourceState::Failed(SourceReason::Unreachable) && !self.is_online() {
            state = SourceState::NotChecked;
        }
        self.record_source(runner, state, newly_expired);
        if result.is_ok() {
            self.record_folders(runner, store.folder_statuses());
        }
    }

    /// Keep each scanned folder's state, drop folders no longer scanned and
    /// tell the user about the ones that started failing.
    fn record_folders(&self, runner: Runner, folders: BTreeMap<String, SourceState>) {
        let mut changed = {
            let mut sources = self.sources.0.write();
            let before = sources.len();
            sources.retain(|key, _| match key {
                Key::Folder(r, folder) => *r != runner || folders.contains_key(folder),
                Key::Store(_) | Key::Import(_) => true,
            });
            before != sources.len()
        };
        for (folder, state) in folders {
            let change = self
                .sources
                .keep(Key::Folder(runner, folder.clone()), state);
            changed |= state != change.before || state != SourceState::Complete;
            let title = match state {
                SourceState::Failed(_) => "shell.notice.folder_failed",
                SourceState::Partial { .. } => "shell.notice.folder_partial",
                SourceState::Complete | SourceState::NotChecked => continue,
            };
            if change.was_failing {
                continue;
            }
            self.bus.notice(
                Notice::new(
                    NoticeLevel::Warning,
                    format!("Couldn't read all of {folder}"),
                )
                .keys(
                    title,
                    Some("shell.notice.folder_message"),
                    &[("folder", &folder)],
                )
                .source(runner),
            );
        }
        if changed {
            self.bus.emit(Event::AccountChanged(runner));
        }
    }

    /// Keep `runner`'s new state and tell the user if it started failing. A
    /// refused login is told once, even after another failure was.
    pub(crate) fn record_source(&self, runner: Runner, state: SourceState, newly_expired: bool) {
        let Change {
            before,
            was_failing,
        } = self.sources.keep(Key::Store(runner), state);
        if state != before || state != SourceState::Complete {
            self.bus.emit(Event::AccountChanged(runner));
        }
        let (title, reason) = match state {
            SourceState::Failed(reason) => ("shell.notice.refresh_failed", reason),
            SourceState::Partial {
                reason: reason @ SourceReason::GamePassCatalog,
                ..
            } => ("shell.notice.game_pass_catalog", reason),
            // "Other launchers" is a heading, not a name to put in a sentence.
            SourceState::Partial { reason, .. } if runner == Runner::Launchers => {
                ("shell.notice.launchers_partial", reason)
            }
            SourceState::Partial { reason, .. } => ("shell.notice.refresh_partial", reason),
            SourceState::Complete | SourceState::NotChecked => return,
        };
        let store = runner.store_name();
        let args = [("store", store)];
        let message = match reason {
            SourceReason::SignedOut => {
                if newly_expired {
                    self.bus.notice(self.login_notice(runner));
                }
                return;
            }
            SourceReason::Unreachable => "shell.notice.refresh_unreachable_message",
            // Folder reasons are told per folder, by `record_folders`.
            SourceReason::Unreadable
            | SourceReason::FolderMissing
            | SourceReason::NoAccess
            | SourceReason::Sandboxed
            | SourceReason::UnreadableFolders
            | SourceReason::Unrecognized
            | SourceReason::ExoCollection => "shell.notice.refresh_unreadable_message",
            SourceReason::GamePassCatalog => "shell.notice.game_pass_catalog_message",
        };
        // RomM's card is on the Accounts page.
        if was_failing || !(has_store_card(runner) || runner == Runner::Romm) {
            return;
        }
        self.bus.notice(
            Notice::new(NoticeLevel::Warning, format!("Couldn't refresh {store}"))
                .keys(title, Some(message), &args)
                .source(runner),
        );
    }

    fn login_notice(&self, runner: Runner) -> Notice {
        let store = runner.store_name();
        let reason = self.expired_logins.read().get(&runner).cloned();
        let card = has_store_card(runner);
        let message = if card {
            "shell.notice.source_login_expired_message"
        } else {
            "shell.notice.login_expired_message"
        };
        let notice = Notice::new(NoticeLevel::Warning, format!("Log in to {store} again"))
            .message(reason.unwrap_or_default())
            .keys(
                "shell.notice.login_expired",
                Some(message),
                &[("store", store)],
            );
        if card {
            notice.source(runner)
        } else {
            notice.account(runner)
        }
    }
}
