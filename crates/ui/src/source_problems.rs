//! The library sources whose last read left games out and that the user can
//! still see, with their plain-language wording. Source cards and rows share
//! the wording; the Library and Big Picture list the problems.

use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, PathPromptOptions, SharedString, Subscription,
    Task,
};
use irori_core::{
    AppSettings, ImportSource, Runner, SourceFix, SourceReason, SourceState, SourceStatus,
};

use crate::i18n::{t, t_args};
use crate::models::{AccountsModel, models};
use crate::nav::Route;

pub use irori_core::SourceId as Source;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceProblem {
    pub source: Source,
    pub status: SourceStatus,
}

impl SourceProblem {
    pub fn name(&self) -> SharedString {
        match &self.source {
            Source::Store(runner) => runner.store_name().into(),
            Source::Folder(folder) => folder.clone().into(),
            Source::Import(source) => source.name().into(),
        }
    }

    pub fn message(&self) -> Option<SharedString> {
        match &self.source {
            Source::Store(runner) => store_message(*runner, self.status.state),
            Source::Folder(_) => folder_message(self.status.state),
            Source::Import(source) => import_message(source.name(), self.status.state),
        }
    }

    /// The page holding the source's card.
    pub fn route(&self) -> Route {
        match &self.source {
            Source::Store(runner) => crate::system_notify::source_route(*runner),
            Source::Folder(_) => Route::RomFolders,
            Source::Import(_) => Route::StoreCards,
        }
    }
}

/// Whether an opt-in store is turned on (stores without a switch always are).
pub fn store_enabled(app: &AppSettings, runner: Runner) -> bool {
    match runner {
        Runner::Zoom => app.zoom_platform,
        Runner::Itch => app.itch_io,
        Runner::GameJolt => app.game_jolt,
        Runner::Xbox => app.xbox,
        Runner::Psn => app.psn,
        _ => true,
    }
}

pub fn store_message(runner: Runner, state: SourceState) -> Option<SharedString> {
    let args = [("store", runner.store_name())];
    Some(match state {
        SourceState::Complete => return None,
        SourceState::NotChecked => t("ui.source.store.offline"),
        SourceState::Failed(SourceReason::SignedOut) => t_args("ui.source.store.signed_out", &args),
        SourceState::Failed(SourceReason::Unreachable) => {
            t_args("ui.source.store.unreachable", &args)
        }
        SourceState::Failed(SourceReason::GamePassCatalog)
        | SourceState::Partial {
            reason: SourceReason::GamePassCatalog,
            ..
        } => t("ui.source.store.game_pass_catalog"),
        SourceState::Partial {
            reason: SourceReason::GamePassMembership,
            ..
        } => t("ui.source.store.game_pass_membership"),
        SourceState::Partial {
            reason: SourceReason::SteamLibrary,
            skipped: 1,
        } => t("ui.source.store.steam_library_one"),
        SourceState::Partial {
            reason: SourceReason::SteamLibrary,
            skipped,
        } => t_args(
            "ui.source.store.steam_library_other",
            &[("count", &skipped.to_string())],
        ),
        SourceState::Partial { skipped: 1, .. } => t("ui.source.store.skipped_one"),
        SourceState::Partial { skipped, .. } => t_args(
            "ui.source.store.skipped_other",
            &[("count", &skipped.to_string())],
        ),
        // The folder reasons are shown on their folder's row.
        SourceState::Failed(_) => t_args("ui.source.store.unreadable", &args),
    })
}

pub fn folder_message(state: SourceState) -> Option<SharedString> {
    let (reason, skipped) = match state {
        SourceState::Complete | SourceState::NotChecked => return None,
        SourceState::Failed(reason) => (reason, 0),
        SourceState::Partial { reason, skipped } => (reason, skipped),
    };
    let count = skipped.to_string();
    let args = [("count", count.as_str())];
    Some(match reason {
        SourceReason::FolderMissing => t("ui.source.folder.missing"),
        SourceReason::Sandboxed => t("ui.source.folder.sandboxed"),
        SourceReason::NoAccess => t("ui.source.folder.no_access"),
        SourceReason::UnreadableFolders if skipped == 1 => t("ui.source.folder.subfolders_one"),
        SourceReason::UnreadableFolders => t_args("ui.source.folder.subfolders_other", &args),
        SourceReason::Unrecognized if skipped == 1 => t("ui.source.folder.unrecognized_one"),
        SourceReason::Unrecognized => t_args("ui.source.folder.unrecognized_other", &args),
        SourceReason::ExoCollection => t("ui.source.folder.exo"),
        // A folder is never signed out of or unreachable.
        SourceReason::Unreadable
        | SourceReason::Unreachable
        | SourceReason::SignedOut
        | SourceReason::GamePassCatalog
        | SourceReason::GamePassMembership
        | SourceReason::SteamLibrary => t("ui.source.folder.unreadable"),
    })
}

pub fn import_message(launcher: &str, state: SourceState) -> Option<SharedString> {
    let args = [("launcher", launcher)];
    Some(match state {
        SourceState::Complete | SourceState::NotChecked => return None,
        SourceState::Failed(_) => t_args("ui.source.import.failed", &args),
        SourceState::Partial { skipped: 1, .. } => t_args("ui.source.import.partial_one", &args),
        SourceState::Partial { skipped, .. } => t_args(
            "ui.source.import.partial_other",
            &[("launcher", launcher), ("count", &skipped.to_string())],
        ),
    })
}

pub fn fix_label(fix: SourceFix) -> SharedString {
    t(match fix {
        SourceFix::SignInAgain => "ui.source.fix.sign_in",
        SourceFix::TryAgain => "ui.source.fix.try_again",
        SourceFix::ChooseFolder => "ui.source.fix.choose_folder",
        SourceFix::GrantAccess => "ui.source.fix.grant_access",
        SourceFix::OpenFolder => "ui.source.fix.open_folder",
    })
}

/// "Last checked 5 minutes ago".
pub fn checked_line(checked_at: u64) -> SharedString {
    let when = crate::dates::relative_time(checked_at, irori_core::util::unix_now());
    t_args("ui.source.checked", &[("when", &when)])
}

/// Ask for a folder to read in a ROM folder's place. Picking it is also how
/// a sandbox is let into it.
pub fn choose_folder(cx: &mut App) -> Task<Option<PathBuf>> {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(fix_label(SourceFix::ChooseFolder)),
    });
    cx.spawn(async move |_| paths.await.ok()?.ok()??.into_iter().next())
}

/// The sources with a card or row on screen whose last read fell short.
/// Not being checked while offline is not a problem.
fn visible(
    accounts: &AccountsModel,
    app: &AppSettings,
    found: &BTreeSet<ImportSource>,
) -> Vec<SourceProblem> {
    let short = |status: &SourceStatus| {
        matches!(
            status.state,
            SourceState::Partial { .. } | SourceState::Failed(_)
        )
    };
    let stores = accounts
        .sources
        .iter()
        .filter(|(runner, status)| match **runner {
            // The launcher cards only show games they skipped.
            Runner::Launchers => {
                app.third_party_launchers && matches!(status.state, SourceState::Partial { .. })
            }
            Runner::Steam => true,
            runner => runner.has_account() && store_enabled(app, runner),
        })
        .map(|(runner, status)| (Source::Store(*runner), status));
    let folders = accounts
        .folders
        .iter()
        .filter(|(folder, _)| app.rom_folders.contains(folder))
        .map(|(folder, status)| (Source::Folder(folder.clone()), status));
    let imports = accounts
        .imports
        .iter()
        .filter(|(source, _)| found.contains(source))
        .map(|(source, status)| (Source::Import(*source), status));
    stores
        .chain(folders)
        .chain(imports)
        .filter(|(_, status)| short(status))
        .map(|(source, status)| SourceProblem {
            source,
            status: *status,
        })
        .collect()
}

/// The launchers still on this computer. Reads the disk.
fn found_launchers() -> BTreeSet<ImportSource> {
    use crate::hooks;
    [
        (ImportSource::Heroic, hooks::heroic_detected()),
        (ImportSource::Lutris, hooks::lutris_detected()),
        (ImportSource::Bottles, hooks::bottles_detected()),
        (ImportSource::Faugus, hooks::faugus_detected()),
    ]
    .into_iter()
    .filter_map(|(source, found)| found.then_some(source))
    .collect()
}

/// The current [`SourceProblem`]s, kept up to date; observe it.
pub struct SourceProblems {
    list: Vec<SourceProblem>,
    found: BTreeSet<ImportSource>,
    _probe: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

struct Shared(Entity<SourceProblems>);
impl Global for Shared {}

pub fn source_problems(cx: &mut App) -> Entity<SourceProblems> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    let m = models(cx).clone();
    let entity = cx.new(|cx| {
        let mut this = SourceProblems {
            list: Vec::new(),
            found: BTreeSet::new(),
            _probe: None,
            _subscriptions: [
                cx.observe(&m.accounts, |this: &mut SourceProblems, _, cx| {
                    this.find_launchers(cx);
                    this.update(cx);
                }),
                cx.observe(&m.settings, |this: &mut SourceProblems, _, cx| {
                    this.update(cx)
                }),
            ],
        };
        this.find_launchers(cx);
        this.update(cx);
        this
    });
    cx.set_global(Shared(entity.clone()));
    entity
}

impl SourceProblems {
    pub fn list(&self) -> &[SourceProblem] {
        &self.list
    }

    /// A launcher removed since its import fell short has no row to show.
    fn find_launchers(&mut self, cx: &mut Context<Self>) {
        if models(cx).accounts.read(cx).imports.is_empty() {
            return;
        }
        let probe = cx.background_spawn(async { found_launchers() });
        self._probe = Some(cx.spawn(async move |this, cx| {
            let found = probe.await;
            let _ = this.update(cx, |this, cx| {
                this.found = found;
                this.update(cx);
            });
        }));
    }

    fn update(&mut self, cx: &mut Context<Self>) {
        let m = models(cx);
        let list = visible(m.accounts.read(cx), &m.settings.read(cx).app, &self.found);
        if list != self.list {
            self.list = list;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn only_short_reads_with_something_on_screen_are_problems() {
        let status = |state| SourceStatus {
            state,
            checked_at: 0,
        };
        let failed = status(SourceState::Failed(SourceReason::Unreadable));
        let accounts = AccountsModel {
            users: BTreeMap::new(),
            accounts: BTreeMap::new(),
            expired: BTreeMap::new(),
            sources: [
                (Runner::Gog, failed),
                (Runner::Legendary, status(SourceState::NotChecked)),
                (Runner::Nile, status(SourceState::Complete)),
                // Turned off, and without a card.
                (Runner::Itch, failed),
                (Runner::Sideload, failed),
            ]
            .into(),
            folders: [("/roms".to_string(), failed), ("/gone".to_string(), failed)].into(),
            imports: [
                (ImportSource::Lutris, failed),
                // Uninstalled since.
                (ImportSource::Bottles, failed),
            ]
            .into(),
            online: true,
        };
        let app = AppSettings {
            itch_io: false,
            rom_folders: vec!["/roms".into()],
            ..Default::default()
        };
        let found = [ImportSource::Lutris].into();
        let sources: Vec<Source> = visible(&accounts, &app, &found)
            .into_iter()
            .map(|p| p.source)
            .collect();
        assert_eq!(
            sources,
            [
                Source::Store(Runner::Gog),
                Source::Folder("/roms".into()),
                Source::Import(ImportSource::Lutris),
            ]
        );
    }
}
