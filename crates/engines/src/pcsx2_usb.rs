//! Setting up the accessories PS2 games use in PCSX2: Buzz! buzzers, USB
//! microphones and the Riffmaster guitar. At launch Irori looks for their USB
//! adapters and, for one the game uses that PCSX2 doesn't have yet, puts it in
//! a free `[USB1]`/`[USB2]` port of `inis/PCSX2.ini` with its buttons or
//! microphones bound. Ports the user already filled are kept. Guitars go
//! in controller ports 1 and 2 instead; see [`guitar`].

use std::path::Path;

use anyhow::{Context as _, Result};
use nusb::MaybeFuture as _;

mod guitar;
#[cfg(target_os = "linux")]
mod pulse;

#[cfg(target_os = "linux")]
use pulse::audio_inputs;

#[cfg(any(windows, target_os = "macos"))]
fn audio_inputs() -> Result<Vec<AudioInput>> {
    Ok(irori_core::audio_inputs::microphones()?
        .into_iter()
        .map(|mic| AudioInput {
            id: mic.id,
            name: mic.name,
            usb: None,
        })
        .collect())
}

/// The accessories Irori sets up. Adding one whose adapter is set up like
/// one of these takes only a new entry.
const ACCESSORIES: &[Accessory] = &[
    Accessory {
        kind: "BuzzDevice",
        // Wired, then wireless.
        usb: &[(0x054c, 0x0002), (0x054c, 0x1000)],
        games: &["Buzz"],
        setup: Setup::Buttons {
            players: 4,
            buttons: &["Red", "Yellow", "Green", "Orange", "Blue"],
        },
    },
    Accessory {
        kind: "singstar",
        usb: &[(0x1415, 0x0000), (0x1415, 0x0020)],
        games: &["SingStar"],
        setup: Setup::Microphones { subtype: 0 },
    },
    Accessory {
        kind: "singstar",
        usb: &[(0x046d, 0x0a03)],
        games: &["Rock Band", "Guitar Hero", "Band Hero"],
        setup: Setup::Microphones { subtype: 1 },
    },
];
const PORTS: [&str; 2] = ["USB1", "USB2"];
/// SDL numbers controllers in an order Irori can't predict, so an adapter's
/// buttons are bound on the first few numbers. Gamepads don't trigger these:
/// PCSX2 ignores raw button events of buttons it maps for a gamepad.
const SDL_INDICES: u32 = 4;

/// A capture device as PCSX2's audio library (cubeb) names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AudioInput {
    pub id: String,
    pub name: String,
    /// The USB vendor and product IDs, where the system tells them.
    pub usb: Option<(u16, u16)>,
}

#[derive(Debug, PartialEq, Eq)]
struct Accessory {
    /// PCSX2's name for the device type.
    kind: &'static str,
    /// The USB vendor and product IDs of its adapters.
    usb: &'static [(u16, u16)],
    /// Words in the titles of the games that use it.
    games: &'static [&'static str],
    setup: Setup,
}

#[derive(Debug, PartialEq, Eq)]
enum Setup {
    /// An SDL joystick whose buttons are, in order, each player's `buttons`.
    Buttons {
        players: u32,
        buttons: &'static [&'static str],
    },
    /// The adapter's capture device, as PCSX2's microphone `subtype`.
    Microphones { subtype: u32 },
}

/// An accessory to put in a port, with its adapter's capture device when it
/// has microphones.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    accessory: &'static Accessory,
    mic: String,
}

impl Accessory {
    fn plays(&self, title: &str) -> bool {
        title_uses(title, self.games)
    }

    fn with_mic(&'static self, mic: &str) -> Found {
        Found {
            accessory: self,
            mic: mic.to_string(),
        }
    }

    /// The accessory a port holds, when it holds exactly what Irori writes
    /// for it: a setup the user changed is theirs.
    fn set_up_by_irori(pairs: &[(String, String)]) -> Option<&'static Self> {
        let mut pairs = pairs.to_vec();
        pairs.sort();
        ACCESSORIES.iter().find(|accessory| {
            let mic = pairs
                .iter()
                .find(|(k, _)| *k == format!("{}_player1_device_name", accessory.kind))
                .map_or("", |(_, v)| v);
            let mut settings = accessory.with_mic(mic).settings();
            settings.sort();
            settings == pairs
        })
    }
}

impl Found {
    fn settings(&self) -> Vec<(String, String)> {
        let kind = self.accessory.kind;
        let mut settings = vec![("Type".to_string(), kind.to_string())];
        match self.accessory.setup {
            Setup::Buttons { players, buttons } => {
                let count = buttons.len() as u32;
                for player in 0..players {
                    for (name, button) in buttons.iter().zip(player * count..) {
                        for sdl in 0..SDL_INDICES {
                            settings.push((
                                format!("{kind}_{name}{}", player + 1),
                                format!("SDL-{sdl}/JoyButton{button}"),
                            ));
                        }
                    }
                }
            }
            // Both players on the adapter's one device: on SingStar's stereo
            // adapter PCSX2 then reads player 1 from the left channel and
            // player 2 from the right; single-mic subtypes read player 1.
            Setup::Microphones { subtype } => settings.extend([
                (format!("{kind}_subtype"), subtype.to_string()),
                (format!("{kind}_player1_device_name"), self.mic.clone()),
                (format!("{kind}_player2_device_name"), self.mic.clone()),
            ]),
        }
        settings
    }
}

/// Whether the game `title` has one of the `games` in its name.
fn title_uses(title: &str, games: &[&str]) -> bool {
    let title = normalise(title);
    games.iter().any(|game| title.contains(&normalise(game)))
}

/// Put the accessories plugged into this computer that the game `title`
/// uses into free USB ports of the PCSX2 settings file `ini`, and clear the
/// ports Irori set up for ones unplugged since or not used by this game.
/// Guitars take controller ports 1 and 2 the same way, the user's own ports
/// kept beside `ini` meanwhile.
/// Blocking: lists USB and audio devices and writes the files.
pub(crate) fn configure(ini: &Path, title: &str) -> Result<()> {
    let devices: Vec<(u16, u16, Option<String>)> = nusb::list_devices()
        .wait()
        .context("listing USB devices")?
        .map(|d| {
            (
                d.vendor_id(),
                d.product_id(),
                d.product_string().map(str::to_string),
            )
        })
        .collect();
    // What stays in its port, even when its microphone isn't found: a port is
    // cleared only once its adapter is gone or another game starts.
    let mut keep = Vec::new();
    let mut found = Vec::new();
    for accessory in ACCESSORIES.iter().filter(|a| a.plays(title)) {
        let Some((vendor, id, product)) = devices
            .iter()
            .find(|(v, p, _)| accessory.usb.contains(&(*v, *p)))
        else {
            continue;
        };
        keep.push(accessory);
        match accessory.setup {
            Setup::Buttons { .. } => found.push(accessory.with_mic("")),
            Setup::Microphones { .. } => {
                let inputs = audio_inputs().context("listing microphones")?;
                match pick_mic(&inputs, (*vendor, *id), product.as_deref()) {
                    Some(mic) => found.push(accessory.with_mic(mic)),
                    None => tracing::warn!(
                        "USB microphone {product:?} is plugged in but no capture device matches it: {inputs:?}"
                    ),
                }
            }
        }
    }
    let guitars = if title_uses(title, guitar::GAMES) {
        devices
            .iter()
            .filter(|(v, p, _)| guitar::USB.contains(&(*v, *p)))
            .count()
    } else {
        0
    };
    // A file that exists but can't be read must not be replaced by a new one.
    let text = read_or_empty(ini)?;
    let backup_file = ini.with_file_name("irori-pads-backup.ini");
    let backup = read_or_empty(&backup_file)?;
    let mut new_text = assign(&text, &keep, &found);
    let swap = guitar::assign(new_text.as_deref().unwrap_or(&text), &backup, guitars);
    new_text = swap.text.or(new_text);
    // The user's ports are saved before they are replaced, and the copy
    // dropped only once they are back.
    if let guitar::Backup::Save(saved) = &swap.backup {
        irori_core::json_store::write_bytes(&backup_file, saved.as_bytes())
            .with_context(|| format!("writing {}", backup_file.display()))?;
    }
    if let Some(new_text) = new_text {
        if let Some(dir) = ini.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        irori_core::json_store::write_bytes(ini, new_text.as_bytes())
            .with_context(|| format!("writing {}", ini.display()))?;
    }
    if swap.backup == guitar::Backup::Remove {
        std::fs::remove_file(&backup_file)
            .with_context(|| format!("removing {}", backup_file.display()))?;
    }
    Ok(())
}

fn read_or_empty(path: &Path) -> Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// The capture device of the USB adapter `usb` named `product`: the one the
/// system ties to its USB IDs, else the one whose name or ID contains it.
fn pick_mic<'a>(
    inputs: &'a [AudioInput],
    usb: (u16, u16),
    product: Option<&str>,
) -> Option<&'a str> {
    inputs
        .iter()
        .find(|i| i.usb == Some(usb))
        .or_else(|| {
            let product = normalise(product?);
            if product.is_empty() {
                return None;
            }
            inputs.iter().find(|i| {
                normalise(&i.name).contains(&product) || normalise(&i.id).contains(&product)
            })
        })
        .map(|i| i.id.as_str())
}

/// Lowercase ASCII letters and digits, so `USB MIC` matches `usb_mic`,
/// `USBMIC` and `usb-mic`.
fn normalise(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// `text` with the ports Irori set up for an accessory not in `keep`
/// cleared, and each accessory in `found` PCSX2 doesn't have yet in a free
/// port; `None` when nothing changes.
fn assign(text: &str, keep: &[&Accessory], found: &[Found]) -> Option<String> {
    // PCSX2 resets a file without its settings version to defaults and runs
    // its setup wizard, so wait until it has written the file itself.
    crate::cheevos::ini_value(text, "UI", "SettingsVersion")?;
    let mut text = text.to_string();
    let mut changed = false;
    for port in PORTS {
        if Accessory::set_up_by_irori(&section(&text, port))
            .is_some_and(|accessory| !keep.contains(&accessory))
        {
            text = replace_section(&text, port, &[("Type".into(), "None".into())]);
            changed = true;
        }
    }
    for found in found {
        let kind = found.accessory.kind;
        let types = PORTS.map(|port| {
            crate::cheevos::ini_value(&text, port, "Type")
                .unwrap_or("None")
                .to_string()
        });
        if types.iter().any(|t| t == kind) {
            continue;
        }
        let Some(port) = PORTS
            .iter()
            .zip(&types)
            .find(|(_, t)| t.is_empty() || t.eq_ignore_ascii_case("None"))
            .map(|(port, _)| *port)
        else {
            tracing::warn!("PCSX2's USB ports are both in use; {kind} left out");
            continue;
        };
        text = replace_section(&text, port, &found.settings());
        changed = true;
    }
    changed.then_some(text)
}

/// The `key = value` lines of `[name]` in `text`, in order.
fn section(text: &str, name: &str) -> Vec<(String, String)> {
    let header = format!("[{name}]");
    text.lines()
        .skip_while(|l| l.trim() != header)
        .skip(1)
        .take_while(|l| !l.trim_start().starts_with('['))
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

/// `text` with `[section]` holding only `pairs` (a key may repeat: PCSX2
/// reads each line of a binding), every other section kept.
fn replace_section(text: &str, section: &str, pairs: &[(String, String)]) -> String {
    let header = format!("[{section}]");
    let body =
        || std::iter::once(header.clone()).chain(pairs.iter().map(|(k, v)| format!("{k} = {v}")));
    let mut out: Vec<String> = Vec::new();
    let mut inside = false;
    let mut written = false;
    for line in text.lines() {
        if line.trim_start().starts_with('[') {
            let was_inside = inside;
            inside = line.trim() == header;
            if inside {
                if !written {
                    out.extend(body());
                    written = true;
                }
                continue;
            }
            if was_inside {
                out.push(String::new());
            }
        }
        if !inside {
            out.push(line.to_string());
        }
    }
    if !written {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.extend(body());
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PCSX2.ini as PCSX2 starts it.
    const NEW: &str = "[UI]\nSettingsVersion = 1\n";

    const BUZZ: &Accessory = &ACCESSORIES[0];
    const SINGSTAR: &Accessory = &ACCESSORIES[1];

    fn buzz() -> Found {
        BUZZ.with_mic("")
    }

    fn singstar() -> Found {
        SINGSTAR.with_mic("alsa_input.usb-mic")
    }

    #[test]
    fn accessories_are_for_the_games_named_after_them() {
        assert!(BUZZ.plays("Buzz! The Big Quiz"));
        assert!(BUZZ.plays("buzz junior: jungle party"));
        assert!(SINGSTAR.plays("SingStar Pop"));
        assert!(SINGSTAR.plays("Sing Star '80s"));
        assert!(!BUZZ.plays("SingStar Pop"));
        assert!(!SINGSTAR.plays("Gran Turismo 4"));
        assert!(ACCESSORIES[2].plays("Rock Band 2"));
    }

    #[test]
    fn buzz_buttons_follow_the_dongle_report_on_every_sdl_index() {
        let settings = buzz().settings();
        let values = |key: &str| -> Vec<&str> {
            settings
                .iter()
                .filter(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
                .collect()
        };
        assert_eq!(values("Type"), ["BuzzDevice"]);
        assert_eq!(
            values("BuzzDevice_Red1"),
            [
                "SDL-0/JoyButton0",
                "SDL-1/JoyButton0",
                "SDL-2/JoyButton0",
                "SDL-3/JoyButton0"
            ]
        );
        assert_eq!(values("BuzzDevice_Blue1")[0], "SDL-0/JoyButton4");
        assert_eq!(values("BuzzDevice_Red2")[0], "SDL-0/JoyButton5");
        assert_eq!(values("BuzzDevice_Blue4")[3], "SDL-3/JoyButton19");
    }

    #[test]
    fn accessories_take_free_ports_and_keep_the_users() {
        let text = "[UI]\nSettingsVersion = 1\n\n[EmuCore]\nFoo = 1\n\n[USB1]\nType = None\nstale = 1\n\n[USB2]\nType = Pad\nPad_x = y\n";
        let out = assign(text, &[SINGSTAR], &[singstar()]).unwrap();
        assert!(out.contains("[EmuCore]\nFoo = 1\n\n[USB1]\nType = singstar\n"));
        assert!(out.contains("singstar_player1_device_name = alsa_input.usb-mic\n"));
        assert!(out.contains("singstar_player2_device_name = alsa_input.usb-mic\n"));
        assert!(!out.contains("stale"));
        assert!(out.ends_with("\n\n[USB2]\nType = Pad\nPad_x = y\n"));
        // Already there: nothing to change.
        assert_eq!(assign(&out, &[SINGSTAR], &[singstar()]), None);
        // Both ports taken: the user's setup stays.
        assert_eq!(assign(&out, &[SINGSTAR, BUZZ], &[buzz()]), None);
    }

    #[test]
    fn accessories_fill_a_new_file_in_port_order() {
        let out = assign(NEW, &[BUZZ, SINGSTAR], &[buzz(), singstar()]).unwrap();
        assert!(out.starts_with("[UI]\nSettingsVersion = 1\n\n[USB1]\nType = BuzzDevice\n"));
        assert!(out.contains("\n\n[USB2]\nType = singstar\n"));
        assert_eq!(out.matches("BuzzDevice_Yellow3 = ").count(), 4);
    }

    #[test]
    fn a_file_pcsx2_has_not_set_up_is_left_alone() {
        let found = [buzz()];
        assert_eq!(assign("", &[BUZZ], &found), None);
        assert_eq!(assign("[EmuCore]\nFoo = 1\n", &[BUZZ], &found), None);
    }

    #[test]
    fn unplugged_accessories_free_only_the_ports_irori_set_up() {
        let both = assign(NEW, &[BUZZ, SINGSTAR], &[buzz(), singstar()]).unwrap();
        // Still plugged in: nothing to change.
        assert_eq!(assign(&both, &[BUZZ, SINGSTAR], &[]), None);
        // The Buzz! dongle unplugged or a SingStar game started: its port is
        // free, the mics stay.
        let out = assign(&both, &[SINGSTAR], &[]).unwrap();
        assert!(out.contains("\n[USB1]\nType = None\n\n[USB2]\nType = singstar\n"));
        assert!(!out.contains("BuzzDevice"));
        // Everything unplugged.
        let out = assign(&out, &[], &[]).unwrap();
        assert_eq!(
            out,
            format!("{NEW}\n[USB1]\nType = None\n\n[USB2]\nType = None\n")
        );
        // A Buzz! the user mapped to their keyboard, and mics with their own
        // latency, are theirs even without the hardware.
        let users = "[UI]\nSettingsVersion = 1\n[USB1]\nType = BuzzDevice\nBuzzDevice_Red1 = Keyboard/Q\n\n\
            [USB2]\nType = singstar\nsingstar_subtype = 0\n\
            singstar_player1_device_name = a\nsingstar_player2_device_name = a\n\
            singstar_input_latency = 50\n";
        assert_eq!(assign(users, &[], &[]), None);
    }

    #[test]
    fn the_mic_is_found_by_usb_ids_then_by_name() {
        let input = |id: &str, name: &str, usb| AudioInput {
            id: id.into(),
            name: name.into(),
            usb,
        };
        let inputs = [
            input("webcam", "Webcam Microphone", Some((0x046d, 0x0825))),
            input("ss", "Microphone (USBMIC Serial# 0410)", None),
        ];
        assert_eq!(
            pick_mic(&inputs, SINGSTAR.usb[0], Some("USBMIC Serial# 0410")),
            Some("ss")
        );
        assert_eq!(pick_mic(&inputs, SINGSTAR.usb[0], None), None);
        assert_eq!(pick_mic(&inputs, SINGSTAR.usb[0], Some(" # ")), None);
        let tagged = [input("by-id", "Something else", Some(SINGSTAR.usb[1]))];
        assert_eq!(
            pick_mic(&tagged, SINGSTAR.usb[1], Some("USBMIC")),
            Some("by-id")
        );
        // Linux names the source after the adapter with its spaces replaced.
        let pulse = [input(
            "alsa_input.usb-Nam_Tai_USB_MIC-00.analog-stereo",
            "Analog Stereo",
            None,
        )];
        assert_eq!(
            pick_mic(&pulse, SINGSTAR.usb[0], Some("USB MIC")),
            Some("alsa_input.usb-Nam_Tai_USB_MIC-00.analog-stereo")
        );
    }
}
