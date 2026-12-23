//! The Systems page: a carousel of tiles, one per system (or collection),
//! the focused one larger and showing its latest covers, with the system's
//! name, facts and last played games below. The tiles glide on springs, each
//! toward its place relative to the focus, and only those near the view are
//! built.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, BoxShadow, Context, Hsla, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Role, SharedString, SpringAnimation,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, img,
    linear_color_stop, linear_gradient, point, px, rems,
};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::art_tint;

use super::BigPictureView;
use super::parts::count_label;
use crate::layout::Metrics;
use crate::systems::{Entry, Kind};
use crate::text;
use crate::theme::Rgb;
use crate::view::Colors;
use crate::view::chrome::glyph;
use crate::view::home::SCROLL_SPRING;
use irori_ui::gamepad::GamepadInput;

impl BigPictureView {
    /// The colour of an entry's tile: a system's own, held to a middle
    /// lightness so text reads on it, or a collection's.
    fn entry_tint(entry: &Entry, c: Colors, cx: &gpui_kit::App) -> Hsla {
        if let Some([background, _]) = &entry.colors
            && let Some(rgb) = Rgb::parse(background)
        {
            return art_tint(rgb.0, cx);
        }
        irori_ui::categories::colour(entry.colour.as_deref(), cx).unwrap_or(c.muted_foreground)
    }

    fn kind_switch(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let kind = self.systems.tab.kind;
        let gp = super::parts::active_kind(cx);
        h_flex()
            .flex_shrink_0()
            .gap_3()
            .items_center()
            .child(glyph(GamepadInput::PrevPage, gp, c, cx))
            .child(
                h_flex()
                    .id("bp-systems-kinds")
                    .role(Role::RadioGroup)
                    .p_1()
                    .gap_1()
                    .rounded_full()
                    .bg(c.foreground.opacity(0.08))
                    .children(Kind::ALL.into_iter().enumerate().map(|(i, k)| {
                        let on = k == kind;
                        div()
                            .id(("bp-systems-kind", i))
                            .role(Role::RadioButton)
                            .aria_selected(on)
                            .px_5()
                            .py_2()
                            .rounded_full()
                            .text_lg()
                            .cursor_pointer()
                            .map(|d| {
                                if on {
                                    d.bg(c.foreground.opacity(0.16))
                                        .text_color(c.foreground)
                                        .font_bold()
                                } else {
                                    d.text_color(c.foreground.opacity(0.8))
                                }
                            })
                            .child(k.label())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.switch_systems_kind(k, cx);
                                this.focus.focus(window, cx);
                            }))
                    })),
            )
            .child(glyph(GamepadInput::NextPage, gp, c, cx))
            .into_any_element()
    }

    fn render_tile(
        &self,
        ix: usize,
        entry: &Entry,
        m: Metrics,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let geo = m.carousel();
        let focus = self.systems.tab.tile;
        let count = self.systems.tab.entries.len();
        let focused = ix == focus;
        let tint = Self::entry_tint(entry, c, cx);
        let missing = matches!(&entry.source, crate::systems::Source::System(id) if self.systems.bios_missing.contains(id));
        let shape = self.look.theme().covers.shape;
        let art = match &entry.source {
            crate::systems::Source::System(id) => crate::art::console_art(id),
            crate::systems::Source::Category(_) => None,
        };
        // A system with a picture of its console shows that; the rest show
        // the covers of their latest games on the focused tile.
        let covers: Vec<AnyElement> = if focused && art.is_none() {
            entry
                .recent
                .iter()
                .take(2)
                .rev()
                .enumerate()
                .filter_map(|(i, game)| {
                    let url = shape.art(game)?;
                    let img = art_img(
                        url,
                        physical_width(rems(geo.focus_w * 0.45), window),
                        false,
                        cx,
                    )?;
                    Some(
                        div()
                            .absolute()
                            .top(rems(1.25 + i as f32 * 0.75))
                            .left(rems(geo.focus_w * (0.12 + i as f32 * 0.24)))
                            .w(rems(geo.focus_w * 0.42))
                            .h(rems(geo.focus_w * 0.42 * 1.4))
                            .overflow_hidden()
                            .rounded(c.radius)
                            .shadow_md()
                            .child(
                                img.image_cache(&self.image_cache)
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            )
                            .into_any_element(),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let status = if missing {
            h_flex()
                .gap_2()
                .items_center()
                .text_color(c.yellow)
                .child(Icon::new(IconName::TriangleAlert).small())
                .child(t("bigpicture.systems.bios_missing"))
                .into_any_element()
        } else {
            div()
                .when(focused, |d| d.font_bold())
                .child(count_label(entry.games))
                .into_any_element()
        };
        let id = SharedString::from(format!("bp-sys-tile-{ix}-{}", entry.name));
        let spring_id = id.clone();
        div()
            .id(id)
            .role(Role::ListItem)
            .aria_label(SharedString::from(format!(
                "{}, {}",
                entry.name,
                count_label(entry.games)
            )))
            .aria_selected(focused)
            .absolute()
            .overflow_hidden()
            .rounded(c.radius_lg)
            .cursor_pointer()
            .border_2()
            .border_color(if focused {
                c.primary
            } else {
                c.foreground.opacity(0.08)
            })
            .when(focused, |d| {
                d.shadow(vec![BoxShadow {
                    color: tint.opacity(0.35),
                    offset: point(px(0.), px(16.)),
                    blur_radius: px(56.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
            .bg(c.background)
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(tint.opacity(if focused { 0.45 } else { 0.5 }), 0.),
                linear_color_stop(tint.opacity(0.06), 1.),
            )))
            .children(covers)
            .when_some(art, |d, art| {
                d.child(
                    div()
                        .absolute()
                        .top(rems(geo.focus_h * 0.14))
                        .left_0()
                        .right_0()
                        .h(rems(geo.focus_h * 0.6))
                        .p_3()
                        .child(img(art).size_full().object_fit(ObjectFit::Contain)),
                )
            })
            .child(
                v_flex()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .pb_5()
                    .px_3()
                    .child(Self::system_mark(
                        entry,
                        if focused { 1.5 } else { 1.25 },
                        (if focused { geo.focus_w } else { geo.tile_w }) * 0.8,
                        if focused { 4.0 } else { 3.25 },
                        c,
                    ))
                    .child(div().text_color(c.foreground.opacity(0.8)).child(status)),
            )
            .when(!focused, |d| {
                d.child(
                    div().absolute().inset_0().bg(c
                        .background
                        .opacity(if ix.abs_diff(focus) > 1 { 0.6 } else { 0.3 })),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.systems.tab.tile == ix {
                    this.open_focused_system(cx);
                } else {
                    this.systems.tab.tile = ix;
                    cx.notify();
                }
                this.focus.focus(window, cx);
            }))
            .with_spring(
                spring_id,
                // Every tile springs toward the same focus position, so
                // they move together.
                SpringAnimation::new(SCROLL_SPRING).to(focus as f32),
                move |el, p: f32| {
                    let off = ix as f32 - p;
                    let w = geo.width_at(off);
                    let h = geo.height_at(off);
                    let at = geo.anchor(p, count, m.width, m.gutter);
                    el.left(rems(at + geo.center_at(off) - w / 2.0))
                        .top(rems((geo.band() - h) / 2.0))
                        .w(rems(w))
                        .h(rems(h))
                },
            )
            .into_any_element()
    }

    pub(in crate::view) fn render_carousel_page(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let geo = m.carousel();
        let tab = &self.systems.tab;
        let Some(entry) = tab.entry().cloned() else {
            return v_flex()
                .size_full()
                .px(rems(m.gutter))
                .pt_6()
                .gap_4()
                .child(self.kind_switch(c, cx))
                .child(
                    div()
                        .text_xl()
                        .text_color(c.foreground.opacity(0.7))
                        .child(t(match tab.kind {
                            Kind::Consoles => "bigpicture.systems.empty_consoles",
                            Kind::Collections => "bigpicture.systems.empty_collections",
                        })),
                )
                .into_any_element();
        };
        let focus = tab.tile;
        let total_games: usize = tab.entries.iter().map(|e| e.games).sum();
        let side = geo.side(m.width);
        let from = focus.saturating_sub(side);
        let to = (focus + side + 1).min(tab.entries.len());
        let tiles: Vec<AnyElement> = (from..to)
            .map(|ix| {
                let entry = self.systems.tab.entries[ix].clone();
                self.render_tile(ix, &entry, m, c, window, cx)
            })
            .collect();
        let tint = Self::entry_tint(&entry, c, cx);

        let summary = t_args(
            match tab.kind {
                Kind::Consoles => "bigpicture.systems.summary_consoles",
                Kind::Collections => "bigpicture.systems.summary_collections",
            },
            &[
                ("systems", tab.entries.len().to_string().as_str()),
                ("games", total_games.to_string().as_str()),
            ],
        );
        let header = h_flex()
            .w_full()
            .h(rems(geo.header))
            .flex_shrink_0()
            .px(rems(m.gutter))
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .id("bp-systems-title")
                            .role(Role::Heading)
                            .text_size(rems(if m.compact { 1.75 } else { 2.25 }))
                            .font_extrabold()
                            .child(t("bigpicture.tab.systems")),
                    )
                    .child(
                        div()
                            .text_lg()
                            .text_color(c.foreground.opacity(0.65))
                            .child(summary),
                    ),
            )
            .child(self.kind_switch(c, cx));

        let dots = h_flex()
            .id("bp-systems-dots")
            .h(rems(geo.dots))
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .items_center()
            .justify_center()
            .children((0..self.systems.tab.entries.len().min(16)).map(|i| {
                let at = if self.systems.tab.entries.len() > 16 {
                    // Long lists show a window of dots around the focus.
                    (focus.saturating_sub(8) + i).min(self.systems.tab.entries.len() - 1)
                } else {
                    i
                };
                div()
                    .h(rems(0.4))
                    .w(rems(if at == focus { 1.75 } else { 0.4 }))
                    .rounded_full()
                    .bg(if at == focus {
                        c.primary
                    } else {
                        c.foreground.opacity(0.3)
                    })
            }));

        let facts = {
            let mut parts: Vec<String> = Vec::new();
            if let Some(maker) = &entry.maker {
                parts.push(maker.clone());
            }
            if let Some(year) = entry.year {
                parts.push(year.to_string());
            }
            parts.join(" · ")
        };
        let engine = match &entry.source {
            crate::systems::Source::System(id) => self.systems.engines.get(id).cloned(),
            _ => None,
        };
        let chip = |icon: IconName, text: SharedString| {
            h_flex()
                .gap_2()
                .items_center()
                .px_4()
                .h(rems(2.75))
                .rounded_full()
                .bg(c.foreground.opacity(0.1))
                .text_color(c.foreground.opacity(0.85))
                .child(Icon::new(icon).small())
                .child(text)
        };
        let info = v_flex()
            .w_full()
            .h(rems(geo.info))
            .flex_shrink_0()
            .px(rems(m.gutter))
            .gap_3()
            .items_center()
            .child(
                div()
                    .id("bp-systems-name")
                    .role(Role::Heading)
                    .max_w_full()
                    .min_w_0()
                    .truncate()
                    .text_size(rems(if m.compact { 2.0 } else { 3.0 }))
                    .font_extrabold()
                    .child(SharedString::from(entry.name.clone())),
            )
            .when(!facts.is_empty(), |d| {
                d.child(
                    div()
                        .text_lg()
                        .text_color(c.foreground.opacity(0.8))
                        .child(SharedString::from(facts)),
                )
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_3()
                    .pt_2()
                    .when(entry.favourites > 0, |d| {
                        d.child(chip(
                            IconName::Star,
                            t_args(
                                "bigpicture.systems.favourites_count",
                                &[("count", entry.favourites.to_string().as_str())],
                            ),
                        ))
                    })
                    .when(entry.minutes > 0, |d| {
                        d.child(chip(
                            IconName::Clock,
                            t_args(
                                "bigpicture.systems.played_total",
                                &[("playtime", text::playtime(entry.minutes).as_str())],
                            ),
                        ))
                    })
                    .when_some(engine, |d, engine| d.child(chip(IconName::Cpu, engine))),
            );

        // The tiles fade into the page where they leave the band.
        let fade = |left: bool| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(rems(6.0))
                .map(|d| if left { d.left_0() } else { d.right_0() })
                .bg(linear_gradient(
                    if left { 90. } else { 270. },
                    linear_color_stop(c.background.opacity(0.55), 0.),
                    linear_color_stop(c.background.opacity(0.0), 1.),
                ))
        };

        div()
            .id("bp-systems")
            .size_full()
            .relative()
            // The focused system's colour rising from the top.
            .child(
                // Reaching up behind the top bar, so the colour has no seam.
                div()
                    .absolute()
                    .top(rems(-m.top_bar))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(tint.opacity(0.22), 0.),
                        linear_color_stop(tint.opacity(0.0), 0.65),
                    )),
            )
            .child(
                v_flex()
                    .size_full()
                    .child(header)
                    .child(
                        div()
                            .id("bp-systems-carousel")
                            .role(Role::List)
                            .w_full()
                            .h(rems(geo.band()))
                            .flex_shrink_0()
                            .relative()
                            .overflow_hidden()
                            .children(tiles)
                            .child(fade(true))
                            .child(fade(false)),
                    )
                    .child(dots)
                    .child(info),
            )
            .into_any_element()
    }
}
