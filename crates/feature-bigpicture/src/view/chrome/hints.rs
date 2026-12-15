//! The bottom bar of button hints: what each button does for what is focused.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div, linear_color_stop, linear_gradient, rems,
};
use irori_ui::i18n::t;
use irori_ui::models;

use super::{Hint, active_kind, glyph};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::model::{Chip, GameAction, main_action};
use crate::osk::OskLayer;
use crate::view::{BigPictureView, Colors, HomeFocus, LibraryFocus, Overlay, Tab, uses_shelf_rail};

impl BigPictureView {
    /// The hints for what is focused now.
    pub(in crate::view) fn hints(&self, cx: &App) -> Vec<Hint> {
        use GamepadInput::*;
        let one = |input: GamepadInput, key: &str| (vec![input], t(key));
        // A cover starts no stream, so the library offers no Play for a
        // cloud-only game; its page does.
        let main_hint = |out: &mut Vec<Hint>, game: Option<&irori_core::GameInfo>, page: bool| {
            if let Some(game) = game {
                let state = Self::game_state(game, cx);
                match main_action(state) {
                    GameAction::Play => out.push(one(Alt, "bigpicture.hint.play")),
                    GameAction::PlayInCloud if page => out.push(one(Alt, "bigpicture.hint.play")),
                    GameAction::Install if state.installable => {
                        out.push(one(Alt, "bigpicture.hint.install"))
                    }
                    _ => {}
                }
            }
        };
        if let Some(welcome) = self.welcome {
            let mut out = vec![(vec![Up, Down], t("bigpicture.hint.choose"))];
            if welcome.step == crate::view::welcome::WelcomeStep::Intro && welcome.ix == 0 {
                out.push((vec![Left, Right], t("bigpicture.hint.change")));
            }
            out.push(one(Confirm, "bigpicture.hint.select"));
            out.push(one(
                Back,
                if welcome.step == crate::view::welcome::WelcomeStep::Intro {
                    "bigpicture.hint.skip"
                } else {
                    "bigpicture.hint.back"
                },
            ));
            return out;
        }
        if let Some((_, osk)) = self.active_osk() {
            let layer_key = match osk.layer {
                OskLayer::Alpha | OskLayer::Upper => "bigpicture.osk.symbols",
                OskLayer::Symbols => "bigpicture.osk.accents",
                OskLayer::Accents => "bigpicture.osk.letters",
            };
            return vec![
                one(Confirm, "bigpicture.osk.type"),
                one(Alt, "bigpicture.osk.backspace"),
                one(Search, "bigpicture.osk.space"),
                (vec![PrevPage, NextPage], t(layer_key)),
                one(Back, "bigpicture.hint.done"),
            ];
        }
        if self.library.searching || self.home_search.searching || self.log_filter.editing {
            return vec![one(Confirm, "bigpicture.hint.done")];
        }
        match &self.overlay {
            Some(Overlay::Sources { .. }) => {
                return vec![
                    (vec![Up, Down], t("bigpicture.hint.choose")),
                    one(Confirm, "bigpicture.hint.select"),
                    one(Back, "bigpicture.hint.close"),
                ];
            }
            Some(Overlay::PowerMode { .. }) => {
                return vec![
                    (vec![Up, Down], t("bigpicture.hint.choose")),
                    one(Confirm, "bigpicture.hint.select"),
                    one(Back, "bigpicture.hint.cancel"),
                ];
            }
            Some(
                Overlay::Uninstall { .. }
                | Overlay::DeleteTheme { .. }
                | Overlay::Power { .. }
                | Overlay::PowerMenu { .. },
            ) => {
                return vec![
                    one(Confirm, "bigpicture.hint.select"),
                    one(Back, "bigpicture.hint.cancel"),
                ];
            }
            Some(Overlay::ChooseExecutable { .. }) => {
                return vec![
                    (vec![Up, Down], t("bigpicture.hint.choose")),
                    one(Confirm, "bigpicture.hint.select"),
                    one(Back, "bigpicture.hint.cancel"),
                ];
            }
            Some(Overlay::InstallSheet { .. } | Overlay::ManageGame { .. }) => {
                return vec![
                    one(Confirm, "bigpicture.hint.select"),
                    (vec![Left, Right], t("bigpicture.hint.change")),
                    one(Back, "bigpicture.hint.close"),
                ];
            }
            Some(Overlay::FilePicker) => {
                return vec![
                    one(Confirm, "bigpicture.hint.select"),
                    one(Alt, "bigpicture.picker.select_folder"),
                    one(Back, "bigpicture.hint.back"),
                ];
            }
            Some(Overlay::ModStore) => {
                let Some(ms) = self.mod_store.as_ref() else {
                    return vec![one(Back, "bigpicture.hint.close")];
                };
                if ms.detail.is_some() || ms.confirm_remove.is_some() {
                    return vec![
                        one(Confirm, "bigpicture.hint.select"),
                        one(Back, "bigpicture.hint.back"),
                    ];
                }
                if ms.focus == crate::view::mod_store::ModStoreFocus::Games {
                    return vec![
                        one(Confirm, "bigpicture.mods.browse_mods"),
                        one(Search, "bigpicture.mods.filter_games"),
                        (vec![PrevPage, NextPage], t("bigpicture.hint.switch_tab")),
                        one(Back, "bigpicture.hint.close"),
                    ];
                }
                let back_key = if ms.opened_from_menu {
                    "bigpicture.mods.change_game"
                } else {
                    "bigpicture.hint.close"
                };
                if ms.tab == crate::view::mod_store::ModSourceTab::Installed {
                    return vec![
                        one(Confirm, "bigpicture.mods.toggle_hint"),
                        one(Alt, "bigpicture.mods.remove"),
                        one(Search, "bigpicture.hint.search"),
                        (vec![PrevPage, NextPage], t("bigpicture.hint.switch_tab")),
                        one(Back, back_key),
                    ];
                }
                return vec![
                    one(Confirm, "bigpicture.hint.details"),
                    one(Alt, "bigpicture.action.install"),
                    one(Search, "bigpicture.hint.search"),
                    (vec![PrevPage, NextPage], t("bigpicture.hint.switch_tab")),
                    one(Back, back_key),
                ];
            }
            Some(Overlay::MediaActivity) => {
                let Some(st) = self.media_activity.as_ref() else {
                    return vec![one(Back, "bigpicture.hint.close")];
                };
                if st.lightbox.is_some() {
                    return vec![
                        (vec![Left, Right], t("bigpicture.activity.hint.step")),
                        one(Alt, "bigpicture.activity.open_game"),
                        one(Back, "bigpicture.hint.back"),
                    ];
                }
                if st.note_reader.is_some() {
                    return vec![
                        one(Confirm, "bigpicture.activity.open_game"),
                        one(Back, "bigpicture.hint.back"),
                    ];
                }
                return match st.tab {
                    crate::view::media_activity::MediaActivityTab::Activity => vec![
                        one(Confirm, "bigpicture.activity.open_game"),
                        one(Alt, "bigpicture.activity.hint.period"),
                        one(Search, "bigpicture.activity.hint.filter"),
                        (vec![PrevPage, NextPage], t("bigpicture.hint.switch_tab")),
                        one(Back, "bigpicture.hint.close"),
                    ],
                    crate::view::media_activity::MediaActivityTab::Media => vec![
                        one(Confirm, "bigpicture.activity.hint.view"),
                        one(Alt, "bigpicture.activity.hint.filter"),
                        one(Search, "bigpicture.mods.filter_games"),
                        (vec![PrevPage, NextPage], t("bigpicture.hint.switch_tab")),
                        one(Back, "bigpicture.hint.close"),
                    ],
                    crate::view::media_activity::MediaActivityTab::Achievements => vec![
                        one(Confirm, "bigpicture.activity.open_game"),
                        (vec![PrevPage, NextPage], t("bigpicture.hint.switch_tab")),
                        one(Back, "bigpicture.hint.close"),
                    ],
                    crate::view::media_activity::MediaActivityTab::JournalBacklog => vec![
                        one(Confirm, "bigpicture.hint.select"),
                        one(Alt, "bigpicture.activity.hint.filter"),
                        (vec![PrevPage, NextPage], t("bigpicture.hint.switch_tab")),
                        one(Back, "bigpicture.hint.close"),
                    ],
                };
            }
            Some(Overlay::PerfStudio) => {
                let mut out = vec![one(Confirm, "bigpicture.hint.select")];
                let rows = self.perf_studio_rows(cx);
                let ix = self
                    .perf_studio
                    .as_ref()
                    .map_or(0, |s| s.ix)
                    .min(rows.len().saturating_sub(1));
                if rows.get(ix).is_some_and(|r| r.is_stepper()) {
                    out.push((vec![Left, Right], t("bigpicture.hint.change")));
                }
                if self
                    .perf_studio
                    .as_ref()
                    .is_some_and(|s| s.candidate_game.is_some())
                {
                    out.push(one(Search, "bigpicture.perf.scope"));
                }
                out.push((vec![PrevPage, NextPage], t("bigpicture.hint.switch_tab")));
                out.push(one(Back, "bigpicture.hint.close"));
                return out;
            }
            Some(Overlay::Menu { ix }) => {
                let mut out = vec![one(Confirm, "bigpicture.hint.select")];
                let rows = self.quick_rows(cx);
                if rows
                    .get((*ix).min(rows.len().saturating_sub(1)))
                    .is_some_and(|r| r.has_value())
                {
                    out.push((vec![Left, Right], t("bigpicture.hint.change")));
                }
                out.push((vec![PrevPage, NextPage], t("bigpicture.hint.switch_tab")));
                out.push(one(Back, "bigpicture.hint.close"));
                return out;
            }
            None => {}
        }
        if let Some(editor) = &self.look.editor {
            if editor.naming {
                return vec![one(Confirm, "bigpicture.hint.done")];
            }
            let rows = editor.rows();
            let row = rows.get(editor.ix.min(rows.len().saturating_sub(1)));
            let mut out = vec![(vec![Up, Down], t("bigpicture.hint.choose"))];
            if row.is_some_and(|r| r.has_value()) {
                out.push((vec![Left, Right], t("bigpicture.hint.change")));
            } else {
                out.push(one(Confirm, "bigpicture.hint.select"));
            }
            if !editor.history.is_empty() {
                out.push(one(PrevPage, "bigpicture.hint.undo"));
            }
            if !editor.undone.is_empty() {
                out.push(one(NextPage, "bigpicture.hint.redo"));
            }
            out.push(one(Back, "bigpicture.hint.done"));
            return out;
        }
        if models(cx).library.read(cx).snapshot.games.is_empty() {
            return vec![
                (vec![Up, Down], t("bigpicture.hint.choose")),
                one(Confirm, "bigpicture.hint.select"),
                one(Search, "bigpicture.hint.menu"),
                one(Back, "bigpicture.hint.exit"),
            ];
        }
        let mut out = Vec::new();
        if let Some(page) = &self.page {
            out.push(one(Confirm, "bigpicture.hint.select"));
            if let Some(game) = self.page_game(cx) {
                let rows = self.current_page_rows(&game, cx);
                let row = rows.get(page.ix.min(rows.len().saturating_sub(1)));
                if row.is_some_and(|r| r.has_value()) {
                    out.push((vec![Left, Right], t("bigpicture.hint.change")));
                }
                main_hint(&mut out, Some(&game), true);
            }
            if self.log.is_some() {
                out.push((vec![PrevPage, NextPage], t("bigpicture.hint.scroll_log")));
            } else {
                out.push((vec![PrevPage, NextPage], t("bigpicture.hint.switch_info")));
            }
            out.push(one(Back, "bigpicture.hint.back"));
            out.push(one(Menu, "bigpicture.hint.menu"));
            return out;
        }
        if self.tab == Tab::Systems {
            return self.systems_hints();
        }
        let on_shelf_rail = self.tab == Tab::Home
            && uses_shelf_rail(self.look.layout())
            && self.home_focus == HomeFocus::ShelfBar;
        match (self.tab, self.library.focus) {
            (Tab::Home, _) if on_shelf_rail => {
                out.push(one(Confirm, "bigpicture.hint.select"));
            }
            (Tab::Library, LibraryFocus::Chips(ix)) => {
                let search = self.chips().get(ix) == Some(&Chip::Search);
                out.push(one(
                    Confirm,
                    if search {
                        "bigpicture.hint.search"
                    } else {
                        "bigpicture.hint.change"
                    },
                ));
            }
            _ => {
                out.push(one(Confirm, "bigpicture.hint.details"));
                main_hint(&mut out, self.tab_game().map(|g| &**g), false);
            }
        }
        out.push((vec![PrevPage, NextPage], t("bigpicture.hint.tabs")));
        out.push(one(Search, "bigpicture.hint.search"));
        out.push(match self.tab {
            Tab::Home if on_shelf_rail => one(Back, "bigpicture.hint.back"),
            Tab::Home if !self.home_search.query.is_empty() => one(Back, "bigpicture.osk.clear"),
            Tab::Home => one(Back, "bigpicture.hint.exit"),
            Tab::Library | Tab::Systems => one(Back, "bigpicture.hint.back"),
        });
        out.push(one(Menu, "bigpicture.hint.menu"));
        out
    }

    pub(in crate::view) fn render_hints(
        &self,
        c: Colors,
        metrics: Metrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let kind = active_kind(cx);
        let hints = self.hints(cx);
        let mut left = Vec::with_capacity(hints.len());
        let mut right = Vec::new();
        for (i, (inputs, label)) in hints.into_iter().enumerate() {
            let is_menu = inputs.len() == 1 && inputs[0] == GamepadInput::Menu;
            let first = inputs[0];
            let el = h_flex()
                .id(("bp-hint", i))
                .role(Role::Button)
                .aria_label(label.clone())
                .flex_shrink_0()
                .gap_2()
                .items_center()
                .cursor_pointer()
                .children(inputs.into_iter().map(|input| glyph(input, kind, c, cx)))
                .child(div().text_color(c.foreground.opacity(0.85)).child(label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.library.searching {
                        this.close_search(window, cx);
                    } else if this.home_search.searching {
                        this.close_home_search_input(window, cx);
                    } else if this.log_filter.editing {
                        this.close_log_filter(window, cx);
                    } else {
                        this.on_input(first, window, cx);
                    }
                }))
                .into_any_element();
            if is_menu {
                right.push(el);
            } else {
                left.push(el);
            }
        }
        h_flex()
            .id("bp-hints")
            .w_full()
            .flex_shrink_0()
            .h(rems(metrics.hints))
            .px(rems(metrics.gutter))
            .gap_12()
            .items_center()
            .justify_end()
            .overflow_hidden()
            .bg(linear_gradient(
                180.,
                linear_color_stop(c.background.opacity(0.0), 0.),
                linear_color_stop(c.background.opacity(0.7), 1.),
            ))
            .text_base()
            .child(h_flex().gap_6().items_center().children(left))
            .when(!right.is_empty(), |d| {
                d.child(div().flex_1()).child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_6()
                        .items_center()
                        .children(right),
                )
            })
    }
}
