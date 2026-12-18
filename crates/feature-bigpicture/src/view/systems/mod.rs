//! The Systems tab: a carousel of systems (or collections) and, once one is
//! chosen, its games in the layout the user picked
//! ([`SystemListLayout`](crate::layout::SystemListLayout)). The layouts share
//! one [`OpenList`](crate::systems::OpenList) and one focus, so switching
//! keeps the focused game; each has a renderer module here.

mod carousel;
mod data;
mod emulator;
mod grid;
mod input;
mod list;
mod parts;
mod spotlight;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::Utc;
use gpui_kit::{AnyElement, Context, SharedString, Task, Window};
use irori_core::GameId;
use irori_services::{CategoryIndex, LibrarySnapshot, UserData};

use super::BigPictureView;
use crate::layout::{Metrics, SystemListLayout};
use crate::systems::{self, Kind, Source, SystemChip, SystemsTab};

pub(super) use data::Detail;
pub(super) use parts::active_kind;

/// Everything the Systems tab holds besides its tiles and list: what its
/// views were derived from and what was asked of the backend.
#[derive(Default)]
pub(super) struct SystemsState {
    pub tab: SystemsTab,
    entries_key: Option<(u64, usize, Kind)>,
    list_key: Option<(u64, usize, Source, SystemChip, crate::model::Sort)>,
    /// Systems whose BIOS lacks a required file.
    pub bios_missing: HashSet<String>,
    /// The emulator each system plays with unless a game says otherwise.
    pub engines: HashMap<String, SharedString>,
    /// What was learned about games that were focused, from the backend.
    pub details: HashMap<GameId, Detail>,
    detail_task: Option<Task<()>>,
    /// The game `detail_task` is waiting to ask about.
    detail_for: Option<GameId>,
}

impl BigPictureView {
    /// The layout the focused system's games are drawn in.
    pub(super) fn system_layout(&self) -> SystemListLayout {
        self.look.system_layout()
    }

    /// Rebuild the tiles and the open list when their inputs changed.
    pub(super) fn refresh_systems(
        &mut self,
        library: &LibrarySnapshot,
        user: &Arc<UserData>,
        index: &CategoryIndex,
    ) {
        let user_ptr = Arc::as_ptr(user) as usize;
        let state = &mut self.systems;
        let key = (library.revision, user_ptr, state.tab.kind);
        if state.entries_key != Some(key) {
            let entries = systems::entries(state.tab.kind, library, user, index);
            state.tab.set_entries(entries);
            state.entries_key = Some(key);
            state.list_key = None;
            state.details.clear();
            // A list whose system or category is gone closes.
            if state.tab.open.is_some() && state.tab.open_entry().is_none() {
                state.tab.open = None;
            }
        }
        let Some(open) = state.tab.open.as_ref() else {
            return;
        };
        let lkey = (
            library.revision,
            user_ptr,
            open.source.clone(),
            open.chip,
            open.sort,
        );
        if state.list_key.as_ref() == Some(&lkey) {
            return;
        }
        let Some(entry) = state.tab.open_entry().cloned() else {
            return;
        };
        let now = Utc::now();
        let chips = systems::chip_counts(&entry, library, user, index, now);
        let Some(open) = state.tab.open.as_mut() else {
            return;
        };
        if !chips.iter().any(|(c, _)| *c == open.chip) {
            open.chip = SystemChip::All;
        }
        let games = systems::games(&entry, library, user, index, open.chip, open.sort, now);
        open.set_games(games);
        open.chips = chips;
        state.list_key = Some((
            library.revision,
            user_ptr,
            open.source.clone(),
            open.chip,
            open.sort,
        ));
    }

    /// Show the Systems tab as [`crate::show_systems`] asked.
    pub(super) fn show_requested_systems(&mut self, cx: &mut Context<Self>) {
        let Some(system) = crate::take_shown_systems(cx) else {
            return;
        };
        self.page = None;
        self.set_tab(super::Tab::Systems, cx);
        let at = system.and_then(|id| {
            self.systems
                .tab
                .entries
                .iter()
                .position(|e| e.source == Source::System(id.clone()))
        });
        if let Some(at) = at {
            self.systems.tab.tile = at;
            self.systems.tab.open_focused();
            self.systems_changed(cx);
        }
        cx.notify();
    }

    /// Rebuild the open list now, after a tile was opened or its chip or
    /// sort changed.
    pub(super) fn systems_changed(&mut self, cx: &mut Context<Self>) {
        self.systems.list_key = None;
        self.refresh(cx);
        self.after_focus_change(cx);
    }

    /// Show the other kind of tile.
    pub(super) fn switch_systems_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.systems.tab.switch_kind(kind);
        self.systems.entries_key = None;
        self.systems_changed(cx);
        self.refresh_system_engines(cx);
    }

    pub(super) fn render_systems(
        &mut self,
        c: super::Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.systems.tab.open.is_none() {
            return self.render_carousel_page(c, m, window, cx);
        }
        match self.system_layout() {
            SystemListLayout::List => self.render_system_list(c, m, window, cx),
            SystemListLayout::Grid => self.render_system_grid(c, m, window, cx),
            SystemListLayout::Spotlight => self.render_system_spotlight(c, m, window, cx),
        }
    }
}
