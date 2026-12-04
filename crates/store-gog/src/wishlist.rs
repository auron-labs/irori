//! The games on the account's GOG wishlist.

use std::collections::HashSet;

use anyhow::Result;
use futures::StreamExt as _;
use irori_core::WishlistGame;
use irori_gog_api::content::Client;

use crate::GogStore;

/// How many products are looked up at once.
const LOOKUPS_AT_ONCE: usize = 4;

impl GogStore {
    /// The wishlisted games not in `known`. One that can't be looked up is
    /// left out for next time and counted; fails when none could be.
    pub(crate) async fn read_wishlist(
        &self,
        known: &HashSet<String>,
    ) -> Result<(Vec<WishlistGame>, usize)> {
        let ids = self.content().await?.wishlist().await?;
        let lookups: Vec<_> = ids
            .into_iter()
            .filter(|id| !known.contains(id))
            .map(|id| look_up(self.content.clone(), id))
            .collect();
        let mut found = futures::stream::iter(lookups).buffer_unordered(LOOKUPS_AT_ONCE);
        let (mut games, mut failure, mut skipped) = (Vec::new(), None, 0);
        while let Some(looked_up) = found.next().await {
            match looked_up {
                Ok(game) => games.push(game),
                Err(e) => {
                    tracing::warn!("looking up a wishlisted GOG game: {e:#}");
                    failure = Some(e);
                    skipped += 1;
                }
            }
        }
        match failure {
            Some(e) if games.is_empty() => Err(e),
            _ => Ok((games, skipped)),
        }
    }
}

/// Owns what it needs so many of these can be polled together.
async fn look_up(client: Client, app_name: String) -> Result<WishlistGame> {
    let listing = client.listing(&app_name).await?;
    Ok(WishlistGame {
        app_name,
        title: listing.title,
        steam_app_id: listing.steam_app_id,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use irori_core::{EventBus, Store as _, json_store};
    use irori_depot::test_server::{Resp, TestServer};
    use irori_gog_api::content::Endpoints;
    use serde_json::json;

    use super::*;
    use crate::{GogPaths, auth};

    /// A signed-in store whose wishlist is `wishlist`. GamesDB knows Hades
    /// (also on Steam), not product 2, and fails for product 3.
    fn store(wishlist: serde_json::Value) -> (tempfile::TempDir, TestServer, Arc<GogStore>) {
        let dir = tempfile::tempdir().unwrap();
        let server = TestServer::start(move |req| {
            if req.path.starts_with("/user/wishlist.json") {
                if req.header("authorization") != Some("Bearer AT") {
                    return Resp::status(403);
                }
                return Resp::json(json!({"wishlist": wishlist, "checksum": "c"}));
            }
            if req.path.starts_with("/platforms/gog/external_releases/1") {
                return Resp::json(json!({
                    "title": {"*": "Hades"},
                    "game": {"releases": [
                        {"platform_id": "gog", "external_id": "1"},
                        {"platform_id": "steam", "external_id": "1145360"},
                    ]},
                }));
            }
            if req.path.starts_with("/platforms/gog/external_releases/3") {
                return Resp::status(500);
            }
            if req.path.starts_with("/products/2") {
                return Resp::json(json!({"id": 2, "title": "Celeste"}));
            }
            Resp::status(404)
        });
        let paths = GogPaths::under(dir.path());
        json_store::write(
            &paths.auth_file(),
            &json!({auth::CLIENT_ID: {"access_token": "AT", "refresh_token": "RT",
                "user_id": "7", "expires_in": 3600,
                "loginTime": irori_core::util::unix_now()}}),
        )
        .unwrap();
        let base = server.base();
        let store = GogStore::with_endpoints(
            EventBus::new(),
            Arc::new(Default::default),
            paths,
            Endpoints {
                api: base.clone(),
                embed: base.clone(),
                gamesdb: base,
                ..Endpoints::default()
            },
        );
        (dir, server, store)
    }

    async fn read(store: &GogStore, known: &[&str]) -> Result<Vec<WishlistGame>> {
        let known = known.iter().map(|k| k.to_string()).collect();
        let (mut games, _) = store.wishlist(&known).await?;
        games.sort_by(|a, b| a.app_name.cmp(&b.app_name));
        Ok(games)
    }

    fn hades() -> WishlistGame {
        WishlistGame {
            app_name: "1".into(),
            title: "Hades".into(),
            steam_app_id: Some("1145360".into()),
        }
    }

    #[tokio::test]
    async fn wishlisted_games_come_with_their_title_and_steam_id() {
        // Product 3 can't be looked up now, and "false" is not wishlisted.
        let (_dir, _server, store) = store(json!({"1": true, "2": true, "3": true, "4": false}));
        let celeste = WishlistGame {
            app_name: "2".into(),
            title: "Celeste".into(),
            steam_app_id: None,
        };
        assert_eq!(read(&store, &[]).await.unwrap(), [hades(), celeste]);
        assert_eq!(store.wishlist(&HashSet::new()).await.unwrap().1, 1);
    }

    #[tokio::test]
    async fn known_games_are_not_looked_up() {
        let (_dir, server, store) = store(json!({"1": true, "2": true}));
        assert_eq!(read(&store, &["2"]).await.unwrap(), [hades()]);
        assert!(
            server
                .requests()
                .iter()
                .all(|r| !r.path.contains("/products/2") && !r.path.ends_with("/2"))
        );
    }

    #[tokio::test]
    async fn an_empty_wishlist_has_no_games_and_a_total_failure_is_an_error() {
        let (_dir, _server, empty) = store(json!([]));
        assert_eq!(read(&empty, &[]).await.unwrap(), []);
        let (_dir, _server, failing) = store(json!({"3": true}));
        assert!(read(&failing, &[]).await.is_err());
        let (_dir, _server, garbled) = store(json!("nope"));
        assert!(read(&garbled, &[]).await.is_err());
    }
}
