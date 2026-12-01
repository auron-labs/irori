//! A system's [`Look`] as RetroArch settings: scaling, filtering and, for CRT
//! and Handheld LCD, one of RetroArch's own shader presets. Irori never
//! downloads shaders; a preset RetroArch doesn't have plays as Sharp.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::setting;
use crate::discovery::{Installation, Origin};
use crate::host::Os;
use crate::look::Look;

/// Where RetroArch's Flatpak keeps its shaders, as seen inside the sandbox.
const FLATPAK_SHADERS: &str = "/app/share/libretro/shaders";

/// What a Look asks RetroArch for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Applied {
    /// Settings written on every launch, so a Look the user left behind
    /// (RetroArch saves its own changes on exit) never lingers.
    pub settings: Vec<(&'static str, String)>,
    /// The shader preset to load (`--set-shader`).
    pub shader: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Slang,
    Glsl,
}

impl Format {
    fn folder(self) -> &'static str {
        match self {
            Format::Slang => "shaders_slang",
            Format::Glsl => "shaders_glsl",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Format::Slang => "slangp",
            Format::Glsl => "glslp",
        }
    }
}

/// The shader formats `driver` loads, preferred first.
fn formats(driver: &str) -> &'static [Format] {
    match driver {
        "gl" => &[Format::Glsl],
        "glcore" => &[Format::Slang, Format::Glsl],
        _ => &[Format::Slang],
    }
}

/// The video driver RetroArch will run: the one Irori sets, else the one
/// RetroArch left in the managed settings, else its default for the OS.
pub(crate) fn effective_driver(
    values: &std::collections::BTreeMap<String, Value>,
    config: &Path,
    os: Os,
) -> String {
    values
        .get("video_driver")
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|d| !d.is_empty())
        .or_else(|| setting(config, "video_driver").filter(|d| !d.is_empty()))
        .unwrap_or_else(|| {
            match os {
                Os::Linux => "gl",
                Os::Windows => "d3d11",
                Os::Macos => "vulkan",
            }
            .to_string()
        })
}

/// Folders that may hold `shaders_slang` and `shaders_glsl` for `installation`.
pub(crate) fn shader_roots(installation: &Installation, os: Os, home: &Path) -> Vec<PathBuf> {
    let program = &installation.program;
    let beside = |sub: &str| program.parent().map(|dir| dir.join(sub));
    let mut roots = Vec::new();
    match os {
        _ if installation.origin == Origin::Flatpak => roots.push(PathBuf::from(FLATPAK_SHADERS)),
        Os::Windows => roots.extend(beside("shaders")),
        Os::Macos => roots.extend([
            program.join("Contents/Resources/shaders"),
            home.join("Library/Application Support/RetroArch/shaders"),
        ]),
        Os::Linux => {
            // The managed AppImage keeps its files in `<AppImage>.home`.
            let mut appimage_home = program.clone().into_os_string();
            appimage_home.push(".home");
            roots.push(Path::new(&appimage_home).join(".config/retroarch/shaders"));
            roots.extend(beside("../share/libretro/shaders"));
            roots.extend(
                ["/usr/share", "/usr/local/share"]
                    .map(|prefix| Path::new(prefix).join("libretro/shaders")),
            );
            roots.push(home.join(".config/retroarch/shaders"));
        }
    }
    roots
}

/// The preset `name` (`crt/zfast-crt`) in the first of `roots` that has it in
/// a format `driver` loads. `present` says whether a file exists: a Flatpak's
/// shaders are inside its sandbox, out of Irori's sight.
fn find_preset(
    name: &str,
    driver: &str,
    roots: &[PathBuf],
    present: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    formats(driver).iter().find_map(|format| {
        roots.iter().find_map(|root| {
            let path = root
                .join(format.folder())
                .join(format!("{name}.{}", format.extension()));
            present(&path).then_some(path)
        })
    })
}

/// [`apply`] for a launch of `installation` with the option `values` and
/// the managed settings file `config`.
pub(crate) fn for_launch(
    look: Look,
    installation: &Installation,
    values: &std::collections::BTreeMap<String, Value>,
    config: &Path,
) -> Applied {
    let os = Os::current();
    let home = dirs::home_dir().unwrap_or_default();
    let driver = effective_driver(values, config, os);
    let roots = shader_roots(installation, os, &home);
    if installation.origin == Origin::Flatpak {
        // The sandbox's own shaders aren't visible from here.
        apply(look, &driver, &roots, &|_| true)
    } else {
        apply(look, &driver, &roots, &Path::is_file)
    }
}

/// The settings and shader that give `look` under `driver`. A shader Look
/// whose preset isn't in `roots` plays as Sharp.
pub(crate) fn apply(
    look: Look,
    driver: &str,
    roots: &[PathBuf],
    present: &dyn Fn(&Path) -> bool,
) -> Applied {
    let (preset, integer) = match look {
        Look::Sharp | Look::Smooth => (None, look == Look::Sharp),
        Look::Crt => (Some("crt/zfast-crt"), false),
        Look::HandheldLcd => (Some("handheld/lcd-grid-v2"), true),
    };
    let mut shader = None;
    let mut integer = integer;
    if let Some(name) = preset {
        shader = find_preset(name, driver, roots, present);
        if shader.is_none() {
            tracing::warn!(
                "RetroArch has no {name} shader for the {driver} video driver in {roots:?}, so \
                 this game plays with a sharp picture; RetroArch's Online Updater can install shaders"
            );
            integer = true;
        }
    }
    Applied {
        settings: vec![
            ("video_scale_integer", integer.to_string()),
            ("video_smooth", (look == Look::Smooth).to_string()),
            ("video_shader_enable", shader.is_some().to_string()),
            // A failed preset must not fall back to one saved from the menu.
            ("auto_shaders_enable", "false".to_string()),
        ],
        shader,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots_with(files: &[&str]) -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"preset").unwrap();
        }
        let roots = vec![dir.path().to_path_buf()];
        (dir, roots)
    }

    fn get<'a>(applied: &'a Applied, key: &str) -> &'a str {
        &applied.settings.iter().find(|(k, _)| *k == key).unwrap().1
    }

    #[test]
    fn sharp_and_smooth_scale_without_a_shader() {
        let sharp = apply(Look::Sharp, "gl", &[], &Path::is_file);
        assert_eq!(get(&sharp, "video_scale_integer"), "true");
        assert_eq!(get(&sharp, "video_smooth"), "false");
        assert_eq!(get(&sharp, "video_shader_enable"), "false");
        assert_eq!(get(&sharp, "auto_shaders_enable"), "false");
        assert_eq!(sharp.shader, None);
        let smooth = apply(Look::Smooth, "gl", &[], &Path::is_file);
        assert_eq!(get(&smooth, "video_scale_integer"), "false");
        assert_eq!(get(&smooth, "video_smooth"), "true");
        assert_eq!(smooth.shader, None);
    }

    #[test]
    fn shader_looks_load_the_preset_of_the_drivers_format() {
        let (_dir, roots) = roots_with(&[
            "shaders_slang/crt/zfast-crt.slangp",
            "shaders_glsl/crt/zfast-crt.glslp",
            "shaders_slang/handheld/lcd-grid-v2.slangp",
            "shaders_glsl/handheld/lcd-grid-v2.glslp",
        ]);
        let root = &roots[0];
        let crt = apply(Look::Crt, "vulkan", &roots, &Path::is_file);
        assert_eq!(
            crt.shader,
            Some(root.join("shaders_slang/crt/zfast-crt.slangp"))
        );
        assert_eq!(get(&crt, "video_shader_enable"), "true");
        assert_eq!(get(&crt, "video_scale_integer"), "false");
        let lcd = apply(Look::HandheldLcd, "gl", &roots, &Path::is_file);
        assert_eq!(
            lcd.shader,
            Some(root.join("shaders_glsl/handheld/lcd-grid-v2.glslp"))
        );
        assert_eq!(get(&lcd, "video_scale_integer"), "true");
        assert_eq!(get(&lcd, "video_smooth"), "false");
    }

    #[test]
    fn glcore_prefers_slang_and_falls_back_to_glsl() {
        let (_dir, roots) = roots_with(&["shaders_glsl/crt/zfast-crt.glslp"]);
        let crt = apply(Look::Crt, "glcore", &roots, &Path::is_file);
        assert_eq!(
            crt.shader,
            Some(roots[0].join("shaders_glsl/crt/zfast-crt.glslp"))
        );
        let (_dir, roots) = roots_with(&[
            "shaders_glsl/crt/zfast-crt.glslp",
            "shaders_slang/crt/zfast-crt.slangp",
        ]);
        let crt = apply(Look::Crt, "glcore", &roots, &Path::is_file);
        assert_eq!(
            crt.shader,
            Some(roots[0].join("shaders_slang/crt/zfast-crt.slangp"))
        );
    }

    #[test]
    fn a_missing_preset_plays_as_sharp() {
        // Only the other driver's format is installed.
        let (_dir, roots) = roots_with(&["shaders_glsl/crt/zfast-crt.glslp"]);
        for (look, driver, roots) in [
            (Look::Crt, "vulkan", roots.as_slice()),
            (Look::HandheldLcd, "gl", &[]),
        ] {
            let applied = apply(look, driver, roots, &Path::is_file);
            assert_eq!(applied.shader, None);
            assert_eq!(get(&applied, "video_shader_enable"), "false");
            assert_eq!(get(&applied, "video_scale_integer"), "true");
            assert_eq!(get(&applied, "video_smooth"), "false");
        }
    }

    #[test]
    fn the_driver_is_irori_s_then_the_settings_file_then_the_os_default() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("retroarch.cfg");
        let set = |driver: &str| {
            [("video_driver".to_string(), Value::from(driver))]
                .into_iter()
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        assert_eq!(effective_driver(&set(""), &cfg, Os::Linux), "gl");
        assert_eq!(effective_driver(&set(""), &cfg, Os::Windows), "d3d11");
        assert_eq!(effective_driver(&set(""), &cfg, Os::Macos), "vulkan");
        std::fs::write(&cfg, "video_driver = \"glcore\"\n").unwrap();
        assert_eq!(effective_driver(&set(""), &cfg, Os::Linux), "glcore");
        assert_eq!(effective_driver(&set("vulkan"), &cfg, Os::Linux), "vulkan");
    }

    #[test]
    fn shaders_are_looked_for_where_each_origin_keeps_them() {
        let install = |origin, program: &str| Installation {
            engine: "retroarch".into(),
            origin,
            version: None,
            program: PathBuf::from(program),
            flatpak: None,
            dir: None,
            size: 0,
        };
        let home = Path::new("/home/me");
        let managed = install(
            Origin::Managed,
            "/irori/RetroArch-Linux-x86_64/RetroArch-Linux-x86_64.AppImage",
        );
        assert_eq!(
            shader_roots(&managed, Os::Linux, home)[0],
            Path::new(
                "/irori/RetroArch-Linux-x86_64/RetroArch-Linux-x86_64.AppImage.home/.config/retroarch/shaders"
            )
        );
        let flatpak = install(Origin::Flatpak, "flatpak");
        assert_eq!(
            shader_roots(&flatpak, Os::Linux, home),
            [PathBuf::from("/app/share/libretro/shaders")]
        );
        let windows = install(Origin::Managed, "/irori/RetroArch-Win64/retroarch.exe");
        assert_eq!(
            shader_roots(&windows, Os::Windows, home),
            [PathBuf::from("/irori/RetroArch-Win64/shaders")]
        );
        let system = install(Origin::System, "/usr/bin/retroarch");
        let roots = shader_roots(&system, Os::Linux, home);
        assert!(roots.contains(&PathBuf::from("/usr/share/libretro/shaders")));
        assert!(roots.contains(&PathBuf::from("/home/me/.config/retroarch/shaders")));
    }
}
