//! A system's games as a spotlight: the focused game's art behind its
//! title, facts, description and actions, over a strip of the system's
//! covers.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, SpringAnimation, Styled as _, Window, div, rems,
};
use irori_ui::i18n::t_args;
use irori_ui::motion::rise_in;

use super::BigPictureView;
use crate::layout::{FOCUS_SCALE, Metrics, TILE_GAP, strip_range, strip_start, strip_tiles};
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
        let ratio_override = self
            .systems
            .tab
            .open
            .as_ref()
            .and_then(|o| crate::view::tile::console_list_ratio(&o.games, shape, cx));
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
            let actions = self.game_actions(game, "bp-sys-spot", c, cx);
            v_flex().gap_4().child(info).child(actions)
        });

        let tile = geo.tile;
        let slot = tile * FOCUS_SCALE + TILE_GAP;
        let shown = strip_tiles(m.width, m.gutter, tile);
        let start = strip_start(ix, len, shown);
        let range = strip_range(start, len, shown, 2);
        let first = range.start;
        let mut tiles = Vec::with_capacity(range.len());
        for i in range {
            let Some(game) = self.systems.tab.open_game(i) else {
                continue;
            };
            let key = game.id().key();
            let cover = Cover {
                game,
                id: SharedString::from(format!("bp-sys-spot-{key}")),
                width: tile,
                scale: FOCUS_SCALE,
                shape,
                ratio_override,
                gap: TILE_GAP,
                focused: i == ix && self.overlay.is_none(),
                slot: CoverSlot::System(i),
                expand_wide: false,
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
