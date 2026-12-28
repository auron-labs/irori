//! Secondary management dialogs split out of `manage.rs`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, Window, div};
use irori_core::GameId;
use irori_services_backups::RemovedGamesServiceExt as _;
use irori_ui::backend;
use irori_ui::components::{
    CapsuleBtn, ConfirmModalSpec, ModalShellSpec, close_modal_button, modal_footer,
    open_confirm_modal, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::nav::{Route, navigate};

use super::{run_reporting, title_of};

/// Ask how to stop a running install: keep the partial download (resumable)
/// or delete it.
pub fn open_cancel_download_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let title = title_of(&id, cx);
    let spec = ModalShellSpec::new(
        t_args("game.cancel_download.title", &[("title", &title)]),
        32.0,
    );
    let body = Rc::new(|_: &mut Window, _: &mut App| {
        div()
            .text_sm()
            .child(t("game.cancel_download.description"))
            .into_any_element()
    });
    let footer = Rc::new(move |_: &mut Window, cx: &mut App| {
        let (keep_id, delete_id) = (id.clone(), id.clone());
        modal_footer(
            None,
            vec![
                close_modal_button("cancel-dl-back", t("game.cancel_download.keep_installing")),
                CapsuleBtn {
                    on_click: Some(Box::new(move |_, window, cx| {
                        backend(cx).cancel_download(&keep_id, true);
                        window.close_dialog(cx);
                    })),
                    ..CapsuleBtn::outline("cancel-dl-keep", t("game.cancel_download.stop_keep"))
                }
                .into_any_element(),
                CapsuleBtn {
                    on_click: Some(Box::new(move |_, window, cx| {
                        backend(cx).cancel_download(&delete_id, false);
                        window.close_dialog(cx);
                    })),
                    ..CapsuleBtn::danger("cancel-dl-delete", t("game.cancel_download.stop_delete"))
                }
                .into_any_element(),
            ],
            cx,
        )
    });
    open_modal_shell(spec, body, Some(footer), window, cx);
}

/// Confirm removing this copy of a store game from the library. It goes on
/// the removed list, from which Settings brings it back. The store account and
/// the game's other copies are untouched.
pub fn open_remove_from_library_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let Some(game) = backend(cx).game(&id) else {
        return;
    };
    let title = game.title.clone();
    let store = backend(cx)
        .stores_registry()
        .descriptor(&id.runner)
        .map(|d| d.display_name)
        .unwrap_or_else(|| id.runner.store_name().to_string());
    let spec = ConfirmModalSpec::new(
        "remove-store-game",
        IconName::ListX,
        t_args("game.store_remove.title", &[("title", &title)]),
        t_args("game.store_remove.description", &[("store", &store)]),
        t("game.common.cancel"),
        t("game.store_remove.confirm"),
    )
    .danger(true);
    let failure = t_args("game.store_remove.failed", &[("title", &title)]);
    open_confirm_modal(
        spec,
        Rc::new(move |window, cx| {
            let (b, id) = (backend(cx), id.clone());
            let removal = async move {
                let report = b.remove_from_library(std::slice::from_ref(&id));
                anyhow::ensure!(report.removed == 1, "{report:?}");
                Ok(())
            };
            run_reporting(window, cx, failure.clone(), removal, |_, _, cx| {
                navigate(Route::Library, cx)
            })
            .detach();
        }),
        window,
        cx,
    );
}
