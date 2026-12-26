//! What the last scan couldn't read in a ROM folder or eXo collection, under
//! its row, with the one-click fix.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    PathPromptOptions, Styled as _, Window, div,
};
use irori_core::SourceFix;
use irori_ui::components::{SectionTitle, source_warning};
use irori_ui::i18n::t;
use irori_ui::source_problems::Source;
use irori_ui::source_problems::{choose_folder, fix_label, folder_message};
use irori_ui::{backend, models};

use super::EmulatorsView;
use crate::common::muted_xs;
use crate::common::{card, notify_error};

impl EmulatorsView {
    pub(super) fn render_folder_status(
        &self,
        ix: usize,
        folder: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let status = *models(cx).accounts.read(cx).folders.get(folder)?;
        let message = folder_message(status.state)?;
        let fix = status.fix().and_then(|fix| {
            let part = match fix {
                SourceFix::ChooseFolder => "choose",
                SourceFix::GrantAccess => "grant",
                SourceFix::OpenFolder => "open",
                SourceFix::TryAgain => "retry",
                SourceFix::SignInAgain => return None,
            };
            let folder = folder.to_string();
            Some(
                Button::new(ElementId::Name(format!("rom-folder-{part}-{ix}").into()))
                    .debug_selector(move || format!("rom-folder-{part}-{ix}"))
                    .small()
                    .outline()
                    .label(fix_label(fix))
                    .disabled(self.scanning)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.fix_folder(fix, folder.clone(), window, cx)
                    })),
            )
        });
        let line = v_flex()
            .debug_selector(move || format!("rom-folder-source-{ix}"))
            .gap_2()
            // Closer to its own folder's row than to the next one.
            .mb_2();
        let id = ElementId::Name(format!("rom-folder-alert-{ix}").into());
        let checked = Some(status.checked_at);
        let source = Some(Source::Folder(folder.to_string()));
        Some(source_warning(line, id, message, checked, fix, source, cx).into_any_element())
    }

    fn pick_rom_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.emulators.folders.add")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                this.run_scan(window, cx, async move { b.add_rom_folder(path).await });
            });
        })
        .detach();
    }

    /// Run a folder change or rescan, showing it as scanning.
    fn run_scan(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
    ) {
        self.scanning = true;
        cx.notify();
        let task = irori_ui::run(cx, work);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                if let Err(e) = result {
                    notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx);
                }
                this.load(window, cx);
            });
        })
        .detach();
    }

    fn rescan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.run_scan(window, cx, async move {
            b.refresh_store(&irori_core::Runner::Emulation, false)
                .await?;
            b.rescan_all_bios().await?;
            Ok(())
        });
    }

    /// The ROM folders, each with what its last scan couldn't read.
    pub(super) fn render_folders(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, secondary, radius) = (theme.muted_foreground, theme.secondary, theme.radius);
        let folders = models(cx).settings.read(cx).app.rom_folders.clone();
        let rows: Vec<AnyElement> = folders
            .iter()
            .enumerate()
            .map(|(ix, folder)| {
                let remove = folder.clone();
                let row = h_flex()
                    .id(ElementId::Name(format!("rom-folder-{ix}").into()))
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .rounded(radius)
                    .bg(secondary)
                    .child(Icon::new(IconName::Folder).small().text_color(muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .truncate()
                            .child(folder.clone()),
                    )
                    .child(
                        Button::new("remove-folder")
                            .ghost()
                            .xsmall()
                            .label(t("manage.emulators.folders.remove"))
                            .disabled(self.scanning)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let (b, folder) = (backend(cx), remove.clone());
                                this.run_scan(window, cx, async move {
                                    b.remove_rom_folder(&folder).await
                                });
                            })),
                    );
                v_flex()
                    .gap_2()
                    .child(row)
                    .children(self.render_folder_status(ix, folder, cx))
                    .into_any_element()
            })
            .collect();
        card(cx)
            .debug_selector(|| "emulators-rom-folders".into())
            .child(
                SectionTitle::new(t("manage.emulators.folders.title")).trailing(
                    h_flex()
                        .gap_1p5()
                        .flex_wrap()
                        .child(
                            Button::new("add-folder")
                                .outline()
                                .small()
                                .icon(IconName::FolderPlus)
                                .label(t("manage.emulators.folders.add"))
                                .disabled(self.scanning)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_rom_folder(window, cx)
                                })),
                        )
                        .when(!folders.is_empty(), |row| {
                            row.child(
                                Button::new("rescan")
                                    .ghost()
                                    .small()
                                    .icon(IconName::RefreshCw)
                                    .tooltip(t("manage.emulators.folders.rescan"))
                                    .accessibility_label(t("manage.emulators.folders.rescan"))
                                    .loading(self.scanning)
                                    .disabled(self.scanning)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.rescan(window, cx)),
                                    ),
                            )
                        }),
                ),
            )
            .when(folders.is_empty(), |c| {
                c.child(muted_xs(t("manage.emulators.folders.description"), cx))
            })
            .children(rows)
            .when(self.scanning, |c| {
                c.child(muted_xs(t("manage.emulators.folders.scanning"), cx))
            })
            .into_any_element()
    }

    fn fix_folder(
        &mut self,
        fix: SourceFix,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match fix {
            SourceFix::OpenFolder => cx.reveal_path(&irori_core::paths::expand_home(&folder)),
            SourceFix::TryAgain => self.rescan(window, cx),
            SourceFix::ChooseFolder | SourceFix::GrantAccess => {
                let chosen = choose_folder(cx);
                cx.spawn_in(window, async move |this, cx| {
                    let Some(path) = chosen.await else {
                        return;
                    };
                    let _ = this.update_in(cx, |this, window, cx| {
                        let b = backend(cx);
                        this.run_scan(window, cx, async move {
                            b.replace_rom_folder(&folder, path).await
                        })
                    });
                })
                .detach();
            }
            SourceFix::SignInAgain => {}
        }
    }
}
