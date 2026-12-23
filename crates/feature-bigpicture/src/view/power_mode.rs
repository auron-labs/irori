//! The computer's power mode from the quick menu: a short list of the modes
//! the system offers, the one in use marked. What is offered is asked again
//! whenever the menu opens ([`irori_services::Backend::power_modes`]).

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{StyledExt as _, WindowExt as _, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services::PowerMode;
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use super::{BigPictureView, Colors, Overlay};
use crate::layout::Metrics;
use crate::model::power_mode_label;
use irori_ui::gamepad::GamepadInput;

fn power_mode_icon(mode: PowerMode) -> IconName {
    match mode {
        PowerMode::PowerSaver => IconName::Leaf,
        PowerMode::Balanced => IconName::Scale,
        PowerMode::Performance => IconName::Zap,
    }
}

impl BigPictureView {
    /// Ask the system again which power modes it offers and which is in use.
    pub(super) fn refresh_power_modes(&mut self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.power_modes().await });
        cx.spawn(async move |this, cx| {
            let Some(modes) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.power_modes != modes {
                    this.power_modes = modes;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Open the chooser with the mode in use focused.
    pub(super) fn open_power_mode_chooser(&mut self) {
        let Some(modes) = &self.power_modes else {
            return;
        };
        let choice = modes
            .active
            .and_then(|active| modes.available.iter().position(|m| *m == active))
            .unwrap_or(0);
        self.overlay = Some(Overlay::PowerMode { choice });
    }

    pub(super) fn power_mode_input(
        &mut self,
        choice: usize,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offered = self.power_modes.as_ref().map_or(0, |m| m.available.len());
        match input {
            GamepadInput::Up => {
                self.overlay = Some(Overlay::PowerMode {
                    choice: choice.saturating_sub(1),
                });
            }
            GamepadInput::Down => {
                self.overlay = Some(Overlay::PowerMode {
                    choice: (choice + 1).min(offered.saturating_sub(1)),
                });
            }
            GamepadInput::Confirm | GamepadInput::Alt => self.choose_power_mode(choice, window, cx),
            GamepadInput::Back | GamepadInput::Search | GamepadInput::Menu => {
                self.overlay = None;
            }
            _ => {}
        }
    }

    /// Switch to the `choice`th offered mode and close the chooser,
    /// reporting a failure.
    fn choose_power_mode(&mut self, choice: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self
            .power_modes
            .as_ref()
            .and_then(|m| m.available.get(choice).copied())
        else {
            return;
        };
        self.overlay = None;
        let b = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            let switched = b.set_power_mode(mode).await;
            Ok((switched, b.power_modes().await))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((switched, modes)) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.power_modes = modes;
                if let Err(e) = switched {
                    window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("bigpicture.error.power_mode")),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn power_mode_dialog(
        &self,
        choice: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let modes = self
            .power_modes
            .clone()
            .unwrap_or_else(|| irori_services::PowerModes {
                available: Vec::new(),
                active: None,
            });
        let title = t("bigpicture.power_mode.title");
        let rows: Vec<AnyElement> = modes
            .available
            .iter()
            .copied()
            .enumerate()
            .map(|(i, mode)| {
                let active = modes.active == Some(mode);
                let name = power_mode_label(mode);
                let (icon, label): (_, SharedString) = if active {
                    (
                        IconName::Check,
                        t_args("bigpicture.power_mode.active", &[("mode", name.as_str())]),
                    )
                } else {
                    (power_mode_icon(mode), name)
                };
                Self::overlay_row(
                    SharedString::from(format!("bp-power-mode-{}", mode.profile())),
                    icon,
                    label,
                    i == choice,
                    false,
                    false,
                    c,
                    move |this, window, cx| this.choose_power_mode(i, window, cx),
                    cx,
                )
            })
            .collect();
        let dialog = v_flex()
            .id("bp-power-mode")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .w(rems(26.))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .p_8()
            .gap_4()
            .rounded(c.radius_lg)
            .bg(c.popover)
            .border_1()
            .border_color(c.border)
            .shadow_lg()
            .child(div().text_2xl().font_bold().line_clamp(2).child(title))
            .child(v_flex().gap_2().children(rows));
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-power-mode-in", dialog))
            .into_any_element()
    }
}
