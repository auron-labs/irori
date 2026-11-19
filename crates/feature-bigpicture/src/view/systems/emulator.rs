//! Changing the emulator from the Systems tab: Y on a system's tile changes
//! the system's default, Y on a game in the list layout changes that game's.
//! Both step through the emulators that can play the system now (installed
//! ones, RetroArch's installed cores); the choices live in the settings the
//! emulators page edits.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use irori_core::GameInfo;
use irori_engines::{EngineRef, play};
use irori_services::SettingsService;
use irori_ui::i18n::t;

use super::BigPictureView;
use std::sync::Arc;

/// The emulators that play `system` now, best first.
pub(super) fn candidates(system: &str) -> Vec<EngineRef> {
    let state = irori_engines::state::load();
    irori_engines::systems::get(system)
        .map(|s| {
            s.engines
                .iter()
                .filter_map(|e| EngineRef::parse(e))
                .filter(|c| irori_engines::plays_now(c, &state))
                .collect()
        })
        .unwrap_or_default()
}

/// A libretro core's id as a name: `genesis_plus_gx` is "Genesis Plus GX".
fn core_name(core: &str) -> String {
    core.split('_')
        .map(|word| {
            if word.len() <= 3 {
                word.to_uppercase()
            } else {
                let mut chars = word.chars();
                chars
                    .next()
                    .map_or(String::new(), |f| f.to_uppercase().chain(chars).collect())
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// "Genesis Plus GX · RetroArch", or the emulator's name alone.
pub(super) fn label(choice: &EngineRef) -> Option<String> {
    let manifest = irori_engines::engine(&choice.engine)?;
    Some(match &choice.core {
        Some(core) => format!("{} · {}", core_name(core), manifest.name),
        None => manifest.name.clone(),
    })
}

/// The emulator `system` plays with unless a game says otherwise.
pub(super) fn system_default(settings: &SettingsService, system: &str) -> Option<EngineRef> {
    play::choice_for(&settings.app(), system, "")
}

/// The emulator for `game` of `system` and whether another could play it.
pub(super) fn game_choice(
    settings: &SettingsService,
    game: &GameInfo,
    system: &str,
) -> Option<(EngineRef, bool)> {
    let own = settings.game(&game.id()).engine;
    let chosen = play::choice_for(&settings.app(), system, &own)?;
    let others = candidates(system).iter().any(|c| *c != chosen);
    Some((chosen, others))
}

/// The choice after `current` among `candidates`.
fn next_after(candidates: &[EngineRef], current: Option<&EngineRef>) -> Option<EngineRef> {
    let at = current.and_then(|c| candidates.iter().position(|x| x == c));
    let next = at.map_or(0, |i| (i + 1) % candidates.len());
    candidates
        .get(next)
        .filter(|n| Some(*n) != current)
        .cloned()
}

impl BigPictureView {
    fn nothing_to_change(window: &mut Window, cx: &mut Context<Self>) {
        window.push_notification(Notification::info(t("bigpicture.systems.one_emulator")), cx);
    }

    /// Make the next emulator the default of `system`.
    pub(in crate::view) fn cycle_system_engine(
        &mut self,
        system: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, {
            let b = b.clone();
            async move {
                let blocking = b.clone();
                b.spawn_blocking(move || {
                    let next = next_after(
                        &candidates(&system),
                        system_default(&blocking.settings, &system).as_ref(),
                    )?;
                    blocking.set_system_engine(&system, Some(&next));
                    Some(())
                })
                .await
                .ok()
                .flatten()
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let changed = task.await.flatten().is_some();
            let _ = this.update_in(cx, |this, window, cx| {
                if changed {
                    this.refresh_system_engines(cx);
                } else {
                    Self::nothing_to_change(window, cx);
                }
            });
        })
        .detach();
    }

    /// Make the next emulator the one `game` plays with; the system's own
    /// default clears the game's choice.
    pub(in crate::view) fn cycle_game_engine(
        &mut self,
        game: Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(system) = game.system.clone() else {
            return;
        };
        let b = irori_ui::backend(cx);
        let id = game.id();
        let task = irori_ui::state::run_infallible(cx, {
            async move {
                let settings = b.settings.clone();
                b.spawn_blocking(move || {
                    let (current, _) = game_choice(&settings, &game, &system)?;
                    let next = next_after(&candidates(&system), Some(&current))?;
                    let value = (system_default(&settings, &system).as_ref() != Some(&next))
                        .then(|| serde_json::Value::String(next.to_string()));
                    settings.set_game_value(&game.id(), "iroriEngine", value);
                    Some(())
                })
                .await
                .ok()
                .flatten()
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let changed = task.await.flatten().is_some();
            let _ = this.update_in(cx, |this, window, cx| {
                if changed {
                    this.systems.details.remove(&id);
                    this.schedule_detail(cx);
                } else {
                    Self::nothing_to_change(window, cx);
                }
            });
        })
        .detach();
    }
}
