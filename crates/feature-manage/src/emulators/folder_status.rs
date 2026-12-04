//! What the last scan couldn't read in a ROM folder or eXo collection, under
//! its row, with the one-click fix.

use gpui_kit::component::button::Button;
use gpui_kit::component::{Disableable as _, Sizable as _, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement as _, PathPromptOptions, SharedString, Styled as _, Window,
};
use irori_core::{SourceFix, SourceReason, SourceState};
use irori_ui::components::source_warning;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::EmulatorsView;

/// Whether the ROM folders were asked for.
struct Signal(Entity<bool>);
impl gpui_kit::Global for Signal {}

pub(super) fn signal(cx: &mut App) -> Entity<bool> {
    if let Some(signal) = cx.try_global::<Signal>() {
        return signal.0.clone();
    }
    let entity = cx.new(|_| false);
    cx.set_global(Signal(entity.clone()));
    entity
}

/// Have the Emulators page show its ROM folders.
pub fn request_rom_folders(cx: &mut App) {
    signal(cx).update(cx, |asked, cx| {
        *asked = true;
        cx.notify();
    });
}

fn message(state: SourceState) -> Option<SharedString> {
    let (reason, skipped) = match state {
        SourceState::Complete | SourceState::NotChecked => return None,
        SourceState::Failed(reason) => (reason, 0),
        SourceState::Partial { reason, skipped } => (reason, skipped),
    };
    let count = skipped.to_string();
    let args = [("count", count.as_str())];
    Some(match reason {
        SourceReason::FolderMissing => t("manage.emulators.folders.source.missing"),
        SourceReason::Sandboxed => t("manage.emulators.folders.source.sandboxed"),
        SourceReason::NoAccess => t("manage.emulators.folders.source.no_access"),
        SourceReason::UnreadableFolders if skipped == 1 => {
            t("manage.emulators.folders.source.subfolders_one")
        }
        SourceReason::UnreadableFolders => {
            t_args("manage.emulators.folders.source.subfolders_other", &args)
        }
        SourceReason::Unrecognized if skipped == 1 => {
            t("manage.emulators.folders.source.unrecognized_one")
        }
        SourceReason::Unrecognized => {
            t_args("manage.emulators.folders.source.unrecognized_other", &args)
        }
        SourceReason::ExoCollection => t("manage.emulators.folders.source.exo"),
        // A folder is never signed out of or unreachable.
        SourceReason::Unreadable
        | SourceReason::Unreachable
        | SourceReason::SignedOut
        | SourceReason::GamePassCatalog => t("manage.emulators.folders.source.unreadable"),
    })
}

impl EmulatorsView {
    pub(super) fn render_folder_status(
        &self,
        ix: usize,
        folder: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let status = *models(cx).accounts.read(cx).folders.get(folder)?;
        let message = message(status.state)?;
        let fix = status.fix().and_then(|fix| {
            let (part, label) = match fix {
                SourceFix::ChooseFolder => ("choose", t("manage.emulators.folders.source.choose")),
                SourceFix::GrantAccess => ("grant", t("manage.emulators.folders.source.grant")),
                SourceFix::OpenFolder => ("open", t("manage.emulators.folders.source.open")),
                SourceFix::TryAgain => ("retry", t("manage.stores.source.try_again")),
                SourceFix::SignInAgain => return None,
            };
            let folder = folder.to_string();
            Some(
                Button::new(ElementId::Name(format!("rom-folder-{part}-{ix}").into()))
                    .debug_selector(move || format!("rom-folder-{part}-{ix}"))
                    .small()
                    .outline()
                    .label(label)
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
        Some(source_warning(line, id, message, checked, fix, cx).into_any_element())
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
            // Picking the folder is also how a sandbox is let into it.
            SourceFix::ChooseFolder | SourceFix::GrantAccess => {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(t("manage.emulators.folders.source.choose")),
                });
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(Ok(Some(paths))) = paths.await else {
                        return;
                    };
                    let Some(path) = paths.into_iter().next() else {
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
