//! `Backend::take_screenshot` with a fake capturer, up to the saved file.

use std::sync::Arc;
use std::time::Duration;

use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPDecoder;
use image::{ImageDecoder as _, ImageEncoder as _};
use irori_core::{Event, async_trait};

use super::*;
use crate::screenshots::{Folder, build};

/// A capturer saving into a folder of the test's own.
struct Fake {
    folder: PathBuf,
    shot: Shot,
}

#[derive(Clone)]
enum Shot {
    Pixels(image::RgbaImage),
    /// The bytes of a PNG the capturer writes itself.
    Png(Vec<u8>),
    /// The same, taking a while after writing.
    SlowPng(Vec<u8>),
}

#[async_trait]
impl Capturer for Fake {
    fn folder(&self) -> PathBuf {
        self.folder.clone()
    }

    async fn capture(&self, target: &Path) -> Result<Picture> {
        match &self.shot {
            Shot::Pixels(image) => Ok(Picture::Pixels(image.clone())),
            Shot::Png(bytes) => {
                std::fs::create_dir_all(&self.folder)?;
                std::fs::write(target, bytes)?;
                Ok(Picture::File(target.to_path_buf()))
            }
            Shot::SlowPng(bytes) => {
                std::fs::create_dir_all(&self.folder)?;
                std::fs::write(target, bytes)?;
                tokio::time::sleep(Duration::from_millis(200)).await;
                Ok(Picture::File(target.to_path_buf()))
            }
        }
    }
}

/// Pixels that differ in every channel, so a swap or a loss shows.
fn pixels() -> image::RgbaImage {
    image::RgbaImage::from_fn(37, 23, |x, y| {
        image::Rgba([(x * 7) as u8, (y * 11) as u8, (x * y) as u8, 255])
    })
}

/// Take a screenshot with `shot` and give the file the player is told about.
fn take(folder: &Path, shot: Shot, png: bool) -> PathBuf {
    crate::tests::isolate_paths();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    b.settings.update_app(|app| app.screenshots_png = png);
    b.set_capturer(Arc::new(Fake {
        folder: folder.to_path_buf(),
        shot,
    }));
    let mut events = b.subscribe();
    b.take_screenshot(None);
    let message = b.runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let Event::Notice(n) = events.recv().await.unwrap()
                    && n.title_key == Some("shell.notice.screenshot_saved")
                {
                    return n.message.unwrap();
                }
            }
        })
        .await
        .unwrap()
    });
    PathBuf::from(message)
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_screenshot_is_saved_as_the_same_pixels_in_webp() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Screenshots");
    let path = take(&folder, Shot::Pixels(pixels()), false);

    let name = path.file_name().unwrap().to_str().unwrap();
    assert!(
        name.starts_with("Irori 2") && name.ends_with(".webp"),
        "{name}"
    );
    assert_eq!(names(&folder), [name]);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(
        image::guess_format(&bytes).unwrap(),
        image::ImageFormat::WebP
    );
    assert_eq!(
        image::load_from_memory(&bytes).unwrap().to_rgba8(),
        pixels()
    );

    // The screenshot index lists it.
    let found = build(
        &[Folder {
            path: folder,
            game: Some("gog:hades".into()),
            clips: false,
        }],
        &[],
        &dir.path().join("screenshots.json"),
    );
    assert_eq!(found.shots.len(), 1);
    assert_eq!(found.shots[0].path, path);
}

/// `image` as a PNG file's bytes, with a colour profile as macOS writes one.
fn png_bytes(image: impl Into<image::DynamicImage>, icc: Option<&[u8]>) -> Vec<u8> {
    let image = image.into();
    let mut out = Vec::new();
    let mut encoder = PngEncoder::new(&mut out);
    if let Some(icc) = icc {
        encoder.set_icc_profile(icc.to_vec()).unwrap();
    }
    encoder
        .write_image(
            image.as_bytes(),
            image.width(),
            image.height(),
            image.color().into(),
        )
        .unwrap();
    out
}

#[test]
fn a_capturers_png_becomes_one_webp_and_other_files_stay() {
    let dir = tempfile::tempdir().unwrap();
    let theirs = dir.path().join("Screenshot_20261103_191505.png");
    std::fs::write(&theirs, png_bytes(pixels(), None)).unwrap();
    let before = std::fs::metadata(&theirs).unwrap().modified().unwrap();
    let icc = b"a colour profile".as_slice();

    let path = take(dir.path(), Shot::Png(png_bytes(pixels(), Some(icc))), false);

    let name = path.file_name().unwrap().to_str().unwrap();
    assert!(name.ends_with(".webp"), "{name}");
    assert_eq!(names(dir.path()), [name, "Screenshot_20261103_191505.png"]);
    let mut decoder =
        WebPDecoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap())).unwrap();
    assert_eq!(decoder.icc_profile().unwrap().as_deref(), Some(icc));
    assert_eq!(
        image::DynamicImage::from_decoder(decoder)
            .unwrap()
            .to_rgba8(),
        pixels()
    );
    assert_eq!(std::fs::read(&theirs).unwrap(), png_bytes(pixels(), None));
    assert_eq!(
        std::fs::metadata(&theirs).unwrap().modified().unwrap(),
        before
    );
}

#[test]
fn the_png_stays_when_webp_cannot_hold_it() {
    // WebP has eight bits a channel: converting this one would lose colour.
    let deep = image::ImageBuffer::<image::Rgb<u16>, _>::from_fn(9, 5, |x, y| {
        image::Rgb([x as u16 * 3001, y as u16 * 7003, 257])
    });
    let bytes = png_bytes(deep, None);
    let dir = tempfile::tempdir().unwrap();

    let path = take(dir.path(), Shot::Png(bytes.clone()), false);

    assert_eq!(
        names(dir.path()),
        [path.file_name().unwrap().to_str().unwrap()]
    );
    assert_eq!(path.extension().unwrap(), "png");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn the_png_setting_saves_png() {
    let dir = tempfile::tempdir().unwrap();
    let path = take(dir.path(), Shot::Pixels(pixels()), true);
    assert_eq!(
        names(dir.path()),
        [path.file_name().unwrap().to_str().unwrap()]
    );
    assert_eq!(path.extension().unwrap(), "png");
    assert_eq!(image::open(&path).unwrap().to_rgba8(), pixels());
}

#[test]
fn a_picture_too_large_to_encode_is_saved_as_png() {
    // One row past the limit; a flat picture, so the PNG stays small.
    let side = 6325;
    assert!(u64::from(side) * u64::from(side) > save::MAX_WEBP_PIXELS);
    let flat = image::GrayImage::new(side, side);
    let dir = tempfile::tempdir().unwrap();

    let path = take(dir.path(), Shot::Png(png_bytes(flat, None)), false);

    assert_eq!(path.extension().unwrap(), "png");
    assert_eq!(names(dir.path()).len(), 1);
}

/// `png` with `chunk` (length, type, data, CRC) right after its header.
fn with_chunk(png: &[u8], chunk: &[u8]) -> Vec<u8> {
    // The signature and IHDR take 33 bytes.
    [&png[..33], chunk, &png[33..]].concat()
}

/// A linear gamma of 1/2.2, and "this is sRGB".
const GAMA: &[u8] = b"\x00\x00\x00\x04gAMA\x00\x00\xb1\x8f\x0b\xfc\x61\x05";
const SRGB: &[u8] = b"\x00\x00\x00\x01sRGB\x00\xae\xce\x1c\xe9";

#[test]
fn a_png_whose_colours_webp_cannot_carry_stays() {
    let bytes = with_chunk(&png_bytes(pixels(), None), GAMA);
    let dir = tempfile::tempdir().unwrap();

    let path = take(dir.path(), Shot::Png(bytes.clone()), false);

    assert_eq!(path.extension().unwrap(), "png");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    // sRGB overrides the gamma, and is what WebP means without a profile.
    let dir = tempfile::tempdir().unwrap();
    let bytes = with_chunk(&bytes, SRGB);
    let path = take(dir.path(), Shot::Png(bytes), false);
    assert_eq!(path.extension().unwrap(), "webp");
}

// `/dev/full` makes the write fail with "no space left".
#[cfg(target_os = "linux")]
#[test]
fn a_failed_write_keeps_the_png_and_leaves_no_part_file() {
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("shot.png");
    std::fs::write(&png, png_bytes(pixels(), None)).unwrap();
    let webp = dir.path().join("shot.webp");
    std::os::unix::fs::symlink("/dev/full", webp.with_extension("webp.irori-part")).unwrap();

    let path = save::save(Picture::File(png.clone()), &png, Some(&webp)).unwrap();

    assert_eq!(path, png);
    assert_eq!(names(dir.path()), ["shot.png"]);
    assert_eq!(std::fs::read(&png).unwrap(), png_bytes(pixels(), None));
}

#[test]
fn screenshots_taken_together_get_a_file_each() {
    crate::tests::isolate_paths();
    let dir = tempfile::tempdir().unwrap();
    let b = Backend::start_headless(|_, _| Vec::new()).unwrap();
    b.settings.update_app(|app| app.screenshots_png = true);
    b.set_capturer(Arc::new(Fake {
        folder: dir.path().to_path_buf(),
        shot: Shot::SlowPng(png_bytes(pixels(), None)),
    }));
    let mut events = b.subscribe();
    b.take_screenshot(None);
    b.take_screenshot(None);
    b.runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(30), async {
            let mut saved = 0;
            while saved < 2 {
                if let Event::Notice(n) = events.recv().await.unwrap()
                    && n.title_key == Some("shell.notice.screenshot_saved")
                {
                    saved += 1;
                }
            }
        })
        .await
        .unwrap()
    });
    assert_eq!(names(dir.path()).len(), 2);
}
