//! Linking the user's BIOS files where an engine looks for them.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::{BiosIndex, effective_spec, ps2, status_for_spec};
use crate::manifest::BiosLayout;
use crate::systems::System;

/// Result of linking BIOS files into an engine's BIOS directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkReport {
    /// Number of BIOS files linked (or already copied on non-Unix hosts).
    pub linked: usize,
    /// Unique canonical source directories referenced by linked symlinks
    /// (needed for read-only Flatpak sandbox grants).
    pub source_dirs: Vec<PathBuf>,
}

/// Link every found file of `system` into `target` under its expected
/// name, replacing older links. Returns how many were linked. Blocking.
pub fn link_into(system: &System, index: &BiosIndex, target: &Path) -> Result<usize> {
    link_into_with_layout(system, index, target, &BiosLayout::default())
}

/// Like [`link_into`], applying an engine's [`BiosLayout`] overrides. Blocking.
pub fn link_into_with_layout(
    system: &System,
    index: &BiosIndex,
    target: &Path,
    layout: &BiosLayout,
) -> Result<usize> {
    Ok(link_with_layout(system, index, target, layout)?.linked)
}

/// Like [`link_into_with_layout`], also returning the source directories
/// referenced by any created symlinks so Flatpak launches can grant minimal
/// read-only access. Blocking.
pub fn link_with_layout(
    system: &System,
    index: &BiosIndex,
    target: &Path,
    layout: &BiosLayout,
) -> Result<LinkReport> {
    let from_override = layout.system_bios.contains_key(&system.id);
    let spec = effective_spec(system, layout);
    let mut report = LinkReport::default();
    for file in status_for_spec(&system.id, spec, index, None).files {
        let Some(found) = file.found else { continue };
        let effective_subdir = match layout.system_subdirs.get(&system.id) {
            Some(sub) => (!sub.is_empty()).then_some(sub.as_str()),
            None if layout.ignore_system_subdir && !from_override => None,
            None => file.subdir.as_deref(),
        };
        let dest_dir = match effective_subdir {
            Some(sub) if crate::manifest::is_safe_relative_path(sub) => target.join(sub),
            _ => target.to_path_buf(),
        };
        // Files found by a pattern keep their own name; otherwise apply any
        // engine-specific filename mapping from `layout.file_names`.
        let dest = if file.pattern {
            let Some(name) = found
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| crate::manifest::is_safe_relative_path(n))
            else {
                continue;
            };
            dest_dir.join(name)
        } else if let Some(mapped) = layout
            .file_name_for(&file.name)
            .filter(|p| crate::manifest::is_safe_relative_path(p))
        {
            dest_dir.join(mapped)
        } else if crate::manifest::is_safe_relative_path(&file.name) {
            dest_dir.join(&file.name)
        } else {
            continue;
        };
        if dest == found {
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        if let Ok(meta) = std::fs::symlink_metadata(&dest) {
            if !meta.file_type().is_symlink() {
                // Without symbolic links (Windows) Irori places copies; one of
                // the same size is already in place. Any other real file is
                // the user's and is never replaced.
                if cfg!(not(unix)) && std::fs::metadata(&found).is_ok_and(|f| f.len() == meta.len())
                {
                    report.linked += 1;
                    if system.id == "ps2" {
                        ps2::stage_companions(&found, &dest_dir, link, &mut report)?;
                    }
                }
                continue;
            }
            let _ = std::fs::remove_file(&dest);
        }
        link(&found, &dest).with_context(|| format!("linking {}", dest.display()))?;
        report.linked += 1;
        record_source_dir(&found, &mut report.source_dirs);
        if system.id == "ps2" {
            ps2::stage_companions(&found, &dest_dir, link, &mut report)?;
        }
    }
    Ok(report)
}

pub(super) fn record_source_dir(found: &Path, source_dirs: &mut Vec<PathBuf>) {
    if let Some(parent) = found.parent() {
        let dir = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        if !dir.as_os_str().is_empty() && !source_dirs.contains(&dir) {
            source_dirs.push(dir);
        }
    }
    if let Ok(canon) = std::fs::canonicalize(found)
        && let Some(parent) = canon.parent()
    {
        let dir = parent.to_path_buf();
        if !dir.as_os_str().is_empty() && !source_dirs.contains(&dir) {
            source_dirs.push(dir);
        }
    }
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

#[cfg(not(unix))]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    // Symbolic links need developer mode on Windows; BIOS files are small.
    std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(|_| ()))
}
