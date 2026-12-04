//! How the last read of a library source went, for the UI to say in plain
//! words and offer the fix.

use anyhow::Error;

use crate::net::WorkingOffline;
use crate::store::SessionExpired;

/// Why a source couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceReason {
    /// Its server couldn't be reached, or answered with an error of its own.
    Unreachable,
    /// It refused the saved login.
    SignedOut,
    /// The Game Pass catalog couldn't be loaded, so the games it adds are
    /// missing.
    GamePassCatalog,
    /// The folder isn't there: moved, deleted or on an unplugged drive.
    FolderMissing,
    /// The system doesn't let Irori read it.
    NoAccess,
    /// The folder is outside what Irori's Flatpak sandbox sees.
    Sandboxed,
    /// Folders inside it couldn't be opened.
    UnreadableFolders,
    /// Files that look like games but no system claims.
    Unrecognized,
    /// An eXo collection's catalog or game folders couldn't be read.
    ExoCollection,
    /// Anything else: what it holds couldn't be read.
    Unreadable,
}

/// A launcher Irori imports games from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ImportSource {
    Heroic,
    Lutris,
    Bottles,
    Faugus,
}

impl ImportSource {
    pub fn name(self) -> &'static str {
        match self {
            Self::Heroic => "Heroic",
            Self::Lutris => "Lutris",
            Self::Bottles => "Bottles",
            Self::Faugus => "Faugus Launcher",
        }
    }
}

/// What the user can do about it in one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFix {
    SignInAgain,
    TryAgain,
    ChooseFolder,
    /// Pick the folder again, which lets Irori into it.
    GrantAccess,
    OpenFolder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceState {
    Complete,
    /// Read, but `skipped` items were left out (0 when it isn't known how
    /// many).
    Partial {
        skipped: usize,
        reason: SourceReason,
    },
    Failed(SourceReason),
    /// It needs the network and there is none to use.
    NotChecked,
}

impl SourceState {
    /// The state a read that ended in `result` leaves a source in.
    pub fn of(result: &anyhow::Result<()>) -> Self {
        match result {
            Ok(()) => Self::Complete,
            Err(e) if WorkingOffline::of(e) => Self::NotChecked,
            Err(e) => Self::Failed(SourceReason::of(e)),
        }
    }
}

impl SourceReason {
    pub fn of(error: &Error) -> Self {
        if SessionExpired::of(error).is_some() {
            Self::SignedOut
        } else if error.chain().any(is_network) {
            Self::Unreachable
        } else {
            Self::Unreadable
        }
    }
}

fn is_network(cause: &(dyn std::error::Error + 'static)) -> bool {
    use std::io::ErrorKind;
    if let Some(e) = cause.downcast_ref::<reqwest::Error>() {
        return e.is_connect()
            || e.is_timeout()
            || e.is_request()
            || e.status().is_some_and(|s| s.is_server_error());
    }
    cause.downcast_ref::<std::io::Error>().is_some_and(|e| {
        matches!(
            e.kind(),
            ErrorKind::ConnectionRefused
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::NotConnected
                | ErrorKind::NetworkDown
                | ErrorKind::NetworkUnreachable
                | ErrorKind::HostUnreachable
                | ErrorKind::TimedOut
        )
    })
}

/// One source's state and when it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceStatus {
    pub state: SourceState,
    /// Unix seconds.
    pub checked_at: u64,
}

impl SourceStatus {
    pub fn fix(&self) -> Option<SourceFix> {
        let (SourceState::Failed(reason) | SourceState::Partial { reason, .. }) = self.state else {
            return None;
        };
        Some(match reason {
            SourceReason::SignedOut => SourceFix::SignInAgain,
            SourceReason::FolderMissing => SourceFix::ChooseFolder,
            SourceReason::Sandboxed => SourceFix::GrantAccess,
            SourceReason::UnreadableFolders
            | SourceReason::Unrecognized
            | SourceReason::ExoCollection => SourceFix::OpenFolder,
            SourceReason::Unreachable
            | SourceReason::GamePassCatalog
            | SourceReason::NoAccess
            | SourceReason::Unreadable => SourceFix::TryAgain,
        })
    }
}

#[cfg(test)]
mod tests {
    use anyhow::{Context as _, anyhow};

    use super::*;
    use crate::runner::Runner;

    #[test]
    fn errors_become_reasons_and_fixes() {
        let io = |kind| Error::new(std::io::Error::from(kind));
        let state = |e: Error| SourceState::of(&Err::<(), _>(e).context("refreshing"));
        let fix = |state| {
            SourceStatus {
                state,
                checked_at: 0,
            }
            .fix()
        };
        for (error, expected, offered) in [
            (
                Error::new(SessionExpired::new(Runner::Gog, "revoked")),
                SourceState::Failed(SourceReason::SignedOut),
                Some(SourceFix::SignInAgain),
            ),
            (
                io(std::io::ErrorKind::TimedOut),
                SourceState::Failed(SourceReason::Unreachable),
                Some(SourceFix::TryAgain),
            ),
            (
                anyhow!("unexpected answer"),
                SourceState::Failed(SourceReason::Unreadable),
                Some(SourceFix::TryAgain),
            ),
            (Error::new(WorkingOffline), SourceState::NotChecked, None),
        ] {
            let got = state(error);
            assert_eq!(got, expected);
            assert_eq!(fix(got), offered, "{expected:?}");
        }
        for (reason, offered) in [
            (SourceReason::FolderMissing, SourceFix::ChooseFolder),
            (SourceReason::Sandboxed, SourceFix::GrantAccess),
            (SourceReason::Unrecognized, SourceFix::OpenFolder),
            (SourceReason::NoAccess, SourceFix::TryAgain),
        ] {
            assert_eq!(
                fix(SourceState::Failed(reason)),
                Some(offered),
                "{reason:?}"
            );
        }
        assert_eq!(SourceState::of(&Ok(())), SourceState::Complete);
        assert_eq!(fix(SourceState::Complete), None);
    }
}
