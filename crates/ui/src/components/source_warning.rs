use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::{
    App, ClipboardItem, Div, ElementId, InteractiveElement as _, ParentElement as _, SharedString,
    Styled as _, div,
};

use crate::i18n::t;
use crate::source_problems::{Source, checked_line};

/// Fill `line` with why a source's games are missing, when it was last
/// read, the one-click fix and, when `source` has an error kept, a way to
/// copy it.
pub fn source_warning(
    line: Div,
    id: ElementId,
    message: SharedString,
    checked_at: Option<u64>,
    fix: Option<Button>,
    source: Option<Source>,
    cx: &App,
) -> Div {
    let checked = checked_at.map(checked_line);
    let copy = source
        .filter(|source| crate::backend(cx).source_detail(source).is_some())
        .map(|source| {
            let selector = format!("{id}-copy");
            Button::new(ElementId::Name(selector.clone().into()))
                .debug_selector(move || selector)
                .small()
                .ghost()
                .label(t("ui.source.copy_details"))
                .on_click(move |_, window, cx| {
                    let Some(detail) = crate::backend(cx).source_detail(&source) else {
                        return;
                    };
                    cx.write_to_clipboard(ClipboardItem::new_string(detail));
                    window.push_notification(
                        Notification::success(t("ui.source.details_copied")),
                        cx,
                    );
                })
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
            .children(copy)
            .children(fix),
    )
}
