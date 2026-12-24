//! News feeds, upcoming releases and ITAD deals service
//! extensions for [`irori_services::Backend`].

#![forbid(unsafe_code)]

use std::future::Future;
use std::ops::Deref;
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, GameInfo, async_trait};
use irori_services::Backend;
use irori_services::extensions::KeyringUnlockHook;
use irori_services::smart_categories::CategoryIndex;

mod itad;
pub mod news;
pub mod news_feeds;
pub mod news_progressive;
pub mod news_state;

pub use irori_extras::news_feeds::{
    ArticleContent, CustomFeed, FeedArticle, FeedFetchResult, NewsFeedsConfig, PRESET_FEEDS,
    validate_feed_url,
};
pub use irori_steam_api::news::classify_badge as classify_news_badge;
pub use irori_steam_api::{
    NewsBadge, NewsKind, ReleaseFeedKind, SteamNewsItem, StoreHit as SteamHit, StoreReleaseItem,
};
pub use news::{GameNewsEntry, GameNewsResult, NewsFeedSnapshot, NewsScope};
pub use news_feeds::ReleasesSnapshot;
pub use news_state::{NewsState, PressPreferences};

/// Thin wrapper around `&Backend` enabling modular inherent `impl Svc<'_>`
/// blocks across submodules without violating Rust's orphan rule.
pub(crate) struct Svc<'a>(pub(crate) &'a Backend);

impl Deref for Svc<'_> {
    type Target = Backend;
    fn deref(&self) -> &Backend {
        self.0
    }
}

/// Extension methods adding news feeds, upcoming releases, ITAD API key
/// management to [`Backend`].
pub trait DiscoverServiceExt {
    fn itad_api_key(&self) -> impl Future<Output = Option<String>> + Send;
    fn itad_key_saved(&self) -> impl Future<Output = bool> + Send;
    fn set_itad_api_key(&self, key: Option<String>) -> impl Future<Output = Result<()>> + Send;

    fn is_news_followed(&self, game: &GameInfo) -> bool;
    fn follow_news(&self, id: &GameId, on: bool);
    fn mute_news(&self, id: &GameId, on: bool);
    fn news_for_game(
        &self,
        game: &GameInfo,
        force: bool,
    ) -> impl Future<Output = Result<Option<GameNewsResult>>> + Send;
    fn cached_news_feed(&self, scope: &NewsScope, categories: &CategoryIndex) -> NewsFeedSnapshot;
    fn refresh_news_feed(
        &self,
        scope: &NewsScope,
        categories: &CategoryIndex,
        force: bool,
    ) -> impl Future<Output = Result<NewsFeedSnapshot>> + Send;
    fn refresh_news_batches(
        &self,
        scope: &NewsScope,
        categories: &CategoryIndex,
        force: bool,
        progress: Option<tokio::sync::watch::Sender<Option<NewsFeedSnapshot>>>,
    ) -> impl Future<Output = Result<NewsFeedSnapshot>> + Send;

    fn news_feeds_config(&self) -> NewsFeedsConfig;
    fn save_news_feeds_config(&self, cfg: NewsFeedsConfig) -> Result<()>;
    fn cached_gaming_news(&self) -> impl Future<Output = Vec<FeedArticle>> + Send;
    fn refresh_gaming_news(&self, force: bool) -> impl Future<Output = FeedFetchResult> + Send;
    fn refresh_gaming_news_with_preview(
        &self,
        force: bool,
        preview: Option<tokio::sync::oneshot::Sender<Vec<FeedArticle>>>,
    ) -> impl Future<Output = FeedFetchResult> + Send;
    fn read_gaming_article(
        &self,
        article: &FeedArticle,
    ) -> impl Future<Output = ArticleContent> + Send;
    fn cached_store_releases(&self) -> ReleasesSnapshot;
    fn refresh_store_releases(
        &self,
        force: bool,
    ) -> impl Future<Output = Result<ReleasesSnapshot>> + Send;

    fn save_news_preferences(&self, scope: NewsScope, press: Arc<PressPreferences>);
    fn news_state(&self) -> NewsState;
    fn ensure_news_watermark(&self) -> NewsState;
    fn mark_update_read(&self, gid: &str) -> NewsState;
    fn mark_update_unread(&self, gid: &str) -> NewsState;
    fn set_matching_updates_read(&self, posts: &[(String, u64)], read: bool);
    fn mark_all_updates_read(&self) -> NewsState;
    fn news_last_visited(&self) -> u64;
    fn mark_news_visited(&self) -> u64;
}

impl DiscoverServiceExt for Backend {
    async fn itad_api_key(&self) -> Option<String> {
        Svc(self).itad_api_key().await
    }
    async fn itad_key_saved(&self) -> bool {
        Svc(self).itad_key_saved().await
    }
    async fn set_itad_api_key(&self, key: Option<String>) -> Result<()> {
        Svc(self).set_itad_api_key(key).await
    }
    fn is_news_followed(&self, game: &GameInfo) -> bool {
        Svc(self).is_news_followed(game)
    }
    fn follow_news(&self, id: &GameId, on: bool) {
        Svc(self).follow_news(id, on)
    }
    fn mute_news(&self, id: &GameId, on: bool) {
        Svc(self).mute_news(id, on)
    }
    async fn news_for_game(&self, game: &GameInfo, force: bool) -> Result<Option<GameNewsResult>> {
        Svc(self).news_for_game(game, force).await
    }
    fn cached_news_feed(&self, scope: &NewsScope, categories: &CategoryIndex) -> NewsFeedSnapshot {
        Svc(self).cached_news_feed(scope, categories)
    }
    async fn refresh_news_feed(
        &self,
        scope: &NewsScope,
        categories: &CategoryIndex,
        force: bool,
    ) -> Result<NewsFeedSnapshot> {
        Svc(self).refresh_news_feed(scope, categories, force).await
    }
    async fn refresh_news_batches(
        &self,
        scope: &NewsScope,
        categories: &CategoryIndex,
        force: bool,
        progress: Option<tokio::sync::watch::Sender<Option<NewsFeedSnapshot>>>,
    ) -> Result<NewsFeedSnapshot> {
        Svc(self)
            .refresh_news_batches(scope, categories, force, progress)
            .await
    }
    fn news_feeds_config(&self) -> NewsFeedsConfig {
        Svc(self).news_feeds_config()
    }
    fn save_news_feeds_config(&self, cfg: NewsFeedsConfig) -> Result<()> {
        Svc(self).save_news_feeds_config(cfg)
    }
    async fn cached_gaming_news(&self) -> Vec<FeedArticle> {
        Svc(self).cached_gaming_news().await
    }
    async fn refresh_gaming_news(&self, force: bool) -> FeedFetchResult {
        Svc(self).refresh_gaming_news(force).await
    }
    async fn refresh_gaming_news_with_preview(
        &self,
        force: bool,
        preview: Option<tokio::sync::oneshot::Sender<Vec<FeedArticle>>>,
    ) -> FeedFetchResult {
        Svc(self)
            .refresh_gaming_news_with_preview(force, preview)
            .await
    }
    async fn read_gaming_article(&self, article: &FeedArticle) -> ArticleContent {
        Svc(self).read_gaming_article(article).await
    }
    fn cached_store_releases(&self) -> ReleasesSnapshot {
        Svc(self).cached_store_releases()
    }
    async fn refresh_store_releases(&self, force: bool) -> Result<ReleasesSnapshot> {
        Svc(self).refresh_store_releases(force).await
    }
    fn save_news_preferences(&self, scope: NewsScope, press: Arc<PressPreferences>) {
        Svc(self).save_news_preferences(scope, press);
    }
    fn news_state(&self) -> NewsState {
        Svc(self).news_state()
    }
    fn ensure_news_watermark(&self) -> NewsState {
        Svc(self).ensure_news_watermark()
    }
    fn mark_update_read(&self, gid: &str) -> NewsState {
        Svc(self).mark_update_read(gid)
    }
    fn mark_update_unread(&self, gid: &str) -> NewsState {
        Svc(self).mark_update_unread(gid)
    }
    fn set_matching_updates_read(&self, posts: &[(String, u64)], read: bool) {
        Svc(self).set_matching_updates_read(posts, read);
    }
    fn mark_all_updates_read(&self) -> NewsState {
        Svc(self).mark_all_updates_read()
    }
    fn news_last_visited(&self) -> u64 {
        Svc(self).news_last_visited()
    }
    fn mark_news_visited(&self) -> u64 {
        Svc(self).mark_news_visited()
    }
}

struct DiscoverKeyringHook;

#[async_trait]
impl KeyringUnlockHook for DiscoverKeyringHook {
    async fn on_keyring_unlock(&self, backend: &Backend) {
        if let Some(itad) = backend.extension::<itad::ItadState>() {
            itad.clear_cache().await;
        }
    }
}

/// Register ITAD state and keyring-unlock cache invalidation
/// on `backend`.
pub fn register(backend: &Backend) {
    backend.get_or_init_extension(itad::ItadState::default);
    backend.register_keyring_unlock_hook(Arc::new(DiscoverKeyringHook));
}
