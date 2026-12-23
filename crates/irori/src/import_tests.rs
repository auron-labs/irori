//! Import statuses and notices of the other launchers' importers.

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
        .block_on(irori_import_dialogs::heroic_import::apply_launcher_data(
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
