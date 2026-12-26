//! How each source's last read went (stores, ROM folders and imports from
//! other launchers), kept in memory, and the one notice raised when a source
//! starts failing.

use std::collections::{BTreeMap, BTreeSet};

use irori_core::{
    DynStore, Event, ImportSource, Notice, NoticeLevel, Runner, SessionExpired, SourceId,
    SourceReason, SourceState, SourceStatus,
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

struct Source {
    status: SourceStatus,
    /// The error behind it, for a bug report; free of credentials.
    detail: Option<String>,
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
    fn keep(&self, key: Key, state: SourceState, detail: Option<String>) -> Change {
        let home = irori_core::crash::current_home_dir();
        let detail = detail.map(|d| irori_core::redact_detail(&d, home.as_deref()));
        let mut sources = self.0.write();
        let old = sources.get(&key);
        let was_failing = old.is_some_and(|s| s.failing);
        let before = old.map_or(SourceState::Complete, |s| s.status.state);
        // Reading one account of several leaves the same problem, and its
        // error, behind.
        let detail = detail.or_else(|| {
            old.filter(|s| s.status.state == state)
                .and_then(|s| s.detail.clone())
        });
        let failing = match state {
            // Stray files are only shown on their folder's row: they are
            // found again on every start.
            SourceState::Complete
            | SourceState::Partial {
                reason: SourceReason::Unrecognized,
                ..
            } => false,
            SourceState::NotChecked => was_failing,
            SourceState::Partial { .. } | SourceState::Failed(_) => true,
        };
        let status = SourceStatus {
            state,
            checked_at: irori_core::util::unix_now(),
        };
        sources.insert(
            key,
            Source {
                status,
                detail,
                failing,
            },
        );
        Change {
            before,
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
                Key::Store(runner) => Some((runner.clone(), s.status)),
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

    /// The error behind `source`'s last read, safe to paste into a bug
    /// report.
    pub fn source_detail(&self, source: &SourceId) -> Option<String> {
        let sources = self.sources.0.read();
        sources.iter().find_map(|(key, s)| {
            let same = match (key, source) {
                (Key::Store(a), SourceId::Store(b)) => a == b,
                (Key::Folder(_, a), SourceId::Folder(b)) => a == b,
                (Key::Import(a), SourceId::Import(b)) => a == b,
                _ => false,
            };
            s.detail.clone().filter(|_| same)
        })
    }

    /// Record how an import or sync from `source` ended: what it couldn't
    /// bring over, or why it couldn't be read at all.
    pub fn note_import(&self, source: ImportSource, result: Result<&[String], &anyhow::Error>) {
        let launcher = source.name();
        let detail = match result {
            Ok([]) => None,
            Ok(warnings) => Some(warnings.join("\n")),
            Err(e) => Some(format!("{e:#}")),
        };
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
        let change = self.sources.keep(Key::Import(source), state, detail);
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
    pub fn forget_expired_login(&self, runner: &Runner) {
        let expired = self.expired_logins.write().remove(runner).is_some();
        let status = self
            .sources
            .0
            .write()
            .remove(&Key::Store(runner.clone()))
            .is_some();
        if expired || status {
            self.bus.emit(Event::AccountChanged(runner.clone()));
        }
    }

    /// Record how a scan a store ran by itself left it.
    pub fn note_scan(&self, runner: Runner) {
        if let Some(store) = self.store(&runner) {
            self.note_refresh(&store, &Ok(()));
        }
    }

    /// Record how a refresh of `store` ended.
    pub(crate) fn note_refresh(&self, store: &DynStore, result: &anyhow::Result<()>) {
        let runner = store.runner();
        let mut state = store.refresh_status(result);
        let newly_expired = match result {
            Ok(()) => {
                // Another of the store's accounts may still be refused.
                if state != SourceState::Failed(SourceReason::SignedOut)
                    && self.expired_logins.write().remove(&runner).is_some()
                {
                    self.bus.emit(Event::AccountChanged(runner.clone()));
                }
                false
            }
            Err(e) => {
                tracing::warn!("refreshing {}: {e:#}", runner.store_name());
                SessionExpired::of(e).is_some_and(|expired| {
                    self.expired_logins
                        .write()
                        .insert(runner.clone(), expired.reason.clone())
                        .is_none()
                })
            }
        };
        // A dropped connection is being offline, not this source failing.
        if state == SourceState::Failed(SourceReason::Unreachable) && !self.is_online() {
            state = SourceState::NotChecked;
        }
        let detail = result.as_ref().err().map(|e| format!("{e:#}"));
        self.record_source(runner.clone(), state, detail, newly_expired);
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
            let detail = match state {
                SourceState::Failed(reason) => Some(format!("{folder}: {reason:?}")),
                SourceState::Partial { skipped, reason } => {
                    Some(format!("{folder}: {reason:?}, {skipped} skipped"))
                }
                SourceState::Complete | SourceState::NotChecked => None,
            };
            let change =
                self.sources
                    .keep(Key::Folder(runner.clone(), folder.clone()), state, detail);
            changed |= state != change.before || state != SourceState::Complete;
            let title = match state {
                SourceState::Partial {
                    reason: SourceReason::Unrecognized,
                    ..
                } => continue,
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
                .source(runner.clone()),
            );
        }
        if changed {
            self.bus.emit(Event::AccountChanged(runner));
        }
    }

    /// Keep `runner`'s new state and tell the user if it started failing. A
    /// refused login is told once, even after another failure was.
    pub(crate) fn record_source(
        &self,
        runner: Runner,
        state: SourceState,
        detail: Option<String>,
        newly_expired: bool,
    ) {
        let Change {
            before,
            was_failing,
        } = self.sources.keep(Key::Store(runner.clone()), state, detail);
        if state != before || state != SourceState::Complete {
            self.bus.emit(Event::AccountChanged(runner.clone()));
        }
        let (title, reason) = match state {
            SourceState::Failed(reason) => ("shell.notice.refresh_failed", reason),
            SourceState::Partial {
                reason: reason @ SourceReason::GamePassCatalog,
                ..
            } => ("shell.notice.game_pass_catalog", reason),
            SourceState::Partial {
                reason: reason @ SourceReason::SteamLibrary,
                ..
            } => ("shell.notice.steam_library", reason),
            SourceState::Partial {
                reason: reason @ SourceReason::GamePassMembership,
                ..
            } => ("shell.notice.game_pass_membership", reason),
            // "Other launchers" is a heading, not a name to put in a sentence.
            SourceState::Partial { reason, .. } if runner == Runner::Launchers => {
                ("shell.notice.launchers_partial", reason)
            }
            SourceState::Partial { reason, .. } => ("shell.notice.refresh_partial", reason),
            SourceState::Complete | SourceState::NotChecked => return,
        };
        let store = self.store_display_name(&runner);
        let args = [("store", store.as_str())];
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
            SourceReason::GamePassMembership => "shell.notice.game_pass_catalog_message",
            SourceReason::SteamLibrary => "shell.notice.steam_library_message",
        };
        // RomM's card is on the Accounts page.
        if was_failing || !(has_store_card(runner.clone()) || runner == Runner::Romm) {
            return;
        }
        self.bus.notice(
            Notice::new(NoticeLevel::Warning, format!("Couldn't refresh {store}"))
                .keys(title, Some(message), &args)
                .source(runner),
        );
    }

    fn login_notice(&self, runner: Runner) -> Notice {
        let store = self.store_display_name(&runner);
        let reason = self.expired_logins.read().get(&runner).cloned();
        let card = has_store_card(runner.clone());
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
                &[("store", store.as_str())],
            );
        if card {
            notice.source(runner)
        } else {
            notice.account(runner)
        }
    }
}
