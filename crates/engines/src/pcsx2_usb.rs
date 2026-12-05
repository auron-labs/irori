//! Setting up the USB accessories PS2 games use in PCSX2: Buzz! buzzers and
//! SingStar microphones. At launch Irori looks for their USB adapters and,
//! for one PCSX2 doesn't have yet, puts it in a free `[USB1]`/`[USB2]` port
//! of `inis/PCSX2.ini` with its buttons or microphones bound. Ports the user
//! already filled are kept.

use std::path::Path;

use anyhow::{Context as _, Result};
use nusb::MaybeFuture as _;

#[cfg(target_os = "macos")]
mod core_audio;
#[cfg(target_os = "linux")]
mod pulse;
#[cfg(windows)]
mod wasapi;

#[cfg(target_os = "macos")]
use core_audio::audio_inputs;
#[cfg(target_os = "linux")]
use pulse::audio_inputs;
#[cfg(windows)]
use wasapi::audio_inputs;

/// Buzz! dongles (USB vendor and product IDs): wired, then wireless.
const BUZZ: [(u16, u16); 2] = [(0x054c, 0x0002), (0x054c, 0x1000)];
/// SingStar's microphone adapters.
const SINGSTAR: [(u16, u16); 2] = [(0x1415, 0x0000), (0x1415, 0x0020)];
const PORTS: [&str; 2] = ["USB1", "USB2"];
/// PCSX2's names for the device types.
const BUZZ_KIND: &str = "BuzzDevice";
const SINGSTAR_KIND: &str = "singstar";
/// The Buzz! dongle's buttons in its report's order, per player.
const BUZZ_COLOURS: [&str; 5] = ["Red", "Yellow", "Green", "Orange", "Blue"];
/// SDL numbers controllers in an order Irori can't predict, so the dongle's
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum Accessory {
    Buzz,
    /// With the adapter's capture device.
    SingStar {
        mic: String,
    },
}

impl Accessory {
    /// PCSX2's name for the device type.
    fn kind(&self) -> &'static str {
        match self {
            Self::Buzz => BUZZ_KIND,
            Self::SingStar { .. } => SINGSTAR_KIND,
        }
    }

    /// The accessory a port holds, when it holds exactly what Irori writes
    /// for it: a setup the user changed is theirs.
    fn set_up_by_irori(pairs: &[(String, String)]) -> Option<Self> {
        let mic = pairs
            .iter()
            .find(|(k, _)| k == "singstar_player1_device_name")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let mut pairs = pairs.to_vec();
        pairs.sort();
        [Self::Buzz, Self::SingStar { mic }]
            .into_iter()
            .find(|accessory| {
                let mut settings = accessory.settings();
                settings.sort();
                settings == pairs
            })
    }

    fn settings(&self) -> Vec<(String, String)> {
        let kind = self.kind();
        let mut settings = vec![("Type".to_string(), kind.to_string())];
        match self {
            Self::Buzz => {
                for player in 0..4u32 {
                    for (colour, button) in BUZZ_COLOURS.iter().zip(player * 5..) {
                        for sdl in 0..SDL_INDICES {
                            settings.push((
                                format!("{kind}_{colour}{}", player + 1),
                                format!("SDL-{sdl}/JoyButton{button}"),
                            ));
                        }
                    }
                }
            }
            // Both players on the adapter's one stereo device: PCSX2 then
            // reads player 1 from the left channel and player 2 from the right.
            Self::SingStar { mic } => settings.extend([
                (format!("{kind}_subtype"), "0".into()),
                (format!("{kind}_player1_device_name"), mic.clone()),
                (format!("{kind}_player2_device_name"), mic.clone()),
            ]),
        }
        settings
    }
}

/// Put the Buzz! and SingStar adapters plugged into this computer into free
/// USB ports of the PCSX2 settings file `ini`, and clear the ports Irori set
/// up for ones unplugged since. Blocking: lists USB and audio devices and
/// writes the file.
pub(crate) fn configure(ini: &Path) -> Result<()> {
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
    // What is plugged in, even when its microphone isn't found: a port is
    // cleared only once its adapter is gone.
    let mut plugged = Vec::new();
    let mut found = Vec::new();
    if devices.iter().any(|(v, p, _)| BUZZ.contains(&(*v, *p))) {
        plugged.push(BUZZ_KIND);
        found.push(Accessory::Buzz);
    }
    if let Some((vendor, id, product)) = devices
        .iter()
        .find(|(v, p, _)| SINGSTAR.contains(&(*v, *p)))
    {
        plugged.push(SINGSTAR_KIND);
        let inputs = audio_inputs().context("listing microphones")?;
        match pick_mic(&inputs, (*vendor, *id), product.as_deref()) {
            Some(mic) => found.push(Accessory::SingStar {
                mic: mic.to_string(),
            }),
            None => tracing::warn!(
                "SingStar adapter {product:?} is plugged in but no microphone matches it: {inputs:?}"
            ),
        }
    }
    // A file that exists but can't be read must not be replaced by a new one.
    let text = match std::fs::read_to_string(ini) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", ini.display())),
    };
    let Some(text) = assign(&text, &plugged, &found) else {
        return Ok(());
    };
    if let Some(dir) = ini.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    irori_core::json_store::write_bytes(ini, text.as_bytes())
        .with_context(|| format!("writing {}", ini.display()))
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

/// `text` with the ports Irori set up for an accessory not in `plugged`
/// cleared, and each accessory in `found` PCSX2 doesn't have yet in a free
/// port; `None` when nothing changes.
fn assign(text: &str, plugged: &[&str], found: &[Accessory]) -> Option<String> {
    // PCSX2 resets a file without its settings version to defaults and runs
    // its setup wizard, so wait until it has written the file itself.
    crate::cheevos::ini_value(text, "UI", "SettingsVersion")?;
    let mut text = text.to_string();
    let mut changed = false;
    for port in PORTS {
        if Accessory::set_up_by_irori(&section(&text, port))
            .is_some_and(|accessory| !plugged.contains(&accessory.kind()))
        {
            text = replace_section(&text, port, &[("Type".into(), "None".into())]);
            changed = true;
        }
    }
    for accessory in found {
        let types = PORTS.map(|port| {
            crate::cheevos::ini_value(&text, port, "Type")
                .unwrap_or("None")
                .to_string()
        });
        if types.iter().any(|t| t == accessory.kind()) {
            continue;
        }
        let Some(port) = PORTS
            .iter()
            .zip(&types)
            .find(|(_, t)| t.is_empty() || t.eq_ignore_ascii_case("None"))
            .map(|(port, _)| *port)
        else {
            tracing::warn!(
                "PCSX2's USB ports are both in use; {} left out",
                accessory.kind()
            );
            continue;
        };
        text = replace_section(&text, port, &accessory.settings());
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

    fn singstar() -> Accessory {
        Accessory::SingStar {
            mic: "alsa_input.usb-mic".into(),
        }
    }

    #[test]
    fn buzz_buttons_follow_the_dongle_report_on_every_sdl_index() {
        let settings = Accessory::Buzz.settings();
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
        let out = assign(text, &[SINGSTAR_KIND], &[singstar()]).unwrap();
        assert!(out.contains("[EmuCore]\nFoo = 1\n\n[USB1]\nType = singstar\n"));
        assert!(out.contains("singstar_player1_device_name = alsa_input.usb-mic\n"));
        assert!(out.contains("singstar_player2_device_name = alsa_input.usb-mic\n"));
        assert!(!out.contains("stale"));
        assert!(out.ends_with("\n\n[USB2]\nType = Pad\nPad_x = y\n"));
        // Already there: nothing to change.
        assert_eq!(assign(&out, &[SINGSTAR_KIND], &[singstar()]), None);
        // Both ports taken: the user's setup stays.
        assert_eq!(
            assign(&out, &[SINGSTAR_KIND, BUZZ_KIND], &[Accessory::Buzz]),
            None
        );
    }

    #[test]
    fn accessories_fill_a_new_file_in_port_order() {
        let out = assign(
            NEW,
            &[BUZZ_KIND, SINGSTAR_KIND],
            &[Accessory::Buzz, singstar()],
        )
        .unwrap();
        assert!(out.starts_with("[UI]\nSettingsVersion = 1\n\n[USB1]\nType = BuzzDevice\n"));
        assert!(out.contains("\n\n[USB2]\nType = singstar\n"));
        assert_eq!(out.matches("BuzzDevice_Yellow3 = ").count(), 4);
    }

    #[test]
    fn a_file_pcsx2_has_not_set_up_is_left_alone() {
        let found = [Accessory::Buzz];
        assert_eq!(assign("", &[BUZZ_KIND], &found), None);
        assert_eq!(assign("[EmuCore]\nFoo = 1\n", &[BUZZ_KIND], &found), None);
    }

    #[test]
    fn unplugged_accessories_free_only_the_ports_irori_set_up() {
        let both = assign(
            NEW,
            &[BUZZ_KIND, SINGSTAR_KIND],
            &[Accessory::Buzz, singstar()],
        )
        .unwrap();
        // Still plugged in: nothing to change.
        assert_eq!(assign(&both, &[BUZZ_KIND, SINGSTAR_KIND], &[]), None);
        // The Buzz! dongle unplugged: its port is free, the mics stay.
        let out = assign(&both, &[SINGSTAR_KIND], &[]).unwrap();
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
            pick_mic(&inputs, SINGSTAR[0], Some("USBMIC Serial# 0410")),
            Some("ss")
        );
        assert_eq!(pick_mic(&inputs, SINGSTAR[0], None), None);
        assert_eq!(pick_mic(&inputs, SINGSTAR[0], Some(" # ")), None);
        let tagged = [input("by-id", "Something else", Some(SINGSTAR[1]))];
        assert_eq!(
            pick_mic(&tagged, SINGSTAR[1], Some("USBMIC")),
            Some("by-id")
        );
        // Linux names the source after the adapter with its spaces replaced.
        let pulse = [input(
            "alsa_input.usb-Nam_Tai_USB_MIC-00.analog-stereo",
            "Analog Stereo",
            None,
        )];
        assert_eq!(
            pick_mic(&pulse, SINGSTAR[0], Some("USB MIC")),
            Some("alsa_input.usb-Nam_Tai_USB_MIC-00.analog-stereo")
        );
    }
}
