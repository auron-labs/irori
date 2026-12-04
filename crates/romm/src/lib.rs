//! RomM protocol client (RomM 5.0 or later).
//!
//! RomM is self-hosted, so every call starts from the server address the
//! user typed ([`server_url`]).
//!
//! * Sign-in ([`device`]): RomM's device authorization flow. Irori asks the
//!   server for a code, the user approves it on RomM's `/pair/device` page in
//!   the browser, and Irori's poll receives a client API token (`rmm_…`).
//! * Library ([`Client::roms`]): every ROM the account can see, page by page,
//!   with its files.
//! * Downloads ([`Client::download_url`]): one file of a ROM, sent with the
//!   token in the `Authorization` header (see [`Client::download_client`]).
//! * Firmware ([`Client::firmware`]): the BIOS and system files the server
//!   keeps for a platform, downloaded the same way ([`Client::firmware_url`]).
//! * Saves ([`saves`]): device-tracked save sync, compared by
//!   [`content_hash`].
//! * Playtime ([`Client::send_play_sessions`]).
//! * Installs pushed to this device ([`installs`]).
//!
//! [`Client::server_version`] with [`at_least`] says what a server supports.

mod api;
pub mod device;
pub mod installs;
mod model;
pub mod saves;

pub use api::{ApiError, Client, PlaySession, RomStatus};
pub use model::{Firmware, Rom, RomFile, User};

use anyhow::{Context as _, Result, bail};
use url::Url;

/// What Irori asks RomM to allow: the account (to name it), reading the
/// library, its files and the platforms' firmware, syncing saves
/// ([`SAVE_SCOPES`]) and writing the user's activity on ROMs
/// ([`ROM_USER_WRITE_SCOPE`]).
pub const SCOPES: &[&str] = &[
    "me.read",
    "roms.read",
    "platforms.read",
    "firmware.read",
    "assets.read",
    "assets.write",
    "devices.read",
    "devices.write",
    ROM_USER_WRITE_SCOPE,
];

/// The scope RomM requires to record playtime and play status.
pub const ROM_USER_WRITE_SCOPE: &str = "roms.user.write";

/// The scopes save sync needs, all of them. The approval page lets the user
/// untick scopes, so a token may lack some.
pub const SAVE_SCOPES: &[&str] = &[
    "assets.read",
    "assets.write",
    "devices.read",
    "devices.write",
];

/// Whether RomM version `version` is `major.minor` or later. Development
/// builds count as the newest; a version that can't be read counts as none.
pub fn at_least(version: &str, (major, minor): (u32, u32)) -> bool {
    if version == "development" {
        return true;
    }
    let mut parts = version.split(['.', '-']).map(|p| p.parse::<u32>().ok());
    matches!(
        (parts.next().flatten(), parts.next().flatten()),
        (Some(a), Some(b)) if (a, b) >= (major, minor)
    )
}

/// RomM's content hash of a save: MD5 of the bytes, lower-case hex, except
/// that a zip is hashed by its entries (sorted names, folders skipped,
/// `<name>:<md5 of the entry>` lines joined with `\n`, then MD5 of that
/// text), so the hash follows the content, not the zip's encoding.
pub fn content_hash(bytes: &[u8]) -> String {
    use md5::{Digest as _, Md5};
    let md5 = |data: &[u8]| hex::encode(Md5::digest(data));
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
        return md5(bytes);
    };
    let mut lines = Vec::new();
    for i in 0..zip.len() {
        let Ok(mut entry) = zip.by_index(i) else {
            return md5(bytes);
        };
        let Ok(name) = entry.name().map(|n| n.to_string()) else {
            return md5(bytes);
        };
        if name.ends_with('/') {
            continue;
        }
        let mut data = Vec::new();
        if std::io::Read::read_to_end(&mut entry, &mut data).is_err() {
            return md5(bytes);
        }
        lines.push(format!("{name}:{}", md5(&data)));
    }
    lines.sort();
    md5(lines.join("\n").as_bytes())
}

/// The server address the user typed, as a base URL without a trailing
/// slash. A bare host gets `https://`; a path (RomM behind a reverse proxy
/// under a prefix) is kept.
pub fn server_url(input: &str) -> Result<Url> {
    let input = input.trim().trim_end_matches('/');
    if input.is_empty() {
        bail!("Enter the address of your RomM server");
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let url = Url::parse(&with_scheme)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
        .with_context(|| format!("{input} is not a web address"))?;
    let mut url = url;
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// `base` joined with an absolute `path` (`/api/…`), keeping a prefix the
/// server lives under.
pub(crate) fn join(base: &Url, path: &str) -> String {
    format!("{}{path}", base.as_str().trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_a_zip_by_its_entries() {
        use std::io::Write as _;
        assert_eq!(content_hash(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        let zip_of = |entries: &[(&str, &[u8])], method| {
            let mut out = std::io::Cursor::new(Vec::new());
            let mut zip = zip::ZipWriter::new(&mut out);
            zip.add_directory("dir/", zip::write::SimpleFileOptions::default())
                .unwrap();
            for (name, data) in entries {
                let options = zip::write::SimpleFileOptions::default().compression_method(method);
                zip.start_file(*name, options).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
            out.into_inner()
        };
        let stored = zip_of(&[("b", b"2"), ("a", b"1")], zip::CompressionMethod::Stored);
        let deflated = zip_of(
            &[("a", b"1"), ("b", b"2")],
            zip::CompressionMethod::Deflated,
        );
        assert_ne!(stored, deflated);
        assert_eq!(content_hash(&stored), content_hash(&deflated));
        let text = format!("a:{}\nb:{}", content_hash(b"1"), content_hash(b"2"));
        assert_eq!(content_hash(&stored), content_hash(text.as_bytes()));
    }

    #[test]
    fn compares_server_versions() {
        for version in ["5.0.0", "5.4.1", "5.5.0-alpha.3", "10.0", "development"] {
            assert!(at_least(version, (5, 0)), "{version}");
        }
        for version in ["4.9.2", "", "5", "nightly"] {
            assert!(!at_least(version, (5, 0)), "{version}");
        }
        assert!(!at_least("5.3.0", (5, 4)));
    }

    #[test]
    fn reads_the_server_address_the_way_people_type_it() {
        for (typed, base) in [
            ("romm.example.com", "https://romm.example.com/"),
            ("https://romm.example.com/", "https://romm.example.com/"),
            ("http://192.168.1.5:8080", "http://192.168.1.5:8080/"),
            (
                "https://home.example.com/romm/",
                "https://home.example.com/romm",
            ),
            ("  romm.lan?x=1#top ", "https://romm.lan/"),
        ] {
            assert_eq!(server_url(typed).unwrap().as_str(), base, "{typed}");
        }
        for typed in ["", "  ", "ftp://romm.lan"] {
            assert!(server_url(typed).is_err(), "{typed}");
        }
        let prefixed = server_url("https://home.example.com/romm").unwrap();
        assert_eq!(
            join(&prefixed, "/api/roms"),
            "https://home.example.com/romm/api/roms"
        );
    }
}
