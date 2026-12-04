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
    /// Anything else: what it holds couldn't be read.
    Unreadable,
}

/// What the user can do about it in one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFix {
    SignInAgain,
    TryAgain,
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
        match self.state {
            SourceState::Complete | SourceState::NotChecked => None,
            SourceState::Failed(SourceReason::SignedOut)
            | SourceState::Partial {
                reason: SourceReason::SignedOut,
                ..
            } => Some(SourceFix::SignInAgain),
            SourceState::Failed(_) | SourceState::Partial { .. } => Some(SourceFix::TryAgain),
        }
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
        assert_eq!(SourceState::of(&Ok(())), SourceState::Complete);
        assert_eq!(fix(SourceState::Complete), None);
    }
}
