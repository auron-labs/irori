//! The Systems tab's controller, keyboard and wheel input: the carousel's
//! (Left and Right between systems, A opens one) and the game list's, which
//! every layout shares and which differs only in what the layout says for
//! the directions, Y and the triggers.

use gpui_kit::{Context, Window};

use super::BigPictureView;
use crate::layout::home::Dir;
use crate::layout::systems::{TriggerAction, YAction};
use crate::model::{Sort, cycle};
use crate::systems::{self, Kind, SystemChip};
use irori_ui::gamepad::GamepadInput;

impl BigPictureView {
    pub(in crate::view) fn systems_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.systems.tab.open.is_some() {
            self.system_list_input(input, window, cx);
        } else {
            self.carousel_input(input, window, cx);
        }
    }

    fn carousel_input(&mut self, input: GamepadInput, window: &mut Window, cx: &mut Context<Self>) {
        match input {
            GamepadInput::Left | GamepadInput::Right => {
                let step = if input == GamepadInput::Left { -1 } else { 1 };
                if self.systems.tab.move_tile(step) {
                    cx.notify();
                }
            }
            GamepadInput::Confirm => self.open_focused_system(cx),
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                let kind = self.systems.tab.kind.other();
                self.switch_systems_kind(kind, cx);
            }
            GamepadInput::Search => {
                if let Some(entry) = self.systems.tab.entry()
                    && self.systems.tab.kind == Kind::Consoles
                    && let crate::systems::Source::System(id) = entry.source.clone()
                {
                    self.cycle_system_engine(id, window, cx);
                }
            }
            GamepadInput::Alt => self.open_random_game(cx),
            GamepadInput::Back => self.set_tab(super::super::Tab::Home, cx),
            _ => {}
        }
    }

    pub(super) fn open_focused_system(&mut self, cx: &mut Context<Self>) {
        if self.systems.tab.open_focused() {
            self.systems_changed(cx);
        }
    }

    /// Open the focused system with a game of it chosen at random.
    fn open_random_game(&mut self, cx: &mut Context<Self>) {
        if !self.systems.tab.open_focused() {
            return;
        }
        self.systems_changed(cx);
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        if let Some(open) = self.systems.tab.open.as_mut()
            && let Some(ix) = systems::pick(open.games.len(), seed)
        {
            open.ix = ix;
        }
        self.after_focus_change(cx);
    }

    fn system_list_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layout = self.system_layout();
        let cols = self.metrics(window).system_grid().cols;
        let Some(open) = self.systems.tab.open.as_ref() else {
            return;
        };
        let (ix, len) = (open.ix, open.games.len());
        let dir = match input {
            GamepadInput::Up => Some(Dir::Up),
            GamepadInput::Down => Some(Dir::Down),
            GamepadInput::Left => Some(Dir::Left),
            GamepadInput::Right => Some(Dir::Right),
            _ => None,
        };
        if let Some(dir) = dir {
            if let Some(next) = layout.step(dir, ix, len, cols) {
                self.focus_system_game(next, cx);
            }
            return;
        }
        let game = self.tab_game().cloned();
        match input {
            GamepadInput::Confirm => {
                if let Some(game) = game {
                    self.cover_command(game, window, cx);
                }
            }
            GamepadInput::Alt => {
                if let Some(game) = game {
                    let on = !models_favourite(&game, cx);
                    self.set_favourite(game.id(), on, cx);
                }
            }
            GamepadInput::Search => match layout.y_action() {
                YAction::Emulator => {
                    if let Some(game) = game {
                        self.cycle_game_engine(game, window, cx);
                    }
                }
                YAction::Sort => self.cycle_system_sort(cx),
                YAction::GamePage => {
                    if let Some(game) = game {
                        self.open_page(game.id(), cx);
                    }
                }
            },
            GamepadInput::PrevPage | GamepadInput::NextPage => {
                let step = if input == GamepadInput::PrevPage {
                    -1
                } else {
                    1
                };
                if self.systems.tab.step_open(step) {
                    self.systems_changed(cx);
                }
            }
            GamepadInput::PrevTrigger | GamepadInput::NextTrigger => {
                let forward = input == GamepadInput::NextTrigger;
                match layout.triggers() {
                    TriggerAction::Letters => self.jump_system_list(forward, cx),
                    TriggerAction::Filters => self.step_system_chip(forward, cx),
                    TriggerAction::None => {}
                }
            }
            GamepadInput::Back => {
                self.systems.tab.open = None;
                self.after_focus_change(cx);
            }
            _ => {}
        }
    }

    /// Focus game `ix` of the open list.
    pub(in crate::view) fn focus_system_game(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(open) = self.systems.tab.open.as_mut()
            && ix < open.games.len()
        {
            open.ix = ix;
            self.after_focus_change(cx);
        }
    }

    pub(super) fn jump_system_list(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(open) = self.systems.tab.open.as_ref() else {
            return;
        };
        if let Some(to) = systems::jump(&open.games, open.ix, forward, open.alphabetical()) {
            self.focus_system_game(to, cx);
        }
    }

    pub(super) fn cycle_system_sort(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.systems.tab.open.as_mut() {
            open.sort = cycle(&Sort::ALL, open.sort);
            self.systems_changed(cx);
        }
    }

    pub(super) fn set_system_chip(&mut self, chip: SystemChip, cx: &mut Context<Self>) {
        if let Some(open) = self.systems.tab.open.as_mut()
            && open.chip != chip
        {
            open.chip = chip;
            open.ix = 0;
            self.systems_changed(cx);
        }
    }

    fn step_system_chip(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(open) = self.systems.tab.open.as_ref() else {
            return;
        };
        let chips: Vec<SystemChip> = open.chips.iter().map(|(c, _)| *c).collect();
        let at = chips.iter().position(|c| *c == open.chip).unwrap_or(0);
        let next = if forward {
            (at + 1).min(chips.len().saturating_sub(1))
        } else {
            at.saturating_sub(1)
        };
        if let Some(chip) = chips.get(next).copied() {
            self.set_system_chip(chip, cx);
        }
    }

    /// Switch the system list to `layout`, saved at once.
    pub(in crate::view) fn set_system_layout(
        &mut self,
        layout: crate::layout::SystemListLayout,
        cx: &mut Context<Self>,
    ) {
        if self.look.system_layout() == layout {
            return;
        }
        self.look.set_system_layout(layout);
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.settings
                .update_app(|app| app.ui.big_picture_system_layout = layout.id().to_owned())
        })
        .detach();
        cx.notify();
    }

    /// The quick menu's entry: the next layout.
    pub(in crate::view) fn next_system_layout(&mut self, cx: &mut Context<Self>) {
        use crate::layout::SystemListLayout;
        let next = cycle(&SystemListLayout::ALL, self.look.system_layout());
        self.set_system_layout(next, cx);
    }
}

fn models_favourite(game: &irori_core::GameInfo, cx: &gpui_kit::App) -> bool {
    irori_ui::models(cx)
        .library
        .read(cx)
        .is_favourite(&game.id())
}

impl BigPictureView {
    /// The hints for what is focused on the Systems tab.
    pub(in crate::view) fn systems_hints(&self) -> Vec<super::super::chrome::Hint> {
        use GamepadInput::*;
        let one = |input: GamepadInput, key: &str| (vec![input], irori_ui::i18n::t(key));
        let mut out = Vec::new();
        match self.systems.tab.open.as_ref() {
            None => {
                out.push(one(Confirm, "bigpicture.systems.hint.open"));
                if self.systems.tab.kind == Kind::Consoles {
                    out.push(one(Search, "bigpicture.systems.hint.emulator"));
                }
                out.push(one(Alt, "bigpicture.systems.hint.random"));
                out.push(one(Menu, "bigpicture.hint.menu"));
                out.push(one(Back, "bigpicture.hint.back"));
            }
            Some(_) => {
                let layout = self.system_layout();
                out.push(one(Confirm, "bigpicture.hint.play"));
                out.push(one(Alt, "bigpicture.systems.hint.favourite"));
                match layout.y_action() {
                    YAction::Emulator => {}
                    YAction::Sort => out.push(one(Search, "bigpicture.systems.hint.sort")),
                    YAction::GamePage => out.push(one(Search, "bigpicture.systems.hint.game_page")),
                }
                if layout.triggers() == TriggerAction::Letters {
                    out.push((
                        vec![PrevTrigger, NextTrigger],
                        irori_ui::i18n::t("bigpicture.systems.hint.letters"),
                    ));
                }
                out.push(one(Menu, "bigpicture.hint.menu"));
                out.push(one(Back, "bigpicture.tab.systems"));
            }
        }
        out
    }
}
