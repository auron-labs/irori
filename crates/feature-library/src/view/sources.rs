//! The header's way to the sources whose games may be missing. Nothing while
//! every source reads well.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::{AnyElement, App, InteractiveElement as _, IntoElement as _, Styled as _};
use irori_ui::i18n::{t, t_args};
use irori_ui::navigate;
use irori_ui::source_problems::source_problems;

/// One source opens its card; with several, a menu picks which.
pub(super) fn entry(cx: &mut App) -> Option<AnyElement> {
    let problems = source_problems(cx);
    let problems = problems.read(cx).list();
    let first = problems.first()?;
    let hint = match problems {
        [only] => t_args("library.sources.hint_one", &[("source", &only.name())]),
        _ => t("library.sources.hint_other"),
    };
    let button = Button::new("library-source-problems")
        .debug_selector(|| "library-source-problems".into())
        .small()
        .outline()
        .rounded_full()
        .icon(Icon::new(IconName::TriangleAlert).text_color(cx.theme().warning))
        .tooltip(hint.clone())
        .accessibility_label(hint);
    if problems.len() == 1 {
        let route = first.route();
        return Some(
            button
                .on_click(move |_, _, cx| navigate(route.clone(), cx))
                .into_any_element(),
        );
    }
    let items: Vec<_> = problems.iter().map(|p| (p.name(), p.route())).collect();
    Some(
        button
            .dropdown_menu(move |mut menu, _, _| {
                for (name, route) in items.clone() {
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .on_click(move |_, _, cx| navigate(route.clone(), cx)),
                    );
                }
                menu
            })
            .into_any_element(),
    )
}
