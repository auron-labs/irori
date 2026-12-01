//! A system's Look: how its games are scaled, filtered and shaded, chosen
//! per system from the Looks the system offers.

use irori_core::AppSettings;
use serde::{Deserialize, Serialize};

use crate::{EngineKind, EngineRef, systems};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    /// Crisp pixels, no shader.
    Sharp,
    /// Filtered scaling.
    Smooth,
    /// Scanlines and a curved tube.
    Crt,
    /// The grid and tint of a handheld's screen.
    HandheldLcd,
}

/// The key of the launch option values that carries a game's resolved Look
/// (in its [`Look::as_str`] form) to the command builder.
pub(crate) const OPTION: &str = "look";

impl Look {
    /// The stable form stored in settings.
    pub fn as_str(self) -> &'static str {
        match self {
            Look::Sharp => "sharp",
            Look::Smooth => "smooth",
            Look::Crt => "crt",
            Look::HandheldLcd => "handheldLcd",
        }
    }

    /// Whether RetroArch plays this Look with a shader preset.
    pub fn uses_shader(self) -> bool {
        matches!(self, Look::Crt | Look::HandheldLcd)
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Look::Sharp, Look::Smooth, Look::Crt, Look::HandheldLcd]
            .into_iter()
            .find(|l| l.as_str() == s)
    }
}

/// Whether the emulator `choice` applies Looks (RetroArch so far).
pub fn applied_by(choice: &EngineRef) -> bool {
    crate::engine(&choice.engine).is_some_and(|m| matches!(m.kind, EngineKind::Retroarch))
}

/// The Look a game of `system` plays with: the game's own Look (`game_look`,
/// empty when unset) or else the user's choice for the system, each while it
/// parses and the system offers it, else the system's default (the first Look
/// it offers). `None` when the system has no Look.
pub fn look_for(app: &AppSettings, system: &str, game_look: &str) -> Option<Look> {
    let offered = &systems::get(system)?.looks;
    let chosen = |s: &str| Look::parse(s).filter(|l| offered.contains(l));
    chosen(game_look)
        .or_else(|| app.system_looks.get(system).and_then(|s| chosen(s)))
        .or_else(|| offered.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with(system: &str, stored: &str) -> AppSettings {
        let mut app = AppSettings::default();
        app.system_looks.insert(system.into(), stored.into());
        app
    }

    #[test]
    fn looks_round_trip_through_their_stored_form() {
        for look in [Look::Sharp, Look::Smooth, Look::Crt, Look::HandheldLcd] {
            assert_eq!(Look::parse(look.as_str()), Some(look));
            assert_eq!(
                serde_json::to_value(look).unwrap(),
                serde_json::json!(look.as_str())
            );
        }
        assert_eq!(Look::parse("scanlines"), None);
    }

    #[test]
    fn a_stored_look_wins() {
        assert_eq!(
            look_for(&app_with("nes", "smooth"), "nes", ""),
            Some(Look::Smooth)
        );
    }

    #[test]
    fn a_games_look_beats_the_systems() {
        let app = app_with("nes", "smooth");
        assert_eq!(look_for(&app, "nes", "sharp"), Some(Look::Sharp));
        // Unset inherits the system's choice, then its default.
        assert_eq!(look_for(&app, "nes", ""), Some(Look::Smooth));
        assert_eq!(
            look_for(&AppSettings::default(), "nes", ""),
            Some(Look::Crt)
        );
    }

    #[test]
    fn a_games_invalid_or_unoffered_look_falls_back_to_the_systems() {
        let app = app_with("nes", "smooth");
        assert_eq!(look_for(&app, "nes", "scanlines"), Some(Look::Smooth));
        // 3D systems offer only Sharp and Smooth.
        let app = app_with("psx", "smooth");
        assert_eq!(look_for(&app, "psx", "crt"), Some(Look::Smooth));
        assert_eq!(look_for(&app, "dos", "crt"), None);
    }

    #[test]
    fn an_unset_look_is_the_systems_default() {
        let app = AppSettings::default();
        assert_eq!(look_for(&app, "nes", ""), Some(Look::Crt));
        assert_eq!(look_for(&app, "gb", ""), Some(Look::HandheldLcd));
        assert_eq!(look_for(&app, "psx", ""), Some(Look::Sharp));
    }

    #[test]
    fn an_invalid_or_unoffered_look_falls_back_to_the_default() {
        assert_eq!(
            look_for(&app_with("nes", "scanlines"), "nes", ""),
            Some(Look::Crt)
        );
        // 3D systems offer only Sharp and Smooth.
        assert_eq!(
            look_for(&app_with("psx", "crt"), "psx", ""),
            Some(Look::Sharp)
        );
    }

    #[test]
    fn a_system_without_looks_has_none() {
        let app = app_with("dos", "crt");
        assert_eq!(look_for(&app, "dos", ""), None);
        assert_eq!(look_for(&app, "no-such-system", ""), None);
    }

    #[test]
    fn a_systems_look_list_is_never_empty_when_written() {
        // An empty list would deserialize like an absent one and silently
        // drop the system's Look, so check the raw catalog.
        let catalog: serde_json::Value =
            serde_json::from_str(include_str!("../../../assets/engines/systems.json")).unwrap();
        for system in catalog["systems"].as_array().unwrap() {
            if let Some(looks) = system.get("looks") {
                assert!(
                    !looks.as_array().unwrap().is_empty(),
                    "{}: empty looks",
                    system["id"]
                );
            }
        }
    }

    #[test]
    fn every_offered_look_list_has_no_repeats() {
        for system in systems::all() {
            let mut seen = Vec::new();
            for look in &system.looks {
                assert!(!seen.contains(look), "{}: {look:?} twice", system.id);
                seen.push(*look);
            }
        }
    }
}
