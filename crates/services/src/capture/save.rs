//! Turning a capture into the file the player keeps: PNG, or lossless WebP.
//! Only the file the capturer just made is ever rewritten or removed.

use std::fs::File;
use std::io::{BufReader, Read as _, Write as _};

use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageDecoder as _, ImageEncoder as _};
use irori_core::fs_part::finalize_part;

use super::*;

/// Above this many pixels (8K has 33 million) a capture stays PNG, so the
/// memory encoding takes stays bounded.
pub(super) const MAX_WEBP_PIXELS: u64 = 40_000_000;

/// Write `picture` as the file to keep: as WebP under `webp` (numbered when
/// that name is taken) if given and it can hold the picture exactly, else as
/// PNG (`png` for pixels not written yet).
pub(super) fn save(picture: Picture, png: &Path, webp: Option<&Path>) -> Result<PathBuf> {
    match picture {
        Picture::Pixels(image) => {
            if let Some(dir) = png.parent() {
                std::fs::create_dir_all(dir)?;
            }
            if let Some(webp) = webp {
                match write_webp(
                    &image,
                    image.dimensions(),
                    ExtendedColorType::Rgba8,
                    None,
                    webp,
                ) {
                    Ok(path) => return Ok(path),
                    Err(e) => tracing::warn!("saving the screenshot as PNG instead: {e:#}"),
                }
            }
            image.save(png).context("Could not save the screenshot")?;
            Ok(png.to_path_buf())
        }
        Picture::File(path) => {
            let Some(webp) = webp else {
                return Ok(path);
            };
            match convert(&path, webp) {
                Ok(webp) => {
                    if let Err(e) = std::fs::remove_file(&path) {
                        tracing::warn!("removing {}: {e}", path.display());
                    }
                    Ok(webp)
                }
                Err(e) => {
                    tracing::warn!("keeping the screenshot as PNG: {e:#}");
                    Ok(path)
                }
            }
        }
    }
}

/// Whether the PNG at `png` states its colours in chunks WebP can't carry:
/// cICP, or gAMA/cHRM not overridden by sRGB. An ICC profile is not looked at.
fn has_colour_chunks(png: &Path) -> Result<bool> {
    let mut file = BufReader::new(File::open(png)?);
    file.seek_relative(8)?;
    let (mut cicp, mut gamma, mut srgb) = (false, false, false);
    loop {
        // Each chunk: length, type, data, CRC. Colour chunks precede IDAT.
        let (mut len, mut kind) = ([0; 4], [0; 4]);
        file.read_exact(&mut len)?;
        file.read_exact(&mut kind)?;
        match &kind {
            b"IDAT" => return Ok(cicp || (gamma && !srgb)),
            b"cICP" => cicp = true,
            b"gAMA" | b"cHRM" => gamma = true,
            b"sRGB" => srgb = true,
            _ => {}
        }
        file.seek_relative(i64::from(u32::from_be_bytes(len)) + 4)?;
    }
}

/// The PNG at `png` as WebP, with its colour profile and no other metadata.
fn convert(png: &Path, webp: &Path) -> Result<PathBuf> {
    let mut decoder = PngDecoder::new(BufReader::new(File::open(png)?))?;
    let size = decoder.dimensions();
    check_size(size)?;
    let color = decoder.color_type();
    let icc = decoder.icc_profile()?;
    anyhow::ensure!(
        icc.is_some() || !has_colour_chunks(png)?,
        "WebP can't keep the PNG's colour information"
    );
    let mut pixels = vec![0; usize::try_from(decoder.total_bytes())?];
    decoder.read_image(&mut pixels)?;
    write_webp(&pixels, size, color.into(), icc, webp)
}

fn check_size((width, height): (u32, u32)) -> Result<()> {
    anyhow::ensure!(
        u64::from(width) * u64::from(height) <= MAX_WEBP_PIXELS,
        "{width}x{height} is too large to encode as WebP"
    );
    Ok(())
}

/// Encode into a part file and rename it, so a half-written picture never
/// carries the final name. Colours WebP can't hold (16 bits) are an error.
fn write_webp(
    pixels: &[u8],
    size: (u32, u32),
    color: ExtendedColorType,
    icc: Option<Vec<u8>>,
    target: &Path,
) -> Result<PathBuf> {
    check_size(size)?;
    let mut out = Vec::new();
    let mut encoder = WebPEncoder::new_lossless(&mut out);
    if let Some(icc) = icc {
        encoder.set_icc_profile(icc)?;
    }
    encoder.write_image(pixels, size.0, size.1, color)?;

    let (Some(dir), Some(name)) = (target.parent(), target.file_name().and_then(|n| n.to_str()))
    else {
        anyhow::bail!("{} is no file name", target.display());
    };
    let target = crate::replay::free_path(dir, name);
    let part = target.with_extension("webp.irori-part");
    // Synced here, where a failure still keeps the PNG: `finalize_part`
    // ignores sync errors.
    let written = File::create(&part).and_then(|mut file| {
        file.write_all(&out)?;
        file.sync_all()
    });
    if let Err(e) = written.and_then(|()| finalize_part(&part, &target)) {
        if let Err(e) = std::fs::remove_file(&part)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("removing {}: {e}", part.display());
        }
        return Err(e.into());
    }
    Ok(target)
}
