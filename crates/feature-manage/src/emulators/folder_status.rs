//! What the last scan couldn't read in a ROM folder or eXo collection, under
//! its row, with the one-click fix.

use gpui_kit::component::button::Button;
use gpui_kit::component::{Disableable as _, Sizable as _, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement as _, Styled as _, Window,
};
use irori_core::SourceFix;
use irori_ui::components::source_warning;
use irori_ui::source_problems::Source;
use irori_ui::source_problems::{choose_folder, fix_label, folder_message};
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
