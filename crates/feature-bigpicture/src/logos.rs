//! The marks of consoles shown in place of their names on the Systems tab
//! (`assets/systems/logos/<system id>.svg`, provenance in its `README.md`).
//! Each mark is one-colour SVG whose fills are `currentColor`, so it is drawn
//! in a theme colour and reads on every theme. A system without a file shows
//! its name instead.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{Hsla, Image, ImageFormat, Rgba};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

macro_rules! logos {
    ($($id:literal),* $(,)?) => {
        /// Every bundled mark by systems catalog id.
        const LOGOS: &[(&str, &str)] = &[
            $(($id, include_str!(concat!("../../../assets/systems/logos/", $id, ".svg")))),*
        ];
    };
}

logos!(
    "3ds",
    "dreamcast",
    "gamecube",
    "n64",
    "nds",
    "ps2",
    "ps3",
    "ps4",
    "ps5",
    "psp",
    "psvita",
    "psx",
    "sms",
    "snes",
    "switch",
    "wii",
    "wiiu",
);

/// Height in pixels the mark is rasterized at: GPUI draws an SVG image at its
/// intrinsic size, so this keeps edges sharp up to the sizes Big Picture uses.
const RASTER_HEIGHT: f32 = 256.0;

fn source(system: &str) -> Option<&'static str> {
    LOGOS.iter().find(|(id, _)| *id == system).map(|(_, s)| *s)
}

/// The value of attribute `name` in the tag `tag`.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    let end = start + tag[start..].find('"')?;
    Some(&tag[start..end])
}

/// A mark's width over its height, from its `viewBox` (else its size).
fn aspect_of(svg: &str) -> Option<f32> {
    let tag = &svg[svg.find("<svg")?..];
    let tag = tag[..tag.find('>')?]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let tag = tag.as_str();
    let number = |s: &str| s.trim().trim_end_matches("px").parse::<f32>().ok();
    let (w, h) = match attribute(tag, "viewBox") {
        Some(vb) => {
            let v: Vec<f32> = vb
                .split([' ', ','])
                .filter(|p| !p.is_empty())
                .filter_map(number)
                .collect();
            (*v.get(2)?, *v.get(3)?)
        }
        None => (
            number(attribute(tag, "width")?)?,
            number(attribute(tag, "height")?)?,
        ),
    };
    (w > 0.0 && h > 0.0).then_some(w / h)
}

/// `svg` with its `currentColor` made `hex` and a pixel size set on its root,
/// in place of any size it had (and a `viewBox` if it had none).
fn prepared(svg: &str, hex: &str) -> Option<String> {
    let aspect = aspect_of(svg)?;
    let open = svg.find("<svg")?;
    let close = open + svg[open..].find('>')?;
    // One space between attributes, so each can be found by ` name="`.
    let mut tag = svg[open..close]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let (w, h) = (attribute(&tag, "width"), attribute(&tag, "height"));
    let fallback_box = match (attribute(&tag, "viewBox"), w, h) {
        (None, Some(w), Some(h)) => Some(format!(" viewBox=\"0 0 {w} {h}\"")),
        _ => None,
    };
    for name in ["width", "height"] {
        while let Some(value) = attribute(&tag, name) {
            tag = tag.replacen(&format!(" {name}=\"{value}\""), "", 1);
        }
    }
    let rest = &svg[close..];
    Some(
        format!(
            "{tag} width=\"{:.0}\" height=\"{:.0}\"{}{rest}",
            RASTER_HEIGHT * aspect,
            RASTER_HEIGHT,
            fallback_box.unwrap_or_default()
        )
        .replace("currentColor", hex),
    )
}

fn hex(colour: Hsla) -> String {
    let c = Rgba::from(colour);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
}

/// A mark ready to draw.
#[derive(Clone)]
pub struct Logo {
    pub image: Arc<Image>,
    /// Width over height.
    pub aspect: f32,
}

impl Logo {
    /// The size in rem that fits `max_w` × `max_h` without distortion.
    pub fn fit(&self, max_w: f32, max_h: f32) -> (f32, f32) {
        let width = max_w.min(max_h * self.aspect);
        (width, width / self.aspect)
    }
}

static CACHE: Lazy<Mutex<HashMap<(String, String), Logo>>> = Lazy::new(Default::default);

/// The mark of `system` drawn in `colour`, if one is bundled.
pub fn logo(system: &str, colour: Hsla) -> Option<Logo> {
    let svg = source(system)?;
    let hex = hex(colour);
    let key = (system.to_string(), hex.clone());
    if let Some(found) = CACHE.lock().get(&key) {
        return Some(found.clone());
    }
    let made = Logo {
        aspect: aspect_of(svg)?,
        image: Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            prepared(svg, &hex)?.into_bytes(),
        )),
    };
    CACHE.lock().insert(key, made.clone());
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_logo_file_is_registered_under_a_known_system() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/systems/logos");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .expect("logos folder")
            .filter_map(|e| {
                let name = e.ok()?.file_name().into_string().ok()?;
                name.strip_suffix(".svg").map(str::to_owned)
            })
            .collect();
        files.sort();
        let mut registered: Vec<String> = LOGOS.iter().map(|(id, _)| id.to_string()).collect();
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
    fn every_mark_takes_the_theme_colour_and_has_a_shape() {
        for (id, svg) in LOGOS {
            assert!(svg.contains("currentColor"), "{id} fixes its own colours");
            let aspect = aspect_of(svg).unwrap_or_else(|| panic!("{id} has no size"));
            assert!(aspect > 0.2 && aspect < 10.0, "{id}: {aspect}");
            let drawn = prepared(svg, "#ffffff").unwrap_or_else(|| panic!("{id} can't be sized"));
            assert!(!drawn.contains("currentColor"));
            assert_eq!(drawn.matches(" width=\"").count(), 1, "{id}");
        }
    }

    #[test]
    fn a_system_without_a_mark_has_none() {
        let white = Hsla {
            h: 0.0,
            s: 0.0,
            l: 1.0,
            a: 1.0,
        };
        assert!(logo("arcade", white).is_none());
        assert!(logo("not-a-system", white).is_none());
    }

    #[test]
    fn a_mark_fits_its_box_without_distortion() {
        let wide = Logo {
            image: Arc::new(Image::from_bytes(ImageFormat::Svg, Vec::new())),
            aspect: 5.0,
        };
        assert_eq!(wide.fit(10.0, 4.0), (10.0, 2.0));
        let tall = Logo {
            aspect: 0.5,
            ..wide
        };
        assert_eq!(tall.fit(10.0, 4.0), (2.0, 4.0));
    }
}
