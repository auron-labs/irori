//! How each store's last refresh went, kept in memory, and the one notice
//! raised when a store starts failing.

use std::collections::BTreeMap;

use irori_core::{
    DynStore, Event, Notice, NoticeLevel, Runner, SessionExpired, SourceReason, SourceState,
    SourceStatus,
};
use parking_lot::RwLock;

use crate::Backend;

#[derive(Default)]
pub(crate) struct Sources(RwLock<BTreeMap<Runner, Source>>);

#[derive(Clone, Copy)]
struct Source {
    status: SourceStatus,
    /// The failure was told and the source hasn't read cleanly since.
    failing: bool,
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
        sources.iter().map(|(r, s)| (*r, s.status)).collect()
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
        let status = self.sources.0.write().remove(&runner).is_some();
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
    }

    /// Keep `runner`'s new state and tell the user if it started failing. A
    /// refused login is told once, even after another failure was.
    pub(crate) fn record_source(&self, runner: Runner, state: SourceState, newly_expired: bool) {
        let (before, was_failing) = {
            let mut sources = self.sources.0.write();
            let old = sources.get(&runner).copied();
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
            sources.insert(runner, Source { status, failing });
            let before = old.map_or(SourceState::Complete, |s| s.status.state);
            (before, was_failing)
        };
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
            SourceReason::Unreadable => "shell.notice.refresh_unreadable_message",
            SourceReason::GamePassCatalog => "shell.notice.game_pass_catalog_message",
        };
        if was_failing || !has_store_card(runner) {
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
