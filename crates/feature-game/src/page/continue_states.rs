//! "Continue" on a ROM game's page: the save states its emulator wrote,
//! newest first, each a tile with the picture the emulator saved (a quiet
//! placeholder without one), the date and time, and the slot. Choosing one
//! starts the game with that state loaded. The list is read after a session
//! and a failed start, never while drawing, and the section is absent while
//! there is nothing to continue from.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Window, div, rems,
};
use irori_core::SaveState;
use irori_services::LaunchParams;
use irori_ui::components::{art_img, physical_width};
use irori_ui::dates::local_date_and_time;
use irori_ui::i18n::{t, t_args};
use irori_ui::journal::shot_url;
use irori_ui::style::KeyboardFocusable as _;

use super::GamePage;

/// States shown before "Show all".
const SHOWN: usize = 4;
/// Width of a state's tile, in rem.
const TILE_REM: f32 = 11.;

/// The date and time a state was written, in the user's time zone.
fn state_when(state: &SaveState) -> String {
    let (date, time) = local_date_and_time(state.modified);
    t_args("game.continue.when", &[("date", &date), ("time", &time)]).to_string()
}

/// The Play with... entry that resumes from `state`.
pub(super) fn continue_label(state: Option<&SaveState>) -> String {
    let when = state.map(state_when).unwrap_or_default();
    t_args("game.continue.from", &[("when", &when)]).to_string()
}

impl GamePage {
    #[cfg(test)]
    pub(crate) fn continue_states(&self) -> &[SaveState] {
        &self.states
    }

    /// The "Continue from" entry of Play with..., for the newest save state.
    #[cfg(test)]
    pub(crate) fn continue_option(&self) -> Option<irori_core::LaunchOption> {
        self.continue_option.clone()
    }

    /// Read the game's save states again.
    pub(super) fn load_states(&mut self, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { Ok(b.save_states(&id).await) });
        cx.spawn(async move |this, cx| {
            let states = match task.await {
                Ok(states) => states,
                Err(e) => {
                    tracing::warn!("reading save states failed: {e:#}");
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.states = states;
                cx.notify();
            });
        })
        .detach();
    }

    /// The section, or `None` when there is no state to continue from.
    pub(super) fn render_continue(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.states.is_empty() {
            return None;
        }
        let ink = self.ink;
        let shown = if self.states_expanded {
            self.states.len()
        } else {
            SHOWN
        };
        let width = physical_width(rems(TILE_REM), window);
        let tiles: Vec<AnyElement> = (0..shown.min(self.states.len()))
            .map(|ix| self.render_state_tile(ix, width, cx))
            .collect();
        let more = self.states.len().saturating_sub(SHOWN);
        let toggle = (more > 0).then(|| {
            let label = if self.states_expanded {
                t("game.continue.show_fewer")
            } else {
                t_args("game.continue.show_all", &[("count", &more.to_string())])
            };
            Button::new("continue-toggle")
                .ghost()
                .small()
                .label(label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.states_expanded = !this.states_expanded;
                    cx.notify();
                }))
        });
        Some(
            v_flex()
                .id("game-continue")
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(super::section_title(t("game.continue.title"), ink.text))
                        .children(toggle),
                )
                .child(div().w_full().flex().flex_wrap().gap_3().children(tiles))
                .into_any_element(),
        )
    }

    fn render_state_tile(&mut self, ix: usize, width: u32, cx: &mut Context<Self>) -> AnyElement {
        let state = self.states[ix].clone();
        let ink = self.ink;
        let when = state_when(&state);
        let picture = state
            .thumbnail
            .as_ref()
            .and_then(|p| art_img(&shot_url(&p.to_string_lossy()), width, false, cx));
        let theme = cx.theme();
        let frame = div()
            .w_full()
            .aspect_ratio(4. / 3.)
            .rounded_md()
            .overflow_hidden()
            .bg(theme.muted)
            .flex()
            .items_center()
            .justify_center();
        let frame = match picture {
            Some(img) => frame.child(
                img.image_cache(&self.image_cache)
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            ),
            None => frame.child(
                Icon::new(IconName::Play)
                    .small()
                    .text_color(theme.muted_foreground),
            ),
        };
        let slot = t_args("game.continue.slot", &[("slot", &state.slot.to_string())]);
        let aria = t_args(
            "game.continue.tile",
            &[("slot", &state.slot.to_string()), ("when", &when)],
        );
        v_flex()
            .id(ElementId::Name(
                format!("continue-state:{}", state.path.display()).into(),
            ))
            .role(Role::Button)
            .aria_label(aria)
            .keyboard_focusable(cx)
            .when(ix == 0, |d| d.debug_selector(|| "continue-state".into()))
            .w(rems(TILE_REM))
            .gap_1p5()
            .cursor_pointer()
            .rounded_lg()
            .child(frame)
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .text_color(ink.text)
                    .truncate()
                    .child(when),
            )
            .child(div().text_xs().text_color(ink.muted).truncate().child(slot))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.play_with(
                    LaunchParams {
                        state: Some(state.clone()),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            }))
            .into_any_element()
    }
}
