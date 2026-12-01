//! Save states of standalone emulators (DuckStation, PCSX2), found by the
//! game's disc serial and the engine's [`StatesSpec`].

use std::path::Path;

use irori_core::SaveState;

use crate::iso9660;
use crate::manifest::StatesSpec;

/// A boot file is a few lines.
const SYSTEM_CNF_MAX: u64 = 4096;

/// The serial of the PlayStation disc image at `path`, in the form both
/// emulators name their files by (`SLUS-00694`): the `BOOT` (PlayStation) or
/// `BOOT2` (PlayStation 2) entry of `SYSTEM.CNF` (`cdrom:\SLUS_006.94;1`).
/// Only plain ISO images are read. Blocking.
pub fn disc_serial(path: &Path) -> Option<String> {
    let serial = read_disc_serial(path);
    if serial.is_none() {
        tracing::debug!("no PlayStation disc serial in {}", path.display());
    }
    serial
}

fn read_disc_serial(path: &Path) -> Option<String> {
    let mut image = iso9660::Image::open(path)?;
    let entry = image.find("SYSTEM.CNF")?;
    let text = String::from_utf8_lossy(&image.read(&entry, SYSTEM_CNF_MAX)?).into_owned();
    let boot = text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        matches!(key.trim().to_ascii_uppercase().as_str(), "BOOT" | "BOOT2").then_some(value)
    })?;
    let file = boot.trim().rsplit(['\\', '/', ':']).next()?;
    let file = file.split(';').next()?.to_ascii_uppercase();
    let (prefix, digits) = file.split_once('_')?;
    let digits: String = digits.chars().filter(char::is_ascii_digit).collect();
    (!prefix.is_empty() && !digits.is_empty()).then(|| format!("{prefix}-{digits}"))
}

/// The entries of a states folder. A folder that doesn't exist yet is
/// normal (nothing was saved), anything else is logged.
pub(crate) fn read_states_dir(dir: &Path) -> Option<std::fs::ReadDir> {
    match std::fs::read_dir(dir) {
        Ok(entries) => Some(entries),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            tracing::warn!("reading save states in {}: {e}", dir.display());
            None
        }
    }
}

/// When the state file `entry` was written, in Unix seconds.
pub(crate) fn modified_secs(entry: &std::fs::DirEntry) -> Option<u64> {
    let modified = match entry.metadata().and_then(|m| m.modified()) {
        Ok(modified) => modified,
        Err(e) => {
            tracing::warn!("reading the age of {}: {e}", entry.path().display());
            return None;
        }
    };
    Some(
        modified
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    )
}

/// Newest first, then by slot.
pub(crate) fn sort_newest_first(states: &mut [SaveState]) {
    states.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.slot.cmp(&b.slot)));
}

/// The states in `dir` that `spec` names for the game with `serial`, newest
/// first. Neither emulator saves a picture file beside its states.
pub fn list(spec: &StatesSpec, dir: &Path, serial: &str) -> Vec<SaveState> {
    let pattern = spec.file.replace("{serial}", &regex::escape(serial));
    let Ok(pattern) = regex::Regex::new(&pattern) else {
        tracing::warn!("save state pattern {pattern:?} is not a regex");
        return Vec::new();
    };
    let Some(entries) = read_states_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<SaveState> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let slot = pattern
                .captures(name.to_str()?)?
                .name("slot")?
                .as_str()
                .parse()
                .ok()?;
            Some(SaveState {
                path: entry.path(),
                modified: modified_secs(&entry)?,
                slot,
                thumbnail: None,
                core: None,
            })
        })
        .collect();
    sort_newest_first(&mut found);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iso(root: &Path, name: &str, boot: &str) -> std::path::PathBuf {
        let path = root.join(name);
        std::fs::write(&path, iso9660::build(&[("SYSTEM.CNF", boot.as_bytes())])).unwrap();
        path
    }

    #[test]
    fn serials_come_from_the_boot_entry() {
        let root = crate::test_root("states-serial");
        let ps1 = iso(
            &root,
            "a.iso",
            "BOOT = cdrom:\\SLUS_006.94;1\r\nTCB = 4\r\n",
        );
        let ps2 = iso(
            &root,
            "b.iso",
            "BOOT2 = cdrom0:\\SLUS_200.62;1\nVER = 1.00\n",
        );
        assert_eq!(disc_serial(&ps1).as_deref(), Some("SLUS-00694"));
        assert_eq!(disc_serial(&ps2).as_deref(), Some("SLUS-20062"));
        let none = iso(&root, "c.iso", "VER = 1\n");
        assert_eq!(disc_serial(&none), None);
    }

    #[test]
    fn lists_only_this_games_states_newest_first() {
        let root = crate::test_root("states-list");
        let cases: [(&str, &str, [&str; 4]); 2] = [
            (
                "duckstation",
                "SLUS-00694",
                [
                    "SLUS-00694_1.sav",
                    "SLUS-00694_3.sav",
                    "SLUS-00694_resume.sav",
                    "SLUS-00001_1.sav",
                ],
            ),
            (
                "pcsx2",
                "SLUS-20062",
                [
                    "SLUS-20062 (A1B2C3D4).01.p2s",
                    "SLUS-20062 (A1B2C3D4).03.p2s",
                    "SLUS-20062 (A1B2C3D4).resume.p2s",
                    "SLUS-20001 (A1B2C3D4).01.p2s",
                ],
            ),
        ];
        for (engine, serial, names) in cases {
            let manifest = crate::engine(engine).unwrap();
            let spec = manifest.states.as_ref().unwrap();
            let dir = root.join(format!("{engine}-states"));
            std::fs::create_dir_all(&dir).unwrap();
            for name in names {
                std::fs::write(dir.join(name), b"s").unwrap();
            }
            let older = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
            std::fs::File::open(dir.join(names[0]))
                .unwrap()
                .set_modified(older)
                .unwrap();

            let slots: Vec<u32> = list(spec, &dir, serial).iter().map(|s| s.slot).collect();
            assert_eq!(slots, [3, 1], "{engine}");
        }
    }
}
