//! What the Systems tab asks the backend for, beyond the library: the BIOS
//! state of the systems, the emulator each plays with, and for the focused
//! game its emulator and achievements (from the totals already recorded;
//! nothing is fetched from a store for them).

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, SharedString};
use irori_core::GameInfo;
use irori_services::GameAchievements;

use super::{BigPictureView, emulator};
use crate::systems::Source;

/// How long a focused game rests before its details are asked for, so
/// scrolling past games asks for none.
const DETAIL_DELAY: Duration = Duration::from_millis(250);

/// A focused game's emulator and achievements.
#[derive(Debug, Clone, Default)]
pub(in crate::view) struct Detail {
    /// "Genesis Plus GX · RetroArch" and whether another emulator could play
    /// the game.
    pub engine: Option<(SharedString, bool)>,
    /// The game's achievement totals, when the backend has recorded some.
    pub achievements: Option<GameAchievements>,
}

impl BigPictureView {
    /// Ask which systems lack a required BIOS file.
    pub(in crate::view) fn refresh_bios(&mut self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.bios_statuses().await });
        cx.spawn(async move |this, cx| {
            let Some(statuses) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let missing = statuses
                    .into_iter()
                    .filter(|s| s.state == irori_engines::bios::SystemState::Missing)
                    .map(|s| s.system)
                    .collect();
                if this.systems.bios_missing != missing {
                    this.systems.bios_missing = missing;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Ask which emulator each listed system plays with.
    pub(in crate::view) fn refresh_system_engines(&mut self, cx: &mut Context<Self>) {
        let systems: Vec<String> = self
            .systems
            .tab
            .entries
            .iter()
            .filter_map(|e| match &e.source {
                Source::System(id) => Some(id.clone()),
                Source::Category(_) => None,
            })
            .collect();
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let settings = b.settings.clone();
            b.spawn_blocking(move || {
                systems
                    .into_iter()
                    .filter_map(|id| {
                        let choice = emulator::system_default(&settings, &id)?;
                        Some((id, SharedString::from(emulator::label(&choice)?)))
                    })
                    .collect::<std::collections::HashMap<_, _>>()
            })
            .await
            .ok()
        });
        cx.spawn(async move |this, cx| {
            let Some(Some(engines)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.systems.engines = engines;
                cx.notify();
            });
        })
        .detach();
    }

    /// The game whose emulator and achievements the screen shows: the open
    /// system list's, or Home's in the Console layout.
    fn detail_game(&self) -> Option<Arc<GameInfo>> {
        match self.tab {
            super::super::Tab::Systems => self.systems.tab.open.as_ref()?.game().cloned(),
            super::super::Tab::Home if self.look.layout() == crate::layout::HomeLayout::Console => {
                self.tab_game().cloned()
            }
            _ => None,
        }
    }

    /// Ask for the focused game's details once it rests, unless they are
    /// known.
    pub(in crate::view) fn schedule_detail(&mut self, cx: &mut Context<Self>) {
        let Some(game) = self
            .detail_game()
            .filter(|g| !self.systems.details.contains_key(&g.id()))
        else {
            self.systems.detail_task = None;
            self.systems.detail_for = None;
            return;
        };
        if self.systems.detail_for.as_ref() == Some(&game.id())
            && self.systems.detail_task.is_some()
        {
            return;
        }
        self.systems.detail_for = Some(game.id());
        self.systems.detail_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DETAIL_DELAY).await;
            let Ok(task) = this.update(cx, |_, cx| fetch_detail(game.clone(), cx)) else {
                return;
            };
            let detail = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.systems.details.insert(game.id(), detail);
                cx.notify();
            });
        }));
    }
}

fn fetch_detail(
    game: Arc<GameInfo>,
    cx: &mut Context<BigPictureView>,
) -> irori_ui::BackendTask<Option<Detail>> {
    let b = irori_ui::backend(cx);
    irori_ui::state::run_infallible(cx, async move {
        let achievements = b
            .achievement_index()
            .await
            .games
            .get(&game.id().key())
            .cloned();
        let settings = b.settings.clone();
        let engine = match (game.system.clone(), game.runner().plays_roms()) {
            (Some(system), true) => b
                .spawn_blocking(move || {
                    let (choice, others) = emulator::game_choice(&settings, &game, &system)?;
                    Some((SharedString::from(emulator::label(&choice)?), others))
                })
                .await
                .ok()
                .flatten(),
            _ => None,
        };
        Detail {
            engine,
            achievements,
        }
    })
}
