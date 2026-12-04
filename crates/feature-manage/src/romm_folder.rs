//! RomM's library folder, under "More options" on its account card.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Window,
    div,
};
use irori_core::LibraryFolderProblem;
use irori_romm::{LibraryFolderStatus, RommStore};
use irori_ui::i18n::{t, t_args};
use irori_ui::{library_folder_problem, models};

use crate::common::notify_error;

struct RommHandle(Arc<RommStore>);
impl Global for RommHandle {}

/// Give the accounts page the RomM store (the backend exposes stores only as
/// `dyn Store`).
pub fn install_romm_store(store: Arc<RommStore>, cx: &mut App) {
    cx.set_global(RommHandle(store));
}

pub(crate) struct RommFolder {
    store: Arc<RommStore>,
    open: bool,
    status: LibraryFolderStatus,
    /// A folder is being set and checked.
    busy: bool,
    _subscription: Subscription,
}

impl RommFolder {
    pub(crate) fn create(cx: &mut App) -> Option<Entity<Self>> {
        let store = cx.try_global::<RommHandle>()?.0.clone();
        Some(cx.new(|cx| {
            let library = models(cx).library.clone();
            let mut this = Self {
                store,
                open: false,
                status: Default::default(),
                busy: false,
                _subscription: cx.observe(&library, |this: &mut Self, _, cx| this.reload(cx)),
            };
            this.reload(cx);
            this
        }))
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let task = irori_ui::run(cx, async move { Ok(store.library_folder_status().await) });
        cx.spawn(async move |this, cx| {
            let Ok(status) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.status = status;
                cx.notify();
            });
        })
        .detach();
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.romm.folder.prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.set(Some(path), window, cx));
        })
        .detach();
    }

    fn set(
        &mut self,
        path: Option<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        cx.notify();
        let store = self.store.clone();
        let task = irori_ui::run(cx, async move {
            let check = path.is_some();
            store.set_library_folder(path).await?;
            // Turning it off must not wait on a check of a hung share.
            if check {
                store.check_library_folder().await?;
            }
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                if let Err(e) = result {
                    let e = match LibraryFolderProblem::of(&e) {
                        Some(problem) => {
                            anyhow::anyhow!("{}", library_folder_problem::text(problem))
                        }
                        None => e,
                    };
                    notify_error(t("manage.romm.folder.failed"), &e, window, cx);
                }
                this.reload(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn status_text(&self) -> Option<(SharedString, bool)> {
        if self.busy {
            return Some((t("manage.romm.folder.checking"), false));
        }
        self.status.path.as_ref()?;
        Some(if self.status.other_account {
            (t("manage.romm.folder.other_account"), true)
        } else if !self.status.found {
            (t("manage.romm.folder.not_found"), true)
        } else if self.status.checking {
            (t("manage.romm.folder.checking"), false)
        } else if self.status.games == 1 {
            (t("manage.romm.folder.checked_one"), false)
        } else {
            let count = self.status.games.to_string();
            (
                t_args("manage.romm.folder.checked_other", &[("count", &count)]),
                false,
            )
        })
    }
}

impl Render for RommFolder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, warning, radius, background, border) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.warning,
                theme.radius,
                theme.background,
                theme.border,
            )
        };
        let (icon, label) = if self.open {
            (IconName::ChevronUp, t("manage.romm.folder.fewer"))
        } else {
            (IconName::ChevronDown, t("manage.romm.folder.more"))
        };
        let toggle = Button::new("romm-more-options")
            .debug_selector(|| "romm-more-options".into())
            .ghost()
            .small()
            .icon(icon)
            .label(label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.open = !this.open;
                cx.notify();
            }));
        let section = self.open.then(|| {
            let path = self.status.path.as_ref().map(|p| p.display().to_string());
            let configured = path.is_some();
            v_flex()
                .w_full()
                .gap_1()
                .px_3()
                .py_2()
                .rounded(radius)
                .bg(background)
                .border_1()
                .border_color(border)
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .child(t("manage.romm.folder.label")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("manage.romm.folder.help")),
                )
                .when_some(path, |col, path| {
                    col.child(div().w_full().min_w_0().text_sm().truncate().child(path))
                })
                .when_some(self.status_text(), |col, (text, warn)| {
                    col.child(
                        div()
                            .text_xs()
                            .text_color(if warn { warning } else { muted })
                            .child(text),
                    )
                })
                .child(
                    h_flex()
                        .pt_1()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("romm-folder-choose")
                                .small()
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label(t("manage.romm.folder.choose"))
                                .loading(self.busy)
                                .disabled(self.busy)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.choose(window, cx)),
                                ),
                        )
                        .when(configured, |row| {
                            row.child(
                                Button::new("romm-folder-off")
                                    .small()
                                    .ghost()
                                    .label(t("manage.romm.folder.turn_off"))
                                    // Also stops a check that runs long.
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.set(None, window, cx)
                                    })),
                            )
                        }),
                )
        });
        v_flex()
            .w_full()
            .gap_1()
            .child(h_flex().child(toggle))
            .children(section)
    }
}
