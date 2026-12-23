//! Home's Console layout: the focused game in a hero (its row's name, title,
//! system or store, emulator, playtime, achievements and buttons) over a
//! filter strip (recent games, favourites, stores, systems, then "All
//! systems") and the covers of the chosen filter. The strip's filters are
//! Home's rows, so the shoulders (and Up and Down) change the row and each
//! filter remembers its focused cover.

use gpui_kit::assets::IconName;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::rise_in;

use super::systems::active_kind;
use super::{BigPictureView, Colors, Tab};
use crate::layout::Metrics;
use crate::text;
use crate::view::chrome::glyph;
use irori_ui::gamepad::GamepadInput;

impl BigPictureView {
    /// The hero's facts: system or store with the emulator, playtime and
    /// achievements, as far as they are known.
    fn console_facts(
        &self,
        game: &irori_core::GameInfo,
        c: Colors,
        cx: &gpui_kit::App,
    ) -> AnyElement {
        let library = irori_ui::models(cx).library.read(cx);
        let minutes = library.playtime_minutes(&game.id());
        let detail = self.systems.details.get(&game.id());
        let system = game.system.as_deref().and_then(irori_engines::systems::get);
        let badge = system.map_or_else(
            || text::store_name(game.runner()),
            |s| SharedString::from(s.short.clone()),
        );
        let origin = detail
            .and_then(|d| d.engine.clone())
            .map(|(engine, _)| engine)
            .unwrap_or_default();
        let played = if minutes > 0 {
            t_args(
                "bigpicture.info.played",
                &[("playtime", text::playtime(minutes).as_str())],
            )
        } else {
            t("bigpicture.info.never_played")
        };
        let trophies = detail
            .and_then(|d| d.achievements.as_ref())
            .filter(|a| a.total > 0)
            .map(|a| {
                t_args(
                    "bigpicture.systems.achievements_progress",
                    &[
                        ("unlocked", a.unlocked.to_string().as_str()),
                        ("total", a.total.to_string().as_str()),
                    ],
                )
            });
        let dim = c.foreground.opacity(0.8);
        let dot = || {
            div()
                .text_color(c.foreground.opacity(0.45))
                .child("·")
                .into_any_element()
        };
        let mut facts: Vec<AnyElement> = Vec::new();
        if !origin.is_empty() {
            facts.push(origin.into_any_element());
            facts.push(dot());
        }
        facts.push(played.into_any_element());
        if let Some(trophies) = trophies {
            facts.push(dot());
            facts.push(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Icon::new(IconName::Trophy).small())
                    .child(trophies)
                    .into_any_element(),
            );
        }
        h_flex()
            .gap_4()
            .items_center()
            .text_lg()
            .text_color(dim)
            .child(Tag::secondary().child(badge))
            .children(facts)
            .into_any_element()
    }

    fn filter_strip(&self, c: Colors, m: Metrics, cx: &mut Context<Self>) -> AnyElement {
        let kind = active_kind(cx);
        let lens = self.lens();
        let focused = self.grid.focused(&lens).map(|(r, _)| r).unwrap_or(0);
        // Long strips start a little before the focused filter.
        let start = focused
            .saturating_sub(3)
            .min(self.rows.len().saturating_sub(1));
        let mut items: Vec<AnyElement> = Vec::new();
        for ix in start..self.rows.len() {
            let row = &self.rows[ix];
            if ix > start && self.rows[ix - 1].kind.strip_group() != row.kind.strip_group() {
                items.push(
                    div()
                        .h(rems(1.5))
                        .w(rems(0.1))
                        .flex_shrink_0()
                        .bg(c.foreground.opacity(0.25))
                        .into_any_element(),
                );
            }
            let on = ix == focused;
            items.push(
                div()
                    .id(("bp-console-filter", ix))
                    .role(Role::Tab)
                    .aria_selected(on)
                    .flex_shrink_0()
                    .pb_1()
                    .text_xl()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if on {
                        c.primary
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .map(|d| {
                        if on {
                            d.font_bold().text_color(c.foreground)
                        } else {
                            d.text_color(c.foreground.opacity(0.7))
                        }
                    })
                    .child(row.kind.strip_label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let lens = this.lens();
                        let col = this.grid.column(ix);
                        this.grid.set(ix, col, &lens);
                        this.after_focus_change(cx);
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element(),
            );
        }
        let all_systems = h_flex()
            .id("bp-console-all-systems")
            .role(Role::Button)
            .flex_shrink_0()
            .gap_1()
            .items_center()
            .pb_1()
            .text_xl()
            .cursor_pointer()
            .text_color(c.foreground.opacity(0.7))
            .child(t("bigpicture.console.all_systems"))
            .child(Icon::new(IconName::ChevronRight).small())
            .on_click(cx.listener(|this, _, window, cx| {
                this.set_tab(Tab::Systems, cx);
                this.focus.focus(window, cx);
            }));
        h_flex()
            .id("bp-console-strip")
            .role(Role::Toolbar)
            .w_full()
            .h(rems(m.console().strip_bar))
            .flex_shrink_0()
            .px(rems(m.gutter))
            .gap_6()
            .items_center()
            .child(glyph(GamepadInput::PrevPage, kind, c, cx))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_6()
                    .items_center()
                    .overflow_hidden()
                    .children(items)
                    .child(all_systems),
            )
            .child(glyph(GamepadInput::NextPage, kind, c, cx))
            .into_any_element()
    }

    pub(super) fn render_console(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let geo = m.console();
        let lens = self.lens();
        let focused = self.grid.focused(&lens);
        let (row_ix, _) = focused.unwrap_or((0, 0));
        let shape = self.look.theme().covers.shape;
        let game = self.tab_game().cloned();
        let key = game.as_ref().map(|g| g.id().key()).unwrap_or_default();
        let caption = self.rows.get(row_ix).map(|r| r.kind.title());

        let hero = game.as_ref().map(|game| {
            let state = Self::game_state(game, cx);
            let _ = state;
            v_flex()
                .w_full()
                .gap_3()
                .justify_center()
                .child(
                    div()
                        .text_color(c.foreground.opacity(0.65))
                        .font_bold()
                        .text_lg()
                        .child(caption.clone().unwrap_or_default()),
                )
                .child(
                    div()
                        .id("bp-title")
                        .role(Role::Heading)
                        .max_w(rems(m.width * 0.8))
                        .text_size(rems(if m.compact { 2.25 } else { 4.0 }))
                        .line_height(rems(if m.compact { 2.75 } else { 5.0 }))
                        .font_extrabold()
                        .line_clamp(1)
                        .child(SharedString::from(game.title.clone())),
                )
                .child(self.console_facts(game, c, cx))
                .child(self.game_actions(game, "bp-console", c, cx))
        });
        let hero = div()
            .w_full()
            .h(rems(geo.hero))
            .flex_shrink_0()
            .px(rems(m.gutter))
            .flex()
            .items_center()
            .when_some(hero, |d, hero| {
                d.child(rise_in(
                    SharedString::from(format!("bp-console-hero-{key}")),
                    hero,
                    12.,
                ))
            });
        let covers =
            div().flex_1().min_h_0().w_full().child(
                self.render_strip_covers(row_ix, focused, geo.tile, shape, c, m, window, cx),
            );
        v_flex()
            .size_full()
            .child(hero)
            .child(self.filter_strip(c, m, cx))
            .child(covers)
            .into_any_element()
    }
}
