//! Cross-crate UI hooks for selective Steam collections import and bulk
//! removal.

use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::{App, Global, Task};

use crate::BackendTask;

/// Summary of an on-demand or automated import of Steam favourites and manual
/// collections.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamCollectionsImportSummary {
    /// True when Steam's local cloudstorage or client library collections were
    /// readable.
    pub known: bool,
    pub favourites_added: usize,
    pub collections_added: usize,
    pub collections_extended: usize,
    pub collections_skipped: usize,
    /// Favourites in Steam that are not currently in Irori's Steam library.
    pub unlisted_favourites: usize,
}

/// Selection of Steam favourites and manual collections to import or remove.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamCollectionsSelection {
    pub favourites: bool,
    pub collections: BTreeSet<String>,
}

/// Snapshot of what Steam collections/favourites are currently recorded as
/// imported or excluded in `state/steam-collections-sync.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamCollectionsSyncSnapshot {
    pub imported_favourites: usize,
    pub imported_collections: Vec<(String, usize)>,
    pub excluded_favourites: bool,
    pub excluded_collections: BTreeSet<String>,
}

/// Counts produced by removing previously imported Steam collections/favourites.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SteamCollectionsRemoveSummary {
    pub favourites_removed: usize,
    pub collections_deleted: usize,
    pub collections_trimmed: usize,
}

pub type OpenSteamUrlFn = Arc<dyn Fn(&str, &mut App) + Send + Sync>;
pub type ImportSteamSelectedFn = Arc<
    dyn Fn(
            SteamCollectionsSelection,
            &mut App,
        ) -> BackendTask<Result<SteamCollectionsImportSummary>>
        + Send
        + Sync,
>;
pub type RemoveSteamImportedFn = Arc<
    dyn Fn(
            SteamCollectionsSelection,
            &mut App,
        ) -> BackendTask<Result<SteamCollectionsRemoveSummary>>
        + Send
        + Sync,
>;
pub type SteamSyncSnapshotFn =
    Arc<dyn Fn(&mut App) -> Task<SteamCollectionsSyncSnapshot> + Send + Sync>;

#[derive(Clone, Default)]
pub struct SteamCollectionsHooks {
    pub open_steam_url: Option<OpenSteamUrlFn>,
    pub import_steam_selected: Option<ImportSteamSelectedFn>,
    pub remove_steam_imported: Option<RemoveSteamImportedFn>,
    pub steam_sync_snapshot: Option<SteamSyncSnapshotFn>,
}

impl Global for SteamCollectionsHooks {}

pub fn install(hooks: SteamCollectionsHooks, cx: &mut App) {
    cx.set_global(hooks);
}

/// Open a `steam://` URL through the Steam store adapter when installed so
/// configured Steam client launch flags (such as `-steamchina`) are preserved,
/// falling back to `cx.open_url` otherwise.
pub fn open_steam_url(url: &str, cx: &mut App) {
    let f = cx
        .try_global::<SteamCollectionsHooks>()
        .and_then(|h| h.open_steam_url.clone());
    if let Some(f) = f {
        f(url, cx);
    } else {
        cx.open_url(url);
    }
}

/// Import a user-selected subset of Steam favourites and manual collections.
pub fn import_steam_collections_selected(
    selection: SteamCollectionsSelection,
    cx: &mut App,
) -> BackendTask<Result<SteamCollectionsImportSummary>> {
    let f = cx
        .try_global::<SteamCollectionsHooks>()
        .and_then(|h| h.import_steam_selected.clone());
    match f {
        Some(f) => f(selection, cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("Steam import is not available"))),
    }
}

/// Remove a user-selected subset of previously imported Steam collections or
/// favourites without touching non-Steam games in merged collections.
pub fn remove_steam_collections(
    selection: SteamCollectionsSelection,
    cx: &mut App,
) -> BackendTask<Result<SteamCollectionsRemoveSummary>> {
    let f = cx
        .try_global::<SteamCollectionsHooks>()
        .and_then(|h| h.remove_steam_imported.clone());
    match f {
        Some(f) => f(selection, cx),
        None => BackendTask::ready(Err(anyhow::anyhow!("Steam removal is not available"))),
    }
}

/// Read the current imported/excluded Steam collections sync state off the UI thread.
pub fn steam_collections_sync_snapshot(cx: &mut App) -> Task<SteamCollectionsSyncSnapshot> {
    let f = cx
        .try_global::<SteamCollectionsHooks>()
        .and_then(|h| h.steam_sync_snapshot.clone());
    match f {
        Some(f) => f(cx),
        None => Task::ready(SteamCollectionsSyncSnapshot::default()),
    }
}
