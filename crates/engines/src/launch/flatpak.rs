//! What a Flatpak launch sees: the sandbox's folders, where its BIOS files
//! go and which host folders it is granted.

use std::path::{Path, PathBuf};

use irori_core::process::CommandSpec;

use super::Vars;
use crate::discovery::{Installation, Origin};
use crate::host::Os;
use crate::manifest::EngineManifest;

/// Sandbox data and config folders (`~/.var/app/<app_id>/{data,config}`) for
/// a Flatpak installation, plus the app root directory.
pub(super) fn flatpak_sandbox_dirs(
    installation: &Installation,
    home: &Path,
) -> (Option<PathBuf>, String, String) {
    if installation.origin != Origin::Flatpak {
        return (None, String::new(), String::new());
    }
    let Some(id) = installation
        .flatpak
        .as_deref()
        .filter(|id| crate::flatpak::is_valid_app_id(id))
    else {
        return (None, String::new(), String::new());
    };
    if home.as_os_str().is_empty() {
        return (None, String::new(), String::new());
    }
    let app_root = home.join(".var/app").join(id);
    let data = app_root.join("data").display().to_string();
    let config = app_root.join("config").display().to_string();
    (Some(app_root), data, config)
}

/// Resolve the BIOS directory to link into for `manifest` and `installation`.
///
/// For Flatpak installs, uses [`EngineManifest::flatpak_bios_dir`] when set,
/// otherwise remaps Linux XDG host paths (`{xdg_data}`, `{xdg_config}`,
/// `{home}/.local/share`, `{home}/.config`) into `~/.var/app/<app_id>/...`.
pub(super) fn resolve_bios_dir(
    manifest: &EngineManifest,
    installation: &Installation,
    os: Os,
    vars: &Vars,
) -> Option<PathBuf> {
    let expanded = if installation.origin == Origin::Flatpak {
        if vars.flatpak_data.is_empty() {
            return None;
        }
        if let Some(template) = manifest.flatpak_bios_dir.as_deref() {
            vars.expand(template)
        } else {
            let template = manifest.bios_dir.get(os).as_deref()?;
            if template.contains("{engine_dir}") {
                return None;
            }
            vars.expand(&remap_flatpak_bios_template(template))
        }
    } else {
        let template = manifest.bios_dir.get(os).as_deref()?;
        if !matches!(
            installation.origin,
            Origin::Managed | Origin::ExternalPortable
        ) && template.contains("{engine_dir}")
        {
            return None;
        }
        vars.expand(template)
    };
    let dir = PathBuf::from(expanded);
    (!dir.as_os_str().is_empty()).then_some(dir)
}

fn remap_flatpak_bios_template(template: &str) -> String {
    let remapped = if let Some(rest) = template.strip_prefix("{home}/.local/share")
        && (rest.is_empty() || rest.starts_with('/'))
    {
        format!("{{flatpak_data}}{rest}")
    } else if let Some(rest) = template.strip_prefix("{home}/.config")
        && (rest.is_empty() || rest.starts_with('/'))
    {
        format!("{{flatpak_config}}{rest}")
    } else {
        template.to_string()
    };
    remapped
        .replace("{xdg_data}", "{flatpak_data}")
        .replace("{xdg_config}", "{flatpak_config}")
}

/// Attach minimal, non-overlapping `--filesystem` flags for a Flatpak launch:
/// skips empty paths and paths already inside `~/.var/app/<app_id>`, emits RW
/// grants first, and drops RO grants already covered by an RW grant.
pub(super) fn append_flatpak_filesystems(
    mut spec: CommandSpec,
    app_root: Option<&Path>,
    shared_rw: &mut Vec<PathBuf>,
    shared_ro: &mut Vec<PathBuf>,
) -> CommandSpec {
    let in_sandbox = |d: &Path| app_root.is_some_and(|root| d.starts_with(root));
    shared_rw.retain(|d| !d.as_os_str().is_empty() && !in_sandbox(d));
    shared_rw.sort();
    shared_rw.dedup();

    let rw_canon: Vec<PathBuf> = shared_rw
        .iter()
        .map(|d| std::fs::canonicalize(d).unwrap_or_else(|_| d.clone()))
        .collect();

    shared_ro.retain(|d| {
        if d.as_os_str().is_empty() || in_sandbox(d) {
            return false;
        }
        let canon = std::fs::canonicalize(d).unwrap_or_else(|_| d.clone());
        !shared_rw.iter().any(|rw| d.starts_with(rw))
            && !rw_canon.iter().any(|rw| canon.starts_with(rw))
    });
    shared_ro.sort();
    shared_ro.dedup();

    for dir in shared_rw.iter() {
        spec = spec.arg(format!("--filesystem={}", dir.display()));
    }
    for dir in shared_ro.iter() {
        spec = spec.arg(format!("--filesystem={}:ro", dir.display()));
    }
    spec
}
