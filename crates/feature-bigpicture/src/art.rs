//! The console pictures drawn on the Systems tab's tiles
//! (`assets/systems/art/<system id>.png`, provenance and licence in its
//! `README.md`). A system without a file shows its mark and name only.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{Image, ImageFormat};
use parking_lot::Mutex;
use std::sync::LazyLock as Lazy;

macro_rules! art {
    ($($id:literal),* $(,)?) => {
        /// Every bundled picture by systems catalog id.
        const ART: &[(&str, &[u8])] = &[
            $(($id, include_bytes!(concat!("../../../assets/systems/art/", $id, ".png")))),*
        ];
    };
}

art!(
    "arcade",
    "dos",
    "dreamcast",
    "gamegear",
    "gb",
    "gba",
    "gbc",
    "genesis",
    "n64",
    "nds",
    "neogeocd",
    "nes",
    "pce",
    "psp",
    "psx",
    "scummvm",
    "segacd",
    "sms",
    "snes",
);

static CACHE: Lazy<Mutex<HashMap<&'static str, Arc<Image>>>> = Lazy::new(Default::default);

/// The picture of `system`'s console, if one is bundled.
pub fn console_art(system: &str) -> Option<Arc<Image>> {
    let (id, bytes) = ART.iter().find(|(id, _)| *id == system)?;
    Some(
        CACHE
            .lock()
            .entry(id)
            .or_insert_with(|| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec())))
            .clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_file_is_registered_under_a_known_system() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/systems/art");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .expect("art folder")
            .filter_map(|e| {
                let name = e.ok()?.file_name().into_string().ok()?;
                name.strip_suffix(".png").map(str::to_owned)
            })
            .collect();
        files.sort();
        let mut registered: Vec<String> = ART.iter().map(|(id, _)| id.to_string()).collect();
        registered.sort();
        assert_eq!(
            files, registered,
            "a file without a table entry or the reverse"
        );
        for id in &registered {
            assert!(
                irori_engines::systems::get(id).is_some(),
                "{id} is no system in the catalog"
            );
        }
    }

    #[test]
    fn a_system_without_a_picture_has_none() {
        assert!(console_art("switch").is_none());
        assert!(console_art("not-a-system").is_none());
        assert!(console_art("nes").is_some());
    }
}
