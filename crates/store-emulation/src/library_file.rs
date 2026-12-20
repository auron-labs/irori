use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use irori_core::GameInfo;

use crate::{LibraryFile, RomEntry, State};

/// Rebuild `cur.games` in place from `cur`'s scanned and manual entries and
/// removals, without cloning the stored `RomEntry` lists.
pub(crate) fn rebuild_games(cur: &mut State, mut build: impl FnMut(&RomEntry) -> Arc<GameInfo>) {
    let scummvm_owned: HashSet<&Path> = cur
        .added
        .iter()
        .filter(|e| e.scummvm.is_some() && !e.path.as_os_str().is_empty())
        .map(|e| e.path.as_path())
        .collect();
    let mut seen: HashSet<&str> = HashSet::with_capacity(cur.entries.len() + cur.added.len());
    let games = cur
        .entries
        .iter()
        .map(|e| (true, e))
        .chain(cur.added.iter().map(|e| (false, e)))
        .filter(|(is_scanned, e)| {
            !cur.removed.contains(&e.path)
                && (!*is_scanned || !scummvm_owned.contains(e.path.as_path()))
                && seen.insert(e.app_name.as_str())
        })
        .map(|(_, e)| build(e))
        .collect();
    cur.games = games;
}

/// Merge live in-memory edits into a startup disk load and update `cur`.
pub(crate) fn apply(
    mut f: LibraryFile,
    cur: &mut State,
    merge: bool,
    build: impl FnMut(&RomEntry) -> Arc<GameInfo>,
) {
    if merge {
        for e in &cur.entries {
            if !f.entries.iter().any(|x| x.app_name == e.app_name) {
                f.entries.push(e.clone());
            }
        }
        for e in &cur.added {
            f.removed.remove(&e.path);
            f.added.retain(|x| x.app_name != e.app_name);
            f.added.push(e.clone());
        }
        f.removed.extend(cur.removed.iter().cloned());
        f.added.retain(|x| !f.removed.contains(&x.path));
    }
    let folders = if merge && f.folders.is_empty() {
        std::mem::take(&mut cur.folders)
    } else {
        f.folders
    };
    *cur = State {
        entries: f.entries,
        added: f.added,
        removed: f.removed,
        folders,
        games: Vec::new(),
    };
    rebuild_games(cur, build);
}
