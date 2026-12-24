//! Where the standalone emulators keep their settings files, as each one
//! looks for them. RetroAchievements sign-in ([`crate::cheevos`]) and a
//! system's Look ([`crate::manifest::LookSpec`]) write there.

use std::path::{Path, PathBuf};

use crate::discovery::{Installation, Origin};
use crate::host::Os;

/// Engines [`settings_dir`] knows.
pub const ENGINES: [&str; 4] = ["pcsx2", "ppsspp", "dolphin", "duckstation"];

/// Folders the emulators keep their settings under, resolved once so
/// tests can point them at a temporary folder.
#[derive(Debug, Clone)]
pub struct Roots {
    pub os: Os,
    pub home: PathBuf,
    /// `$XDG_CONFIG_HOME`, else `~/.config`.
    pub xdg_config: PathBuf,
    /// Whether `$XDG_CONFIG_HOME` names an absolute folder.
    pub xdg_config_set: bool,
    /// The user's Documents folder.
    pub documents: PathBuf,
    /// Windows' `%APPDATA%`.
    pub roaming_app_data: PathBuf,
    /// Windows' `%LOCALAPPDATA%`.
    pub local_app_data: PathBuf,
    /// Irori's folder for RetroArch's settings.
    pub retroarch_home: PathBuf,
    /// Base directory for isolated portable engine homes (`<data>/engines/home`).
    pub engine_homes: PathBuf,
}

impl Roots {
    pub fn current() -> Self {
        let home = dirs::home_dir().unwrap_or_default();
        let xdg_config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        Self {
            os: Os::current(),
            documents: dirs::document_dir().unwrap_or_else(|| home.join("Documents")),
            roaming_app_data: dirs::data_dir().unwrap_or_else(|| home.join("AppData/Roaming")),
            local_app_data: dirs::data_local_dir().unwrap_or_else(|| home.join("AppData/Local")),
            xdg_config_set: xdg_config.is_some(),
            xdg_config: xdg_config.unwrap_or_else(|| home.join(".config")),
            retroarch_home: crate::retroarch::home(),
            engine_homes: irori_core::Paths::get().data.join("engines").join("home"),
            home,
        }
    }

    /// Persistent isolated home folder for `engine` (`<data>/engines/home/<id>`).
    pub(crate) fn engine_home(&self, engine: &str) -> PathBuf {
        self.engine_homes.join(engine)
    }

    /// A Flatpak's `~/.config`.
    fn flatpak_config(&self, app: &str) -> PathBuf {
        self.home.join(".var/app").join(app).join("config")
    }

    /// A Windows folder named `name`: the one in Documents when it exists,
    /// else the one in `fallback`.
    fn documents_or(&self, name: &str, fallback: &Path) -> PathBuf {
        let documents = self.documents.join(name);
        if documents.is_dir() {
            documents
        } else {
            fallback.join(name)
        }
    }

    /// Roots below `tmp` on `os`, for tests.
    #[cfg(test)]
    pub(crate) fn under(tmp: &Path, os: Os) -> Self {
        Self {
            os,
            home: tmp.join("home"),
            xdg_config: tmp.join("home/.config"),
            xdg_config_set: false,
            documents: tmp.join("home/Documents"),
            roaming_app_data: tmp.join("home/AppData/Roaming"),
            local_app_data: tmp.join("home/AppData/Local"),
            retroarch_home: tmp.join("irori/retroarch"),
            engine_homes: tmp.join("irori/engines/home"),
        }
    }
}

/// The folder the standalone emulator `engine` keeps the settings files
/// Irori writes in, `None` for an engine not in [`ENGINES`].
pub fn settings_dir(engine: &str, install: &Installation, roots: &Roots) -> Option<PathBuf> {
    Some(match engine {
        "pcsx2" => pcsx2_root(install, roots),
        "ppsspp" => ppsspp_system(install, roots),
        "dolphin" => dolphin_config(install, roots),
        "duckstation" => duckstation_root(install, roots),
        _ => return None,
    })
}

/// If `install` is a managed installation whose manifest declares an active
/// [`crate::portable::PortableLayout`] on `roots.os`, its isolated
/// `<data>/engines/home/<id>` folder together with the layout.
fn isolated_home(
    engine: &str,
    install: &Installation,
    roots: &Roots,
) -> Option<(PathBuf, crate::portable::PortableLayout)> {
    if install.origin != Origin::Managed {
        return None;
    }
    let manifest = crate::engine(engine)?;
    let layout = crate::portable::active_layout(&manifest, roots.os)?.clone();
    Some((roots.engine_home(engine), layout))
}

/// Whether a managed Windows install runs in portable mode (its settings
/// beside the program), as Irori sets them up.
fn portable_dir(install: &Installation, roots: &Roots) -> Option<PathBuf> {
    if install.origin == Origin::ExternalPortable {
        return install.dir.clone();
    }
    (roots.os == Os::Windows && install.origin == Origin::Managed)
        .then(|| install.dir.clone())
        .flatten()
}

/// Settings folder of PCSX2 (holding `inis/`).
pub(crate) fn pcsx2_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("pcsx2", install, roots) {
        return dir;
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir;
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots.flatpak_config("net.pcsx2.PCSX2").join("PCSX2"),
        (Os::Linux, _) => roots.xdg_config.join("PCSX2"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/PCSX2"),
        (Os::Windows, _) => roots.documents.join("PCSX2"),
    }
}

/// PPSSPP's `memstick` root (holding `PSP/SYSTEM`, `PSP/Cheats`, `PSP/TEXTURES`).
pub(crate) fn ppsspp_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("ppsspp", install, roots) {
        dir.join("memstick")
    } else if let Some(dir) = portable_dir(install, roots) {
        dir.join("memstick")
    } else {
        match (roots.os, install.origin) {
            (Os::Linux, Origin::Flatpak) => {
                roots.flatpak_config("org.ppsspp.PPSSPP").join("ppsspp")
            }
            (Os::Windows, _) => roots.documents.join("PPSSPP"),
            _ => roots.xdg_config.join("ppsspp"),
        }
    }
}

/// PPSSPP's `PSP/SYSTEM` folder.
pub(crate) fn ppsspp_system(install: &Installation, roots: &Roots) -> PathBuf {
    ppsspp_root(install, roots).join("PSP").join("SYSTEM")
}

/// Dolphin's user data folder (holding `Config/`, `GameSettings/`, `Load/Textures/`).
pub(crate) fn dolphin_user_root(install: &Installation, roots: &Roots) -> PathBuf {
    if roots.os == Os::Linux
        && !matches!(install.origin, Origin::Flatpak)
        && isolated_home("dolphin", install, roots).is_none()
        && portable_dir(install, roots).is_none()
        && beside_program(install, &["portable.txt"]).is_none()
    {
        let legacy = roots.home.join(".dolphin-emu");
        return if legacy.exists() {
            legacy
        } else {
            roots.home.join(".local/share/dolphin-emu")
        };
    }
    if roots.os == Os::Linux && install.origin == Origin::Flatpak {
        return roots
            .home
            .join(".var/app/org.DolphinEmu.dolphin-emu/data/dolphin-emu");
    }
    let config = dolphin_config(install, roots);
    config.parent().map(Path::to_path_buf).unwrap_or(config)
}

/// Dolphin's folder of `.ini` files.
pub(crate) fn dolphin_config(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("dolphin", install, roots) {
        return dir.join("Config");
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir.join("User").join("Config");
    }
    // `portable.txt` beside the program: its user folder is beside it too.
    if let Some(dir) = beside_program(install, &["portable.txt"]) {
        let user = if roots.os == Os::Linux {
            "user"
        } else {
            "User"
        };
        return dir.join(user).join("Config");
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots
            .flatpak_config("org.DolphinEmu.dolphin-emu")
            .join("dolphin-emu"),
        (Os::Linux, _) => {
            // An existing `~/.dolphin-emu` is kept in use over the XDG folders.
            let legacy = roots.home.join(".dolphin-emu");
            if legacy.exists() {
                legacy.join("Config")
            } else {
                roots.xdg_config.join("dolphin-emu")
            }
        }
        (Os::Macos, _) => roots
            .home
            .join("Library/Application Support/Dolphin/Config"),
        (Os::Windows, _) => roots
            .documents_or("Dolphin Emulator", &roots.roaming_app_data)
            .join("Config"),
    }
}

/// DuckStation's folder holding `settings.ini`.
pub(crate) fn duckstation_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, layout)) = isolated_home("duckstation", install, roots)
        && layout.preserves_file("settings.ini")
    {
        return dir;
    }
    let beside = || beside_program(install, &["portable.txt", "settings.ini"]);
    if let Some(dir) =
        portable_dir(install, roots).or_else(|| beside().filter(|_| roots.os != Os::Macos))
    {
        return dir;
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots
            .flatpak_config("org.duckstation.DuckStation")
            .join("duckstation"),
        // DuckStation ignores XDG_DATA_HOME, and XDG_CONFIG_HOME unless set.
        (Os::Linux, _) if roots.xdg_config_set => roots.xdg_config.join("duckstation"),
        (Os::Linux, _) => roots.home.join(".local/share/duckstation"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/DuckStation"),
        (Os::Windows, _) => roots.documents_or("DuckStation", &roots.local_app_data),
    }
}

/// Flycast's `emu.cfg`.
pub(crate) fn flycast_config(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("flycast", install, roots) {
        return dir.join("emu.cfg");
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir.join("emu.cfg");
    }
    let root = match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots.flatpak_config("org.flycast.Flycast").join("flycast"),
        (Os::Linux, _) => roots.xdg_config.join("flycast"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/Flycast"),
        (Os::Windows, _) => roots.home.join("AppData/Roaming/Flycast"),
    };
    root.join("emu.cfg")
}

/// RPCS3's config/user folder (holding `patches/patch.yml` and `config/patch_config.yml`).
pub(crate) fn rpcs3_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("rpcs3", install, roots) {
        return dir;
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir;
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots.flatpak_config("net.rpcs3.RPCS3").join("rpcs3"),
        (Os::Linux, _) => roots.xdg_config.join("rpcs3"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/rpcs3"),
        (Os::Windows, _) => roots.home.join("AppData/Roaming/rpcs3"),
    }
}

/// Azahar's user data folder (holding `load/textures/` and `config/qt-config.ini`).
pub fn azahar_root(install: &Installation, roots: &Roots) -> PathBuf {
    if let Some((dir, _)) = isolated_home("azahar", install, roots) {
        return dir;
    }
    if let Some(dir) = portable_dir(install, roots) {
        return dir;
    }
    match (roots.os, install.origin) {
        (Os::Linux, Origin::Flatpak) => roots
            .home
            .join(".var/app/org.azahar_emu.Azahar/data/azahar-emu"),
        (Os::Linux, _) => roots.home.join(".local/share/azahar-emu"),
        (Os::Macos, _) => roots.home.join("Library/Application Support/Azahar"),
        (Os::Windows, _) => roots.home.join("AppData/Roaming/Azahar"),
    }
}

/// The folder of a program (an AppImage included) with one of `markers`
/// beside it, which makes the emulator keep its settings there.
fn beside_program(install: &Installation, markers: &[&str]) -> Option<PathBuf> {
    if install.origin == Origin::Flatpak {
        return None;
    }
    let dir = install.program.parent()?;
    markers
        .iter()
        .any(|file| dir.join(file).exists())
        .then(|| dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(tmp: &Path, origin: Origin, dir: Option<PathBuf>) -> Installation {
        Installation {
            engine: "x".into(),
            origin,
            version: None,
            program: tmp.join("bin/x"),
            flatpak: None,
            dir,
            size: 0,
        }
    }

    #[test]
    fn every_listed_engine_has_a_settings_folder_and_others_none() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = Roots::under(tmp.path(), Os::Linux);
        let system = install(tmp.path(), Origin::System, None);
        for engine in ENGINES {
            assert!(settings_dir(engine, &system, &roots).is_some(), "{engine}");
        }
        assert_eq!(settings_dir("mgba", &system, &roots), None);
    }

    #[test]
    fn duckstation_on_linux_reads_xdg_config_only_when_it_is_set() {
        let tmp = tempfile::tempdir().unwrap();
        let mut roots = Roots::under(tmp.path(), Os::Linux);
        let system = install(tmp.path(), Origin::System, None);
        assert_eq!(
            duckstation_root(&system, &roots),
            tmp.path().join("home/.local/share/duckstation")
        );
        roots.xdg_config = tmp.path().join("cfg");
        roots.xdg_config_set = true;
        assert_eq!(
            duckstation_root(&system, &roots),
            tmp.path().join("cfg/duckstation")
        );
    }

    #[test]
    fn a_duckstation_with_portable_files_beside_it_keeps_its_settings_there() {
        let tmp = tempfile::tempdir().unwrap();
        let program_dir = tmp.path().join("apps");
        std::fs::create_dir_all(&program_dir).unwrap();
        let mut system = install(tmp.path(), Origin::System, None);
        system.program = program_dir.join("DuckStation.AppImage");
        for os in [Os::Linux, Os::Windows] {
            let roots = Roots::under(tmp.path(), os);
            assert_ne!(duckstation_root(&system, &roots), program_dir, "{os:?}");
        }
        std::fs::write(program_dir.join("portable.txt"), "").unwrap();
        for os in [Os::Linux, Os::Windows] {
            let roots = Roots::under(tmp.path(), os);
            assert_eq!(duckstation_root(&system, &roots), program_dir, "{os:?}");
        }
    }

    #[test]
    fn windows_installs_irori_does_not_manage_use_the_folders_the_emulators_pick() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let roots = Roots::under(tmp.path(), Os::Windows);
        let other = install(tmp.path(), Origin::Windows, None);

        // Without a folder in Documents.
        assert_eq!(
            duckstation_root(&other, &roots),
            home.join("AppData/Local/DuckStation")
        );
        assert_eq!(
            dolphin_config(&other, &roots),
            home.join("AppData/Roaming/Dolphin Emulator/Config")
        );
        assert_eq!(pcsx2_root(&other, &roots), home.join("Documents/PCSX2"));
        assert_eq!(
            ppsspp_system(&other, &roots),
            home.join("Documents/PPSSPP/PSP/SYSTEM")
        );

        // With one, which wins.
        for folder in ["DuckStation", "Dolphin Emulator"] {
            std::fs::create_dir_all(home.join("Documents").join(folder)).unwrap();
        }
        assert_eq!(
            duckstation_root(&other, &roots),
            home.join("Documents/DuckStation")
        );
        assert_eq!(
            dolphin_config(&other, &roots),
            home.join("Documents/Dolphin Emulator/Config")
        );
    }

    #[test]
    fn managed_windows_installs_keep_their_settings_where_their_manifest_isolates_them() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = Roots::under(tmp.path(), Os::Windows);
        let dir = tmp.path().join("engines/emu/1");
        let managed = install(tmp.path(), Origin::Managed, Some(dir.clone()));
        // Documents folders don't matter to a portable install.
        for folder in ["DuckStation", "Dolphin Emulator", "PCSX2"] {
            std::fs::create_dir_all(roots.documents.join(folder)).unwrap();
        }
        // The manifests keep these settings in the engine's home, so upgrades
        // keep them.
        assert_eq!(
            duckstation_root(&managed, &roots),
            roots.engine_home("duckstation")
        );
        assert_eq!(pcsx2_root(&managed, &roots), roots.engine_home("pcsx2"));
        assert_eq!(
            dolphin_config(&managed, &roots),
            roots.engine_home("dolphin").join("Config")
        );
        assert_eq!(
            ppsspp_system(&managed, &roots),
            roots.engine_home("ppsspp").join("memstick/PSP/SYSTEM")
        );
    }

    #[test]
    fn dolphin_keeps_its_user_folder_beside_a_program_with_portable_txt() {
        let tmp = tempfile::tempdir().unwrap();
        let program_dir = tmp.path().join("apps/dolphin");
        std::fs::create_dir_all(&program_dir).unwrap();
        let mut system = install(tmp.path(), Origin::System, None);
        system.program = program_dir.join("dolphin-emu");
        // The user folder is lower-case on Linux only.
        let beside = [
            (Os::Linux, "user"),
            (Os::Macos, "User"),
            (Os::Windows, "User"),
        ];
        for (os, _) in beside {
            let roots = Roots::under(tmp.path(), os);
            assert!(
                !dolphin_config(&system, &roots).starts_with(&program_dir),
                "{os:?}"
            );
        }
        std::fs::write(program_dir.join("portable.txt"), "").unwrap();
        for (os, user) in beside {
            let roots = Roots::under(tmp.path(), os);
            assert_eq!(
                dolphin_config(&system, &roots),
                program_dir.join(user).join("Config"),
                "{os:?}"
            );
        }
        // A Flatpak's program isn't beside anything of its own.
        let mut flatpak = install(tmp.path(), Origin::Flatpak, None);
        flatpak.program = program_dir.join("dolphin-emu");
        let roots = Roots::under(tmp.path(), Os::Linux);
        assert_eq!(
            dolphin_config(&flatpak, &roots),
            tmp.path()
                .join("home/.var/app/org.DolphinEmu.dolphin-emu/config/dolphin-emu")
        );
    }

    #[test]
    fn dolphin_on_linux_keeps_using_an_existing_dot_dolphin_emu() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = Roots::under(tmp.path(), Os::Linux);
        let system = install(tmp.path(), Origin::System, None);
        assert_eq!(
            dolphin_config(&system, &roots),
            tmp.path().join("home/.config/dolphin-emu")
        );
        std::fs::create_dir_all(tmp.path().join("home/.dolphin-emu")).unwrap();
        assert_eq!(
            dolphin_config(&system, &roots),
            tmp.path().join("home/.dolphin-emu/Config")
        );
        // Not the sandbox of a Flatpak, nor other systems.
        let flatpak = install(tmp.path(), Origin::Flatpak, None);
        assert!(dolphin_config(&flatpak, &roots).starts_with(tmp.path().join("home/.var")));
        let mac = Roots::under(tmp.path(), Os::Macos);
        assert!(dolphin_config(&system, &mac).ends_with("Dolphin/Config"));
    }
}
