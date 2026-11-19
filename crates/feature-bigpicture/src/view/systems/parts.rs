//! Pieces the Systems tab's screens share: the title block with its
//! neighbours and layout switch, a system's name standing in for its logo,
//! facts about a game and the achievement bar.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::{GameInfo, GameMode};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::BigPictureView;
use crate::gamepad::{self, GamepadInput};
use crate::layout::{Metrics, SystemListLayout};
use crate::systems::Entry;
use crate::text;
use crate::view::Colors;
use crate::view::chrome::glyph;

/// "24 games".
pub(super) fn count_label(n: usize) -> SharedString {
    t_args(
        if n == 1 {
            "bigpicture.systems.games_one"
        } else {
            "bigpicture.systems.games_other"
        },
        &[("count", n.to_string().as_str())],
    )
}

pub(in crate::view) fn active_kind(cx: &gpui_kit::App) -> Option<gamepad::ControllerKind> {
    gamepad::model(cx).and_then(|m| m.read(cx).active_kind())
}

/// The first four digits of a date, as the year.
fn year(date: &str) -> Option<&str> {
    let year = date.get(..4)?;
    year.chars().all(|c| c.is_ascii_digit()).then_some(year)
}

impl BigPictureView {
    /// A system's mark, drawn in the theme's text colour within `max_w` ×
    /// `max_h` rem; its name in heavy type of `size` rem where no mark is
    /// bundled (see [`crate::logos`]).
    pub(super) fn system_mark(
        entry: &Entry,
        size: f32,
        max_w: f32,
        max_h: f32,
        c: Colors,
    ) -> AnyElement {
        use gpui_kit::{ObjectFit, StyledImage as _, img};
        let logo = match &entry.source {
            crate::systems::Source::System(id) => crate::logos::logo(id, c.foreground),
            crate::systems::Source::Category(_) => None,
        };
        match logo {
            Some(logo) => {
                let (w, h) = logo.fit(max_w, max_h);
                img(logo.image)
                    .w(rems(w))
                    .h(rems(h))
                    .flex_shrink_0()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            }
            None => div()
                .max_w_full()
                .min_w_0()
                .truncate()
                .text_size(rems(size))
                .font_extrabold()
                .child(SharedString::from(entry.short.clone()))
                .into_any_element(),
        }
    }

    /// The previous and next system with the shoulder that goes to each.
    pub(super) fn neighbours(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let kind = active_kind(cx);
        let tab = &self.systems.tab;
        let side = |id: &'static str,
                    input: GamepadInput,
                    entry: Option<&Entry>,
                    cx: &mut Context<Self>| {
            let name = entry.map(|e| SharedString::from(e.name.clone()));
            let enabled = name.is_some();
            let label = name.clone().unwrap_or_default();
            let glyph_el = glyph(input, kind, c, cx);
            h_flex()
                .id(id)
                .role(Role::Button)
                .aria_label(label.clone())
                .min_w_0()
                .gap_2()
                .items_center()
                .when(enabled, |d| d.cursor_pointer())
                .text_color(c.foreground.opacity(if enabled { 0.8 } else { 0.3 }))
                .map(|d| {
                    if input == GamepadInput::PrevPage {
                        d.child(glyph_el)
                            .child(div().min_w_0().truncate().child(label))
                    } else {
                        d.child(div().min_w_0().truncate().child(label))
                            .child(glyph_el)
                    }
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.systems_input(input, window, cx);
                    this.focus.focus(window, cx);
                }))
        };
        let prev = tab
            .tile
            .checked_sub(1)
            .and_then(|i| tab.entries.get(i))
            .cloned();
        let next = tab.entries.get(tab.tile + 1).cloned();
        h_flex()
            .flex_shrink_0()
            .gap_6()
            .items_center()
            .text_lg()
            .child(side(
                "bp-sys-prev",
                GamepadInput::PrevPage,
                prev.as_ref(),
                cx,
            ))
            .child(side(
                "bp-sys-next",
                GamepadInput::NextPage,
                next.as_ref(),
                cx,
            ))
            .into_any_element()
    }

    /// Buttons that switch the layout of a system's games.
    pub(super) fn layout_switcher(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let current = self.system_layout();
        h_flex()
            .id("bp-sys-layouts")
            .role(Role::RadioGroup)
            .flex_shrink_0()
            .gap_1()
            .p_1()
            .rounded(c.radius_lg)
            .bg(c.foreground.opacity(0.08))
            .children(
                SystemListLayout::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(i, layout)| {
                        let on = layout == current;
                        div()
                            .id(("bp-sys-layout", i))
                            .role(Role::RadioButton)
                            .aria_label(layout.label())
                            .aria_selected(on)
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(rems(2.25))
                            .rounded(c.radius)
                            .cursor_pointer()
                            .map(|d| {
                                if on {
                                    d.bg(c.foreground).text_color(c.background)
                                } else {
                                    d.text_color(c.foreground.opacity(0.75))
                                }
                            })
                            .child(Icon::new(layout.icon()).small())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_system_layout(layout, cx);
                                this.focus.focus(window, cx);
                            }))
                    }),
            )
            .into_any_element()
    }

    /// The open system's name, game count and neighbours.
    pub(super) fn system_header(
        &self,
        c: Colors,
        m: Metrics,
        height: f32,
        subtitle: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entry) = self.systems.tab.open_entry().cloned() else {
            return div().into_any_element();
        };
        let count = self
            .systems
            .tab
            .open
            .as_ref()
            .map_or(entry.games, |o| o.games.len());
        h_flex()
            .id("bp-system-header")
            .role(Role::Heading)
            .aria_label(SharedString::from(entry.name.clone()))
            .w_full()
            .h(rems(height))
            .flex_shrink_0()
            .px(rems(m.gutter))
            .gap_6()
            .items_center()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_4()
                    .items_center()
                    .child(v_flex().min_w_0().child(Self::system_mark(
                        &entry,
                        if m.compact { 1.75 } else { 2.25 },
                        if m.compact { 9.0 } else { 13.0 },
                        if m.compact { 2.25 } else { 3.0 },
                        c,
                    )))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_lg()
                            .text_color(c.foreground.opacity(0.65))
                            .child(match subtitle {
                                Some(s) => {
                                    SharedString::from(format!("{} · {s}", count_label(count)))
                                }
                                None => count_label(count),
                            }),
                    ),
            )
            .child(self.neighbours(c, cx))
            .child(self.layout_switcher(c, cx))
            .into_any_element()
    }

    /// Released, developer, publisher, genre, players and played: the facts
    /// that are known.
    pub(super) fn game_facts(
        game: &GameInfo,
        cx: &gpui_kit::App,
    ) -> Vec<(SharedString, SharedString)> {
        let library = models(cx).library.read(cx);
        let id = game.id();
        let mut facts: Vec<(SharedString, SharedString)> = Vec::new();
        let mut add = |key: &str, value: Option<SharedString>| {
            if let Some(value) = value.filter(|v| !v.is_empty()) {
                facts.push((t(key), value));
            }
        };
        add(
            "bigpicture.systems.fact.released",
            game.release_date
                .as_deref()
                .and_then(year)
                .map(SharedString::from),
        );
        add(
            "bigpicture.systems.fact.developer",
            game.developer.clone().map(SharedString::from),
        );
        add(
            "bigpicture.systems.fact.publisher",
            game.publisher.clone().map(SharedString::from),
        );
        add(
            "bigpicture.systems.fact.genre",
            Some(
                game.genres
                    .iter()
                    .take(2)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
                    .into(),
            ),
        );
        let players = if game
            .game_modes
            .iter()
            .any(|m| matches!(m, GameMode::Local | GameMode::Coop))
        {
            Some(t("bigpicture.systems.players.multi"))
        } else if game.game_modes.contains(&GameMode::Single) {
            Some(t("bigpicture.systems.players.single"))
        } else {
            None
        };
        add("bigpicture.systems.fact.players", players);
        let minutes = library.playtime_minutes(&id);
        let when = library.last_played(&id).and_then(text::last_played);
        let played = match (minutes, when) {
            (0, None) => None,
            (_, None) => Some(text::playtime(minutes)),
            (_, Some(when)) => Some(format!("{} · {when}", text::playtime(minutes)).into()),
        };
        add("bigpicture.systems.fact.played", played);
        facts
    }

    /// "RetroAchievements 14 of 32 · 135 points" over a progress bar, for a
    /// game whose totals are known.
    pub(super) fn achievement_bar(
        &self,
        game: &GameInfo,
        compact: bool,
        c: Colors,
    ) -> Option<AnyElement> {
        let totals = self
            .systems
            .details
            .get(&game.id())?
            .achievements
            .as_ref()?;
        if totals.total == 0 {
            return None;
        }
        let share = totals.unlocked as f32 / totals.total as f32;
        let progress = t_args(
            "bigpicture.systems.achievements_progress",
            &[
                ("unlocked", totals.unlocked.to_string().as_str()),
                ("total", totals.total.to_string().as_str()),
            ],
        );
        let points = (!compact && totals.points_total > 0).then(|| {
            t_args(
                "bigpicture.systems.achievements_points",
                &[("points", totals.points_unlocked.to_string().as_str())],
            )
        });
        let name = if game.runner().plays_roms() {
            SharedString::new_static("RetroAchievements")
        } else {
            t("bigpicture.systems.achievements")
        };
        Some(
            v_flex()
                .id("bp-system-achievements")
                .role(Role::Meter)
                .aria_label(SharedString::from(format!("{name}: {progress}")))
                .w_full()
                .gap_2()
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(Icon::new(IconName::Trophy).small())
                        .child(div().font_bold().child(name))
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_color(c.foreground.opacity(0.7))
                                .child(match points {
                                    Some(p) => SharedString::from(format!("{progress} · {p}")),
                                    None => progress,
                                }),
                        ),
                )
                .child(
                    div()
                        .h(rems(0.5))
                        .w_full()
                        .rounded_full()
                        .bg(c.foreground.opacity(0.14))
                        .child(
                            div()
                                .h_full()
                                .w(gpui_kit::relative(share.clamp(0.0, 1.0)))
                                .rounded_full()
                                .bg(c.green),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Play (or install), Game page and favourite buttons for `game`, which
    /// must be the focused game of the tab drawn.
    pub(in crate::view) fn game_actions(
        &self,
        game: &GameInfo,
        prefix: &'static str,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui_kit::ClickEvent;
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        let action = crate::model::cover_action(Self::game_state(game, cx));
        let id = game.id();
        let favourite = models(cx).library.read(cx).is_favourite(&id);
        let page_id = id.clone();
        let fav_id = id;
        h_flex()
            .gap_3()
            .child(
                Button::new(SharedString::from(format!("{prefix}-play")))
                    .primary()
                    .large()
                    .icon(action.map_or(IconName::Play, |a| a.icon()))
                    .label(action.map_or_else(|| t("bigpicture.hint.details"), |a| a.label()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(game) = this.tab_game().cloned() {
                            this.cover_command(game, window, cx);
                        }
                        this.focus.focus(window, cx);
                    })),
            )
            .child(
                Button::new(SharedString::from(format!("{prefix}-page")))
                    .large()
                    .label(t("bigpicture.systems.game_page"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.open_page(page_id.clone(), cx);
                        this.focus.focus(window, cx);
                    })),
            )
            .child(
                Button::new(SharedString::from(format!("{prefix}-fav")))
                    .large()
                    .icon(IconName::Star)
                    .when(favourite, |b| b.text_color(c.yellow))
                    .accessibility_label(t("bigpicture.page.favourite"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.set_favourite(fav_id.clone(), !favourite, cx);
                        this.focus.focus(window, cx);
                    })),
            )
            .into_any_element()
    }
}
