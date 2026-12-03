//! The preferred ROM regions list: the order in effect, moved up or down, and
//! the way back to the system's own.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div,
};
use irori_core::rom_regions::preferred_regions;
use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::widgets::panel;

use super::SettingsForm;

const PATH: &str = "iroriPreferredRegions";

impl SettingsForm {
    /// The regions the user ordered; empty while they follow the system.
    fn chosen_regions(&self) -> Vec<String> {
        self.value(PATH)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|region| region.as_str().map(str::to_string))
            .collect()
    }

    /// Swap two neighbours of the order in effect and save all of it, since a
    /// saved order is used without the system's regions behind it.
    fn swap_regions(&mut self, a: usize, b: usize, window: &mut Window, cx: &mut Context<Self>) {
        let mut order = preferred_regions(
            &self.chosen_regions(),
            irori_ui::age_rating::system_locale(),
        );
        if a.max(b) < order.len() {
            order.swap(a, b);
            self.write(PATH, Value::from(order), window, cx);
        }
    }

    pub(super) fn render_preferred_regions(&self, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.chosen_regions();
        let order = preferred_regions(&chosen, irori_ui::age_rating::system_locale());
        let last = order.len().saturating_sub(1);
        let border = cx.theme().border;
        let list = order
            .into_iter()
            .enumerate()
            .fold(panel(cx), |list, (ix, region)| {
                // Keyed by region, so keyboard focus moves with the row.
                let button = |direction: &'static str, icon: IconName| {
                    Button::new(ElementId::Name(
                        format!("region-{direction}-{region}").into(),
                    ))
                    .debug_selector({
                        let selector = format!("region-{direction}-{region}");
                        move || selector
                    })
                    .ghost()
                    .xsmall()
                    .icon(icon)
                };
                let named = |key: &str| t_args(key, &[("region", &region)]);
                let up = button("up", IconName::ArrowUp)
                    .disabled(ix == 0)
                    .tooltip(t("settings.preferred_regions.move_up"))
                    .accessibility_label(named("settings.preferred_regions.move_up_named"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.swap_regions(ix.saturating_sub(1), ix, window, cx)
                    }));
                let down = button("down", IconName::ArrowDown)
                    .disabled(ix == last)
                    .tooltip(t("settings.preferred_regions.move_down"))
                    .accessibility_label(named("settings.preferred_regions.move_down_named"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.swap_regions(ix, ix + 1, window, cx)
                    }));
                list.child(
                    h_flex()
                        .gap_1()
                        .pl_3()
                        .pr_1()
                        .py_0p5()
                        .when(ix > 0, |row| row.border_t_1().border_color(border))
                        .child(div().flex_1().min_w_0().truncate().text_sm().child(region))
                        .child(up)
                        .child(down),
                )
            });
        v_flex()
            .w_full()
            .max_w_80()
            .items_start()
            .gap_2()
            .child(list.w_full())
            .when(!chosen.is_empty(), |column| {
                column.child(
                    Button::new("preferred-regions-system")
                        .debug_selector(|| "preferred-regions-system".into())
                        .ghost()
                        .small()
                        .icon(IconName::RotateCcw)
                        .label(t("settings.preferred_regions.use_system"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.write(PATH, Value::Array(Vec::new()), window, cx)
                        })),
                )
            })
            .into_any_element()
    }
}
