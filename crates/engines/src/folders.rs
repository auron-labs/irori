//! Where an installation of an engine keeps its own files: the data and
//! config folders its manifest names, as the launch command and save sync
//! both need to find them.

use std::path::{Path, PathBuf};

use crate::discovery::{Installation, Origin};
use crate::host::Os;
use crate::launch::Vars;
use crate::manifest::EngineManifest;

/// An installation's own folders on this computer. `None` where the manifest
/// names none for this OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// Settings, saves and firmware (`{data_dir}` in templates).
    pub data: Option<PathBuf>,
    /// Configuration files.
    pub config: Option<PathBuf>,
}

/// The folder an installation runs from: the managed install folder, else the
/// program's own.
pub(crate) fn engine_dir(installation: &Installation) -> PathBuf {
    installation
        .dir
        .clone()
        .or_else(|| installation.program.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

/// The data and config folders of `installation`: the manifest's templates,
/// but inside the sandbox for a Flatpak and below a `user` folder beside the
/// program for a portable install.
pub fn folders(manifest: &EngineManifest, installation: &Installation) -> Folders {
    let os = Os::current();
    let vars = Vars::new(manifest, installation, None);
    let engine_dir = engine_dir(installation);
    let own_folder = |template: &Option<String>, sandbox: &str, portable: &str| {
        template.as_deref().map(|template| {
            let own = PathBuf::from(vars.expand(template));
            let portable = engine_dir.join("user").join(portable);
            match (&installation.flatpak, installation.origin) {
                (Some(id), Origin::Flatpak) => dirs::home_dir()
                    .unwrap_or_default()
                    .join(".var/app")
                    .join(id)
                    .join(sandbox)
                    .join(own.file_name().unwrap_or_default()),
                _ if engine_dir.join("user").is_dir() => portable,
                _ => own,
            }
        })
    };
    Folders {
        data: own_folder(
            manifest.data_dir.get(os),
            manifest.flatpak_data_in.name(),
            "",
        ),
        config: own_folder(manifest.config_dir.get(os), "config", "config"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::PerOs;

    fn manifest() -> EngineManifest {
        let mut m = crate::engine("duckstation").expect("duckstation ships with Irori");
        let m = std::sync::Arc::make_mut(&mut m);
        let per_os = |template: &str| PerOs {
            linux: Some(template.into()),
            macos: Some(template.into()),
            windows: Some(template.into()),
        };
        m.data_dir = per_os("{engine_home}/data");
        m.config_dir = per_os("{engine_home}/settings");
        m.flatpak_data_in = crate::manifest::FlatpakFolder::Data;
        m.clone()
    }

    fn installation(origin: Origin, dir: Option<PathBuf>, flatpak: Option<&str>) -> Installation {
        Installation {
            engine: "duckstation".into(),
            origin,
            version: Some("1".into()),
            program: dir.clone().unwrap_or_default().join("duckstation"),
            flatpak: flatpak.map(str::to_string),
            dir,
            size: 0,
        }
    }

    #[test]
    fn an_install_without_a_user_folder_uses_the_manifests_folders() {
        let root = crate::test_root("folders-managed");
        let m = manifest();
        let home = crate::dirs::home(&m.id);

        let found = folders(&m, &installation(Origin::Managed, Some(root), None));

        assert_eq!(found.data, Some(home.join("data")));
        assert_eq!(found.config, Some(home.join("settings")));
    }

    #[test]
    fn a_flatpak_keeps_its_folders_in_its_sandbox() {
        let root = crate::test_root("folders-flatpak");
        let m = manifest();
        let sandbox = dirs::home_dir()
            .unwrap_or_default()
            .join(".var/app/org.example.Duck");

        let found = folders(
            &m,
            &installation(Origin::Flatpak, Some(root), Some("org.example.Duck")),
        );

        assert_eq!(found.data, Some(sandbox.join("data/data")));
        assert_eq!(found.config, Some(sandbox.join("config/settings")));

        let mut in_config = m.clone();
        in_config.flatpak_data_in = crate::manifest::FlatpakFolder::Config;
        let found = folders(
            &in_config,
            &installation(Origin::Flatpak, None, Some("org.example.Duck")),
        );
        assert_eq!(found.data, Some(sandbox.join("config/data")));
    }

    #[test]
    fn a_portable_install_keeps_its_folders_below_its_user_folder() {
        let root = crate::test_root("folders-portable");
        std::fs::create_dir_all(root.join("user")).unwrap();
        let m = manifest();

        let found = folders(&m, &installation(Origin::Managed, Some(root.clone()), None));

        assert_eq!(found.data, Some(root.join("user")));
        assert_eq!(found.config, Some(root.join("user/config")));
    }
}
