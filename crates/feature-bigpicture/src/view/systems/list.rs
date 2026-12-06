//! A system's games as a list: titles in a column, the focused game's
//! details beside it (cover, facts, Play, description, achievements and the
//! emulator it plays with).

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Role, SharedString, SpringAnimation,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::t;
use irori_ui::models;

use super::BigPictureView;
use super::parts::active_kind;
use crate::gamepad::GamepadInput;
use crate::layout::{Metrics, strip_range, strip_start};
use crate::model::cover_action;
use crate::text;
use crate::view::Colors;
use crate::view::chrome::glyph;
use crate::view::home::SCROLL_SPRING;

impl BigPictureView {
    fn system_row(
        &self,
        ix: usize,
        game: &Arc<GameInfo>,
        focused: bool,
        row: f32,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let library = models(cx).library.read(cx);
        let favourite = library.is_favourite(&game.id());
        let minutes = library.playtime_minutes(&game.id());
        let dim = !game.is_installed && !focused;
        h_flex()
            .id(("bp-sys-row", ix))
            .role(Role::ListItem)
            .aria_label(SharedString::from(game.title.clone()))
            .aria_selected(focused)
            .w_full()
            .h(rems(row - 0.25))
            .px_4()
            .gap_2()
            .items_center()
            .rounded(c.radius_lg)
            .cursor_pointer()
            .border_2()
            .map(|d| {
                if focused {
                    d.border_color(c.foreground)
                        .bg(c.primary.opacity(0.18))
                        .font_bold()
                } else {
                    d.border_color(gpui_kit::transparent_black())
                }
            })
            .text_xl()
            .child(
                div()
                    .w(rems(1.25))
                    .flex_shrink_0()
                    .text_color(if favourite {
                        c.yellow
                    } else {
                        c.foreground.opacity(0.0)
                    })
                    .child(Icon::new(IconName::Star).small()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(dim, |d| d.text_color(c.foreground.opacity(0.6)))
                    .child(SharedString::from(game.title.clone())),
            )
            .when(minutes > 0, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_base()
                        .text_color(c.foreground.opacity(0.65))
                        .child(text::playtime(minutes)),
                )
            })
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                let already = this.systems.tab.open.as_ref().is_some_and(|o| o.ix == ix);
                this.focus_system_game(ix, cx);
                if already
                    && e.click_count() >= 2
                    && let Some(game) = this.tab_game().cloned()
                {
                    this.cover_command(game, window, cx);
                }
                this.focus.focus(window, cx);
            }))
            .into_any_element()
    }

    fn system_detail(
        &self,
        game: &Arc<GameInfo>,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let geo = m.system_list();
        let (panel_w, cover_w, cover_h) = (geo.panel_w, geo.cover_w, geo.cover_h);
        let shape = self.look.theme().covers.shape;
        let art = shape
            .art(game)
            .and_then(|url| art_img(url, physical_width(rems(cover_w), window), false, cx));
        let facts = Self::game_facts(game, cx);
        let state = Self::game_state(game, cx);
        let action = cover_action(state);
        let detail = self.systems.details.get(&game.id());
        let engine = detail.and_then(|d| d.engine.clone());
        let bar = self.achievement_bar(game, false, c);
        let has_bar = bar.is_some();
        let kind = active_kind(cx);
        let description = (!m.compact).then(|| text::description(game)).flatten();
        let id = game.id();
        v_flex()
            .id("bp-sys-detail")
            .w(rems(panel_w))
            .flex_shrink_0()
            .gap_4()
            .child(
                h_flex()
                    .gap_6()
                    .items_start()
                    .child(
                        div()
                            .w(rems(cover_w))
                            .h(rems(cover_h))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .rounded(c.radius_lg)
                            .bg(c.muted)
                            .when_some(art, |d, img| {
                                d.child(
                                    img.image_cache(&self.image_cache)
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_3()
                            .child(
                                div()
                                    .id("bp-sys-title")
                                    .role(Role::Heading)
                                    .text_size(rems(if m.compact { 1.75 } else { 2.5 }))
                                    .font_extrabold()
                                    .line_clamp(2)
                                    .child(SharedString::from(game.title.clone())),
                            )
                            .child(v_flex().gap_1().text_base().children(facts.into_iter().map(
                                |(key, value)| {
                                    h_flex()
                                        .gap_4()
                                        .child(
                                            div()
                                                .w(rems(6.5))
                                                .flex_shrink_0()
                                                .text_color(c.foreground.opacity(0.65))
                                                .child(key),
                                        )
                                        .child(div().min_w_0().truncate().child(value))
                                },
                            )))
                            .child(
                                h_flex().child(
                                    Button::new("bp-sys-play")
                                        .primary()
                                        .large()
                                        .icon(action.map_or(IconName::Play, |a| a.icon()))
                                        .label(action.map_or_else(
                                            || t("bigpicture.hint.details"),
                                            |a| a.label(),
                                        ))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                if let Some(game) = this.tab_game().cloned() {
                                                    this.cover_command(game, window, cx);
                                                }
                                                this.focus.focus(window, cx);
                                            },
                                        )),
                                ),
                            ),
                    ),
            )
            .when_some(description, |d, text| {
                d.child(
                    div()
                        .text_base()
                        .line_clamp(3)
                        .text_color(c.foreground.opacity(0.75))
                        .child(text),
                )
            })
            .child(
                v_flex()
                    .rounded(c.radius_lg)
                    .overflow_hidden()
                    .bg(c.foreground.opacity(0.08))
                    .when_some(bar, |d, bar| d.child(div().px_4().py_3().child(bar)))
                    .when_some(engine, |d, (label, can_change)| {
                        d.child(
                            h_flex()
                                .id("bp-sys-engine")
                                .role(Role::Button)
                                .aria_label(label.clone())
                                .p_4()
                                .gap_3()
                                .items_center()
                                .border_color(c.foreground.opacity(0.1))
                                .when(has_bar, |d| d.border_t_1())
                                .when(can_change, |d| d.cursor_pointer())
                                .child(Icon::new(IconName::Cpu))
                                .child(div().flex_1().min_w_0().truncate().font_bold().child(label))
                                .when(can_change, |d| {
                                    d.child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .text_color(c.foreground.opacity(0.8))
                                            .child(glyph(GamepadInput::Search, kind, c, cx))
                                            .child(t("bigpicture.systems.change")),
                                    )
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let game = this
                                        .systems
                                        .tab
                                        .open
                                        .as_ref()
                                        .and_then(|o| o.game())
                                        .cloned();
                                    if let Some(game) = game.filter(|g| g.id() == id) {
                                        this.cycle_game_engine(game, window, cx);
                                    }
                                    this.focus.focus(window, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(in crate::view) fn render_system_list(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let geo = m.system_list();
        let (ix, len, sort) = match self.systems.tab.open.as_ref() {
            Some(o) => (o.ix, o.games.len(), o.sort),
            None => return div().into_any_element(),
        };
        let header = self.system_header(c, m, geo.header, Some(sort.label()), cx);
        if len == 0 {
            return v_flex()
                .size_full()
                .child(header)
                .child(
                    div()
                        .px(rems(m.gutter))
                        .text_xl()
                        .text_color(c.foreground.opacity(0.7))
                        .child(t("bigpicture.systems.no_games")),
                )
                .into_any_element();
        }
        let start = strip_start(ix.saturating_sub(geo.rows_shown / 2), len, geo.rows_shown);
        let range = strip_range(start, len, geo.rows_shown, 1);
        let first = range.start;
        let rows: Vec<AnyElement> = range
            .map(|i| {
                let game = self.systems.tab.open.as_ref().expect("open").games[i].clone();
                self.system_row(i, &game, i == ix, geo.row, c, cx)
            })
            .collect();
        let row_h = geo.row;
        let list = div()
            .id("bp-sys-list")
            .role(Role::List)
            .w(rems(geo.list_w))
            .h_full()
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .child(
                v_flex()
                    .absolute()
                    .left_0()
                    .right_0()
                    .children(rows)
                    .with_spring(
                        "bp-sys-list-scroll",
                        SpringAnimation::new(SCROLL_SPRING).to(start as f32),
                        move |el, v: f32| el.top(rems((first as f32 - v) * row_h)),
                    ),
            );
        let game = self
            .systems
            .tab
            .open
            .as_ref()
            .and_then(|o| o.game())
            .cloned();
        let detail = game.map(|g| self.system_detail(&g, c, m, window, cx));
        v_flex()
            .size_full()
            .child(header)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(rems(m.gutter))
                    .gap_8()
                    .items_start()
                    .child(list)
                    .when_some(detail, |d, detail| d.child(detail)),
            )
            .into_any_element()
    }
}
