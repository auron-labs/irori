//! A game that plays from a store's own library folder (RomM's) can't start
//! from it: its file changed or is gone, the folder isn't there, or the
//! emulator would write beside it. The dialog offers a downloaded copy or
//! another folder. Every place that starts a game reaches this through
//! [`crate::save_conflict::resolve_launch_error`].

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, ParentElement as _, SharedString, Styled as _, Window, div};
use irori_core::{GameFilesMissing, GameId, LibraryFolderProblem};

use crate::i18n::{t, t_args};
use crate::nav::{self, Route};
use crate::state::{backend, run};

/// `problem` in the interface language.
pub fn text(problem: &LibraryFolderProblem) -> SharedString {
    use LibraryFolderProblem as P;
    match problem {
        P::Changed { title } => t_args("ui.library_folder.changed", &[("title", title)]),
        P::Missing => t("ui.library_folder.missing"),
        P::SavesBeside { emulator, .. } => {
            t_args("ui.library_folder.saves_beside", &[("emulator", emulator)])
        }
        P::NotAnswering => t("ui.library_folder.not_answering"),
        P::NotAFolder { folder } => t_args(
            "ui.library_folder.not_a_folder",
            &[("folder", &folder.display().to_string())],
        ),
        P::HoldsOwnFolder { folder, own } => t_args(
            "ui.library_folder.holds_own_folder",
            &[
                ("folder", &folder.display().to_string()),
                ("own", &own.display().to_string()),
            ],
        ),
    }
}

/// Handle a library folder game that can't start in `error`. Returns whether
/// it did.
pub(crate) fn resolve(
    id: &GameId,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let problem = match LibraryFolderProblem::of(error) {
        Some(problem) => problem.clone(),
        // Its file went before the store was asked to start it.
        None => match GameFilesMissing::of(error) {
            Some(missing) if backend(cx).keeps_files(id) => LibraryFolderProblem::Changed {
                title: missing.title.clone(),
            },
            _ => return false,
        },
    };
    let game = backend(cx).game(id);
    let title = game
        .as_ref()
        .map_or_else(|| id.app_name.to_string(), |g| g.title.clone());
    // Signed out of the store, there is nothing to download from.
    let downloadable = game.is_some_and(|g| g.installable);
    let another_folder = !matches!(problem, LibraryFolderProblem::SavesBeside { .. });
    let width = window.rem_size() * 32.;
    let id = id.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let (id, name) = (id.clone(), title.clone());
        dialog
            .title(t_args("ui.library_folder.title", &[("title", &title)]))
            .w(width)
            .child(
                v_flex()
                    .gap_3()
                    .child(div().text_sm().child(text(&problem))),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("library-folder-close")
                            .ghost()
                            .label(t("ui.library_folder.not_now"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(another_folder, |footer| {
                        footer.child(
                            Button::new("library-folder-choose")
                                .outline()
                                .label(t("ui.library_folder.choose"))
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                    nav::navigate(Route::StoreCards, cx);
                                }),
                        )
                    })
                    .when(downloadable, |footer| {
                        footer.child(
                            Button::new("library-folder-download")
                                .primary()
                                .label(t("ui.library_folder.download"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    download(id.clone(), &name, window, cx);
                                }),
                        )
                    }),
            )
    });
    true
}

fn download(id: GameId, title: &str, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let failed = t_args("ui.library_folder.download_failed", &[("title", title)]);
    let task = run(cx, async move { b.download_copy(&id).await });
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    window
                        .push_notification(Notification::error(format!("{e:#}")).title(failed), cx)
                });
            }
        })
        .detach();
}
