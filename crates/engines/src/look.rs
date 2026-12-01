//! A system's Look: how its games are scaled, filtered and shaded, chosen
//! per system from the Looks the system offers.

use std::collections::BTreeMap;

use irori_core::AppSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{EngineKind, EngineManifest, EngineRef, systems};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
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

/// The Look a launch's option `values` carry to the command builder.
pub(crate) fn chosen(values: &BTreeMap<String, Value>) -> Option<Look> {
    values
        .get(OPTION)
        .and_then(Value::as_str)
        .and_then(Look::parse)
}

/// The Looks `system` offers when played with `manifest`, the system's
/// default first: RetroArch plays all of the system's Looks, a standalone
/// engine those its [`LookSpec`](crate::manifest::LookSpec) maps. Empty when
/// the engine can't apply any.
pub fn offered(manifest: &EngineManifest, system: &str) -> Vec<Look> {
    let Some(system) = systems::get(system) else {
        return Vec::new();
    };
    let mut looks = system.looks.clone();
    if manifest.kind != EngineKind::Retroarch {
        looks.retain(|l| {
            manifest
                .look
                .as_ref()
                .is_some_and(|s| s.presets.contains_key(l))
        });
    }
    looks
}

/// [`offered`] for the emulator `choice`; empty for an unknown one.
pub fn offered_by(choice: &EngineRef, system: &str) -> Vec<Look> {
    crate::engine(&choice.engine)
        .map(|m| offered(&m, system))
        .unwrap_or_default()
}

/// The Look a game of `system` plays with, among the `offered` ones: the
/// game's own Look (`game_look`, empty when unset) or else the user's choice
/// for the system, each while it parses and is offered, else the first one
/// offered. `None` when none is offered.
pub fn look_for(
    app: &AppSettings,
    system: &str,
    offered: &[Look],
    game_look: &str,
) -> Option<Look> {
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

    fn manifest(kind: &str, presets: serde_json::Value) -> EngineManifest {
        let mut json = serde_json::json!({
            "id": "emu", "name": "Emu", "license": "MIT", "kind": kind,
            "systems": ["nes", "psx", "dos"], "sources": []
        });
        if !presets.is_null() {
            json["look"] =
                serde_json::json!({"ini": "emu.ini", "sections": ["S"], "presets": presets});
        }
        EngineManifest::parse(&json.to_string()).unwrap()
    }

    /// The Look of a RetroArch game, which offers every Look of its system.
    fn look_for(app: &AppSettings, system: &str, game_look: &str) -> Option<Look> {
        let retroarch = manifest("retroarch", serde_json::Value::Null);
        super::look_for(app, system, &offered(&retroarch, system), game_look)
    }

    #[test]
    fn retroarch_offers_the_looks_of_the_system() {
        let m = manifest("retroarch", serde_json::Value::Null);
        assert_eq!(
            offered(&m, "nes"),
            [Look::Crt, Look::Sharp, Look::Smooth, Look::HandheldLcd]
        );
        assert_eq!(offered(&m, "psx"), [Look::Sharp, Look::Smooth]);
        assert_eq!(offered(&m, "dos"), []);
        assert_eq!(offered(&m, "no-such-system"), []);
    }

    #[test]
    fn a_standalone_engine_offers_the_mapped_looks_in_the_systems_order() {
        let sharp_only = manifest("standalone", serde_json::json!({"sharp": {"A": "1"}}));
        // The system's default is CRT, but the engine can't play it.
        assert_eq!(offered(&sharp_only, "nes"), [Look::Sharp]);
        let app = AppSettings::default();
        let looks = offered(&sharp_only, "nes");
        assert_eq!(super::look_for(&app, "nes", &looks, ""), Some(Look::Sharp));
        // An unmapped Look, chosen for the game or the system, is ignored.
        let app = app_with("nes", "crt");
        assert_eq!(
            super::look_for(&app, "nes", &looks, "smooth"),
            Some(Look::Sharp)
        );
        assert_eq!(super::look_for(&app, "nes", &looks, ""), Some(Look::Sharp));

        let both = manifest(
            "standalone",
            serde_json::json!({"smooth": {"A": "2"}, "sharp": {"A": "1"}}),
        );
        assert_eq!(offered(&both, "nes"), [Look::Sharp, Look::Smooth]);
        // A mapping for a Look the system doesn't offer adds nothing.
        assert_eq!(offered(&both, "dos"), []);
    }

    #[test]
    fn a_standalone_engine_without_a_mapping_offers_nothing() {
        let m = manifest("standalone", serde_json::Value::Null);
        assert_eq!(offered(&m, "nes"), []);
        let app = AppSettings::default();
        assert_eq!(
            super::look_for(&app, "nes", &offered(&m, "nes"), "sharp"),
            None
        );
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
    fn every_bundled_look_mapping_is_offered_and_finds_its_file() {
        for manifest in crate::engines().iter() {
            let Some(spec) = &manifest.look else { continue };
            assert_ne!(manifest.kind, EngineKind::Retroarch, "{}", manifest.id);
            for look in spec.presets.keys() {
                assert!(
                    manifest
                        .systems
                        .iter()
                        .any(|s| offered(manifest, s).contains(look)),
                    "{}: no system offers {look:?}",
                    manifest.id
                );
            }
            for (placeholder, folder) in [
                ("{data_dir}", &manifest.data_dir),
                ("{config_dir}", &manifest.config_dir),
            ] {
                if spec.ini.contains(placeholder) {
                    assert!(
                        folder.linux.is_some()
                            && folder.macos.is_some()
                            && folder.windows.is_some(),
                        "{}: look.ini uses {placeholder} without it on every OS",
                        manifest.id
                    );
                }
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
