//! Session cache, background loading, global search, lazy ProtonDB/BYOK
//! enrichment.

use irori_services_discover::DiscoverServiceExt as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Entity, Global, SharedString};
use irori_core::sort_key;
use irori_extras::discounts::{
    self, CatalogLocale, CatalogProduct, DealBundle, DealsRegion, FreeGame, PriceHistoryPoint,
};
use irori_extras::wiki::{self, ProtonDbLookup, ProtonDbTier};
use irori_ui::{backend, models};

use super::{ENRICH_BATCH, deal_store_key, store_key_hidden};

#[derive(Clone, Default)]
pub(crate) enum DealsState {
    #[default]
    Idle,
    Loading,
    Loaded {
        free_games: Arc<Vec<FreeGame>>,
        products: Arc<Vec<CatalogProduct>>,
        bundles: Arc<Vec<DealBundle>>,
        failed: Vec<&'static str>,
    },
    Failed(SharedString),
    Unavailable,
}

#[derive(Clone, Default)]
pub(super) enum SearchState {
    #[default]
    Idle,
    Loading(String),
    Loaded {
        results: Arc<Vec<CatalogProduct>>,
        failed: Vec<&'static str>,
    },
}

#[derive(Default)]
pub(crate) struct DealsCache {
    pub region_code: String,
    pub state: DealsState,
    pub(super) search_state: SearchState,
    pub(super) loaded_hidden: Vec<String>,
    pub(super) resolved_steam_ids: HashMap<String, String>,
    pub(super) protondb: HashMap<String, ProtonDbTier>,
    pub(super) enrichment_requested: HashSet<String>,
    pub(super) history: HashMap<String, Vec<PriceHistoryPoint>>,
    pub(super) history_requested: HashSet<String>,
    pub(super) itad_key_saved: bool,
    pub(super) ggdeals_key_saved: bool,
}

struct DealsCacheHandle(Entity<DealsCache>);
impl Global for DealsCacheHandle {}

pub(super) fn cache(cx: &mut App) -> Entity<DealsCache> {
    if let Some(h) = cx.try_global::<DealsCacheHandle>() {
        return h.0.clone();
    }
    let entity = cx.new(|_| DealsCache::default());
    cx.set_global(DealsCacheHandle(entity.clone()));
    entity
}

pub fn clear_deals_cache(cx: &mut App) {
    if let Some(entity) = cx.try_global::<DealsCacheHandle>().map(|h| h.0.clone()) {
        entity.update(cx, |c, _| *c = DealsCache::default());
    }
}

#[cfg(test)]
pub(crate) fn seed_deals_cache_for_test(
    free_games: Vec<FreeGame>,
    products: Vec<CatalogProduct>,
    cx: &mut App,
) {
    seed_deals_cache_with_bundles_for_test(free_games, products, Vec::new(), cx);
}

#[cfg(test)]
pub(crate) fn seed_deals_cache_with_bundles_for_test(
    free_games: Vec<FreeGame>,
    products: Vec<CatalogProduct>,
    bundles: Vec<DealBundle>,
    cx: &mut App,
) {
    let region_code = active_region(cx).code.to_string();
    cache(cx).update(cx, |c, cx| {
        c.region_code = region_code;
        c.enrichment_requested.clear();
        c.enrichment_requested
            .extend(free_games.iter().map(|g| format!("free:{}", g.id)));
        c.enrichment_requested
            .extend(products.iter().map(|p| p.id.clone()));
        c.state = DealsState::Loaded {
            free_games: Arc::new(free_games),
            products: Arc::new(products),
            bundles: Arc::new(bundles),
            failed: Vec::new(),
        };
        cx.notify();
    });
}

pub(super) fn active_region(cx: &App) -> &'static DealsRegion {
    let setting = &models(cx).settings.read(cx).app.deals_region;
    discounts::resolve_region(setting, irori_ui::age_rating::system_locale())
}

pub(crate) fn interleave_featured(groups: Vec<Vec<CatalogProduct>>) -> Vec<CatalogProduct> {
    let max_len = groups.iter().map(Vec::len).max().unwrap_or(0);
    let total: usize = groups.iter().map(Vec::len).sum();
    let (mut out, mut seen) = (Vec::with_capacity(total), HashSet::with_capacity(total));
    let mut iters: Vec<_> = groups.into_iter().map(Vec::into_iter).collect();
    for _ in 0..max_len {
        for it in &mut iters {
            if let Some(item) = it.next()
                && seen.insert((
                    deal_store_key(item.store, item.store_name.as_deref()),
                    sort_key(&item.title),
                ))
            {
                out.push(item);
            }
        }
    }
    out
}

async fn opt_feed<F: std::future::Future<Output = anyhow::Result<Vec<CatalogProduct>>>>(
    on: bool,
    f: F,
) -> anyhow::Result<Vec<CatalogProduct>> {
    if on { f.await } else { Ok(Vec::new()) }
}

pub(super) fn load(
    entity: Entity<DealsCache>,
    region: &'static DealsRegion,
    force_refresh: bool,
    cx: &mut App,
) {
    let snap = entity.read(cx);
    if snap.region_code == region.code && matches!(snap.state, DealsState::Loading) {
        return;
    }
    let hidden = models(cx).settings.read(cx).app.deals_hidden_stores.clone();
    entity.update(cx, |c, cx| {
        if c.region_code != region.code {
            c.search_state = SearchState::Idle;
            c.history.clear();
            c.history_requested.clear();
        }
        c.region_code = region.code.to_string();
        c.loaded_hidden = hidden.clone();
        c.state = DealsState::Loading;
        cx.notify();
    });
    let b = backend(cx);
    let task = irori_ui::run(cx, async move {
        if force_refresh {
            discounts::clear_cache().await;
        }
        let (locale, show) = (CatalogLocale::from(region), |k: &str| {
            !store_key_hidden(&hidden, k)
        });
        let (itad_deals, itad_hist, itad_bundles, free_res, itad_key_saved, ggdeals_key_saved) = futures::join!(
            discounts::itad_deals_feed(region),
            discounts::itad_history_feed(region),
            discounts::itad_bundles_feed(),
            discounts::free_games(region),
            b.itad_key_saved(),
            b.ggdeals_key_saved(),
        );
        let mut failed = free_res.1;
        let itad_products = itad_deals
            .map(|f| discounts::itad_deals_to_catalog(&f))
            .unwrap_or_else(|e| {
                tracing::warn!("ITAD deals feed unavailable ({}): {e:#}", region.code);
                Vec::new()
            });
        let products = if !itad_products.is_empty() {
            itad_products
        } else {
            let (steam, gog, gmg) = futures::join!(
                opt_feed(show("steam"), discounts::steam_discounts(region)),
                opt_feed(show("gog"), discounts::gog_discounts(&locale, None)),
                opt_feed(
                    show("gmg"),
                    discounts::gmg_discounts(Some(region.currency_code))
                ),
            );
            let mut groups = Vec::new();
            for (name, feed) in [("Steam", steam), ("GOG", gog), ("GreenManGaming", gmg)] {
                match feed {
                    Ok(list) if !list.is_empty() => groups.push(list),
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!("deals from {name}: {e:#}");
                        failed.push(name);
                    }
                }
            }
            interleave_featured(groups)
        };
        let history = itad_hist.map(|h| h.series).unwrap_or_default();
        let state = if products.is_empty() && free_res.0.is_empty() && failed.len() >= 4 {
            DealsState::Unavailable
        } else {
            DealsState::Loaded {
                free_games: Arc::new(free_res.0),
                products: Arc::new(products),
                bundles: Arc::new(itad_bundles.unwrap_or_default()),
                failed,
            }
        };
        Ok((state, history, itad_key_saved, ggdeals_key_saved))
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        entity.update(cx, |c, cx| {
            if c.region_code != region.code {
                return;
            }
            match result {
                Err(e) => c.state = DealsState::Failed(format!("{e:#}").into()),
                Ok((state, history, itad_key_saved, ggdeals_key_saved)) => {
                    c.itad_key_saved = itad_key_saved;
                    c.history = history;
                    c.ggdeals_key_saved = ggdeals_key_saved;
                    c.state = state;
                }
            }
            cx.notify();
        });
    })
    .detach();
}

pub(super) fn run_global_search(
    entity: Entity<DealsCache>,
    query: String,
    region: &'static DealsRegion,
    cx: &mut App,
) {
    let trimmed = query.trim().to_string();
    if trimmed.len() < 2 {
        entity.update(cx, |c, cx| {
            if !matches!(c.search_state, SearchState::Idle) {
                c.search_state = SearchState::Idle;
                cx.notify();
            }
        });
        return;
    }
    let cached = match &entity.read(cx).state {
        DealsState::Loaded { products, .. } => products.clone(),
        _ => Arc::default(),
    };
    entity.update(cx, |c, cx| {
        c.search_state = SearchState::Loading(trimmed.clone());
        cx.notify();
    });
    let q = trimmed.clone();
    let task = irori_ui::run(cx, async move {
        Ok(discounts::search_global(&q, region, &cached).await)
    });
    cx.spawn(async move |cx| {
        let res = task.await;
        entity.update(cx, |c, cx| {
            if !matches!(&c.search_state, SearchState::Loading(cur) if cur == &trimmed)
                || c.region_code != region.code
            {
                return;
            }
            c.search_state = match res {
                Ok((results, failed)) => SearchState::Loaded {
                    results: Arc::new(results),
                    failed,
                },
                Err(e) => {
                    tracing::warn!("global deals search failed: {e:#}");
                    SearchState::Loaded {
                        results: Arc::default(),
                        failed: vec!["Search"],
                    }
                }
            };
            cx.notify();
        });
    })
    .detach();
}

pub(super) fn enrich_visible(
    entity: Entity<DealsCache>,
    lookups: Vec<ProtonDbLookup>,
    cx: &mut App,
) {
    let missing: Vec<_> = entity.update(cx, |c, _| {
        lookups
            .into_iter()
            .filter(|i| c.enrichment_requested.insert(i.key.clone()))
            .take(ENRICH_BATCH)
            .collect()
    });
    if missing.is_empty() {
        return;
    }
    let task = irori_ui::run(cx, async move {
        Ok(wiki::resolve_protondb_batch(missing).await)
    });
    cx.spawn(async move |cx| {
        if let Ok(res) = task.await
            && (!res.resolved_steam_ids.is_empty()
                || !res.tiers.is_empty()
                || !res.retry_keys.is_empty())
        {
            entity.update(cx, |c, cx| {
                for key in res.retry_keys {
                    c.enrichment_requested.remove(&key);
                }
                let changed = !res.resolved_steam_ids.is_empty() || !res.tiers.is_empty();
                c.resolved_steam_ids.extend(res.resolved_steam_ids);
                c.protondb.extend(res.tiers);
                if changed {
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

pub(super) fn fetch_byok_history(
    entity: Entity<DealsCache>,
    p: &CatalogProduct,
    region: &'static DealsRegion,
    cx: &mut App,
) {
    let Some(itad_id) = p.itad_id.clone() else {
        return;
    };
    let fetch = entity.update(cx, |c, _| {
        c.itad_key_saved
            && !c.history.contains_key(&itad_id)
            && c.history_requested.insert(itad_id.clone())
    });
    if !fetch {
        return;
    }
    let (b, id_req) = (backend(cx), itad_id.clone());
    let task = irori_ui::run(cx, async move {
        match b.itad_api_key().await {
            Some(key) => discounts::itad_byok_history(&id_req, region, &key).await,
            None => Ok(Vec::new()),
        }
    });
    cx.spawn(async move |cx| {
        if let Ok(series) = task.await
            && !series.is_empty()
        {
            entity.update(cx, |c, cx| {
                if c.region_code == region.code {
                    c.history.insert(itad_id, series);
                    cx.notify();
                }
            });
        }
    })
    .detach();
}
