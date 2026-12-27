//! Copies helpers.
use super::*;
/// The game's copies on other stores: a submenu to open, prefer or
/// separate them, or, for a game of one copy, combining it with others
/// (picked in selection mode, then combined from the bar).
pub(super) fn copies_menu(
    menu: PopupMenu,
    view: &WeakEntity<LibraryView>,
    game: &Arc<GameInfo>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let id = game.id();
    if irori_ui::copies::of(&id, cx).len() > 1 {
        return menu.submenu_with_icon(
            Some(Icon::new(IconName::Layers)),
            t("ui.copies.title"),
            window,
            cx,
            move |sub, _, cx| irori_ui::copies::menu_items(sub, &id, cx),
        );
    }
    let (view, title) = (view.clone(), game.title.clone());
    let (label, hint) = if game.runner().plays_roms() {
        (
            "library.menu.combine_versions",
            "library.combine.versions_hint",
        )
    } else {
        ("library.menu.combine", "library.combine.hint")
    };
    menu.item(
        PopupMenuItem::new(t(label))
            .icon(Icon::new(IconName::Combine))
            .on_click(move |_, window, cx| {
                if view
                    .update(cx, |this, cx| this.start_combining(&id, cx))
                    .is_err()
                {
                    return;
                }
                window.push_notification(
                    Notification::info(t_args(hint, &[("title", &title)])),
                    cx,
                );
            }),
    )
}
