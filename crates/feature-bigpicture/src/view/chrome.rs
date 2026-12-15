//! The frame around every screen: the top bar (Back on a game's page, tabs
//! between the shoulder buttons, downloads, controller, clock and the button
//! that leaves Big Picture) and the bottom bar of button hints, drawn as the
//! buttons of the controller in hand (Xbox, PlayStation, Nintendo) or as keys
//! when there is none.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_ui::components::BrandMark;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

pub(super) use super::glyphs::{active_kind, glyph};
use super::{BigPictureView, Colors, Tab, clock_text};
use crate::gamepad::{self, GamepadInput};
use crate::layout::Metrics;
use crate::model::Chip;

mod hints;

/// A hint: the buttons (one, or a pair such as LB RB) and what they do.
pub(super) type Hint = (Vec<GamepadInput>, SharedString);

impl BigPictureView {
    pub(crate) fn downloads_summary(cx: &App) -> Option<SharedString> {
        let m = models(cx);
        let dl = m.downloads.read(cx);
        let queue = &dl.queue;
        let web = &dl.web;
        let total_active = queue.active.len() + web.active.len();
        if total_active == 0 {
            return None;
        }
        let store_current = queue.current();
        let store_paused = queue.paused
            || store_current.is_some_and(|c| c.state == irori_services::DownloadState::Paused);
        let store_running = store_current.filter(|_| !store_paused);
        let web_all_paused = web.paused
            || (!web.active.is_empty()
                && web
                    .active
                    .iter()
                    .all(|w| w.state == irori_services::WebDownloadState::Paused));
        let all_paused = match (!queue.active.is_empty(), !web.active.is_empty()) {
            (true, true) => store_paused && web_all_paused,
            (true, false) => store_paused,
            (false, true) => web_all_paused,
            (false, false) => false,
        };
        if all_paused {
            return Some(t_args(
                "bigpicture.downloads.paused",
                &[("count", total_active.to_string().as_str())],
            ));
        }
        let web_running = (!web_all_paused)
            .then(|| {
                web.active.iter().find(|w| w.state.is_busy()).or_else(|| {
                    web.active
                        .iter()
                        .find(|w| w.state != irori_services::WebDownloadState::Paused)
                })
            })
            .flatten();
        let waiting = total_active.saturating_sub(1);
        let (title, pct) = if let Some(current) = store_running {
            let pct = m
                .statuses
                .read(cx)
                .get(&current.id)
                .and_then(|s| s.progress)
                .and_then(|p| p.percent)
                .map(|p| format!("{p:.0}"));
            (current.title.clone(), pct)
        } else if let Some(w) = web_running {
            let pct = w.progress_percent().map(|p| format!("{p:.0}"));
            (w.title.clone(), pct)
        } else if let Some(current) = store_current {
            (current.title.clone(), None)
        } else {
            let w = web.active.first()?;
            (w.title.clone(), None)
        };
        let count = waiting.to_string();
        Some(match (pct, waiting) {
            (None, 0) => SharedString::from(title),
            (Some(p), 0) => t_args(
                "bigpicture.downloads.progress",
                &[("title", title.as_str()), ("percent", p.as_str())],
            ),
            (None, n) => t_args(
                if n == 1 {
                    "bigpicture.downloads.queued_one"
                } else {
                    "bigpicture.downloads.queued_other"
                },
                &[("title", title.as_str()), ("count", count.as_str())],
            ),
            (Some(p), n) => t_args(
                if n == 1 {
                    "bigpicture.downloads.progress_queued_one"
                } else {
                    "bigpicture.downloads.progress_queued_other"
                },
                &[
                    ("title", title.as_str()),
                    ("percent", p.as_str()),
                    ("count", count.as_str()),
                ],
            ),
        })
    }

    fn render_tab(&self, tab: Tab, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let active = self.tab == tab && self.page.is_none();
        let current = self.tab == tab;
        v_flex()
            .id(match tab {
                Tab::Home => "bp-tab-home",
                Tab::Library => "bp-tab-library",
                Tab::Systems => "bp-tab-systems",
            })
            .role(Role::Tab)
            .aria_label(tab.label())
            .aria_selected(current)
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .pt_1()
            .px_2()
            .cursor_pointer()
            .map(|d| {
                if current {
                    d.text_color(c.foreground)
                } else {
                    d.text_color(c.muted_foreground)
                }
            })
            .child(Icon::new(tab.icon()).size_6())
            .child(
                div()
                    .h(rems(0.3))
                    .w(rems(0.3))
                    .rounded_full()
                    .when(active, |d| {
                        d.child(irori_ui::motion::fade_in(
                            SharedString::from(format!("bp-tab-line-{tab:?}")),
                            div().size_full().rounded_full().bg(c.primary),
                        ))
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.page = None;
                this.set_tab(tab, cx);
                this.focus.focus(window, cx);
            }))
            .into_any_element()
    }

    pub(super) fn render_top_bar(
        &self,
        c: Colors,
        metrics: Metrics,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let controller = gamepad::model(cx).and_then(|p| p.read(cx).primary().cloned());
        let is_dark = c.background.l < 0.5;
        let capsule_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            c.background.opacity(if is_dark { 0.58 } else { 0.78 })
        };
        let capsule_border = c.foreground.opacity(if is_dark { 0.10 } else { 0.12 });
        let backend = irori_ui::backend(cx);
        let running = backend.running_games();
        let offline = !backend.is_online() || backend.working_offline();

        let media_pill = self.render_top_media_pill(c, capsule_bg, capsule_border, cx);

        let running_pill = (!running.is_empty()).then(|| {
            let count = running.len();
            let first = running[0].clone();
            let label: SharedString = if count == 1 {
                self.find_game(&first)
                    .map(|g| g.title.clone().into())
                    .unwrap_or_else(|| first.app_name.to_string().into())
            } else {
                t_args(
                    "bigpicture.top.running_count",
                    &[("count", count.to_string().as_str())],
                )
            };
            h_flex()
                .id("bp-running-pill")
                .role(Role::Button)
                .aria_label(label.clone())
                .flex_shrink_0()
                .h(rems(2.3))
                .max_w(rems(14.0))
                .px_3()
                .gap_2()
                .items_center()
                .rounded_full()
                .bg(c.primary.opacity(if is_dark { 0.22 } else { 0.14 }))
                .border_1()
                .border_color(c.primary.opacity(0.6))
                .cursor_pointer()
                .text_sm()
                .font_semibold()
                .text_color(c.foreground)
                .child(
                    div()
                        .w(rems(0.45))
                        .h(rems(0.45))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(c.primary),
                )
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if count == 1 {
                        this.resume_running_game(first.clone(), window, cx);
                    } else {
                        this.open_menu(cx);
                    }
                    this.focus.focus(window, cx);
                }))
        });

        h_flex()
            .w_full()
            .flex_shrink_0()
            .h(rems(metrics.top_bar))
            .px(rems(metrics.bar_inset))
            .gap_10()
            .items_center()
            .map(|d| {
                if self.page.is_some() {
                    // On a game page, LB/RB switch the right-hand info tabs rather
                    // than top-level Home/Library tabs, so show Back + breadcrumb.
                    d.child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_3()
                            .items_center()
                            .child(
                                Button::new("bp-page-back")
                                    .ghost()
                                    .large()
                                    .flex_shrink_0()
                                    .icon(IconName::ArrowLeft)
                                    .label(t("bigpicture.hint.back"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.overlay = None;
                                        this.page = None;
                                        this.after_focus_change(cx);
                                        this.focus.focus(window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(c.muted_foreground.opacity(0.6))
                                    .child("/"),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .text_color(c.muted_foreground)
                                    .child(self.tab.label()),
                            ),
                    )
                } else {
                    d.child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .items_center()
                            .child(BrandMark::new(rems(1.75)))
                            .child(div().text_xl().font_bold().child("Irori")),
                    )
                }
            })
            .child(
                h_flex()
                    .id("bp-tabs")
                    .role(Role::TabList)
                    .flex_shrink_0()
                    .gap_4()
                    .items_center()
                    .children(Tab::ALL.map(|tab| self.render_tab(tab, c, cx))),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .gap_6()
                    .text_base()
                    .when_some(running_pill, |d, pill| d.child(pill))
                    .when(offline, |d| {
                        d.child(
                            h_flex()
                                .id("bp-offline-pill")
                                .role(Role::Button)
                                .aria_label(t("bigpicture.status.offline"))
                                .flex_shrink_0()
                                .h(rems(2.1))
                                .px_2p5()
                                .gap_1p5()
                                .items_center()
                                .rounded_full()
                                .bg(c.danger.opacity(0.18))
                                .border_1()
                                .border_color(c.danger.opacity(0.5))
                                .cursor_pointer()
                                .text_sm()
                                .font_semibold()
                                .text_color(c.danger)
                                .child(Icon::new(IconName::WifiOff).small())
                                .child(t("bigpicture.status.offline"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_offline_mode(cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                    })
                    .when_some(media_pill, |d, pill| d.child(pill))
                    .when_some(Self::downloads_summary(cx), |d, s| {
                        d.child(
                            h_flex()
                                .id("bp-downloads")
                                .role(Role::Status)
                                .min_w_0()
                                .gap_2()
                                .text_color(c.muted_foreground)
                                .child(Icon::new(IconName::Download))
                                .child(div().min_w_0().truncate().child(s)),
                        )
                    })
                    .when_some(self.render_output_control(c, cx), |d, control| {
                        d.child(control)
                    })
                    .when_some(self.system_battery_status(), |d, status| {
                        d.child(
                            h_flex()
                                .id("bp-system-battery")
                                .role(Role::Status)
                                .aria_label(status.aria)
                                .flex_shrink_0()
                                .gap_2()
                                .text_color(if status.low {
                                    c.danger
                                } else {
                                    c.muted_foreground
                                })
                                .child(Icon::new(status.icon))
                                .child(status.label),
                        )
                    })
                    .when_some(controller, |d, info| {
                        let battery_icon = super::system_battery::battery_icon(info.battery);
                        let name = info.kind.label();
                        let aria = match info.battery.label() {
                            Some(battery) => t_args(
                                "bigpicture.controller.connected_battery",
                                &[("controller", name.as_str()), ("battery", battery.as_str())],
                            ),
                            None => t_args(
                                "bigpicture.controller.connected",
                                &[("controller", name.as_str())],
                            ),
                        };
                        let low = info.battery.is_low();
                        d.child(
                            h_flex()
                                .id("bp-controller")
                                .role(Role::Status)
                                .aria_label(aria)
                                .flex_shrink_0()
                                .gap_2()
                                .text_color(if low { c.danger } else { c.muted_foreground })
                                .child(Icon::new(IconName::Gamepad2))
                                .when_some(battery_icon, |d, icon| d.child(Icon::new(icon)))
                                .when_some(info.battery.label(), |d, l| d.child(l)),
                        )
                    })
                    .child({
                        let clock = clock_text();
                        div()
                            .id("bp-clock")
                            .role(Role::Timer)
                            .aria_label(clock.clone())
                            .flex_shrink_0()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_xl()
                            .font_semibold()
                            .child(clock)
                    })
                    .child(
                        Button::new("bp-search")
                            .ghost()
                            .large()
                            .flex_shrink_0()
                            .icon(IconName::Search)
                            .tooltip(t("bigpicture.chip.search"))
                            .accessibility_label(t("bigpicture.chip.search"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.page = None;
                                this.set_tab(Tab::Library, cx);
                                this.activate_chip(Chip::Search, false, window, cx);
                            })),
                    )
                    .child(
                        Button::new("bp-exit")
                            .ghost()
                            .large()
                            .flex_shrink_0()
                            .icon(IconName::X)
                            .tooltip(t("bigpicture.exit"))
                            .accessibility_label(t("bigpicture.exit"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.overlay = None;
                                crate::exit_big_picture(cx);
                            })),
                    ),
            )
    }
}
