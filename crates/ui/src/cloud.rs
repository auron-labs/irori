//! Playing a game in the cloud (Xbox Cloud Gaming): which copy of a game
//! can stream, whether any copy can run here instead, and opening the
//! stream in the browser. A stream starts no local process, so it has no
//! session, sleep inhibition or save sync.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Window};
use irori_core::{CLOUD_GAMING_TAG, GameId, GameInfo, LaunchOption, Runner};

use crate::i18n::t;
use crate::{backend, copies, models, run};

/// Every copy of `id`'s entry, itself included.
fn group(id: &GameId, cx: &App) -> Vec<std::sync::Arc<GameInfo>> {
    let copies = copies::of(id, cx);
    if !copies.is_empty() {
        return copies;
    }
    let library = models(cx).library.read(cx);
    library.snapshot.get(id).cloned().into_iter().collect()
}

/// Whether `game` runs on this computer: installed, or installable by a
/// launcher Irori drives.
pub fn runs_here(game: &GameInfo) -> bool {
    game.is_installed
        || ((game.installable || game.runner() == Runner::Sideload)
            && !game.is_unsupported_third_party())
}

/// What `id`'s game offers in the cloud: the copy that streams it (itself,
/// or the combined copy that carries the cloud tag), and whether any copy,
/// itself included, runs here instead.
pub fn state(id: &GameId, cx: &App) -> (Option<GameId>, bool) {
    let group = group(id, cx);
    let streams = group
        .iter()
        .filter(|g| g.store_tags.iter().any(|t| t.as_ref() == CLOUD_GAMING_TAG))
        .map(|g| g.id())
        .min_by_key(|copy| copy != id);
    (streams, group.iter().any(|g| runs_here(g)))
}

/// The copy that streams `id`'s game, if any.
pub fn copy(id: &GameId, cx: &App) -> Option<GameId> {
    state(id, cx).0
}

/// What asking to stream a game found.
struct Stream {
    url: String,
    /// The connection is metered and the user hasn't been told yet.
    warn: bool,
}

/// Open the stream of `id`'s game in the default browser. On a metered
/// connection the first time, tell the user about the data instead, and
/// start on the next choice. Callers disable it while offline.
pub fn open(id: &GameId, window: &mut Window, cx: &mut App) {
    let Some(cloud) = copy(id, cx) else {
        return;
    };
    let b = backend(cx);
    let copy = cloud.clone();
    let task = run(cx, async move {
        let store = b.store(&copy.runner).ok_or_else(|| {
            anyhow::anyhow!("The {} store is not available", copy.runner.store_name())
        })?;
        let options = store
            .launch_options(&copy.app_name, &b.settings.game(&copy))
            .await?;
        let url = options.into_iter().find_map(|option| match option {
            LaunchOption::Cloud { url } => Some(url),
            _ => None,
        });
        let Some(url) = url else {
            return Ok(None);
        };
        let warn =
            b.is_metered().await == Some(true) && !b.settings.app().cloud_metered_notice_shown;
        Ok(Some(Stream { url, warn }))
    });
    window
        .spawn(cx, async move |cx| {
            let stream = match task.await {
                Ok(Some(stream)) => stream,
                Ok(None) => {
                    tracing::warn!("The store offers no cloud play link for {cloud}");
                    let _ = cx.update(unavailable);
                    return;
                }
                Err(e) => {
                    tracing::warn!("Could not get the cloud play link for {cloud}: {e:#}");
                    let _ = cx.update(unavailable);
                    return;
                }
            };
            let _ = cx.update(|window, cx| {
                if stream.warn {
                    window.push_notification(
                        Notification::warning(t("ui.cloud.metered_body"))
                            .title(t("ui.cloud.metered_title")),
                        cx,
                    );
                    backend(cx)
                        .settings
                        .update_app(|a| a.cloud_metered_notice_shown = true);
                    return;
                }
                match crate::web_url(&stream.url) {
                    Some(url) => cx.open_url(&url),
                    None => tracing::warn!(
                        "Ignoring a cloud play link that is not a web URL: {}",
                        stream.url
                    ),
                }
            });
        })
        .detach();
}

fn unavailable(window: &mut Window, cx: &mut App) {
    window.push_notification(
        Notification::warning(t("ui.cloud.unavailable_body"))
            .title(t("ui.cloud.unavailable_title")),
        cx,
    );
}
