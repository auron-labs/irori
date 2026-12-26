//! Sign-in, page-tab and verification hooks.

use gpui_kit::{App, Window};
use irori_core::{GameId, Runner};

use super::Hooks;

/// Log in again to a store whose saved login was refused; without the hook,
/// open its card, where the button is.
pub fn sign_in_again(runner: Runner, window: &mut Window, cx: &mut App) {
    match cx
        .try_global::<Hooks>()
        .and_then(|h| h.sign_in_again.clone())
    {
        Some(open) => open(runner, window, cx),
        None => crate::navigate(crate::system_notify::source_route(&runner), cx),
    }
}

/// Have the page of `route` show the tab it names.
pub fn show_route_tab(route: &crate::Route, cx: &mut App) {
    if let Some(show) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.show_route_tab.clone())
    {
        show(route, cx);
    }
}

/// Verify the files of `id`, when the game feature hook is installed.
pub fn verify_game(id: GameId, window: &mut Window, cx: &mut App) {
    if let Some(verify) = cx.try_global::<Hooks>().and_then(|h| h.verify.clone()) {
        verify(id, window, cx);
    }
}
