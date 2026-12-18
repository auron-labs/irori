//! How the last read of a library source went, for the UI to say in plain
//! words and offer the fix.

use std::path::Path;

use anyhow::Error;
use once_cell::sync::Lazy;
use regex::Regex;

use crate::net::WorkingOffline;
use crate::runner::Runner;
use crate::store::SessionExpired;

/// A library source: a store, a ROM folder as the settings name it, or a
/// launcher imported from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceId {
    Store(Runner),
    Folder(String),
    Import(ImportSource),
}

/// The longest error text kept for "Copy details".
const MAX_DETAIL_CHARS: usize = 8192;

/// What can carry a credential in an error's text, and what stays of it.
#[expect(clippy::expect_used, reason = "valid regexes")]
static SECRETS: Lazy<[(Regex, &str); 4]> = Lazy::new(|| {
    let rule = |pattern, kept| (Regex::new(pattern).expect("valid regex"), kept);
    [
        // An address's user, query and fragment.
        rule(
            r#"\b([A-Za-z][A-Za-z0-9+.-]*://)(?:[^/\s@"']*@)?([^\s?#"')]*)(?:[?#][^\s"')]*)?"#,
            "$1$2",
        ),
        // Headers: the rest of the line.
        rule(
            r"(?i)\b((?:set-)?cookie|authorization)\b([\x22']?\s*[:=]).*",
            "$1$2 [redacted]",
        ),
        // Named values, as `key=value` or JSON.
        rule(
            r#"(?i)((?:token|secret|password|api_?key|api-key|auth_?code|sessionid)["']?\s*[:=]\s*|\bbearer\s+)(?:"[^"]*"|'[^']*'|[^\s,;&})\]]+)"#,
            "$1[redacted]",
        ),
        // A bare JSON web token.
        rule(
            r"\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]*",
            "[redacted]",
        ),
    ]
});

/// `detail` made safe to paste into a bug report: no credentials and no
/// account name in paths.
pub fn redact_detail(detail: &str, home: Option<&Path>) -> String {
    let mut text = crate::crash::redact_home_paths(detail, home);
    for (secret, kept) in SECRETS.iter() {
        text = secret.replace_all(&text, *kept).into_owned();
    }
    text.chars().take(MAX_DETAIL_CHARS).collect()
}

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
    /// The Game Pass membership couldn't be checked, so its games are
    /// missing.
    GamePassMembership,
    /// A library folder Steam lists couldn't be read.
    SteamLibrary,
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
            | SourceReason::GamePassMembership
            | SourceReason::SteamLibrary
            | SourceReason::NoAccess
            | SourceReason::Unreadable => SourceFix::TryAgain,
        })
    }
}

#[cfg(test)]
mod tests {
    use anyhow::{Context as _, anyhow};

    use super::*;

    #[test]
    fn details_keep_the_cause_without_credentials() {
        let detail = "GET https://me:pw@api.example.com/lib?access_token=abc123: 401\n\
            Authorization: Bearer abc123\n\
            Cookie: a=abc123; b=abc123\n\
            {\"refresh_token\": \"abc123\", \"password\":\"abc123\"}\n\
            bearer abc123, api_key=abc123 eyJhbGci.eyJzdWIi.abc123\n\
            reading /home/alice/roms: permission denied";
        let safe = redact_detail(detail, Some(Path::new("/home/alice")));
        for secret in ["abc123", "pw@", "alice"] {
            assert!(!safe.contains(secret), "{secret} in {safe}");
        }
        assert!(
            safe.contains("GET https://api.example.com/lib 401"),
            "{safe}"
        );
        assert!(safe.contains("reading ~/roms: permission denied"), "{safe}");
    }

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
