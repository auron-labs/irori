//! The PDP Riffmaster guitar for PS2 Guitar Hero. The game reads it as a
//! controller in port 1, not as a USB accessory, so while the guitar is
//! plugged in and a Guitar Hero game starts, `[Pad1]` holds the guitar and the
//! user's own `[Pad1]` is kept in a file beside the settings. Any other game
//! puts it back. A `[Pad1]` that is already a guitar is the user's own.

use super::{SDL_INDICES, replace_section, section};

/// The Riffmaster for PS5 in its PS4/PS5 mode, the only one checked.
pub(super) const USB: &[(u16, u16)] = &[(0x0e6f, 0x0249)];
/// Other games with guitars haven't been checked against this mapping.
pub(super) const GAMES: &[&str] = &["Guitar Hero"];
const PAD: &str = "Pad1";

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

/// What to do with the file holding the user's `[Pad1]`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum Backup {
    #[default]
    Keep,
    Save(String),
    Remove,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Swap {
    /// The settings file with `[Pad1]` changed; `None` when nothing changes.
    pub text: Option<String>,
    pub backup: Backup,
}

/// Every control on each of the first SDL numbers, as the guitar's number
/// isn't known beforehand.
fn settings() -> Vec<(String, String)> {
    let mut settings = vec![("Type".to_string(), "Guitar".to_string())];
    for (key, binding) in BINDINGS {
        for sdl in 0..SDL_INDICES {
            settings.push((key.to_string(), format!("SDL-{sdl}/{binding}")));
        }
    }
    settings
}

/// Put the guitar in `[Pad1]` of `text` when `wanted` (a Guitar Hero game and
/// the guitar plugged in), keeping the user's section in `backup`'s file;
/// otherwise put the section in `backup` back where Irori's guitar still is.
pub(super) fn assign(text: &str, backup: Option<&str>, wanted: bool) -> Swap {
    // As for the USB ports: wait until PCSX2 has written the file itself.
    if crate::cheevos::ini_value(text, "UI", "SettingsVersion").is_none() {
        return Swap::default();
    }
    let current = section(text, PAD);
    if wanted {
        let is_guitar = current
            .iter()
            .any(|(k, v)| k == "Type" && v.eq_ignore_ascii_case("Guitar"));
        if is_guitar {
            return Swap::default();
        }
        return Swap {
            text: Some(replace_section(text, PAD, &settings())),
            backup: Backup::Save(replace_section("", PAD, &current)),
        };
    }
    let Some(backup) = backup else {
        return Swap::default();
    };
    // A guitar mapping the user changed since is theirs now.
    let untouched = settings().iter().all(|pair| current.contains(pair));
    Swap {
        text: untouched.then(|| replace_section(text, PAD, &section(backup, PAD))),
        backup: Backup::Remove,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcsx2_usb::title_uses;

    const USERS: &str = "[UI]\nSettingsVersion = 1\n\n[Pad1]\nType = DualShock2\nCross = Keyboard/X\nCross = SDL-0/FaceSouth\n\n[Pad2]\nType = None\n";

    fn plugged_in(text: &str) -> (String, String) {
        let swap = assign(text, None, true);
        let Backup::Save(backup) = swap.backup else {
            panic!("the user's [Pad1] was not saved");
        };
        (swap.text.expect("[Pad1] unchanged"), backup)
    }

    #[test]
    fn guitar_hero_games_only() {
        assert!(title_uses("Guitar Hero III: Legends of Rock", GAMES));
        assert!(!title_uses("Rock Band 2", GAMES));
        assert!(!title_uses("Gran Turismo 4", GAMES));
    }

    #[test]
    fn the_guitar_takes_port_1_on_every_sdl_number_and_the_users_is_saved() {
        let (out, backup) = plugged_in(USERS);
        assert!(out.contains("[Pad1]\nType = Guitar\n"));
        assert!(out.contains("Green = SDL-0/+RightTrigger\n"));
        assert!(out.contains("Tilt = SDL-3/+LeftTrigger\n"));
        assert!(!out.contains("Cross"));
        assert!(out.ends_with("\n[Pad2]\nType = None\n"));
        assert_eq!(
            backup,
            "[Pad1]\nType = DualShock2\nCross = Keyboard/X\nCross = SDL-0/FaceSouth\n"
        );
    }

    #[test]
    fn the_users_pad_comes_back_once_the_guitar_is_not_wanted() {
        let (out, backup) = plugged_in(USERS);
        // The guitar is still there for the next Guitar Hero game.
        assert_eq!(assign(&out, Some(&backup), true), Swap::default());
        let swap = assign(&out, Some(&backup), false);
        assert_eq!(swap.backup, Backup::Remove);
        let restored = swap.text.unwrap();
        assert_eq!(section(&restored, "Pad1"), section(USERS, "Pad1"));
        assert_eq!(section(&restored, "Pad2"), section(USERS, "Pad2"));
    }

    #[test]
    fn a_guitar_the_user_mapped_is_theirs() {
        let users = "[UI]\nSettingsVersion = 1\n\n[Pad1]\nType = Guitar\nGreen = SDL-0/FaceSouth\n";
        assert_eq!(assign(users, None, true), Swap::default());
        // Irori's guitar the user then changed: nothing is put back over it,
        // and the stale copy goes.
        let (out, backup) = plugged_in(USERS);
        let edited = out.replace("Green = SDL-0/+RightTrigger", "Green = SDL-0/FaceSouth");
        let swap = assign(&edited, Some(&backup), false);
        assert_eq!(swap.text, None);
        assert_eq!(swap.backup, Backup::Remove);
    }

    #[test]
    fn other_games_leave_a_pad_alone_that_irori_did_not_swap() {
        assert_eq!(assign(USERS, None, false), Swap::default());
    }

    #[test]
    fn a_file_pcsx2_has_not_set_up_is_left_alone() {
        assert_eq!(assign("", None, true), Swap::default());
        assert_eq!(
            assign("[Pad1]\nType = DualShock2\n", None, true),
            Swap::default()
        );
    }
}
