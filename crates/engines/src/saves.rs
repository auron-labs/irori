//! Where an engine keeps one game's saves, for save sync: the manifest's
//! `saves` block ([`SaveSpec`]) resolved for a game and an installation
//! ([`GameSaves`]), and reading and writing those saves as the bytes a sync
//! sends.
//!
//! Two layouts:
//!
//! - `files`: files named after the ROM in one folder (a RetroArch core's
//!   battery file, mGBA's save beside the ROM).
//! - `learned`: folders keyed by a title ID or serial Irori doesn't know
//!   (PPSSPP's `PSP/SAVEDATA/<ID…>`). The roots are recorded before a
//!   session ([`GameSaves::snapshot`]) and compared after it
//!   ([`GameSaves::learn`]): the entries at the layout's depth that were
//!   created or changed are the game's, and the store remembers them.
//!
//! The upload format is a property of the layout: a layout of one battery
//! file sends that file as it is, so other RomM clients can read it; every
//! other layout sends one zip whose entries are relative to its folder (for
//! `learned`, `<root number>/<path below the root's fixed part>`). Zips are
//! deterministic (sorted, fixed times, no permissions), and unpacking writes
//! only what the layout names, inside its folders.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use crate::discovery::Installation;
use crate::launch::Vars;
use crate::manifest::{EngineKind, EngineManifest};

/// The slot other RomM clients (RomM's player, Argosy, Grout) file
/// automatic progress under. Only plain battery files go there.
pub const AUTOSAVE_SLOT: &str = "autosave";

/// Files a snapshot looks at below one root, at most: a save folder is
/// small, and a root that isn't one shouldn't make a launch wait.
const MAX_FILES: usize = 100_000;

/// How an engine keeps a game's saves (a manifest's `saves` block).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "layout", rename_all = "camelCase")]
pub enum SaveSpec {
    /// Files named after the ROM in one folder.
    Files {
        /// The folder, a template (`{rom_dir}`, `{data_dir}`,
        /// `{engine_home}`, and `{library_name}` for a RetroArch core).
        root: String,
        /// The file names in that folder, templates with `{stem}` (the
        /// ROM's file name without its last extension).
        files: Vec<String>,
        /// One battery file other RomM clients read: it goes to the shared
        /// [`AUTOSAVE_SLOT`] instead of a slot of Irori's own.
        #[serde(default)]
        autosave: bool,
    },
    /// Entries keyed by something only the game knows, learned by
    /// comparing the roots before and after a session.
    #[serde(rename_all = "camelCase")]
    Learned {
        /// Folder templates. From the first segment holding `*` or `?` on,
        /// segments are patterns matched against the folders on disk
        /// (`{data_dir}/GC/*/Card A`).
        roots: Vec<String>,
        /// How many folders below a root a game's entry sits (1: each
        /// folder or file directly in it).
        #[serde(default = "one")]
        depth: usize,
        /// Entry names that may be a game's (patterns); empty for any.
        #[serde(default)]
        include: Vec<String>,
        /// Entry names that are never a game's (files every game shares).
        #[serde(default)]
        exclude: Vec<String>,
        /// Only this folder inside an entry is the save (Azahar's `data`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub_path: Option<String>,
    },
    /// The engine takes its save folder on its command line: a game Irori
    /// syncs gets a folder of its own ([`game_dir`]), and everything in it
    /// is the game's.
    LaunchArg {
        /// Arguments naming the folder, templates with `{save_dir}`.
        args: Vec<String>,
    },
    /// The game writes its saves into its own folder (DOS games): the saves
    /// are the files there that its store didn't put there, or that changed
    /// since ([`GameSaves::with_game_folder`]).
    GameFolder,
}

/// The save folder of the game named `key` ([`crate::GameFile::saves_key`])
/// for an engine whose layout is [`SaveSpec::LaunchArg`], below the engine's
/// folder in Irori's data.
pub fn game_dir(engine: &str, key: &str) -> PathBuf {
    crate::dirs::home(engine)
        .join("saves")
        .join(irori_core::paths::sanitize(key))
}

fn one() -> usize {
    1
}

/// Whether a path segment of a template is a pattern.
fn is_pattern(segment: &str) -> bool {
    !segment.contains('{') && segment.contains(['*', '?'])
}

impl SaveSpec {
    /// Check the parts serde can't.
    pub fn validate(&self) -> Result<()> {
        match self {
            SaveSpec::Files { root, files, .. } => {
                if root.trim().is_empty() {
                    bail!("saves.root is empty");
                }
                if files.is_empty() {
                    bail!("saves.files is empty");
                }
                for name in files {
                    let plain = name.replace("{stem}", "x");
                    if plain.contains(['/', '\\'])
                        || irori_core::archive_guard::relative_entry_path(Path::new(&plain))
                            .is_none()
                    {
                        bail!("saves.files entry {name:?} must be a file name");
                    }
                }
            }
            SaveSpec::Learned {
                roots,
                depth,
                sub_path,
                ..
            } => {
                if roots.is_empty() || roots.iter().any(|r| r.trim().is_empty()) {
                    bail!("saves.roots is empty");
                }
                if *depth == 0 {
                    bail!("saves.depth must be at least 1");
                }
                for root in roots {
                    let segments: Vec<&str> = root.split('/').collect();
                    if let Some(first) = segments.iter().position(|s| is_pattern(s))
                        && segments[first..]
                            .iter()
                            .any(|s| s.contains('{') || *s == ".." || *s == ".")
                    {
                        bail!("saves.roots entry {root:?} has a placeholder or .. after a pattern");
                    }
                }
                if let Some(sub) = sub_path
                    && (sub.contains(['/', '\\'])
                        || irori_core::archive_guard::relative_entry_path(Path::new(sub)).is_none())
                {
                    bail!("saves.subPath {sub:?} must be a folder name");
                }
            }
            SaveSpec::LaunchArg { args } => {
                if !args.iter().any(|a| a.contains("{save_dir}")) {
                    bail!("saves.args never name {{save_dir}}");
                }
            }
            SaveSpec::GameFolder => {}
        }
        Ok(())
    }

    /// The folder and file templates, for checks.
    fn templates(&self) -> Vec<&str> {
        match self {
            SaveSpec::Files { root, files, .. } => std::iter::once(root.as_str())
                .chain(files.iter().map(String::as_str))
                .collect(),
            SaveSpec::Learned { roots, .. } => roots.iter().map(String::as_str).collect(),
            SaveSpec::LaunchArg { args } => args.iter().map(String::as_str).collect(),
            SaveSpec::GameFolder => Vec::new(),
        }
    }

    /// Why this layout can't be placed on `os` for `manifest`: a
    /// placeholder Irori doesn't know, or `{data_dir}` where the manifest
    /// names no data folder for that OS.
    pub fn check_on(&self, manifest: &EngineManifest, os: crate::Os) -> Result<()> {
        const KNOWN: &[&str] = &[
            "rom",
            "rom_dir",
            "home",
            "engine_home",
            "engine_dir",
            "data_dir",
            "app_data",
            "xdg_data",
            "xdg_config",
            "stem",
            "library_name",
            "save_dir",
        ];
        for template in self.templates() {
            let mut rest = template;
            while let Some(start) = rest.find('{') {
                let Some(len) = rest[start..].find('}') else {
                    bail!("{template:?} has an unclosed placeholder");
                };
                let name = &rest[start + 1..start + len];
                if !KNOWN.contains(&name) {
                    bail!("{template:?} uses the unknown placeholder {{{name}}}");
                }
                if name == "data_dir" && manifest.data_dir.get(os).is_none() {
                    bail!("{template:?} needs dataDir on {os:?}");
                }
                rest = &rest[start + len..];
            }
        }
        Ok(())
    }

    fn format(&self) -> Format {
        match self {
            SaveSpec::Files { files, .. } if files.len() == 1 => Format::Plain,
            _ => Format::Zip,
        }
    }
}

/// What a save travels as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// The one file, as it is.
    Plain,
    /// A zip of the files, relative to the layout's folder.
    Zip,
}

/// Why a game's saves aren't synced.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotSynced {
    /// The engine's manifest says nothing about its saves (xemu, ePSXe, an
    /// emulator the user added), or keeps every game in one shared file.
    #[error("Irori doesn’t know where {engine} keeps each game’s saves, so they aren’t synced")]
    NoLayout { engine: String },
    /// RetroArch runs on the user's own settings, so its save folder is the
    /// user's.
    #[error("{engine} uses its own settings, so Irori doesn’t know where it keeps saves")]
    OwnSettings { engine: String },
    /// The engine keeps saves per game only after a setup the user hasn't
    /// agreed to (`declined`: they said no).
    #[error("{engine} keeps every game’s saves on shared memory cards, so they aren’t synced")]
    SetupNeeded { engine: String, declined: bool },
}

/// Whether the user agreed to `manifest`'s saves setup: `None` while not
/// asked. Blocking.
pub fn setup_decision(manifest: &EngineManifest) -> Option<bool> {
    crate::state::load().saves_setup.get(&manifest.id).copied()
}

/// Remember whether the user agreed to `manifest`'s saves setup, and make it
/// on `installation` when they did. Blocking.
pub fn decide_setup(
    manifest: &EngineManifest,
    installation: Option<&Installation>,
    agreed: bool,
) -> Result<()> {
    if let (true, Some(installation)) = (agreed, installation) {
        apply_setup(manifest, installation)?;
    }
    crate::state::update(|s| s.saves_setup.insert(manifest.id.clone(), agreed))?;
    Ok(())
}

/// Make `manifest`'s saves setup on `installation`: create its folder and
/// marker files when missing and set its INI keys, keeping every other line.
/// Blocking.
pub fn apply_setup(manifest: &EngineManifest, installation: &Installation) -> Result<()> {
    let Some(setup) = &manifest.saves_setup else {
        return Ok(());
    };
    let folders = crate::folders::folders(manifest, installation);
    let vars = Vars::new(manifest, installation, folders.data.as_deref());
    let folder = PathBuf::from(vars.expand(&setup.folder));
    std::fs::create_dir_all(&folder).with_context(|| format!("creating {}", folder.display()))?;
    for name in &setup.files {
        let file = folder.join(name);
        if !file.exists() {
            std::fs::write(&file, b"").with_context(|| format!("creating {}", file.display()))?;
        }
    }
    let pairs: Vec<(&str, String)> = setup
        .set
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    crate::cheevos::update_ini(Path::new(&vars.expand(&setup.ini)), &setup.section, &pairs)
}

/// One game's saves with one engine, resolved on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSaves {
    /// The engine's id.
    pub engine: String,
    /// What RomM records as the save's emulator: the libretro core
    /// (`snes9x`) for a RetroArch core, else the engine's id.
    pub emulator: String,
    /// The RomM slot: [`AUTOSAVE_SLOT`], or `irori-<engine>` /
    /// `irori-retroarch-<core>` for a format other clients don't read.
    pub slot: String,
    pub format: Format,
    /// The folder the saves are in (the first root's fixed part for a
    /// learned layout).
    pub root: PathBuf,
    /// The ROM's file name without its last extension.
    stem: String,
    placed: Placed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Placed {
    /// The save files, by name in [`GameSaves::root`].
    Files(Vec<String>),
    Learned(Learned),
    /// Everything below [`GameSaves::root`].
    Folder,
    /// The files below [`GameSaves::root`] that aren't as the store served
    /// them; unknown until the store says what it served.
    GameFolder(Option<Served>),
}

/// The files a store put in a game's folder: size and modified time
/// (nanoseconds since the Unix epoch) by path there (`/`-separated).
pub type Served = BTreeMap<String, (u64, u64)>;

/// A file's size and modified time as [`Served`] records them.
pub fn served_stat(path: &Path) -> std::io::Result<(u64, u64)> {
    let meta = std::fs::metadata(path)?;
    let modified = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or_default();
    Ok((meta.len(), modified))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Learned {
    roots: Vec<Root>,
    depth: usize,
    include: Vec<String>,
    exclude: Vec<String>,
    sub_path: Option<String>,
    /// The game's entries, as [`GameSaves::learn`] names them.
    entries: Vec<String>,
}

/// A learned root: a fixed folder, then segments matched on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Root {
    base: PathBuf,
    pattern: Vec<String>,
}

/// A game's saves as read from disk, ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSave {
    /// The name the save uploads under.
    pub file_name: String,
    pub bytes: Vec<u8>,
    /// The newest modified time of the files.
    pub modified: SystemTime,
}

/// What the roots of a learned layout held at one time: every file, by its
/// name in an archive, with its size and modified time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot(BTreeMap<String, (u64, Option<SystemTime>)>);

/// The save layout of `manifest` played with `core` (a RetroArch core), if
/// it has one.
pub fn spec_for<'a>(manifest: &'a EngineManifest, core: Option<&str>) -> Option<&'a SaveSpec> {
    let core = core.and_then(|c| manifest.core(c));
    // A core whose folder name isn't known would put its saves in
    // RetroArch's shared folder.
    if manifest.kind == EngineKind::Retroarch && core.is_none_or(|c| c.library_name.is_none()) {
        return None;
    }
    core.and_then(|c| c.saves.as_ref())
        .or(manifest.saves.as_ref())
}

/// Whether `manifest` played with `core` writes its saves into the folder
/// holding the game.
pub fn writes_beside_game(manifest: &EngineManifest, core: Option<&str>) -> bool {
    match spec_for(manifest, core) {
        Some(SaveSpec::GameFolder) => true,
        Some(SaveSpec::Files { root, .. }) => root.starts_with("{rom_dir}"),
        _ => false,
    }
}

/// The saves `manifest` keeps for `game`, played with `core` (a RetroArch
/// core) from `installation`.
pub fn for_game(
    manifest: &EngineManifest,
    core: Option<&str>,
    installation: &Installation,
    game: &crate::GameFile,
    own_settings: bool,
) -> Result<GameSaves, NotSynced> {
    let rom = game.path.as_path();
    let spec = spec_for(manifest, core).ok_or_else(|| NotSynced::NoLayout {
        engine: manifest.name.clone(),
    })?;
    let core = core.and_then(|c| manifest.core(c));
    if own_settings && (manifest.kind == EngineKind::Retroarch || manifest.saves_setup.is_some()) {
        return Err(NotSynced::OwnSettings {
            engine: manifest.name.clone(),
        });
    }
    if manifest.saves_setup.is_some() {
        match setup_decision(manifest) {
            Some(true) => {}
            decided => {
                return Err(NotSynced::SetupNeeded {
                    engine: manifest.name.clone(),
                    declined: decided == Some(false),
                });
            }
        }
    }
    let folders = crate::folders::folders(manifest, installation);
    // Where Irori doesn't know the engine's data folder on this system
    // (Cemu on macOS, Vita3K on Windows), it doesn't guess.
    if folders.data.is_none() && spec.templates().iter().any(|t| t.contains("{data_dir}")) {
        return Err(NotSynced::NoLayout {
            engine: manifest.name.clone(),
        });
    }
    let rom_dir = rom.parent().unwrap_or(Path::new(""));
    let vars = Vars::new(manifest, installation, folders.data.as_deref()).with_game(rom, rom_dir);
    let stem = rom
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let library_name = core
        .and_then(|c| c.library_name.as_deref())
        .unwrap_or_default();
    let expand = |template: &str| {
        vars.expand(template)
            .replace("{library_name}", library_name)
            .replace("{stem}", &stem)
    };
    let (emulator, own_slot) = match core {
        Some(c) => (c.id.clone(), format!("irori-{}-{}", manifest.id, c.id)),
        None => (manifest.id.clone(), format!("irori-{}", manifest.id)),
    };
    let format = spec.format();
    let (slot, root, placed) = match spec {
        SaveSpec::Files {
            root,
            files,
            autosave,
        } => (
            if *autosave && format == Format::Plain {
                AUTOSAVE_SLOT.to_string()
            } else {
                own_slot
            },
            PathBuf::from(expand(root)),
            Placed::Files(files.iter().map(|f| expand(f)).collect()),
        ),
        SaveSpec::LaunchArg { .. } => {
            // Only games whose store syncs saves get a folder of their own.
            let key = game
                .saves_key
                .as_deref()
                .ok_or_else(|| NotSynced::NoLayout {
                    engine: manifest.name.clone(),
                })?;
            (own_slot, game_dir(&manifest.id, key), Placed::Folder)
        }
        SaveSpec::GameFolder => {
            if game.saves_key.is_none() {
                return Err(NotSynced::NoLayout {
                    engine: manifest.name.clone(),
                });
            }
            let folder = if rom.is_dir() { rom } else { rom_dir };
            (own_slot, folder.to_path_buf(), Placed::GameFolder(None))
        }
        SaveSpec::Learned {
            roots,
            depth,
            include,
            exclude,
            sub_path,
        } => {
            let roots: Vec<Root> = roots
                .iter()
                .map(|template| {
                    let segments: Vec<&str> = template.split('/').collect();
                    let first = segments
                        .iter()
                        .position(|s| is_pattern(s))
                        .unwrap_or(segments.len());
                    Root {
                        base: PathBuf::from(expand(&segments[..first].join("/"))),
                        pattern: segments[first..].iter().map(|s| s.to_string()).collect(),
                    }
                })
                .collect();
            (
                own_slot,
                roots[0].base.clone(),
                Placed::Learned(Learned {
                    roots,
                    depth: *depth,
                    include: include.clone(),
                    exclude: exclude.clone(),
                    sub_path: sub_path.clone(),
                    entries: Vec::new(),
                }),
            )
        }
    };
    Ok(GameSaves {
        engine: manifest.id.clone(),
        emulator: romm_emulator(&emulator),
        slot,
        format,
        root,
        stem,
        placed,
    })
}

/// An emulator name RomM takes as one folder name: letters, digits, `_` and
/// `-`, at most 50 characters.
fn romm_emulator(name: &str) -> String {
    name.trim_end_matches("_libretro")
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(50)
        .collect()
}

/// Fixed time for every zip entry, so the same saves give the same bytes.
#[expect(clippy::expect_used, reason = "a valid constant date")]
fn zip_time() -> zip::DateTime {
    zip::DateTime::from_date_and_time(2000, 1, 1, 0, 0, 0).expect("a valid date")
}

/// Whether `name` matches `pattern`, where `*` stands for any run of
/// characters and `?` for one.
fn matches(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], n) || (!n.is_empty() && go(p, &n[1..])),
            (Some('?'), Some(_)) => go(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a == b => go(&p[1..], &n[1..]),
            _ => false,
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    go(&p, &n)
}

/// Every file below `dir`, by its path there (`/`-separated). Links are
/// not followed.
fn tree(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((folder, rel)) = stack.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("reading {}", folder.display())),
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_dir() {
                stack.push((entry.path(), rel));
            } else if kind.is_file() {
                if out.len() >= MAX_FILES {
                    bail!("{} holds too many files to be a save folder", dir.display());
                }
                out.push((rel, entry.path()));
            }
        }
    }
    Ok(out)
}

impl Learned {
    /// The entry an archive name `<root>/<segments…>` belongs to, if it is
    /// inside one this layout counts.
    fn entry_of(&self, name: &str) -> Option<String> {
        let mut parts = name.split('/');
        let index: usize = parts.next()?.parse().ok()?;
        let root = self.roots.get(index)?;
        let rest: Vec<&str> = parts.collect();
        let at = root.pattern.len() + self.depth;
        if rest.len() < at {
            return None;
        }
        if !root.pattern.iter().zip(&rest).all(|(p, s)| matches(p, s)) {
            return None;
        }
        let entry_name = rest[at - 1];
        if !self.include.is_empty() && !self.include.iter().any(|p| matches(p, entry_name)) {
            return None;
        }
        if self.exclude.iter().any(|p| matches(p, entry_name)) {
            return None;
        }
        if let Some(sub) = &self.sub_path
            && rest.get(at) != Some(&sub.as_str())
        {
            return None;
        }
        Some(format!("{index}/{}", rest[..at].join("/")))
    }

    /// The local path of archive name `<root>/<segments…>`.
    fn path_of(&self, name: &str) -> Option<PathBuf> {
        let (index, rest) = name.split_once('/')?;
        let root = self.roots.get(index.parse::<usize>().ok()?)?;
        Some(root.base.join(rest))
    }

    /// Every file below the roots, by archive name.
    fn files(&self) -> Result<Vec<(String, PathBuf)>> {
        let mut out = Vec::new();
        for (index, root) in self.roots.iter().enumerate() {
            out.extend(
                tree(&root.base)?
                    .into_iter()
                    .map(|(rel, path)| (format!("{index}/{rel}"), path)),
            );
        }
        Ok(out)
    }
}

impl GameSaves {
    /// The name the save uploads under: the battery file's own, or
    /// `<stem>.zip`.
    pub fn upload_name(&self) -> String {
        match (&self.placed, self.format) {
            (Placed::Files(files), Format::Plain) => files[0].clone(),
            _ => format!("{}.zip", self.stem),
        }
    }

    /// Whether a server save named `name` (its time tag stripped) is in this
    /// layout's format: a zip for zips, anything else for plain files.
    pub fn takes(&self, name: &str) -> bool {
        let zip = name.to_ascii_lowercase().ends_with(".zip");
        match (&self.placed, self.format) {
            (Placed::Files(files), Format::Plain) => {
                !zip || files[0].to_ascii_lowercase().ends_with(".zip")
            }
            _ => zip,
        }
    }

    /// Whether the game's entries are learned during sessions.
    pub fn is_learned(&self) -> bool {
        matches!(self.placed, Placed::Learned(_))
    }

    /// The game's entries a learned layout knows of.
    pub fn learned(&self) -> &[String] {
        match &self.placed {
            Placed::Learned(l) => &l.entries,
            Placed::Files(_) | Placed::Folder | Placed::GameFolder(_) => &[],
        }
    }

    /// These saves in the game's folder `dir`, where its store put the files
    /// `served`.
    pub fn with_game_folder(mut self, dir: PathBuf, served: Served) -> Self {
        if let Placed::GameFolder(known) = &mut self.placed {
            self.root = dir;
            *known = Some(served);
        }
        self
    }

    /// Whether the saves are files among the game's own.
    pub fn in_game_folder(&self) -> bool {
        matches!(self.placed, Placed::GameFolder(_))
    }

    /// These saves with the game's learned entries.
    pub fn with_learned(mut self, entries: Vec<String>) -> Self {
        if let Placed::Learned(l) = &mut self.placed {
            l.entries = entries;
        }
        self
    }

    /// The files of the game's saves on disk, by name in an archive, sorted.
    fn present(&self) -> Result<Vec<(String, PathBuf)>> {
        let mut found = match &self.placed {
            Placed::Files(files) => files
                .iter()
                .map(|name| (name.clone(), self.root.join(name)))
                .filter(|(_, path)| path.is_file())
                .collect(),
            Placed::Folder => tree(&self.root)?,
            Placed::GameFolder(None) => {
                bail!("Irori doesn’t know which files of the game were downloaded")
            }
            Placed::GameFolder(Some(served)) => tree(&self.root)?
                .into_iter()
                .filter(|(rel, path)| {
                    served
                        .get(rel)
                        .is_none_or(|stat| served_stat(path).ok() != Some(*stat))
                })
                .collect(),
            Placed::Learned(l) if l.entries.is_empty() => Vec::new(),
            Placed::Learned(l) => l
                .files()?
                .into_iter()
                .filter(|(name, _)| {
                    l.entry_of(name)
                        .is_some_and(|entry| l.entries.contains(&entry))
                })
                .collect::<Vec<_>>(),
        };
        found.sort();
        Ok(found)
    }

    /// The saves on disk, or `None` when the game has none. Blocking.
    pub fn read(&self) -> Result<Option<LocalSave>> {
        let found = self.present()?;
        let mut modified = None;
        for (_, path) in &found {
            let time = std::fs::metadata(path)
                .and_then(|m| m.modified())
                .with_context(|| format!("reading {}", path.display()))?;
            modified = modified.max(Some(time));
        }
        let Some(modified) = modified else {
            return Ok(None);
        };
        let bytes = match self.format {
            Format::Plain => std::fs::read(&found[0].1)
                .with_context(|| format!("reading {}", found[0].1.display()))?,
            Format::Zip => {
                let mut out = std::io::Cursor::new(Vec::new());
                let mut zip = zip::ZipWriter::new(&mut out);
                let options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .last_modified_time(zip_time())
                    .unix_permissions(0o644);
                for (name, path) in &found {
                    let data = std::fs::read(path)
                        .with_context(|| format!("reading {}", path.display()))?;
                    zip.start_file(name.as_str(), options)?;
                    zip.write_all(&data)?;
                }
                zip.finish()?;
                out.into_inner()
            }
        };
        Ok(Some(LocalSave {
            file_name: self.upload_name(),
            bytes,
            modified,
        }))
    }

    /// Copy the saves on disk into `dest`, by their names in an archive;
    /// whether there were any. Blocking.
    pub fn copy_to(&self, dest: &Path) -> Result<bool> {
        let found = self.present()?;
        for (name, from) in &found {
            let to = dest.join(name);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
            std::fs::copy(from, &to).with_context(|| format!("copying {}", from.display()))?;
        }
        Ok(!found.is_empty())
    }

    /// Write saves downloaded as `bytes` where the engine reads them; the
    /// entries a learned layout restored. Blocking.
    pub fn write(&self, bytes: &[u8]) -> Result<Vec<String>> {
        match (&self.placed, self.format) {
            (Placed::Files(files), Format::Plain) => {
                let path = self.root.join(&files[0]);
                irori_core::json_store::write_bytes(&path, bytes)
                    .with_context(|| format!("writing {}", path.display()))?;
                Ok(Vec::new())
            }
            _ => self.unpack(bytes),
        }
    }

    /// Record what the roots of a learned layout hold, before a session.
    /// Empty for other layouts. Blocking.
    pub fn snapshot(&self) -> Result<Snapshot> {
        let Placed::Learned(l) = &self.placed else {
            return Ok(Snapshot::default());
        };
        let mut files = BTreeMap::new();
        for (name, path) in l.files()? {
            let meta = std::fs::metadata(&path).ok();
            files.insert(
                name,
                (
                    meta.as_ref().map_or(0, |m| m.len()),
                    meta.and_then(|m| m.modified().ok()),
                ),
            );
        }
        Ok(Snapshot(files))
    }

    /// The entries created or changed since `before`, which the session
    /// that ran in between wrote: the game's. Blocking.
    pub fn learn(&self, before: &Snapshot) -> Result<Vec<String>> {
        let Placed::Learned(l) = &self.placed else {
            return Ok(Vec::new());
        };
        let after = self.snapshot()?;
        let mut learned: Vec<String> = after
            .0
            .iter()
            .filter(|(name, state)| before.0.get(*name) != Some(state))
            .map(|(name, _)| name)
            // A file removed from an entry that is still there changed it.
            .chain(before.0.keys().filter(|name| !after.0.contains_key(*name)))
            .filter_map(|name| l.entry_of(name))
            .filter(|entry| {
                after
                    .0
                    .keys()
                    .any(|name| l.entry_of(name).as_ref() == Some(entry))
            })
            .collect();
        learned.sort();
        learned.dedup();
        Ok(learned)
    }

    /// Unpack a zip of this layout's saves. Entries the layout doesn't
    /// name, folders and links are left out, so a bad archive can't write
    /// anywhere else.
    fn unpack(&self, bytes: &[u8]) -> Result<Vec<String>> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .context("the downloaded save is not a zip")?;
        let mut files = Vec::new();
        let mut restored = Vec::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let name = entry.name()?.to_string();
            let Some(rel) = irori_core::archive_guard::relative_entry_path(Path::new(&name)) else {
                bail!("the downloaded save holds {name:?}, which leaves its folder");
            };
            if entry.is_symlink() {
                bail!("the downloaded save holds a link, {name:?}");
            }
            if entry.is_dir() {
                continue;
            }
            let name = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let (base, path) = match &self.placed {
                Placed::Files(names) if names.contains(&name) => {
                    (self.root.clone(), self.root.join(&name))
                }
                Placed::Learned(l) => match (l.entry_of(&name), l.path_of(&name)) {
                    (Some(entry), Some(path)) => {
                        restored.push(entry);
                        let index: usize = name.split('/').next().unwrap_or("0").parse()?;
                        (l.roots[index].base.clone(), path)
                    }
                    _ => continue,
                },
                Placed::Folder | Placed::GameFolder(_) => {
                    (self.root.clone(), self.root.join(&name))
                }
                Placed::Files(_) => continue,
            };
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            files.push((base, path, data));
        }
        for (base, path, data) in files {
            let rel = path.strip_prefix(&base).unwrap_or(&path);
            irori_core::archive_guard::ensure_no_symlinks(&base, rel)?;
            irori_core::json_store::write_bytes(&path, &data)
                .with_context(|| format!("writing {}", path.display()))?;
        }
        restored.sort();
        restored.dedup();
        Ok(restored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::Origin;

    /// [`for_game`] of a ROM file of no store that syncs saves.
    fn for_rom(
        manifest: &EngineManifest,
        core: Option<&str>,
        installation: &Installation,
        rom: &Path,
        own_settings: bool,
    ) -> Result<GameSaves, NotSynced> {
        let game = crate::GameFile {
            path: rom.to_path_buf(),
            system: String::new(),
            title: String::new(),
            content_dir: None,
            saves_key: None,
        };
        for_game(manifest, core, installation, &game, own_settings)
    }

    fn installation(engine: &str, dir: &Path) -> Installation {
        Installation {
            engine: engine.into(),
            origin: Origin::Managed,
            version: Some("1".into()),
            program: dir.join("program"),
            flatpak: None,
            dir: Some(dir.to_path_buf()),
            size: 0,
        }
    }

    fn retroarch_saves(core: &str, rom: &Path) -> GameSaves {
        let root = crate::test_root("saves-retroarch");
        let m = crate::engine("retroarch").unwrap();
        for_rom(
            &m,
            Some(core),
            &installation("retroarch", &root),
            rom,
            false,
        )
        .unwrap()
    }

    #[test]
    fn a_retroarch_core_keeps_one_battery_file_in_its_own_folder() {
        let roms = crate::test_root("saves-roms");
        let saves = retroarch_saves("snes9x", &roms.join("Super Metroid (USA).v1.1.sfc"));

        assert_eq!(saves.root, crate::retroarch::home().join("saves/Snes9x"));
        assert_eq!(saves.upload_name(), "Super Metroid (USA).v1.1.srm");
        assert_eq!(saves.format, Format::Plain);
        assert_eq!(saves.slot, AUTOSAVE_SLOT);
        assert_eq!(saves.emulator, "snes9x");
        assert_eq!(saves.read().unwrap(), None);

        std::fs::create_dir_all(&saves.root).unwrap();
        std::fs::write(saves.root.join("Super Metroid (USA).v1.1.srm"), b"SRAM").unwrap();
        std::fs::write(saves.root.join("Other Game.srm"), b"other").unwrap();
        let local = saves.read().unwrap().unwrap();
        assert_eq!(local.bytes, b"SRAM");
        assert_eq!(local.file_name, "Super Metroid (USA).v1.1.srm");

        let copy = crate::test_root("saves-copy");
        assert!(saves.copy_to(&copy).unwrap());
        assert_eq!(
            std::fs::read(copy.join("Super Metroid (USA).v1.1.srm")).unwrap(),
            b"SRAM"
        );
        assert!(!copy.join("Other Game.srm").exists());

        saves.write(b"NEWER").unwrap();
        assert_eq!(
            std::fs::read(saves.root.join("Super Metroid (USA).v1.1.srm")).unwrap(),
            b"NEWER"
        );
        assert_eq!(
            std::fs::read(saves.root.join("Other Game.srm")).unwrap(),
            b"other"
        );
    }

    #[test]
    fn engines_without_a_layout_and_retroarchs_own_settings_are_not_synced() {
        let root = crate::test_root("saves-none");
        let xemu = crate::engine("xemu").unwrap();
        let rom = root.join("game.iso");
        assert!(matches!(
            for_rom(&xemu, None, &installation("xemu", &root), &rom, false),
            Err(NotSynced::NoLayout { .. })
        ));
        let retroarch = crate::engine("retroarch").unwrap();
        let unnamed = for_rom(
            &retroarch,
            Some("swanstation"),
            &installation("retroarch", &root),
            &rom,
            false,
        );
        assert!(matches!(unnamed, Err(NotSynced::NoLayout { .. })));
        assert!(matches!(
            for_rom(
                &retroarch,
                Some("snes9x"),
                &installation("retroarch", &root),
                &rom,
                true
            ),
            Err(NotSynced::OwnSettings { .. })
        ));
    }

    #[test]
    fn plain_layouts_take_plain_files_and_zips_take_zips() {
        let saves = retroarch_saves("snes9x", Path::new("/roms/Game.sfc"));
        assert!(saves.takes("Game.srm"));
        assert!(!saves.takes("Game.zip"));
    }

    #[test]
    fn several_files_travel_as_one_deterministic_zip() {
        let roms = crate::test_root("saves-rtc-roms");
        let saves = retroarch_saves("mgba", &roms.join("Pokemon Gold.gbc"));
        assert_eq!(saves.format, Format::Zip);
        assert_eq!(saves.slot, "irori-retroarch-mgba");
        assert_eq!(saves.upload_name(), "Pokemon Gold.zip");
        assert!(saves.takes("Pokemon Gold.zip") && !saves.takes("Pokemon Gold.srm"));
        std::fs::create_dir_all(&saves.root).unwrap();
        let rtc = saves.root.join("Pokemon Gold.rtc");
        let srm = saves.root.join("Pokemon Gold.srm");
        std::fs::write(&rtc, b"clock").unwrap();
        std::fs::write(&srm, b"battery").unwrap();
        let first = saves.read().unwrap().unwrap();

        // The same saves give the same bytes, whatever their times or the
        // order they were written in.
        std::fs::remove_file(&srm).unwrap();
        std::fs::remove_file(&rtc).unwrap();
        std::fs::write(&srm, b"battery").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&rtc, b"clock").unwrap();
        let again = saves.read().unwrap().unwrap();
        assert_eq!(first.bytes, again.bytes);

        // Restored on a computer with neither file.
        std::fs::remove_file(&srm).unwrap();
        std::fs::remove_file(&rtc).unwrap();
        saves.write(&first.bytes).unwrap();
        assert_eq!(std::fs::read(&srm).unwrap(), b"battery");
        assert_eq!(std::fs::read(&rtc).unwrap(), b"clock");
    }

    #[test]
    fn a_save_archive_never_writes_outside_its_folder() {
        use std::io::Write as _;
        let roms = crate::test_root("saves-evil-roms");
        let saves = retroarch_saves("gambatte", &roms.join("Evil.gb"));
        let zip_of = |entries: &[(&str, bool)]| {
            let mut out = std::io::Cursor::new(Vec::new());
            let mut zip = zip::ZipWriter::new(&mut out);
            for (name, link) in entries {
                let options = zip::write::SimpleFileOptions::default();
                if *link {
                    zip.add_symlink(*name, "/etc/passwd", options).unwrap();
                } else {
                    zip.start_file(*name, options).unwrap();
                    zip.write_all(b"x").unwrap();
                }
            }
            zip.finish().unwrap();
            out.into_inner()
        };
        let escaping = zip_of(&[("../Evil.srm", false)]);
        assert!(saves.write(&escaping).is_err());
        assert!(!saves.root.parent().unwrap().join("Evil.srm").exists());
        let linked = zip_of(&[("Evil.srm", true)]);
        assert!(saves.write(&linked).is_err());
        assert!(!saves.root.join("Evil.srm").exists());

        // Entries the layout doesn't name are left out.
        let other = zip_of(&[("Other Game.srm", false), ("Evil.rtc", false)]);
        saves.write(&other).unwrap();
        assert!(!saves.root.join("Other Game.srm").exists());
        assert_eq!(std::fs::read(saves.root.join("Evil.rtc")).unwrap(), b"x");
    }

    #[test]
    fn every_built_in_save_layout_places_on_every_os() {
        for manifest in crate::engines().iter() {
            let layouts = manifest
                .saves
                .iter()
                .chain(manifest.cores.iter().filter_map(|c| c.saves.as_ref()));
            for layout in layouts {
                for os in [crate::Os::Linux, crate::Os::Macos, crate::Os::Windows] {
                    // Data folders not confirmed there: those saves aren't synced.
                    let unknown = [("cemu", crate::Os::Macos), ("vita3k", crate::Os::Windows)];
                    if unknown.contains(&(manifest.id.as_str(), os)) {
                        assert!(manifest.data_dir.get(os).is_none(), "{}", manifest.id);
                        continue;
                    }
                    layout
                        .check_on(manifest, os)
                        .unwrap_or_else(|e| panic!("{}: {e:#}", manifest.id));
                }
            }
        }
    }

    #[test]
    fn standalone_handheld_emulators_keep_the_save_beside_the_rom() {
        let roms = crate::test_root("saves-beside");
        let rom = roms.join("Golden Sun (USA).gba");
        for engine in ["mgba", "melonds"] {
            let m = crate::engine(engine).unwrap();
            let saves = for_rom(&m, None, &installation(engine, &roms), &rom, false).unwrap();
            assert_eq!(saves.root, roms);
            assert_eq!(saves.upload_name(), "Golden Sun (USA).sav");
            assert_eq!(saves.slot, AUTOSAVE_SLOT);
            assert_eq!(saves.emulator, engine);
        }
    }

    /// An engine keeping saves in `<data>/cards/<region>/<entry>`, sharing
    /// `shared.mcd` between games.
    fn learned_engine(data: &Path) -> EngineManifest {
        EngineManifest::parse(
            &serde_json::json!({
                "id": "learner", "name": "Learner", "license": "MIT", "systems": ["psx"],
                "sources": [],
                "dataDir": {"linux": data, "macos": data, "windows": data},
                "saves": {
                    "layout": "learned",
                    "roots": ["{data_dir}/cards/*"],
                    "depth": 1,
                    "exclude": ["shared*"]
                }
            })
            .to_string(),
        )
        .unwrap()
    }

    #[test]
    fn a_session_teaches_which_entries_are_the_games() {
        let root = crate::test_root("saves-learned");
        let data = root.join("data");
        let m = learned_engine(&data);
        let saves = for_rom(
            &m,
            None,
            &installation("learner", &root),
            &root.join("g.iso"),
            false,
        )
        .unwrap();
        assert!(saves.is_learned());
        assert_eq!(saves.slot, "irori-learner");
        let write = |rel: &str, bytes: &[u8]| {
            let path = data.join("cards").join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        write("USA/OTHER-GAME/save.bin", b"other");
        write("USA/OURS-1/save.bin", b"old");
        write("USA/shared.mcd", b"shared");
        let before = saves.snapshot().unwrap();
        // Nothing learned yet: the game has no saves to send.
        assert_eq!(saves.read().unwrap(), None);

        std::thread::sleep(std::time::Duration::from_millis(20));
        write("USA/OURS-1/save.bin", b"newer");
        write("USA/OURS-2/save.bin", b"new");
        write("USA/shared.mcd", b"shared, changed");
        let learned = saves.learn(&before).unwrap();
        assert_eq!(learned, ["0/USA/OURS-1", "0/USA/OURS-2"]);

        let saves = saves.with_learned(learned);
        let local = saves.read().unwrap().unwrap();
        assert_eq!(local.file_name, "g.zip");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(local.bytes.clone())).unwrap();
        let names: Vec<String> = (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
            .collect();
        assert_eq!(names, ["0/USA/OURS-1/save.bin", "0/USA/OURS-2/save.bin"]);

        // Another computer, which never played the game, restores the
        // entries and learns them from the archive.
        let elsewhere = root.join("elsewhere");
        let fresh = for_rom(
            &learned_engine(&elsewhere),
            None,
            &installation("learner", &root),
            &root.join("g.iso"),
            false,
        )
        .unwrap();
        let restored = fresh.write(&local.bytes).unwrap();
        assert_eq!(restored, ["0/USA/OURS-1", "0/USA/OURS-2"]);
        assert_eq!(
            std::fs::read(elsewhere.join("cards/USA/OURS-1/save.bin")).unwrap(),
            b"newer"
        );
        assert!(!elsewhere.join("cards/USA/OTHER-GAME").exists());
    }

    #[test]
    fn a_learned_archive_writes_only_the_games_entries() {
        use std::io::Write as _;
        let root = crate::test_root("saves-learned-evil");
        let data = root.join("data");
        let saves = for_rom(
            &learned_engine(&data),
            None,
            &installation("learner", &root),
            &root.join("g.iso"),
            false,
        )
        .unwrap();
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        for name in [
            "0/USA/shared.mcd",
            "0/top.bin",
            "1/USA/X/y",
            "0/USA/OURS/save.bin",
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
        let restored = saves.write(&out.into_inner()).unwrap();
        assert_eq!(restored, ["0/USA/OURS"]);
        assert!(data.join("cards/USA/OURS/save.bin").is_file());
        assert!(!data.join("cards/USA/shared.mcd").exists());
        assert!(!data.join("cards/top.bin").exists());
    }

    #[test]
    fn ppsspp_learns_below_its_memory_stick_on_every_install() {
        let root = crate::test_root("saves-ppsspp");
        let m = crate::engine("ppsspp").unwrap();
        let rom = root.join("game.iso");
        let managed = for_rom(&m, None, &installation("ppsspp", &root), &rom, false).unwrap();
        assert!(managed.is_learned());
        if cfg!(windows) {
            assert_eq!(managed.root, root.join("memstick/PSP/SAVEDATA"));
        } else {
            assert!(
                managed.root.ends_with("ppsspp/PSP/SAVEDATA"),
                "{:?}",
                managed.root
            );
        }
        let flatpak = Installation {
            origin: crate::Origin::Flatpak,
            flatpak: Some("org.ppsspp.PPSSPP".into()),
            dir: None,
            ..installation("ppsspp", &root)
        };
        let sandboxed = for_rom(&m, None, &flatpak, &rom, false).unwrap();
        assert!(
            sandboxed
                .root
                .ends_with(".var/app/org.ppsspp.PPSSPP/config/ppsspp/PSP/SAVEDATA"),
            "{:?}",
            sandboxed.root
        );
    }

    /// Play one session of `engine` (`core` for RetroArch) on a portable
    /// install in a test folder: lay out `before`, record, write `during`,
    /// and return what was learned and the saves with it.
    fn session(
        engine: &str,
        core: Option<&str>,
        before: &[&str],
        during: &[&str],
    ) -> (Vec<String>, GameSaves) {
        let root = crate::test_root(&format!("saves-session-{engine}-{}", core.unwrap_or("")));
        // A `user` folder beside the program makes it the data folder.
        let data = root.join("user");
        std::fs::create_dir_all(&data).unwrap();
        let m = crate::engine(engine).unwrap();
        let saves = for_rom(
            &m,
            core,
            &installation(engine, &root),
            &root.join("g.iso"),
            false,
        )
        .unwrap();
        let place = if engine == "retroarch" {
            saves.root.clone()
        } else {
            data
        };
        let write = |rel: &&str| {
            let path = place.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("{}", path.display())).unwrap();
        };
        before.iter().for_each(write);
        let snapshot = saves.snapshot().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        during.iter().for_each(|rel| {
            let path = place.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "changed in the session").unwrap();
        });
        let learned = saves.learn(&snapshot).unwrap();
        let saves = saves.with_learned(learned.clone());
        (learned, saves)
    }

    /// The names in the zip `saves` would upload.
    fn uploaded(saves: &GameSaves) -> Vec<String> {
        let local = saves.read().unwrap().unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(local.bytes)).unwrap();
        (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
            .collect()
    }

    #[test]
    fn duckstation_learns_the_games_memory_card_not_the_shared_one() {
        let (learned, saves) = session(
            "duckstation",
            None,
            &[
                "memcards/shared_card_1.mcd",
                "memcards/Spyro the Dragon_1.mcd",
            ],
            &[
                "memcards/shared_card_1.mcd",
                "memcards/Crash Bandicoot_1.mcd",
            ],
        );
        assert_eq!(learned, ["0/Crash Bandicoot_1.mcd"]);
        assert_eq!(uploaded(&saves), ["0/Crash Bandicoot_1.mcd"]);
    }

    #[test]
    fn dolphin_learns_gamecube_and_wii_saves_in_their_own_roots() {
        let (learned, saves) = session(
            "dolphin",
            None,
            &[
                "GC/USA/Card A/MC_SYSTEM_AREA",
                "GC/USA/Card A/01-GMSE-MetroidPrime.gci",
                "Wii/title/00010000/524d4745/data/save.bin",
            ],
            &[
                "GC/USA/Card A/MC_SYSTEM_AREA",
                "GC/USA/Card A/01-GALE-SuperSmashBros.gci",
                "Wii/title/00010000/52534245/data/banner.bin",
                "Wii/title/00010000/52534245/data/save.bin",
            ],
        );
        assert_eq!(
            learned,
            ["0/USA/Card A/01-GALE-SuperSmashBros.gci", "1/52534245"]
        );
        assert_eq!(
            uploaded(&saves),
            [
                "0/USA/Card A/01-GALE-SuperSmashBros.gci",
                "1/52534245/data/banner.bin",
                "1/52534245/data/save.bin"
            ]
        );
    }

    #[test]
    fn azahar_learns_a_titles_save_data_without_its_installed_content() {
        let ids =
            "sdmc/Nintendo 3DS/00000000000000000000000000000000/00000000000000000000000000000000";
        let title = format!("{ids}/title/00040000/00055d00");
        let other = format!("{ids}/title/00040000/00030700/data/00000001/save");
        let save = format!("{title}/data/00000001/main");
        let update = format!("{title}/content/00000000.app");
        let (learned, saves) = session("azahar", None, &[&other], &[&save, &update]);
        let below = |path: &str| format!("0/{}", &path["sdmc/Nintendo 3DS/".len()..]);
        assert_eq!(learned, [below(&title)]);
        assert_eq!(uploaded(&saves), [below(&save)]);
    }

    #[test]
    fn the_ppsspp_core_learns_below_retroarchs_saves() {
        let (learned, saves) = session(
            "retroarch",
            Some("ppsspp"),
            &["ULUS10000OTHER/DATA.BIN"],
            &["UCUS98711DATA/DATA.BIN"],
        );
        assert!(
            saves.root.ends_with("saves/PPSSPP/PSP/SAVEDATA"),
            "{:?}",
            saves.root
        );
        assert_eq!(saves.slot, "irori-retroarch-ppsspp");
        assert_eq!(learned, ["0/UCUS98711DATA"]);
        // The other cores keep their battery files.
        let snes = retroarch_saves("snes9x", Path::new("/roms/Game.sfc"));
        assert!(!snes.is_learned());
    }

    #[test]
    fn eden_learns_a_titles_save_under_whichever_profile_wrote_it() {
        let user = "nand/user/save/0000000000000000/9A1B2C3D4E5F60718293A4B5C6D7E8F9";
        let (learned, _) = session(
            "eden",
            None,
            &[&format!("{user}/0100000000010000/save.dat")],
            &[
                &format!("{user}/01007EF00011E000/0/progress.bin"),
                "nand/system/save/8000000000000010/su/avators/profiles.dat",
                "keys/prod.keys",
            ],
        );
        assert_eq!(
            learned,
            ["0/0000000000000000/9A1B2C3D4E5F60718293A4B5C6D7E8F9/01007EF00011E000"]
        );
    }

    #[test]
    fn cemu_learns_a_titles_save_folder() {
        if cfg!(target_os = "macos") {
            return;
        }
        let (learned, _) = session(
            "cemu",
            None,
            &["mlc01/usr/save/00050000/10101c00/user/80000001/save.dat"],
            &[
                "mlc01/usr/save/00050000/101c9500/user/80000001/game.dat",
                "mlc01/usr/save/00050000/101c9500/meta/saveinfo.xml",
                "mlc01/usr/title/00050000/101c9500/content/app.rpx",
            ],
        );
        assert_eq!(learned, ["0/00050000/101c9500"]);
    }

    #[test]
    fn rpcs3_and_shadps4_learn_saves_of_any_profile_but_no_installed_content() {
        let (learned, _) = session(
            "rpcs3",
            None,
            &["dev_hdd0/home/00000001/savedata/BLUS30443-OTHER/SAVE.DAT"],
            &[
                "dev_hdd0/home/00000002/savedata/BCUS98174-AUTO/SAVE.DAT",
                "dev_hdd0/game/BCUS98174/USRDIR/patch.bin",
            ],
        );
        assert_eq!(learned, ["0/00000002/savedata/BCUS98174-AUTO"]);
        let (learned, _) = session(
            "shadps4",
            None,
            &[],
            &["home/1000/savedata/CUSA00207/SPRJ0005/sdmemory/memory.dat"],
        );
        assert_eq!(learned, ["0/1000/savedata/CUSA00207"]);
    }

    #[test]
    fn vita3k_learns_an_apps_savedata() {
        if cfg!(windows) {
            return;
        }
        let (learned, _) = session(
            "vita3k",
            None,
            &["ux0/user/00/savedata/PCSE00001/sce_sys/param.sfo"],
            &[
                "ux0/user/00/savedata/PCSB00245/SAVEDATA.BIN",
                "ux0/app/PCSB00245/eboot.bin",
            ],
        );
        assert_eq!(learned, ["0/00/savedata/PCSB00245"]);
    }

    #[test]
    fn a_launch_arg_layout_syncs_the_games_whole_folder() {
        let root = crate::test_root("saves-launch-arg");
        let m = crate::engine("scummvm").unwrap();
        let game = |key: Option<&str>| crate::GameFile {
            path: root.join("monkey"),
            system: "scummvm".into(),
            title: String::new(),
            content_dir: None,
            saves_key: key.map(str::to_string),
        };
        let inst = installation("scummvm", &root);
        assert!(matches!(
            for_game(&m, None, &inst, &game(None), false),
            Err(NotSynced::NoLayout { .. })
        ));
        let saves = for_game(&m, None, &inst, &game(Some("romm-16")), false).unwrap();
        assert_eq!(saves.root, game_dir("scummvm", "romm-16"));
        assert_eq!(saves.slot, "irori-scummvm");
        std::fs::create_dir_all(saves.root.join("sub")).unwrap();
        std::fs::write(saves.root.join("monkey.s01"), b"slot 1").unwrap();
        std::fs::write(saves.root.join("sub/extra"), b"x").unwrap();
        let local = saves.read().unwrap().unwrap();
        irori_core::fs_guard::remove_dir_all(&saves.root).unwrap();
        assert!(saves.write(&local.bytes).unwrap().is_empty());
        assert_eq!(
            std::fs::read(saves.root.join("monkey.s01")).unwrap(),
            b"slot 1"
        );
        assert_eq!(std::fs::read(saves.root.join("sub/extra")).unwrap(), b"x");
    }

    #[test]
    fn the_flycast_core_learns_the_games_own_memory_units() {
        let (learned, saves) = session(
            "retroarch",
            Some("flycast"),
            &["Soul Calibur (USA).A1.bin"],
            &["Crazy Taxi (USA).A1.bin", "Crazy Taxi (USA).srm"],
        );
        assert!(saves.root.ends_with("saves/Flycast"), "{:?}", saves.root);
        assert_eq!(learned, ["0/Crazy Taxi (USA).A1.bin"]);
    }

    #[test]
    fn pcsx2_syncs_only_after_the_user_agrees_to_a_card_of_its_own() {
        let root = crate::test_root("saves-pcsx2");
        let data = root.join("user");
        std::fs::create_dir_all(data.join("memcards")).unwrap();
        std::fs::create_dir_all(data.join("inis")).unwrap();
        std::fs::write(data.join("memcards/Mcd001.ps2"), b"shared card").unwrap();
        let ini = data.join("inis/PCSX2.ini");
        std::fs::write(
            &ini,
            "[UI]\nTheme = darkfusion\n\n[MemoryCards]\nSlot1_Enable = true\nSlot1_Filename = Mcd001.ps2\nSlot2_Enable = true\n",
        )
        .unwrap();
        let m = crate::engine("pcsx2").unwrap();
        let inst = installation("pcsx2", &root);
        let rom = root.join("game.iso");

        // Not asked yet, then declined: not synced, and nothing changes.
        assert!(matches!(
            for_rom(&m, None, &inst, &rom, false),
            Err(NotSynced::SetupNeeded {
                declined: false,
                ..
            })
        ));
        decide_setup(&m, Some(&inst), false).unwrap();
        assert!(matches!(
            for_rom(&m, None, &inst, &rom, false),
            Err(NotSynced::SetupNeeded { declined: true, .. })
        ));
        assert!(!data.join("memcards/Irori.ps2").exists());

        decide_setup(&m, Some(&inst), true).unwrap();
        assert!(data.join("memcards/Irori.ps2/_pcsx2_superblock").is_file());
        assert_eq!(
            std::fs::read_to_string(&ini).unwrap(),
            "[UI]\nTheme = darkfusion\n\n[MemoryCards]\nSlot1_Enable = true\nSlot1_Filename = Irori.ps2\nSlot2_Enable = true\n"
        );
        assert_eq!(
            std::fs::read(data.join("memcards/Mcd001.ps2")).unwrap(),
            b"shared card"
        );
        // The engine's own settings stay the user's.
        assert!(matches!(
            for_rom(&m, None, &inst, &rom, true),
            Err(NotSynced::OwnSettings { .. })
        ));

        let saves = for_rom(&m, None, &inst, &rom, false).unwrap();
        let before = saves.snapshot().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let card = data.join("memcards/Irori.ps2");
        std::fs::create_dir_all(card.join("BASLUS-20312GRAN")).unwrap();
        std::fs::write(card.join("BASLUS-20312GRAN/save.dat"), b"lap").unwrap();
        std::fs::write(card.join("_pcsx2_superblock"), b"formatted").unwrap();
        std::fs::write(card.join("_pcsx2_index"), b"index").unwrap();
        assert_eq!(saves.learn(&before).unwrap(), ["0/BASLUS-20312GRAN"]);
    }
}
