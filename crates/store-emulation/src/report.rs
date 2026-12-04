//! What a scan couldn't read in each ROM folder, as the folder's status.

use std::io::ErrorKind;
use std::path::Path;

use irori_core::{SourceReason, SourceState};

/// Where the Flatpak's manifest lets Irori in, besides the home folder.
const SANDBOX_MOUNTS: [&str; 4] = ["/mnt", "/media", "/run/media", "/run/user"];

/// What one ROM folder (or eXo collection) held that wasn't read.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FolderReport {
    /// Why the folder itself couldn't be listed.
    pub failed: Option<ErrorKind>,
    /// Folders inside it that couldn't be listed.
    pub unreadable: usize,
    /// Game-like files no system claims.
    pub unrecognized: usize,
    /// eXo catalogs and collection folders that couldn't be read.
    pub exo_unread: usize,
    /// Games found.
    pub games: usize,
}

impl FolderReport {
    /// The worst of what happened: missing games matter more than stray files.
    pub fn state(&self, folder: &Path, sandbox_home: Option<&Path>) -> SourceState {
        let partial = |skipped, reason| SourceState::Partial { skipped, reason };
        if let Some(kind) = self.failed {
            return SourceState::Failed(match kind {
                ErrorKind::NotFound
                    if sandbox_home.is_some_and(|home| sandbox_hides(folder, home)) =>
                {
                    SourceReason::Sandboxed
                }
                ErrorKind::NotFound => SourceReason::FolderMissing,
                ErrorKind::PermissionDenied => SourceReason::NoAccess,
                _ => SourceReason::Unreadable,
            });
        }
        if self.exo_unread > 0 && self.games == 0 {
            SourceState::Failed(SourceReason::ExoCollection)
        } else if self.exo_unread > 0 {
            partial(self.exo_unread, SourceReason::ExoCollection)
        } else if self.unreadable > 0 {
            partial(self.unreadable, SourceReason::UnreadableFolders)
        } else if self.unrecognized > 0 {
            partial(self.unrecognized, SourceReason::Unrecognized)
        } else {
            SourceState::Complete
        }
    }
}

fn sandbox_hides(folder: &Path, home: &Path) -> bool {
    !folder.starts_with(home) && !SANDBOX_MOUNTS.iter().any(|m| folder.starts_with(m))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_outside_the_flatpak_sandbox_needs_access() {
        let gone = FolderReport {
            failed: Some(ErrorKind::NotFound),
            ..Default::default()
        };
        let home = Path::new("/home/player");
        for (folder, sandbox, reason) in [
            ("/data/roms", Some(home), SourceReason::Sandboxed),
            ("/data/roms", None, SourceReason::FolderMissing),
            ("/home/player/roms", Some(home), SourceReason::FolderMissing),
            (
                "/run/media/usb/roms",
                Some(home),
                SourceReason::FolderMissing,
            ),
        ] {
            let got = gone.state(Path::new(folder), sandbox);
            assert_eq!(got, SourceState::Failed(reason), "{folder}");
        }
    }
}
