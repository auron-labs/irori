use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::{App, Div, ElementId, ParentElement as _, SharedString, Styled as _, div};

use crate::dates::relative_time;
use crate::i18n::t_args;

/// Fill `line` with why a source's games are missing, when it was last
/// read and the one-click fix.
pub fn source_warning(
    line: Div,
    id: ElementId,
    message: SharedString,
    checked_at: Option<u64>,
    fix: Option<Button>,
    cx: &App,
) -> Div {
    let checked = checked_at.map(|at| {
        let when = relative_time(at, irori_core::util::unix_now());
        t_args("ui.source.checked", &[("when", &when)])
    });
    line.child(Alert::warning(id, message)).child(
        h_flex()
            .gap_2()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .children(checked),
            )
            .children(fix),
    )
}
