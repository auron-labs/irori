//! PCSX2's first start without its setup wizard. PCSX2 writes its defaults
//! (controller bindings, hotkeys) only into a settings file it creates, and
//! marks that file for the wizard. The wizard's one essential step, the BIOS,
//! is covered: Irori places the BIOS in PCSX2's `bios` folder, and PCSX2
//! boots the first one there when none is chosen.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::process::CommandSpec;
use wait_timeout::ChildExt as _;

/// `-testconfig` only loads and saves the settings.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Has PCSX2, started as `pcsx2`, write its default settings to `ini` when
/// there are none, then marks its setup wizard done.
pub(crate) fn prepare(pcsx2: CommandSpec, ini: &Path) -> Result<()> {
    if !ini.exists() {
        write_defaults(pcsx2)?;
    }
    let text =
        std::fs::read_to_string(ini).with_context(|| format!("reading {}", ini.display()))?;
    // PCSX2 replaces a file without its settings version by its defaults.
    let pending = crate::cheevos::ini_value(&text, "UI", "SettingsVersion").is_some()
        && crate::cheevos::ini_value(&text, "UI", "SetupWizardIncomplete")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
    if !pending {
        return Ok(());
    }
    crate::cheevos::update_ini(ini, "UI", &[("SetupWizardIncomplete", "false".into())])
}

/// `pcsx2 -testconfig`: PCSX2 creates its settings file and exits before
/// opening a window.
fn write_defaults(pcsx2: CommandSpec) -> Result<()> {
    let spec = irori_core::host::tied_command(pcsx2.arg("-testconfig"));
    let mut command = std::process::Command::new(&spec.program);
    command
        .args(spec.expanded_args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    irori_core::process::hide_console(&mut command);
    let mut child = command
        .spawn()
        .with_context(|| format!("starting {}", spec.program.display()))?;
    match child.wait_timeout(TIMEOUT).context("waiting for PCSX2")? {
        Some(status) if status.success() => Ok(()),
        Some(status) => bail!("PCSX2 couldn't write its default settings ({status})"),
        None => {
            if let Err(e) = child.kill().and_then(|()| child.wait().map(drop)) {
                tracing::warn!("stopping PCSX2: {e}");
            }
            bail!(
                "PCSX2 didn't write its default settings within {} seconds",
                TIMEOUT.as_secs()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn never_runs() -> CommandSpec {
        CommandSpec::new("/nonexistent/pcsx2-qt")
    }

    #[test]
    fn an_unfinished_wizard_is_marked_done_and_the_rest_kept() {
        let dir = tempfile::tempdir().unwrap();
        let ini = dir.path().join("PCSX2.ini");
        std::fs::write(
            &ini,
            "[UI]\nSettingsVersion = 1\nSetupWizardIncomplete = true\n\n[Pad1]\nCross = Keyboard/X\n",
        )
        .unwrap();
        prepare(never_runs(), &ini).unwrap();
        let text = std::fs::read_to_string(&ini).unwrap();
        assert_eq!(
            crate::cheevos::ini_value(&text, "UI", "SetupWizardIncomplete"),
            Some("false")
        );
        assert_eq!(
            crate::cheevos::ini_value(&text, "Pad1", "Cross"),
            Some("Keyboard/X")
        );
    }

    #[test]
    fn a_file_pcsx2_would_reset_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let ini = dir.path().join("PCSX2.ini");
        let text = "[UI]\nSetupWizardIncomplete = true\n";
        std::fs::write(&ini, text).unwrap();
        prepare(never_runs(), &ini).unwrap();
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), text);
    }

    #[test]
    fn without_pcsx2_no_settings_file_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let ini = dir.path().join("inis/PCSX2.ini");
        assert!(prepare(never_runs(), &ini).is_err());
        assert!(!ini.exists());
    }
}
