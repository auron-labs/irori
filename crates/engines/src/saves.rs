//! Where an engine keeps one game's saves, for save sync: the manifest's
//! `saves` block ([`SaveSpec`]) resolved for a game and an installation
//! ([`GameSaves`]), and reading and writing those saves as the bytes a sync
//! sends.
//!
//! The upload format is a property of the layout: a layout of one battery
//! file sends that file as it is, so other RomM clients can read it; every
//! other layout sends one zip whose entries are relative to its folder.
//! Zips are deterministic (sorted, fixed times, no permissions), and
//! unpacking writes only the files the layout names, inside its folder.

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
                Ok(())
            }
        }
    }

    /// The folder and file templates, for checks.
    fn templates(&self) -> Vec<&str> {
        match self {
            SaveSpec::Files { root, files, .. } => std::iter::once(root.as_str())
                .chain(files.iter().map(String::as_str))
                .collect(),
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
            SaveSpec::Files { .. } => Format::Zip,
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
    /// The folder the saves are in.
    pub root: PathBuf,
    /// The ROM's file name without its last extension.
    stem: String,
    /// The save files, by name in [`GameSaves::root`].
    files: Vec<String>,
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

/// The saves `manifest` keeps for the ROM at `rom`, played with `core` (a
/// RetroArch core) from `installation`.
pub fn for_game(
    manifest: &EngineManifest,
    core: Option<&str>,
    installation: &Installation,
    rom: &Path,
    own_settings: bool,
) -> Result<GameSaves, NotSynced> {
    let spec = spec_for(manifest, core).ok_or_else(|| NotSynced::NoLayout {
        engine: manifest.name.clone(),
    })?;
    let core = core.and_then(|c| manifest.core(c));
    if own_settings && manifest.kind == EngineKind::Retroarch {
        return Err(NotSynced::OwnSettings {
            engine: manifest.name.clone(),
        });
    }
    let folders = crate::folders::folders(manifest, installation);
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
    match spec {
        SaveSpec::Files {
            root,
            files,
            autosave,
        } => Ok(GameSaves {
            engine: manifest.id.clone(),
            emulator: romm_emulator(&emulator),
            slot: if *autosave && format == Format::Plain {
                AUTOSAVE_SLOT.to_string()
            } else {
                own_slot
            },
            format,
            root: PathBuf::from(expand(root)),
            files: files.iter().map(|f| expand(f)).collect(),
            stem,
        }),
    }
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
fn zip_time() -> zip::DateTime {
    zip::DateTime::from_date_and_time(2000, 1, 1, 0, 0, 0).expect("a valid date")
}

impl GameSaves {
    /// The name the save uploads under: the battery file's own, or
    /// `<stem>.zip`.
    pub fn upload_name(&self) -> String {
        match self.format {
            Format::Plain => self.files[0].clone(),
            Format::Zip => format!("{}.zip", self.stem),
        }
    }

    /// Whether a server save named `name` (its time tag stripped) is in this
    /// layout's format: a zip for zips, anything else for plain files.
    pub fn takes(&self, name: &str) -> bool {
        let zip = name.to_ascii_lowercase().ends_with(".zip");
        match self.format {
            Format::Zip => zip,
            Format::Plain => !zip || self.files[0].to_ascii_lowercase().ends_with(".zip"),
        }
    }

    /// The saves on disk, or `None` when the game has none. Blocking.
    pub fn read(&self) -> Result<Option<LocalSave>> {
        let mut found = Vec::new();
        for name in &self.files {
            let path = self.root.join(name);
            match std::fs::metadata(&path) {
                Ok(meta) if meta.is_file() => found.push((name, path, meta.modified()?)),
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
            }
        }
        let Some(modified) = found.iter().map(|(_, _, m)| *m).max() else {
            return Ok(None);
        };
        let bytes = match self.format {
            Format::Plain => std::fs::read(&found[0].1)
                .with_context(|| format!("reading {}", found[0].1.display()))?,
            Format::Zip => {
                found.sort_by(|a, b| a.0.cmp(b.0));
                let mut out = std::io::Cursor::new(Vec::new());
                let mut zip = zip::ZipWriter::new(&mut out);
                let options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .last_modified_time(zip_time())
                    .unix_permissions(0o644);
                for (name, path, _) in &found {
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

    /// Copy the saves on disk into `dest`, laid out as below
    /// [`GameSaves::root`]; whether there were any. Blocking.
    pub fn copy_to(&self, dest: &Path) -> Result<bool> {
        let mut copied = false;
        for name in &self.files {
            let from = self.root.join(name);
            if !from.is_file() {
                continue;
            }
            std::fs::create_dir_all(dest)
                .with_context(|| format!("creating {}", dest.display()))?;
            std::fs::copy(&from, dest.join(name))
                .with_context(|| format!("copying {}", from.display()))?;
            copied = true;
        }
        Ok(copied)
    }

    /// Write saves downloaded as `bytes` where the engine reads them.
    /// Blocking.
    pub fn write(&self, bytes: &[u8]) -> Result<()> {
        match self.format {
            Format::Plain => {
                let path = self.root.join(&self.files[0]);
                irori_core::json_store::write_bytes(&path, bytes)
                    .with_context(|| format!("writing {}", path.display()))
            }
            Format::Zip => self.unpack(bytes),
        }
    }

    /// Unpack a zip of this layout's files. Entries the layout doesn't name,
    /// folders and links are left out, so a bad archive can't write
    /// anywhere else.
    fn unpack(&self, bytes: &[u8]) -> Result<()> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .context("the downloaded save is not a zip")?;
        let mut files = Vec::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let name = entry.name()?.to_string();
            let Some(rel) = irori_core::archive_guard::relative_entry_path(Path::new(&name)) else {
                bail!("the downloaded save holds {name:?}, which leaves its folder");
            };
            if entry.is_symlink() {
                bail!("the downloaded save holds a link, {name:?}");
            }
            if entry.is_dir() || !self.files.iter().any(|f| Path::new(f) == rel) {
                continue;
            }
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            files.push((rel, data));
        }
        for (rel, data) in files {
            irori_core::archive_guard::ensure_no_symlinks(&self.root, &rel)?;
            let path = self.root.join(&rel);
            irori_core::json_store::write_bytes(&path, &data)
                .with_context(|| format!("writing {}", path.display()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::Origin;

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
        for_game(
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
            for_game(&xemu, None, &installation("xemu", &root), &rom, false),
            Err(NotSynced::NoLayout { .. })
        ));
        let retroarch = crate::engine("retroarch").unwrap();
        let unnamed = for_game(
            &retroarch,
            Some("swanstation"),
            &installation("retroarch", &root),
            &rom,
            false,
        );
        assert!(matches!(unnamed, Err(NotSynced::NoLayout { .. })));
        assert!(matches!(
            for_game(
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
            let saves = for_game(&m, None, &installation(engine, &roms), &rom, false).unwrap();
            assert_eq!(saves.root, roms);
            assert_eq!(saves.upload_name(), "Golden Sun (USA).sav");
            assert_eq!(saves.slot, AUTOSAVE_SLOT);
            assert_eq!(saves.emulator, engine);
        }
    }
}
