//! The task that receives backend events and applies each drained batch to the
//! models in one update.

use std::sync::Arc;

use gpui_kit::{App, Global, Task};
use irori_core::Event;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use super::*;
use crate::state::backend;

// Keep the subscription tied to this app. Reinitialization or shutdown
// cancels the receiver instead of leaving a detached task on an old model set.
struct EventPump {
    _task: Task<()>,
}

impl Global for EventPump {}

pub(super) fn spawn_pump(cx: &mut App) {
    let mut rx = backend(cx).subscribe();
    backend(cx).bus.ui_listening();
    let task = cx.spawn(async move |cx| {
        loop {
            let mut batch = Vec::with_capacity(16);
            let mut resync = false;
            match rx.recv().await {
                Ok(e) => batch.push(e),
                Err(RecvError::Lagged(_)) => resync = true,
                Err(RecvError::Closed) => break,
            }
            loop {
                match rx.try_recv() {
                    Ok(e) => batch.push(e),
                    Err(TryRecvError::Lagged(_)) => resync = true,
                    Err(_) => break,
                }
            }
            cx.update(|cx| apply(batch, resync, cx));
        }
    });
    cx.set_global(EventPump { _task: task });
}

/// Apply a batch of events, notifying each affected model once.
fn apply(batch: Vec<Event>, resync: bool, cx: &mut App) {
    let b = backend(cx);
    let m = models(cx).clone();
    let mut library = resync;
    let mut downloads = resync;
    let mut accounts = resync;
    let mut settings = resync;
    let mut app_update = resync;
    let mut components = resync;
    let mut news = false;
    let mut now_playing = resync;
    let mut artwork_fill = resync;
    let mut statuses: Vec<Event> = Vec::new();
    let mut changed_games: Vec<GameId> = Vec::new();
    let mut changed_game = None;

    for event in batch {
        match event {
            Event::LibraryUpdated(_) => {
                library = true;
                // Each account's game counts.
                accounts = true;
            }
            Event::GameChanged(id) => {
                library = true;
                changed_games.push(id);
            }
            Event::LibraryChanged(Runner::Emulation) => library = true,
            Event::LibraryChanged(_) => {}
            Event::Status(_) | Event::StatusCleared(_) => statuses.push(event),
            Event::AccountChanged(_) => {
                accounts = true;
            }
            Event::DownloadQueueChanged | Event::LocalTasksChanged => downloads = true,
            Event::SettingsChanged => {
                settings = true;
                library = true;
                // Announcing follows the setting.
                app_update = true;
            }
            Event::AppUpdateChanged => app_update = true,
            // The Sunshine panel follows the settings model.
            Event::SunshineChanged => settings = true,
            Event::ComponentUpdatesChanged => components = true,
            Event::NewsChanged => news = true,
            Event::NowPlayingChanged => now_playing = true,
            Event::ArtworkFillChanged => artwork_fill = true,
            Event::GameSettingsChanged(id) => changed_game = Some(id),
            Event::Connectivity(online) => {
                m.accounts.update(cx, |a, cx| {
                    a.online = online;
                    cx.notify();
                });
            }
            Event::Notice(n) => {
                crate::system_notify::notice(&n, cx);
                m.notices.update(cx, |model, cx| model.push(n, cx));
            }
            Event::GameExited {
                id,
                seconds,
                crashed,
                exit_code,
            } => {
                if crashed && let Some(game) = b.game(&id) {
                    crate::system_notify::failed_start(&id, &game.title, cx);
                }
                m.sessions.update(cx, |s, cx| {
                    s.exited.push_back(ExitedGame {
                        id,
                        seconds,
                        crashed,
                        exit_code,
                    });
                    cx.notify();
                });
            }
            // Handled directly by backend services and Big Picture system hub subscribers.
            Event::SystemSuspending | Event::SystemResumed => {}
            Event::WineVersionsChanged | Event::PrefixesChanged | Event::EnginesChanged => {
                settings = true;
            }
            // Services record it; screens wait for `AccountChanged`.
            Event::SourcesScanned(_) => {}
            Event::ImportsChanged => accounts = true,
            // The mods tab listens on the bus itself.
            Event::ModsChanged(_) | Event::ModToolFinished { .. } => {}
            // Services follow it; screens wait for what it unlocked.
            Event::AchievementSignal(_) => {}
            Event::AchievementsUnlocked(id) => {
                m.library.update(cx, |l, cx| {
                    let rev = l.achievement_revisions.entry(id.clone()).or_insert(0);
                    *rev = rev.wrapping_add(1);
                    cx.notify();
                });
                let unlocks = b.take_live_unlocks(&id);
                if !unlocks.is_empty()
                    && !crate::hooks::show_unlocks(id.clone(), unlocks.clone(), cx)
                {
                    // Nothing can show over the game: a notice, on the
                    // desktop while Irori is in the background.
                    let title = b.game(&id).map(|g| g.title.clone()).unwrap_or_default();
                    let fresh: Vec<&irori_core::Achievement> = unlocks.iter().collect();
                    if let Some(n) = irori_services::unlock_notice(&id, &title, &fresh) {
                        crate::system_notify::notice(&n, cx);
                        m.notices.update(cx, |model, cx| model.push(n, cx));
                    }
                }
            }
        }
    }

    if resync {
        let all = b.statuses.all();
        m.statuses.update(cx, |s, cx| {
            s.statuses = all.into_iter().map(|s| (s.id.clone(), s)).collect();
            cx.notify();
        });
    } else if !statuses.is_empty() {
        m.statuses.update(cx, |s, cx| {
            for e in statuses {
                match e {
                    Event::Status(st) => {
                        s.statuses.insert(st.id.clone(), st);
                    }
                    Event::StatusCleared(id) => {
                        s.statuses.remove(&id);
                    }
                    _ => {}
                }
            }
            cx.notify();
        });
    }
    if library {
        apply_library_update(&b, &m, changed_games, cx);
    }
    if components {
        let report = b.component_updates();
        m.components.update(cx, |c, cx| {
            c.report = report;
            cx.notify();
        });
    }
    if news {
        m.news.update(cx, |n, cx| {
            n.revision = n.revision.wrapping_add(1);
            cx.notify();
        });
    }
    if now_playing {
        let state = b.now_playing();
        m.now_playing.update(cx, |np, cx| {
            if np.state != state {
                np.state = state;
                cx.notify();
            }
        });
        sync_now_playing_local_art(&b, &m.now_playing, cx);
    }
    if artwork_fill {
        let state = b.artwork_fill_state();
        m.artwork_fill.update(cx, |af, cx| {
            if af.state != state {
                af.state = state;
                cx.notify();
            }
        });
    }
    if app_update {
        let status = b.app_update();
        m.app_update.update(cx, |u, cx| {
            if u.status != status {
                u.status = status;
                cx.notify();
            }
        });
    }
    if downloads {
        let (queue, files, web, local_tasks) = (
            b.downloads(),
            b.file_downloads(),
            b.web_downloads(),
            b.local_tasks(),
        );
        m.downloads.update(cx, |d, cx| {
            d.queue = queue;
            d.files = files;
            d.web = web;
            d.local_tasks = local_tasks;
            cx.notify();
        });
    }
    if accounts {
        let (users, accounts) = accounts_now(cx);
        let expired = b.expired_logins();
        let sources = b.source_statuses();
        let folders = b.folder_statuses();
        let imports = b.import_statuses();
        m.accounts.update(cx, |a, cx| {
            if a.users != users
                || a.accounts != accounts
                || a.expired != expired
                || a.sources != sources
                || a.folders != folders
                || a.imports != imports
            {
                a.users = users;
                a.accounts = accounts;
                a.expired = expired;
                a.sources = sources;
                a.folders = folders;
                a.imports = imports;
                cx.notify();
            }
        });
    }
    if library || settings || changed_game.is_some() {
        refresh_engine_icons(cx);
    }
    if settings || changed_game.is_some() {
        let app = b.settings.app();
        m.settings.update(cx, |s, cx| {
            s.app = app;
            if changed_game.is_some() {
                s.game_revision += 1;
                s.last_changed_game = changed_game;
            }
            cx.notify();
        });
    }
}

/// Works out the emulator logos off the UI thread. Answers can finish out of
/// order, so only the latest request's counts.
pub(super) fn refresh_engine_icons(cx: &mut App) {
    let library = models(cx).library.clone();
    let generation = library.update(cx, |l, _| {
        l.engine_icons_generation += 1;
        l.engine_icons_generation
    });
    let b = backend(cx);
    let task = crate::state::run_infallible(cx, async move { b.engine_icons().await });
    cx.spawn(async move |cx| {
        let Some(icons) = task.await else { return };
        library.update(cx, |l, cx| {
            if l.engine_icons_generation == generation && *l.engine_icons != icons {
                l.engine_icons = Arc::new(icons);
                cx.notify();
            }
        });
    })
    .detach();
}

fn apply_library_update(
    b: &irori_services::Backend,
    m: &Models,
    changed_games: Vec<GameId>,
    cx: &mut App,
) {
    let (snapshot, user, updates) = (b.library(), b.userdata.snapshot(), b.updates());
    let inputs = b.category_inputs();
    m.library.update(cx, |l, cx| {
        l.categories = crate::categories::index_for(Some(&l.categories), &snapshot, &user, &inputs);
        l.categories_stale = false;
        l.snapshot = snapshot;
        l.user = user;
        l.updates = updates;
        for id in changed_games {
            let rev = l.extra_revisions.entry(id).or_insert(0);
            *rev = rev.wrapping_add(1);
        }
        cx.notify();
    });
}
