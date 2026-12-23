//! Snapshots of a game's save folders, taken before a cloud sync could
//! replace them (a download, an automatic or a forced sync), for every store
//! with cloud saves, so a sync that went the wrong way can be undone.
//!
//! Each snapshot is a copy of the game's save locations in
//! `<data>/save-snapshots/<runner>/<app>/<time>/`, with a `snapshot.json`
//! naming them and a SHA-256 of their contents. A sync that finds the saves
//! as the newest snapshot holds them takes none, and only the newest
//! `iroriSaveSnapshots` are kept (0 takes none). Restoring copies a
//! snapshot's files back over the save folders after snapshotting what is
//! there now, so a restore is undone the same way; it never deletes a file.
//! All of it reads and writes files: run it on a blocking thread.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{CloudSaveLocation, GameId, Paths, json_store};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// Saves larger than this aren't copied: a snapshot is for save games, and
/// a save folder this large is most likely a whole game folder by mistake.
const MAX_BYTES: u64 = 1024 * 1024 * 1024;

const MANIFEST: &str = "snapshot.json";

/// Where a cloud copy is downloaded to before it becomes a snapshot.
const CLOUD_STAGING: &str = ".cloud.partial";

/// One save location in a snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotLocation {
    /// GOG's location name; empty for a store's single save folder.
    pub name: String,
    /// Where the saves were (and go back to).
    pub path: String,
    /// The folder inside the snapshot holding them.
    pub folder: String,
}

/// Where a snapshot's saves were copied from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotOrigin {
    /// This computer's save folders. Snapshots taken before origins existed
    /// have none and read as this.
    #[default]
    Device,
    /// The store's cloud saves, kept before a forced upload replaced them.
    Cloud,
}

/// A snapshot of a game's saves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveSnapshot {
    /// The snapshot's folder name, which identifies it.
    #[serde(skip)]
    pub id: String,
    /// RFC 3339.
    pub created: String,
    /// What it was taken before: `download`, `auto`, `force-download`,
    /// `force-upload`, `restore` or, for a cloud copy, `before-forced-upload`.
    pub reason: String,
    #[serde(default)]
    pub origin: SnapshotOrigin,
    pub bytes: u64,
    pub files: u64,
    /// SHA-256 of the locations' contents (paths and bytes).
    pub hash: String,
    pub locations: Vec<SnapshotLocation>,
}

/// The save locations a store's sync takes: one folder, or GOG's
/// `name=path` lines.
pub fn locations(saves: &str) -> Vec<(String, PathBuf)> {
    let lines: Vec<&str> = saves
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let named = lines.len() > 1 || lines.first().is_some_and(|l| is_named(l));
    lines
        .into_iter()
        .map(|line| match line.split_once('=').filter(|_| named) {
            Some((name, path)) => (
                name.trim().to_string(),
                irori_core::paths::expand_home(path.trim()),
            ),
            None => (String::new(), irori_core::paths::expand_home(line)),
        })
        .collect()
}

/// Whether a line is GOG's `name=path` rather than a path holding `=`.
fn is_named(line: &str) -> bool {
    line.split_once('=').is_some_and(|(name, path)| {
        !name.is_empty()
            && !name.contains(['/', '\\'])
            && (path.starts_with(['/', '~', '\\']) || path.get(1..3) == Some(":\\"))
    })
}

/// Where a game's snapshots are kept.
pub fn folder(id: &GameId) -> PathBuf {
    Paths::get()
        .data
        .join("save-snapshots")
        .join(id.runner.id())
        .join(irori_core::paths::sanitize(&id.app_name))
}

/// A game's snapshots, newest first.
pub fn list(id: &GameId) -> Vec<SaveSnapshot> {
    list_in(&folder(id))
}

fn list_in(dir: &Path) -> Vec<SaveSnapshot> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<SaveSnapshot> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let mut snapshot: SaveSnapshot =
                json_store::read(&e.path().join(MANIFEST)).ok().flatten()?;
            snapshot.id = e.file_name().to_string_lossy().into_owned();
            Some(snapshot)
        })
        .collect();
    irori_core::util::sort_by(&mut out, |a, b| b.id.cmp(&a.id));
    out
}

/// Every file under the locations, with the location it is in and its path
/// inside it, sorted so the hash doesn't depend on the order the disk lists.
fn files(locations: &[(String, PathBuf)]) -> Vec<(usize, PathBuf, PathBuf)> {
    let mut out = Vec::new();
    for (ix, (_, root)) in locations.iter().enumerate() {
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                // Links are left alone: they may point anywhere.
                if kind.is_dir() {
                    stack.push(entry.path());
                } else if kind.is_file()
                    && let Ok(rel) = entry.path().strip_prefix(root)
                {
                    out.push((ix, rel.to_path_buf(), entry.path()));
                }
            }
        }
    }
    out.sort();
    out
}

/// SHA-256 of the files' places and bytes, with their count and size.
fn fingerprint(files: &[(usize, PathBuf, PathBuf)]) -> Result<(String, u64)> {
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buf = vec![0u8; 64 * 1024];
    for (ix, rel, path) in files {
        hash.update(ix.to_le_bytes());
        hash.update(rel.to_string_lossy().replace('\\', "/").as_bytes());
        hash.update([0]);
        let mut file =
            std::fs::File::open(path).with_context(|| format!("Cannot read {}", path.display()))?;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            if bytes > MAX_BYTES {
                return Err(irori_depot::TooLarge.into());
            }
            hash.update(&buf[..n]);
        }
        hash.update([0]);
    }
    Ok((hex::encode(hash.finalize()), bytes))
}

/// Snapshot `saves` (as the store's sync takes them) of `id` before a sync
/// for `reason`, unless the newest snapshot holds the same saves, then keep
/// the newest `keep`. Returns the snapshot taken.
pub fn take(id: &GameId, saves: &str, reason: &str, keep: u32) -> Result<Option<SaveSnapshot>> {
    take_in(&folder(id), saves, reason, keep)
}

fn take_in(dir: &Path, saves: &str, reason: &str, keep: u32) -> Result<Option<SaveSnapshot>> {
    if keep == 0 {
        return Ok(None);
    }
    let locations = locations(saves);
    let files = files(&locations);
    if files.is_empty() {
        return Ok(None);
    }
    let (hash, bytes) = fingerprint(&files)?;
    if list_in(dir).first().is_some_and(|s| s.hash == hash) {
        return Ok(None);
    }
    let created = irori_core::util::now_rfc3339();
    let id = new_id(dir);
    let partial = dir.join(format!(".{id}.partial"));
    remove_leftover(&partial);
    let snapshot = SaveSnapshot {
        id: id.clone(),
        created,
        reason: reason.to_string(),
        origin: SnapshotOrigin::Device,
        bytes,
        files: files.len() as u64,
        hash,
        locations: locations
            .iter()
            .enumerate()
            .map(|(ix, (name, path))| SnapshotLocation {
                name: name.clone(),
                path: path.to_string_lossy().into_owned(),
                folder: ix.to_string(),
            })
            .collect(),
    };
    for (ix, rel, path) in &files {
        let to = partial.join(ix.to_string()).join(rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Cannot create {}", parent.display()))?;
        }
        std::fs::copy(path, &to).with_context(|| format!("Cannot copy {}", path.display()))?;
    }
    json_store::write(&partial.join(MANIFEST), &snapshot)?;
    std::fs::rename(&partial, dir.join(&id)).context("Cannot keep the snapshot")?;
    prune(dir, keep);
    Ok(Some(snapshot))
}

/// A snapshot folder name, sortable as text and unique: the time to the
/// microsecond (fixed width), then a number in the unlikely case of two at
/// once.
fn new_id(dir: &Path) -> String {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.6fZ").to_string();
    let mut id = stamp.clone();
    let mut n = 1;
    while dir.join(&id).exists() {
        n += 1;
        id = format!("{stamp}-{n}");
    }
    id
}

/// An empty folder to download a game's cloud saves into, beside the
/// snapshots so [`keep_cloud_copy`] can move it into place. Only a finished
/// copy ever becomes a snapshot.
pub fn cloud_staging(id: &GameId) -> Result<PathBuf> {
    let staging = folder(id).join(CLOUD_STAGING);
    remove_leftover(&staging);
    std::fs::create_dir_all(&staging)
        .with_context(|| format!("Cannot create {}", staging.display()))?;
    Ok(staging)
}

/// Remove what [`cloud_staging`] made and no snapshot took.
pub fn discard_cloud_staging(id: &GameId) {
    remove_leftover(&folder(id).join(CLOUD_STAGING));
}

/// Remove a half-made snapshot or cloud copy; a leftover is only wasted disk.
fn remove_leftover(dir: &Path) {
    match irori_core::fs_guard::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!("cannot remove {}: {e}", dir.display());
        }
        _ => {}
    }
}

/// Keep the cloud saves downloaded into [`cloud_staging`] (one folder per
/// location, in the order of `locations`) as a snapshot taken before a
/// forced upload replaces them, unless the newest snapshot holds the same
/// files or there are none. Then keep the newest `keep`; with `keep` 0 the
/// copy is still kept (alone) when the upload would delete a cloud file the
/// local folders lack. Returns the snapshot kept.
pub fn keep_cloud_copy(
    id: &GameId,
    locations: &[CloudSaveLocation],
    keep: u32,
) -> Result<Option<SaveSnapshot>> {
    let dir = folder(id);
    keep_cloud_copy_in(&dir, &dir.join(CLOUD_STAGING), locations, keep)
}

fn keep_cloud_copy_in(
    dir: &Path,
    staging: &Path,
    locations: &[CloudSaveLocation],
    keep: u32,
) -> Result<Option<SaveSnapshot>> {
    // Where this device keeps them, as a device snapshot records.
    let local: Vec<(String, PathBuf)> = locations
        .iter()
        .map(|l| (l.name.clone(), irori_core::paths::expand_home(&l.location)))
        .collect();
    let folders: Vec<(String, PathBuf)> = locations
        .iter()
        .enumerate()
        .map(|(ix, l)| (l.name.clone(), staging.join(ix.to_string())))
        .collect();
    let cloud = files(&folders);
    if cloud.is_empty() {
        return Ok(None);
    }
    let (hash, bytes) = fingerprint(&cloud)?;
    if list_in(dir).first().is_some_and(|s| s.hash == hash) {
        return Ok(None);
    }
    let keep = if keep > 0 {
        keep
    } else {
        let local: std::collections::HashSet<_> = files(&local)
            .into_iter()
            .map(|(ix, rel, _)| (ix, rel))
            .collect();
        if cloud
            .iter()
            .all(|(ix, rel, _)| local.contains(&(*ix, rel.clone())))
        {
            return Ok(None);
        }
        1
    };
    let id = new_id(dir);
    let snapshot = SaveSnapshot {
        id: id.clone(),
        created: irori_core::util::now_rfc3339(),
        reason: "before-forced-upload".to_string(),
        origin: SnapshotOrigin::Cloud,
        bytes,
        files: cloud.len() as u64,
        hash,
        locations: local
            .iter()
            .enumerate()
            .map(|(ix, (name, path))| SnapshotLocation {
                name: name.clone(),
                path: path.to_string_lossy().into_owned(),
                folder: ix.to_string(),
            })
            .collect(),
    };
    json_store::write(&staging.join(MANIFEST), &snapshot)?;
    std::fs::rename(staging, dir.join(&id)).context("Cannot keep the cloud saves")?;
    prune(dir, keep);
    Ok(Some(snapshot))
}

/// Keep the newest `keep` snapshots.
fn prune(dir: &Path, keep: u32) {
    for old in list_in(dir).into_iter().skip(keep as usize) {
        let path = dir.join(&old.id);
        if let Err(e) = irori_core::fs_guard::remove_dir_all(&path) {
            tracing::warn!("removing save snapshot {}: {e}", path.display());
        }
    }
}

/// Copy snapshot `snapshot_id` of `id` back over its save folders, after
/// snapshotting what is there now (kept beside it as `restore`). Files the
/// snapshot doesn't hold stay. Returns how many files were put back.
pub fn restore(id: &GameId, snapshot_id: &str, keep: u32) -> Result<u64> {
    restore_in(&folder(id), snapshot_id, keep)
}

fn restore_in(dir: &Path, snapshot_id: &str, keep: u32) -> Result<u64> {
    if snapshot_id.is_empty() || snapshot_id.contains(['/', '\\']) || snapshot_id.starts_with('.') {
        bail!("That snapshot can’t be found");
    }
    let snapshot = list_in(dir)
        .into_iter()
        .find(|s| s.id == snapshot_id)
        .context("That snapshot can’t be found")?;
    let saves: Vec<String> = snapshot
        .locations
        .iter()
        .map(|l| {
            if l.name.is_empty() {
                l.path.clone()
            } else {
                format!("{}={}", l.name, l.path)
            }
        })
        .collect();
    // One more than the user keeps, so taking it never drops the snapshot
    // being restored.
    take_in(dir, &saves.join("\n"), "restore", keep.max(1) + 1)?;
    let root = dir.join(&snapshot.id);
    let mut restored = 0;
    for location in &snapshot.locations {
        let from = root.join(&location.folder);
        let to = PathBuf::from(&location.path);
        for (_, rel, path) in files(&[(String::new(), from)]) {
            let target = to.join(&rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("Cannot create {}", parent.display()))?;
            }
            std::fs::copy(&path, &target)
                .with_context(|| format!("Cannot write {}", target.display()))?;
            restored += 1;
        }
    }
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_locations_as_stores_take_them() {
        assert_eq!(
            locations("/saves/hades"),
            [(String::new(), PathBuf::from("/saves/hades"))]
        );
        assert_eq!(
            locations("saves=/a\nconfig=/b\n"),
            [
                ("saves".to_string(), PathBuf::from("/a")),
                ("config".to_string(), PathBuf::from("/b"))
            ]
        );
        assert_eq!(
            locations("/odd=folder"),
            [(String::new(), PathBuf::from("/odd=folder"))],
            "a path holding = is still one folder"
        );
        assert!(locations("  ").is_empty());
    }

    #[test]
    fn snapshots_skip_unchanged_saves_keep_the_newest_and_restore() {
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("saves");
        let store = tmp.path().join("snapshots");
        std::fs::create_dir_all(saves.join("slot")).unwrap();
        std::fs::write(saves.join("slot/1.sav"), b"first").unwrap();
        let spec = saves.to_string_lossy().into_owned();

        assert!(
            take_in(&store, &spec, "download", 0).unwrap().is_none(),
            "off"
        );
        let first = take_in(&store, &spec, "download", 2).unwrap().unwrap();
        assert_eq!((first.files, first.bytes), (1, 5));
        assert!(
            take_in(&store, &spec, "auto", 2).unwrap().is_none(),
            "the same saves again"
        );

        std::fs::write(saves.join("slot/1.sav"), b"second").unwrap();
        take_in(&store, &spec, "download", 2).unwrap().unwrap();
        std::fs::write(saves.join("slot/1.sav"), b"third!").unwrap();
        std::fs::write(saves.join("new.sav"), b"x").unwrap();
        take_in(&store, &spec, "force-download", 2)
            .unwrap()
            .unwrap();
        let listed = list_in(&store);
        assert_eq!(listed.len(), 2, "only the newest two are kept");
        assert_eq!(listed[0].reason, "force-download");

        // The sync went wrong: back to "second".
        let second = &listed[1];
        std::fs::write(saves.join("slot/1.sav"), b"broken").unwrap();
        assert_eq!(restore_in(&store, &second.id, 2).unwrap(), 1);
        assert_eq!(std::fs::read(saves.join("slot/1.sav")).unwrap(), b"second");
        assert!(saves.join("new.sav").exists(), "nothing is deleted");
        let after = list_in(&store);
        assert_eq!(after[0].reason, "restore", "what was there is kept");
        assert!(after.iter().any(|s| s.id == second.id));

        assert!(restore_in(&store, "../x", 2).is_err());
        assert!(restore_in(&store, "missing", 2).is_err());
    }

    #[test]
    fn a_cloud_copy_records_the_folder_it_restores_to_like_a_device_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let store = tmp.path().join("snapshots");
        let staging = store.join(CLOUD_STAGING);
        std::fs::create_dir_all(staging.join("0")).unwrap();
        std::fs::write(staging.join("0/slot.sav"), b"cloud").unwrap();
        let location = CloudSaveLocation {
            name: String::new(),
            location: "~/Games/saves".into(),
        };

        let kept = keep_cloud_copy_in(&store, &staging, &[location], 3)
            .unwrap()
            .unwrap();

        let path = Path::new(&kept.locations[0].path);
        assert!(path.is_absolute(), "{}", path.display());
        assert!(path.ends_with("Games/saves"), "{}", path.display());
    }

    #[test]
    fn gog_locations_are_kept_apart() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("same.dat"), b"a").unwrap();
        std::fs::write(b.join("same.dat"), b"b").unwrap();
        let spec = format!("saves={}\nconfig={}", a.display(), b.display());
        let store = tmp.path().join("snapshots");
        let snap = take_in(&store, &spec, "download", 3).unwrap().unwrap();
        assert_eq!(snap.locations.len(), 2);
        std::fs::write(a.join("same.dat"), b"changed").unwrap();
        std::fs::write(b.join("same.dat"), b"changed").unwrap();
        restore_in(&store, &snap.id, 3).unwrap();
        assert_eq!(std::fs::read(a.join("same.dat")).unwrap(), b"a");
        assert_eq!(std::fs::read(b.join("same.dat")).unwrap(), b"b");
    }
}
