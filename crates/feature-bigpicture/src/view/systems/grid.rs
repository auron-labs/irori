//! A system's games as a grid of covers: filter chips with counts, the sort,
//! a letter rail beside the covers and the focused game's summary below.

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, SpringAnimation, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};

use super::BigPictureView;
use super::parts::active_kind;
use crate::layout::systems::{GRID_INSET, RAIL};
use crate::layout::{GRID_FOCUS_SCALE, Metrics, TILE_GAP, strip_range, strip_start};
use crate::systems;
use crate::view::Colors;
use crate::view::chrome::glyph;
use crate::view::home::SCROLL_SPRING;
use crate::view::tile::{Cover, CoverSlot};
use irori_ui::gamepad::GamepadInput;

impl BigPictureView {
    fn system_chips(&self, c: Colors, m: Metrics, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = self.systems.tab.open.as_ref() else {
            return div().into_any_element();
        };
        let kind = active_kind(cx);
        let chips = open.chips.clone();
        let current = open.chip;
        let sort = open.sort;
        h_flex()
            .id("bp-sys-chips")
            .role(Role::Toolbar)
            .w_full()
            .h(rems(3.25))
            .flex_shrink_0()
            .px(rems(m.gutter))
            .gap_6()
            .items_center()
            .child(glyph(GamepadInput::PrevTrigger, kind, c, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_6()
                    .overflow_hidden()
                    .text_lg()
                    .children(chips.into_iter().enumerate().map(|(i, (chip, count))| {
                        let on = chip == current;
                        h_flex()
                            .id(("bp-sys-chip", i))
                            .role(Role::Tab)
                            .aria_selected(on)
                            .flex_shrink_0()
                            .gap_2()
                            .items_baseline()
                            .pb_1()
                            .cursor_pointer()
                            .border_b_2()
                            .border_color(if on {
                                c.primary
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .text_color(if on {
                                c.foreground
                            } else {
                                c.foreground.opacity(0.7)
                            })
                            .when(on, |d| d.font_bold())
                            .child(chip.label())
                            .child(
                                div()
                                    .text_base()
                                    .text_color(c.foreground.opacity(0.55))
                                    .child(count.to_string()),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_system_chip(chip, cx);
                                this.focus.focus(window, cx);
                            }))
                    })),
            )
            .child(glyph(GamepadInput::NextTrigger, kind, c, cx))
            .child(
                h_flex()
                    .id("bp-sys-sort")
                    .role(Role::Button)
                    .aria_label(t_args(
                        "bigpicture.systems.sort_by",
                        &[("sort", sort.label().as_str())],
                    ))
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .cursor_pointer()
                    .text_lg()
                    .text_color(c.foreground.opacity(0.85))
                    .child(glyph(GamepadInput::Search, kind, c, cx))
                    .child(sort.label())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.cycle_system_sort(cx);
                        this.focus.focus(window, cx);
                    })),
            )
            .into_any_element()
    }

    /// The letters beside the covers, as many as fit.
    fn letter_rail(&self, height: f32, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = self.systems.tab.open.as_ref() else {
            return div().into_any_element();
        };
        if !open.alphabetical() {
            return div().w(rems(RAIL)).into_any_element();
        }
        let letters = systems::letters(&open.games);
        let fit = ((height / 2.0).floor() as usize).max(1);
        // Too many letters for the height: every nth, plus the current one.
        let every = letters.len().div_ceil(fit).max(1);
        let current = letters
            .iter()
            .rposition(|(_, first)| *first <= open.ix)
            .unwrap_or(0);
        v_flex()
            .id("bp-sys-rail")
            .role(Role::List)
            .w(rems(RAIL))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .children(
                letters
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, (letter, first))| {
                        Some(i)
                            .filter(|i| i % every == 0 || *i == current)
                            .map(|i| {
                                let on = i == current;
                                div()
                                    .id(("bp-sys-letter", i))
                                    .role(Role::ListItem)
                                    .h(rems(2.0))
                                    .w(rems(2.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .text_base()
                                    .map(|d| {
                                        if on {
                                            d.font_bold().bg(c.foreground).text_color(c.background)
                                        } else {
                                            d.text_color(c.foreground.opacity(0.7))
                                        }
                                    })
                                    .child(SharedString::from(letter.to_string()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.focus_system_game(first, cx);
                                        this.focus.focus(window, cx);
                                    }))
                            })
                    }),
            )
            .into_any_element()
    }

    pub(in crate::view) fn render_system_grid(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let geo = m.system_grid();
        let (ix, len) = match self.systems.tab.open.as_ref() {
            Some(o) => (o.ix, o.games.len()),
            None => return div().into_any_element(),
        };
        let header = self.system_header(c, m, geo.header, None, cx);
        let chips = self.system_chips(c, m, cx);
        let shape = self.look.theme().covers.shape;
        let ratio_override = self
            .systems
            .tab
            .open
            .as_ref()
            .and_then(|o| crate::view::tile::console_list_ratio(&o.games, shape, cx));
        let rows = len.div_ceil(geo.cols);
        let start = strip_start(ix / geo.cols, rows, geo.rows_shown);
        let range = strip_range(start, rows, geo.rows_shown + 1, 1);
        let first = range.start;
        let row_h = geo.row;
        let mut grid_rows = Vec::with_capacity(range.len());
        for row in range {
            let mut tiles = Vec::with_capacity(geo.cols);
            for i in row * geo.cols..((row + 1) * geo.cols).min(len) {
                let Some(game) = self.systems.tab.open_game(i) else {
                    continue;
                };
                let key = game.id().key();
                let cover = Cover {
                    game,
                    id: SharedString::from(format!("bp-sys-grid-{key}")),
                    width: geo.tile,
                    scale: GRID_FOCUS_SCALE,
                    shape,
                    ratio_override,
                    gap: TILE_GAP,
                    focused: i == ix && self.overlay.is_none(),
                    slot: CoverSlot::System(i),
                    expand_wide: false,
                };
                tiles.push(self.render_cover(cover, c, window, cx));
            }
            grid_rows.push(h_flex().h(rems(row_h)).items_center().children(tiles));
        }
        let grid_h = m.area() - geo.header - geo.chips - geo.summary;
        let grid = div()
            .id("bp-sys-grid")
            .role(Role::Grid)
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .overflow_hidden()
            .when(len == 0, |d| {
                d.child(
                    div()
                        .pt_6()
                        .text_xl()
                        .text_color(c.foreground.opacity(0.7))
                        .child(t("bigpicture.systems.no_games")),
                )
            })
            .when(len > 0, |d| {
                d.child(
                    v_flex()
                        .absolute()
                        .left(rems(
                            GRID_INSET - (geo.tile * (GRID_FOCUS_SCALE - 1.0) + TILE_GAP) / 2.0,
                        ))
                        .right_0()
                        .children(grid_rows)
                        .with_spring(
                            "bp-sys-grid-scroll",
                            SpringAnimation::new(SCROLL_SPRING).to(start as f32),
                            move |el, v: f32| el.top(rems(GRID_INSET + (first as f32 - v) * row_h)),
                        ),
                )
            });

        let game = self
            .systems
            .tab
            .open
            .as_ref()
            .and_then(|o| o.game())
            .cloned();
        let summary = game.map(|game| {
            let facts: Vec<SharedString> = Self::game_facts(&game, cx)
                .into_iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(_, v)| v)
                .collect();
            let bar = self.achievement_bar(&game, true, c);
            h_flex()
                .id("bp-sys-summary")
                .w_full()
                .h(rems(geo.summary))
                .flex_shrink_0()
                .px(rems(m.gutter))
                .gap_8()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .id("bp-sys-title")
                                .role(Role::Heading)
                                .min_w_0()
                                .truncate()
                                .text_size(rems(if m.compact { 1.5 } else { 2.25 }))
                                .font_extrabold()
                                .child(SharedString::from(game.title.clone())),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_lg()
                                .text_color(c.foreground.opacity(0.75))
                                .child(SharedString::from(
                                    facts
                                        .iter()
                                        .map(|f| f.as_str())
                                        .collect::<Vec<_>>()
                                        .join(" · "),
                                )),
                        ),
                )
                .when_some(bar, |d, bar| {
                    d.child(div().w(rems(20.0)).flex_shrink_0().child(bar))
                })
        });

        v_flex()
            .size_full()
            .child(header)
            .child(chips)
            .child(
                h_flex()
                    .w_full()
                    .h(rems(grid_h))
                    .flex_shrink_0()
                    .pl(rems(m.gutter - GRID_INSET))
                    .pr(rems(m.gutter - 0.0))
                    .child(grid)
                    .child(self.letter_rail(grid_h, c, cx)),
            )
            .when_some(summary, |d, s| d.child(s))
            .into_any_element()
    }
}
