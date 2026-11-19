//! A system's games as a spotlight: the focused game's art behind its
//! title, facts, description and actions, over a strip of the system's
//! covers.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, SpringAnimation, Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::motion::rise_in;

use super::BigPictureView;
use crate::layout::{FOCUS_SCALE, Metrics, TILE_GAP, strip_range, strip_start, strip_tiles};
use crate::model::cover_action;
use crate::view::Colors;
use crate::view::home::{InfoStyle, SCROLL_SPRING};
use crate::view::tile::{Cover, CoverSlot};

impl BigPictureView {
    pub(in crate::view) fn render_system_spotlight(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let geo = m.system_spotlight();
        let (ix, len) = match self.systems.tab.open.as_ref() {
            Some(o) => (o.ix, o.games.len()),
            None => return div().into_any_element(),
        };
        let game = self
            .systems
            .tab
            .open
            .as_ref()
            .and_then(|o| o.game())
            .cloned();
        let key = game.as_ref().map(|g| g.id().key()).unwrap_or_default();
        let shape = self.look.theme().covers.shape;
        let position = (len > 0).then(|| {
            t_args(
                "bigpicture.library.position",
                &[
                    ("position", (ix + 1).to_string().as_str()),
                    ("total", len.to_string().as_str()),
                ],
            )
        });
        let top = self.system_header(c, m, if m.compact { 3.0 } else { 3.5 }, position, cx);

        let details = game.as_ref().map(|game| {
            let style = InfoStyle {
                title: if m.compact { 2.5 } else { 4.0 },
                logo: if m.compact { 4.0 } else { 7.0 },
                lines: geo.lines,
                centered: false,
                max_w: m.width * 0.6,
            };
            let info = self.game_info(game, style, c, window, cx);
            let state = Self::game_state(game, cx);
            let action = cover_action(state);
            let id = game.id();
            let favourite = models(cx).library.read(cx).is_favourite(&id);
            let page_id = id.clone();
            let fav_id = id.clone();
            v_flex().gap_4().child(info).child(
                h_flex()
                    .gap_3()
                    .child(
                        Button::new("bp-sys-spot-play")
                            .primary()
                            .large()
                            .icon(action.map_or(IconName::Play, |a| a.icon()))
                            .label(
                                action.map_or_else(|| t("bigpicture.hint.details"), |a| a.label()),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if let Some(game) = this.tab_game().cloned() {
                                    this.cover_command(game, window, cx);
                                }
                                this.focus.focus(window, cx);
                            })),
                    )
                    .child(
                        Button::new("bp-sys-spot-page")
                            .large()
                            .label(t("bigpicture.systems.game_page"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.open_page(page_id.clone(), cx);
                                this.focus.focus(window, cx);
                            })),
                    )
                    .child(
                        Button::new("bp-sys-spot-fav")
                            .large()
                            .icon(IconName::Star)
                            .when(favourite, |b| b.text_color(c.yellow))
                            .accessibility_label(t("bigpicture.page.favourite"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.set_favourite(fav_id.clone(), !favourite, cx);
                                this.focus.focus(window, cx);
                            })),
                    ),
            )
        });

        let tile = geo.tile;
        let slot = tile * FOCUS_SCALE + TILE_GAP;
        let shown = strip_tiles(m.width, m.gutter, tile);
        let start = strip_start(ix, len, shown);
        let range = strip_range(start, len, shown, 2);
        let first = range.start;
        let mut tiles = Vec::with_capacity(range.len());
        for i in range {
            let game = self.systems.tab.open.as_ref().expect("open").games[i].clone();
            let key = game.id().key();
            let cover = Cover {
                game,
                id: SharedString::from(format!("bp-sys-spot-{key}")),
                width: tile,
                scale: FOCUS_SCALE,
                shape,
                gap: TILE_GAP,
                focused: i == ix && self.overlay.is_none(),
                slot: CoverSlot::System(i),
            };
            tiles.push(self.render_cover(cover, c, window, cx));
        }
        let gutter = m.gutter - (slot - tile) / 2.0;
        let strip = div()
            .id("bp-sys-spot-strip")
            .w_full()
            .h(rems(geo.strip))
            .flex_shrink_0()
            .relative()
            .child(
                h_flex()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .children(tiles)
                    .with_spring(
                        "bp-sys-spot-scroll",
                        SpringAnimation::new(SCROLL_SPRING).to(start as f32),
                        move |el, v: f32| el.left(rems(gutter + (first as f32 - v) * slot)),
                    ),
            );

        v_flex()
            .size_full()
            .child(top)
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .px(rems(m.gutter))
                    .flex()
                    .items_center()
                    .when_some(details, |d, details| {
                        d.child(rise_in(
                            SharedString::from(format!("bp-sys-spot-info-{key}")),
                            details,
                            12.,
                        ))
                    }),
            )
            .child(strip)
            .into_any_element()
    }
}
