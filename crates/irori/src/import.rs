//! Launcher-level part of the Heroic import (settings, favourites,
//! categories, playtime, overrides). Store credentials and installs are
//! imported by each store crate first, so their games resolve here.

use std::collections::HashMap;
use std::path::Path;

use irori_core::{ImportSource, Runner};
use irori_services::Backend;
use irori_ui::hooks::ImportSummary;

/// `warnings` names what the stores' own imports couldn't copy; with what is
/// read here it becomes Heroic's import status.
pub async fn apply_launcher_data(
    backend: &Backend,
    heroic_dir: &Path,
    summary: &mut ImportSummary,
    mut warnings: Vec<String>,
) -> anyhow::Result<()> {
    let mut index: HashMap<String, Runner> =
        irori_extras::heroic_import::heroic_runner_index(heroic_dir);
    for store in backend.stores() {
        for g in store.games() {
            index.insert(g.app_name.clone(), store.runner());
        }
    }
    let data = irori_extras::heroic_import::import(heroic_dir.to_path_buf(), move |app| {
        index.get(app).copied()
    })
    .await
    .inspect_err(|e| backend.note_import(ImportSource::Heroic, Err(e)))?;
    warnings.extend(data.warnings);
    backend.note_import(ImportSource::Heroic, Ok(&warnings));
    if !data.unresolved.is_empty() {
        tracing::info!(
            "Heroic import skipped {} unknown games",
            data.unresolved.len()
        );
    }

    if let Some(mut settings) = data.settings {
        // Presentation preferences are Irori's own.
        settings.ui = backend.settings.app().ui.clone();
        let imported_sgdb = std::mem::take(&mut settings.legacy_steam_grid_db_api_key);
        backend.settings.replace_app(settings);
        if !imported_sgdb.trim().is_empty()
            && let Err(e) = backend.set_steamgrid_api_key(Some(imported_sgdb)).await
        {
            tracing::warn!("Heroic import: saving SteamGridDB API key: {e:#}");
        }
    }
    summary.games_with_settings = data.game_settings.len();
    for (id, overrides) in data.game_settings {
        backend.settings.replace_overrides(&id, overrides);
    }

    summary.favourites = data.favourites.len();
    summary.categories = data.categories.len();
    backend.userdata.update(None, |u| {
        u.favourites
            .extend(data.favourites.iter().map(|id| id.key()));
        u.hidden.extend(data.hidden.iter().map(|id| id.key()));
        for id in data.recent.iter().rev() {
            let key = id.key();
            if !u.recent.contains(&key) {
                u.recent.insert(0, key);
            }
        }
        for (name, ids) in &data.categories {
            u.categories
                .entry(name.clone())
                .or_default()
                .extend(ids.iter().map(|id| id.key()));
        }
        for (id, rec) in &data.playtime {
            let entry = u.playtime.entry(id.key()).or_default();
            entry.total_minutes = entry.total_minutes.max(rec.total_minutes);
            if entry.last_played.is_none() {
                entry.last_played = rec.last_played.clone();
            }
            if entry.first_played.is_none() {
                entry.first_played = rec.first_played.clone();
            }
        }
        for (id, o) in &data.overrides {
            u.overrides.entry(id.key()).or_insert_with(|| o.clone());
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use irori_core::{Event, ImportSource, SourceFix, SourceReason, SourceState};
    use irori_services::Backend;

    fn state(backend: &Backend, source: ImportSource) -> Option<SourceState> {
        backend.import_statuses().get(&source).map(|s| s.state)
    }

    fn notices(rx: &mut tokio::sync::broadcast::Receiver<Event>) -> Vec<&'static str> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|event| match event {
                Event::Notice(n) if n.imports => n.title_key,
                _ => None,
            })
            .collect()
    }

    fn partial(skipped: usize) -> Option<SourceState> {
        Some(SourceState::Partial {
            skipped,
            reason: SourceReason::Unreadable,
        })
    }

    const FAILED: Option<SourceState> = Some(SourceState::Failed(SourceReason::Unreadable));

    #[gpui_kit::test]
    fn a_failing_import_stays_on_its_launcher_until_a_clean_one(cx: &mut TestAppContext) {
        let (backend, _) = crate::shell::title_bar_tests::start(cx);
        let mut rx = backend.subscribe();
        let dir = tempfile::tempdir().expect("a folder");
        let games = dir.path().join("games.json");
        let read = || {
            backend.runtime().block_on(crate::lutris::read_faugus(
                &backend,
                None,
                vec![games.clone()],
                false,
            ))
        };

        std::fs::write(&games, "not a game list").expect("a broken list");
        assert!(read().is_err());
        assert!(read().is_err());
        assert_eq!(state(&backend, ImportSource::Faugus), FAILED);
        assert_eq!(
            backend.import_statuses()[&ImportSource::Faugus].fix(),
            Some(SourceFix::TryAgain)
        );
        assert_eq!(notices(&mut rx), ["shell.notice.import_failed"]);

        std::fs::write(&games, "[]").expect("an empty list");
        read().expect("the list reads");
        assert_eq!(
            state(&backend, ImportSource::Faugus),
            Some(SourceState::Complete)
        );
        assert!(notices(&mut rx).is_empty());
    }

    #[gpui_kit::test]
    fn games_that_could_not_be_added_leave_the_import_partial(cx: &mut TestAppContext) {
        let (backend, _) = crate::shell::title_bar_tests::start(cx);
        let skip = |reason: &str| irori_ui::hooks::LutrisSkip {
            title: reason.into(),
            reason: reason.into(),
            detail: None,
        };
        let mut summary = irori_ui::hooks::LutrisSummary {
            skipped: vec![skip("notInstalled")],
            ..Default::default()
        };
        let note = |summary: &irori_ui::hooks::LutrisSummary| {
            crate::lutris::note(&backend, ImportSource::Lutris, &Ok(summary.clone()));
            state(&backend, ImportSource::Lutris)
        };

        assert_eq!(note(&summary), Some(SourceState::Complete));
        summary.skipped.push(skip("failed"));
        assert_eq!(note(&summary), partial(1));
    }

    #[gpui_kit::test]
    fn unreadable_launcher_files_leave_its_import_partial(cx: &mut TestAppContext) {
        let (backend, _) = crate::shell::title_bar_tests::start(cx);
        let mut rx = backend.subscribe();
        let dir = tempfile::tempdir().expect("a folder");
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
            std::fs::write(path, text).expect("a file");
        };

        write("bottles/broken/bottle.yml", "Name: [");
        let bottles = irori_extras::wine_launchers::bottles::BottlesDirs {
            flatpak: false,
            bottles_dir: dir.path().join("bottles"),
            runners_dir: dir.path().join("runners"),
        };
        backend
            .runtime()
            .block_on(crate::lutris::read_bottles(
                &backend,
                None,
                vec![bottles],
                false,
            ))
            .expect("the other bottles still import");
        assert_eq!(state(&backend, ImportSource::Bottles), partial(1));

        write("lutris/pga.db", "not a database");
        let lutris = irori_extras::lutris_import::LutrisDirs {
            flatpak: false,
            home: dir.path().into(),
            data_dir: dir.path().join("lutris"),
            config_dir: dir.path().join("lutris"),
            cache_dir: dir.path().join("cache"),
            pga_path: dir.path().join("lutris/pga.db"),
        };
        let read = backend.runtime().block_on(crate::lutris::read_lutris(
            &backend,
            None,
            None,
            vec![lutris],
            false,
        ));
        assert!(read.is_err());
        assert_eq!(state(&backend, ImportSource::Lutris), FAILED);

        write("heroic/config.json", "{}");
        write("heroic/store/config.json", "not JSON");
        let mut summary = irori_ui::hooks::ImportSummary::default();
        backend
            .runtime()
            .block_on(super::apply_launcher_data(
                &backend,
                &dir.path().join("heroic"),
                &mut summary,
                vec!["GOG: refused".into()],
            ))
            .expect("the rest still imports");
        assert_eq!(state(&backend, ImportSource::Heroic), partial(2));

        assert_eq!(
            notices(&mut rx),
            [
                "shell.notice.import_partial",
                "shell.notice.import_failed",
                "shell.notice.import_partial"
            ]
        );
    }
}
