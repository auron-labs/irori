//! Signing emulators in to RetroAchievements with the user's account, by
//! writing the settings each one documents for it:
//!
//! - RetroArch: `cheevos_*` in the `retroarch.cfg` Irori runs it with.
//! - PCSX2: `[Achievements]` in `inis/PCSX2.ini`, the token in
//!   `inis/secrets.ini`.
//! - PPSSPP: `[Achievements]` in `PSP/SYSTEM/ppsspp.ini`, the token in
//!   `ppsspp_retroachievements.dat` beside it.
//! - Dolphin: `[Achievements]` in `Config/RetroAchievements.ini`.
//! - DuckStation keeps its token encrypted with a key of this computer, so
//!   Irori only turns achievements on and the user signs in there.
//! - Flycast: `[achievements]` in `emu.cfg`.
//!
//! The token is the one RetroAchievements gives emulators at sign-in (not
//! the Web API key). Existing settings are kept; only these keys change.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use crate::discovery::Installation;
use crate::settings_files::{
    Roots, dolphin_config, duckstation_root, flycast_config, pcsx2_root, ppsspp_system,
};
use irori_core::json_store;

/// Engines Irori can sign in or turn achievements on for.
pub const SUPPORTED: [&str; 6] = [
    "retroarch",
    "pcsx2",
    "ppsspp",
    "dolphin",
    "duckstation",
    "flycast",
];

/// The account an emulator signs in with.
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub username: String,
    /// The emulators' token (`dorequest.php?r=login2`).
    pub token: String,
    /// Hardcore mode: no save states, rewinding or cheats.
    pub hardcore: bool,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("username", &self.username)
            .field("hardcore", &self.hardcore)
            .finish_non_exhaustive()
    }
}

/// Optional behaviour overrides when signing an emulator in to
/// RetroAchievements.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SignInOptions {
    /// Turn off the emulator's native RetroAchievements on-screen popups when
    /// true (default `false` leaves native notifications untouched).
    pub suppress_osd: bool,
}

/// What signing an engine in did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Signed in; the settings file written.
    SignedIn(PathBuf),
    /// Achievements turned on; the user signs in inside the emulator.
    Enabled(PathBuf),
}

/// Set `key = value` in `[section]` of an INI text, keeping everything
/// else; the section is added when missing.
pub fn set_ini(text: &str, section: &str, pairs: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let header = format!("[{section}]");
    let start = match lines.iter().position(|l| l.trim() == header) {
        Some(i) => i,
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(header);
            lines.len() - 1
        }
    };
    for (key, value) in pairs {
        let end = lines
            .get(start + 1..)
            .and_then(|rest| rest.iter().position(|l| l.trim_start().starts_with('[')))
            .map_or(lines.len(), |p| start + 1 + p);
        let line = format!("{key} = {value}");
        let found = lines.get(start + 1..end).and_then(|section_lines| {
            section_lines.iter().position(|l| {
                l.split_once('=')
                    .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
            })
        });
        match found {
            Some(i) => {
                if let Some(slot) = lines.get_mut(start + 1 + i) {
                    *slot = line;
                }
            }
            None => {
                // After the section's last setting, before blank lines.
                let mut at = end;
                while at > start + 1 && lines.get(at - 1).is_some_and(|prev| prev.trim().is_empty())
                {
                    at -= 1;
                }
                lines.insert(at, line);
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// The value of `key` in `[section]` of an INI text.
pub(crate) fn ini_value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let header = format!("[{section}]");
    text.lines()
        .skip_while(|l| l.trim() != header)
        .skip(1)
        .take_while(|l| !l.trim_start().starts_with('['))
        .find_map(|l| {
            let (k, v) = l.split_once('=')?;
            k.trim().eq_ignore_ascii_case(key).then(|| v.trim())
        })
}

/// Whether the standalone emulator `engine` has RetroAchievements hardcore
/// on in its own settings, which forbids loading save states.
pub fn hardcore_enabled(engine: &str, install: &Installation, roots: &Roots) -> bool {
    let (file, section) = match engine {
        "pcsx2" => (
            pcsx2_root(install, roots).join("inis/PCSX2.ini"),
            "Achievements",
        ),
        "duckstation" => (
            duckstation_root(install, roots).join("settings.ini"),
            "Cheevos",
        ),
        _ => return false,
    };
    std::fs::read_to_string(file).is_ok_and(|text| {
        ini_value(&text, section, "ChallengeMode").is_some_and(|v| v.eq_ignore_ascii_case("true"))
    })
}

pub(crate) fn update_ini(path: &Path, section: &str, pairs: &[(&str, String)]) -> Result<()> {
    // A file that exists but can't be read must not be replaced by a new one.
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let text = set_ini(&text, section, pairs);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    json_store::write_bytes(path, text.as_bytes())
        .with_context(|| format!("writing {}", path.display()))
}

fn flag(on: bool, style: Bool) -> String {
    match (style, on) {
        (Bool::Lower, true) => "true".into(),
        (Bool::Lower, false) => "false".into(),
        (Bool::Title, true) => "True".into(),
        (Bool::Title, false) => "False".into(),
        (Bool::YesNo, true) => "yes".into(),
        (Bool::YesNo, false) => "no".into(),
    }
}

#[derive(Clone, Copy)]
enum Bool {
    Lower,
    Title,
    YesNo,
}

/// Sign the engine `engine` (installed as `install`) in with `login`.
/// Blocking: writes files.
pub fn sign_in(
    engine: &str,
    install: &Installation,
    login: &Login,
    roots: &Roots,
) -> Result<Outcome> {
    sign_in_with_options(engine, install, login, &SignInOptions::default(), roots)
}

/// Sign the engine `engine` (installed as `install`) in with `login` and
/// optional [`SignInOptions`]. Blocking: writes files.
pub fn sign_in_with_options(
    engine: &str,
    install: &Installation,
    login: &Login,
    options: &SignInOptions,
    roots: &Roots,
) -> Result<Outcome> {
    let now = irori_core::util::unix_now().to_string();
    let user = login.username.trim().to_string();
    match engine {
        "retroarch" => {
            let cfg = roots.retroarch_home.join("retroarch.cfg");
            if let Some(dir) = cfg.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut pairs = vec![
                ("cheevos_enable", "true".into()),
                ("cheevos_username", user),
                ("cheevos_token", login.token.clone()),
                // RetroArch signs in with the token; a stale password
                // would replace it.
                ("cheevos_password", String::new()),
                (
                    "cheevos_hardcore_mode_enable",
                    flag(login.hardcore, Bool::Lower),
                ),
            ];
            if options.suppress_osd {
                pairs.extend([
                    ("cheevos_visibility_unlock", "false".into()),
                    ("cheevos_visibility_mastery", "false".into()),
                    ("cheevos_visibility_account", "false".into()),
                    ("cheevos_visibility_lboard_start", "false".into()),
                    ("cheevos_visibility_lboard_submit", "false".into()),
                    ("cheevos_visibility_lboard_cancel", "false".into()),
                    ("cheevos_visibility_lboard_trackers", "false".into()),
                    ("cheevos_visibility_progress_tracker", "false".into()),
                    ("cheevos_visibility_summary", "0".into()),
                ]);
            }
            crate::retroarch::write_config(&cfg, &pairs)?;
            Ok(Outcome::SignedIn(cfg))
        }
        "pcsx2" => {
            let inis = pcsx2_root(install, roots).join("inis");
            let main = inis.join("PCSX2.ini");
            let mut pairs = vec![
                ("Enabled", flag(true, Bool::Lower)),
                ("ChallengeMode", flag(login.hardcore, Bool::Lower)),
                ("Username", user),
                ("LoginTimestamp", now),
            ];
            if options.suppress_osd {
                pairs.extend([
                    ("Notifications", flag(false, Bool::Lower)),
                    ("LeaderboardNotifications", flag(false, Bool::Lower)),
                    ("Overlays", flag(false, Bool::Lower)),
                ]);
            }
            update_ini(&main, "Achievements", &pairs)?;
            update_ini(
                &inis.join("secrets.ini"),
                "Achievements",
                &[("Token", login.token.clone())],
            )?;
            Ok(Outcome::SignedIn(main))
        }
        "ppsspp" => {
            let system = ppsspp_system(install, roots);
            let ini = system.join("ppsspp.ini");
            let mut pairs = vec![
                ("AchievementsEnable", flag(true, Bool::Title)),
                (
                    "AchievementsChallengeMode",
                    flag(login.hardcore, Bool::Title),
                ),
                ("AchievementsUserName", user),
            ];
            if options.suppress_osd {
                pairs.extend([
                    ("AchievementsUnlockPos", "-1".into()),
                    ("AchievementsLeaderboardTrackerPos", "-1".into()),
                    ("AchievementsLeaderboardStartedOrFailedPos", "-1".into()),
                    ("AchievementsLeaderboardSubmittedPos", "-1".into()),
                    ("AchievementsProgressPos", "-1".into()),
                    ("AchievementsChallengePos", "-1".into()),
                ]);
            }
            update_ini(&ini, "Achievements", &pairs)?;
            json_store::write_bytes(
                &system.join("ppsspp_retroachievements.dat"),
                login.token.as_bytes(),
            )?;
            Ok(Outcome::SignedIn(ini))
        }
        "dolphin" => {
            let ini = dolphin_config(install, roots).join("RetroAchievements.ini");
            let mut pairs = vec![
                ("Enabled", flag(true, Bool::Title)),
                ("HardcoreEnabled", flag(login.hardcore, Bool::Title)),
                ("Username", user),
                ("ApiToken", login.token.clone()),
            ];
            if options.suppress_osd {
                pairs.push(("ProgressEnabled", flag(false, Bool::Title)));
            }
            update_ini(&ini, "Achievements", &pairs)?;
            Ok(Outcome::SignedIn(ini))
        }
        "duckstation" => {
            let ini = duckstation_root(install, roots).join("settings.ini");
            let mut pairs = vec![
                ("Enabled", flag(true, Bool::Lower)),
                ("ChallengeMode", flag(login.hardcore, Bool::Lower)),
            ];
            if options.suppress_osd {
                pairs.extend([
                    ("Notifications", flag(false, Bool::Lower)),
                    ("LeaderboardNotifications", flag(false, Bool::Lower)),
                    ("Overlays", flag(false, Bool::Lower)),
                ]);
            }
            update_ini(&ini, "Cheevos", &pairs)?;
            Ok(Outcome::Enabled(ini))
        }
        "flycast" => {
            let cfg = flycast_config(install, roots);
            update_ini(
                &cfg,
                "achievements",
                &[
                    ("Enabled", flag(true, Bool::YesNo)),
                    ("HardcoreMode", flag(login.hardcore, Bool::YesNo)),
                    ("UserName", user),
                    ("Token", login.token.clone()),
                ],
            )?;
            Ok(Outcome::SignedIn(cfg))
        }
        other => anyhow::bail!("Irori can't sign {other} in to RetroAchievements"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::Origin;
    use crate::host::Os;

    fn install(tmp: &Path, origin: Origin, dir: Option<PathBuf>) -> Installation {
        Installation {
            engine: "x".into(),
            origin,
            version: None,
            program: tmp.join("bin/x"),
            flatpak: None,
            dir,
            size: 0,
        }
    }

    fn login() -> Login {
        Login {
            username: "player".into(),
            token: "TOKEN".into(),
            hardcore: true,
        }
    }

    #[test]
    fn ini_updates_keep_other_settings() {
        let text =
            "[UI]\nTheme = dark\n\n[Achievements]\nEnabled = false\nOther = 1\n\n[Next]\nA = b\n";
        let out = set_ini(
            text,
            "Achievements",
            &[("Enabled", "true".into()), ("Username", "p".into())],
        );
        assert_eq!(
            out,
            "[UI]\nTheme = dark\n\n[Achievements]\nEnabled = true\nOther = 1\nUsername = p\n\n[Next]\nA = b\n"
        );
        assert_eq!(
            set_ini("", "Cheevos", &[("Enabled", "true".into())]),
            "[Cheevos]\nEnabled = true\n"
        );
    }

    #[test]
    fn a_failed_ini_update_leaves_no_file_and_keeps_an_unreadable_one() {
        let tmp = tempfile::tempdir().unwrap();
        let pairs = [("Enabled", "true".to_string())];

        // The parent is a file: nothing is created.
        let blocker = tmp.path().join("blocker");
        std::fs::write(&blocker, "file").unwrap();
        assert!(update_ini(&blocker.join("a.ini"), "S", &pairs).is_err());
        assert!(!blocker.join("a.ini").exists());

        // A settings file that isn't text is left as it was.
        let binary = tmp.path().join("b.ini");
        std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
        assert!(update_ini(&binary, "S", &pairs).is_err());
        assert_eq!(std::fs::read(&binary).unwrap(), [0xff, 0xfe, 0x00]);
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 2);

        update_ini(&tmp.path().join("new/c.ini"), "S", &pairs).unwrap();
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("new/c.ini")).unwrap(),
            "[S]\nEnabled = true\n"
        );
    }

    #[test]
    fn standalone_hardcore_is_read_back_from_the_engines_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let r = Roots::under(tmp.path(), Os::Linux);
        let sys = install(tmp.path(), Origin::System, None);
        for engine in ["pcsx2", "duckstation"] {
            assert!(!hardcore_enabled(engine, &sys, &r), "{engine}");
            let mut on = login();
            sign_in(engine, &sys, &on, &r).unwrap();
            assert!(hardcore_enabled(engine, &sys, &r), "{engine}");
            on.hardcore = false;
            sign_in(engine, &sys, &on, &r).unwrap();
            assert!(!hardcore_enabled(engine, &sys, &r), "{engine}");
        }
    }

    #[test]
    fn writes_each_emulator_where_it_reads() {
        let _ = crate::test_root("cheevos-paths");
        let tmp = tempfile::tempdir().unwrap();
        let r = Roots::under(tmp.path(), Os::Linux);
        let sys = install(tmp.path(), Origin::System, None);

        let Outcome::SignedIn(cfg) = sign_in("retroarch", &sys, &login(), &r).unwrap() else {
            panic!()
        };
        let text = std::fs::read_to_string(cfg).unwrap();
        assert!(text.contains("cheevos_token = \"TOKEN\""));
        assert!(text.contains("cheevos_hardcore_mode_enable = \"true\""));

        sign_in("pcsx2", &sys, &login(), &r).unwrap();
        let inis = tmp.path().join("home/.config/PCSX2/inis");
        assert!(
            std::fs::read_to_string(inis.join("PCSX2.ini"))
                .unwrap()
                .contains("Username = player")
        );
        assert!(
            std::fs::read_to_string(inis.join("secrets.ini"))
                .unwrap()
                .contains("Token = TOKEN")
        );

        let flatpak = install(tmp.path(), Origin::Flatpak, None);
        sign_in("ppsspp", &flatpak, &login(), &r).unwrap();
        let system = tmp
            .path()
            .join("home/.var/app/org.ppsspp.PPSSPP/config/ppsspp/PSP/SYSTEM");
        assert_eq!(
            std::fs::read_to_string(system.join("ppsspp_retroachievements.dat")).unwrap(),
            "TOKEN"
        );
        assert!(
            std::fs::read_to_string(system.join("ppsspp.ini"))
                .unwrap()
                .contains("AchievementsEnable = True")
        );

        sign_in("dolphin", &sys, &login(), &r).unwrap();
        let ini = tmp
            .path()
            .join("home/.config/dolphin-emu/RetroAchievements.ini");
        assert!(
            std::fs::read_to_string(ini)
                .unwrap()
                .contains("ApiToken = TOKEN")
        );

        assert!(matches!(
            sign_in("duckstation", &flatpak, &login(), &r).unwrap(),
            Outcome::Enabled(_)
        ));

        let Outcome::SignedIn(flycast_cfg) = sign_in("flycast", &sys, &login(), &r).unwrap() else {
            panic!()
        };
        assert_eq!(flycast_cfg, tmp.path().join("home/.config/flycast/emu.cfg"));
        let fc = std::fs::read_to_string(&flycast_cfg).unwrap();
        assert!(fc.contains("[achievements]"));
        assert!(fc.contains("Enabled = yes"));
        assert!(fc.contains("HardcoreMode = yes"));
        assert!(fc.contains("UserName = player"));
        assert!(fc.contains("Token = TOKEN"));

        let Outcome::SignedIn(fc_fp) = sign_in("flycast", &flatpak, &login(), &r).unwrap() else {
            panic!()
        };
        assert_eq!(
            fc_fp,
            tmp.path()
                .join("home/.var/app/org.flycast.Flycast/config/flycast/emu.cfg")
        );

        assert!(sign_in("mgba", &sys, &login(), &r).is_err());
    }

    #[test]
    fn portable_layout_managed_installs_write_to_isolated_engine_home() {
        let _ = crate::test_root("cheevos-portable");
        let tmp = tempfile::tempdir().unwrap();
        let r = Roots::under(tmp.path(), Os::Windows);
        let dir = tmp.path().join("engines/dolphin/2509");
        let managed = install(tmp.path(), Origin::Managed, Some(dir.clone()));

        let Outcome::SignedIn(ini) = sign_in("dolphin", &managed, &login(), &r).unwrap() else {
            panic!()
        };
        assert_eq!(
            ini,
            r.engine_home("dolphin")
                .join("Config/RetroAchievements.ini")
        );

        let Outcome::SignedIn(pcsx2_ini) = sign_in("pcsx2", &managed, &login(), &r).unwrap() else {
            panic!()
        };
        assert_eq!(pcsx2_ini, r.engine_home("pcsx2").join("inis/PCSX2.ini"));

        // DuckStation preserves `settings.ini` inside `engine_home` alongside
        // its linked portable directories so settings survive upgrades.
        let Outcome::Enabled(ds_ini) = sign_in("duckstation", &managed, &login(), &r).unwrap()
        else {
            panic!()
        };
        assert_eq!(ds_ini, r.engine_home("duckstation").join("settings.ini"));

        let other = install(tmp.path(), Origin::Windows, None);
        let Outcome::SignedIn(ini) = sign_in("pcsx2", &other, &login(), &r).unwrap() else {
            panic!()
        };
        assert!(ini.starts_with(tmp.path().join("home/Documents/PCSX2")));
        assert!(!format!("{:?}", login()).contains("TOKEN"));
    }

    #[test]
    fn suppress_osd_option_turns_off_native_notifications_only_when_enabled() {
        let _ = crate::test_root("cheevos-osd");
        let tmp = tempfile::tempdir().unwrap();
        let r = Roots::under(tmp.path(), Os::Linux);
        let sys = install(tmp.path(), Origin::System, None);

        // Default leaves OSD keys untouched.
        let Outcome::SignedIn(ra_cfg) = sign_in("retroarch", &sys, &login(), &r).unwrap() else {
            panic!()
        };
        let default_ra = std::fs::read_to_string(&ra_cfg).unwrap();
        assert!(!default_ra.contains("cheevos_visibility_unlock"));

        let opts = SignInOptions { suppress_osd: true };
        sign_in_with_options("retroarch", &sys, &login(), &opts, &r).unwrap();
        let suppressed_ra = std::fs::read_to_string(&ra_cfg).unwrap();
        assert!(suppressed_ra.contains("cheevos_visibility_unlock = \"false\""));
        assert!(suppressed_ra.contains("cheevos_visibility_summary = \"0\""));

        let Outcome::SignedIn(pcsx2_ini) =
            sign_in_with_options("pcsx2", &sys, &login(), &opts, &r).unwrap()
        else {
            panic!()
        };
        let pcsx2_text = std::fs::read_to_string(pcsx2_ini).unwrap();
        assert!(pcsx2_text.contains("Notifications = false"));
        assert!(pcsx2_text.contains("Overlays = false"));

        let Outcome::SignedIn(ppsspp_ini) =
            sign_in_with_options("ppsspp", &sys, &login(), &opts, &r).unwrap()
        else {
            panic!()
        };
        let ppsspp_text = std::fs::read_to_string(ppsspp_ini).unwrap();
        assert!(ppsspp_text.contains("AchievementsUnlockPos = -1"));
    }
}
