//! The PDP Riffmaster guitar for PS2 Guitar Hero. The game reads it as a
//! controller in port 1 (a second guitar in port 2), not as a USB accessory,
//! so while guitars are plugged in and a Guitar Hero game starts, `[Pad1]`
//! (and `[Pad2]`) hold the guitars and the user's own sections are kept in a
//! file beside the settings. Any other game puts them back. A pad that is
//! already a guitar is the user's own.

use super::{replace_section, section};

/// The Riffmaster for PS5 in its PS4/PS5 mode, the only one checked.
pub(super) const USB: &[(u16, u16)] = &[(0x0e6f, 0x0249)];
/// Other games with guitars haven't been checked against this mapping.
pub(super) const GAMES: &[&str] = &["Guitar Hero"];
/// The controller ports a guitar can take, in order. The guitar in the Nth
/// takes SDL number N, taking the guitars to be the first controllers SDL
/// lists; which guitar is which doesn't matter.
const PADS: [&str; 2] = ["Pad1", "Pad2"];

/// The guitar's controls as SDL names them for it, as PCSX2 recorded them.
const BINDINGS: &[(&str, &str)] = &[
    ("Up", "DPadUp"),
    ("Down", "DPadDown"),
    ("Select", "Back"),
    ("Start", "Start"),
    ("Green", "+RightTrigger"),
    ("Red", "FaceEast"),
    ("Yellow", "FaceNorth"),
    ("Blue", "FaceSouth"),
    ("Orange", "FaceWest"),
    ("Whammy", "-LeftY"),
    ("Tilt", "+LeftTrigger"),
];

type Pairs = Vec<(String, String)>;

/// What to do with the file holding the user's pads.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum Backup {
    #[default]
    Keep,
    /// The file's new contents.
    Save(String),
    Remove,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Swap {
    /// The settings file with the pads changed; `None` when nothing changes.
    pub text: Option<String>,
    pub backup: Backup,
}

/// A guitar's pad, its controls on SDL number `sdl`.
fn settings(sdl: usize) -> Pairs {
    let mut settings = vec![("Type".to_string(), "Guitar".to_string())];
    settings.extend(
        BINDINGS
            .iter()
            .map(|(key, binding)| (key.to_string(), format!("SDL-{sdl}/{binding}"))),
    );
    settings
}

fn has_section(text: &str, name: &str) -> bool {
    let header = format!("[{name}]");
    text.lines().any(|l| l.trim() == header)
}

/// Put a guitar in each of the first `guitars` pads of `text` (the guitars
/// plugged in while a Guitar Hero game starts), keeping the user's sections in
/// `backup`'s file; the other pads get the sections in `backup` back where
/// Irori's guitar still is.
pub(super) fn assign(text: &str, backup: &str, guitars: usize) -> Swap {
    // As for the USB ports: wait until PCSX2 has written the file itself.
    if crate::cheevos::ini_value(text, "UI", "SettingsVersion").is_none() {
        return Swap::default();
    }
    let mut out = text.to_string();
    let mut saved = String::new();
    let mut backup_changed = false;
    for (sdl, pad) in PADS.iter().enumerate() {
        let current = section(&out, pad);
        let kept = has_section(backup, pad).then(|| section(backup, pad));
        if sdl < guitars {
            let is_guitar = current
                .iter()
                .any(|(k, v)| k == "Type" && v.eq_ignore_ascii_case("Guitar"));
            if is_guitar {
                if let Some(kept) = kept {
                    saved = replace_section(&saved, pad, &kept);
                }
                continue;
            }
            saved = replace_section(&saved, pad, &current);
            out = replace_section(&out, pad, &settings(sdl));
            backup_changed = true;
        } else if let Some(kept) = kept {
            // A guitar mapping the user changed since is theirs now.
            if settings(sdl).iter().all(|pair| current.contains(pair)) {
                out = replace_section(&out, pad, &kept);
            }
            backup_changed = true;
        }
    }
    let backup = if saved.is_empty() {
        if backup.is_empty() {
            Backup::Keep
        } else {
            Backup::Remove
        }
    } else if backup_changed {
        Backup::Save(saved)
    } else {
        Backup::Keep
    };
    Swap {
        text: (out != text).then_some(out),
        backup,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcsx2_usb::title_uses;

    const USERS: &str = "[UI]\nSettingsVersion = 1\n\n[Pad1]\nType = DualShock2\nCross = Keyboard/X\nCross = SDL-0/FaceSouth\n\n[Pad2]\nType = DualShock2\nCross = SDL-1/FaceSouth\n\n[Pad3]\nType = None\n";

    /// The settings and backup after `guitars` guitars start a game.
    fn plugged_in(text: &str, guitars: usize) -> (String, String) {
        let swap = assign(text, "", guitars);
        let Backup::Save(backup) = swap.backup else {
            panic!("the user's pads were not saved");
        };
        (swap.text.expect("pads unchanged"), backup)
    }

    #[test]
    fn guitar_hero_games_only() {
        assert!(title_uses("Guitar Hero III: Legends of Rock", GAMES));
        assert!(!title_uses("Rock Band 2", GAMES));
        assert!(!title_uses("Gran Turismo 4", GAMES));
    }

    #[test]
    fn one_guitar_takes_port_1_on_sdl_0_and_the_users_is_saved() {
        let (out, backup) = plugged_in(USERS, 1);
        assert!(out.contains("[Pad1]\nType = Guitar\n"));
        assert!(out.contains("Green = SDL-0/+RightTrigger\n"));
        assert!(!out.contains("SDL-1/+RightTrigger"));
        assert!(!out.contains("Cross = Keyboard/X"));
        assert!(out.contains("[Pad2]\nType = DualShock2\nCross = SDL-1/FaceSouth\n"));
        assert_eq!(
            backup,
            "[Pad1]\nType = DualShock2\nCross = Keyboard/X\nCross = SDL-0/FaceSouth\n"
        );
    }

    #[test]
    fn two_guitars_take_ports_1_and_2_on_sdl_0_and_1() {
        let (out, backup) = plugged_in(USERS, 2);
        assert!(out.contains("Green = SDL-0/+RightTrigger\n"));
        assert!(out.contains("Green = SDL-1/+RightTrigger\n"));
        assert!(!out.contains("Cross"));
        assert!(out.ends_with("\n[Pad3]\nType = None\n"));
        assert!(backup.contains("[Pad1]\nType = DualShock2\n"));
        assert!(backup.contains("[Pad2]\nType = DualShock2\n"));
        // More than two guitars still only fill the two ports.
        assert_eq!(plugged_in(USERS, 3).0, out);
    }

    #[test]
    fn the_users_pads_come_back_once_the_guitars_are_not_wanted() {
        let (out, backup) = plugged_in(USERS, 2);
        // The guitars are still there for the next Guitar Hero game.
        assert_eq!(assign(&out, &backup, 2), Swap::default());
        let swap = assign(&out, &backup, 0);
        assert_eq!(swap.backup, Backup::Remove);
        assert_eq!(swap.text.as_deref(), Some(USERS));
    }

    #[test]
    fn a_guitar_unplugged_gives_back_port_2_only() {
        let (out, backup) = plugged_in(USERS, 2);
        let swap = assign(&out, &backup, 1);
        let out = swap.text.unwrap();
        assert_eq!(section(&out, "Pad2"), section(USERS, "Pad2"));
        assert_eq!(section(&out, "Pad1"), settings(0));
        let Backup::Save(kept) = swap.backup else {
            panic!("port 1's copy was dropped");
        };
        assert!(kept.contains("[Pad1]") && !kept.contains("[Pad2]"));
        assert_eq!(assign(&out, &kept, 1), Swap::default());
    }

    #[test]
    fn a_guitar_the_user_mapped_is_theirs() {
        let users = "[UI]\nSettingsVersion = 1\n\n[Pad1]\nType = Guitar\nGreen = SDL-0/FaceSouth\n";
        assert_eq!(assign(users, "", 1), Swap::default());
        // Irori's guitar the user then changed: nothing is put back over it,
        // and the stale copy goes.
        let (out, backup) = plugged_in(USERS, 1);
        let edited = out.replace("Green = SDL-0/+RightTrigger", "Green = SDL-0/FaceSouth");
        let swap = assign(&edited, &backup, 0);
        assert_eq!(swap.text, None);
        assert_eq!(swap.backup, Backup::Remove);
    }

    #[test]
    fn other_games_leave_pads_alone_that_irori_did_not_swap() {
        assert_eq!(assign(USERS, "", 0), Swap::default());
    }

    #[test]
    fn a_file_pcsx2_has_not_set_up_is_left_alone() {
        assert_eq!(assign("", "", 1), Swap::default());
        assert_eq!(
            assign("[Pad1]\nType = DualShock2\n", "", 1),
            Swap::default()
        );
    }
}
