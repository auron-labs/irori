//! Watched game prices: the games the user wants to hear about when they get
//! cheap, and the once-a-day check that tells them.
//!
//! The list is user data ([`WatchEntry`] by watch key: `steam:<app id>`,
//! `gog:<id>` or `title:<sort key>`), so it follows sync and backups. When
//! the check last ran is this computer's own (`state/price-check.json`).
//!
//! The check asks GG.deals, with the user's own key, whether a watched game
//! is at its historical low (official stores only), or at or below the
//! target price the user set for it. Without a key a target price is checked
//! against what the Steam and GOG stores list now; a historical low can't
//! be. It asks nothing while no game is watched, the Deals tab is off, Irori
//! is offline or on a metered connection it was told to spare, or there is
//! nothing it can check. A game alerts once per price drop: again only when
//! the price is lower than the one last alerted, or after the price has gone
//! up and come down again. Failures are logged and retried at the next due
//! time, with no notice.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use futures::StreamExt as _;
use irori_core::{Notice, NoticeLevel, json_store, sort_key};
use irori_extras::discounts::{self, GgDealsPrice, StorePrice};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::Backend;

/// How often the prices are checked, in seconds.
const CHECK_EVERY: u64 = 24 * 60 * 60;

/// How many games' store prices are looked up at once.
const LOOKUPS_AT_ONCE: usize = 4;

/// What a watched game's price should do for the user to be told.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WatchCondition {
    /// At the lowest price the game has had.
    #[default]
    HistoricalLow,
    /// At or below a price the user chose, in `currency` (the deals
    /// currency when it was set); `cents` are hundredths of it.
    Target { cents: u64, currency: String },
}

/// The hundredths of a currency unit in what the user typed as a target
/// price (`9.99` or `9,99`), if it is a price at all.
pub fn parse_target_amount(text: &str) -> Option<u64> {
    let amount: f64 = text.trim().replace(',', ".").parse().ok()?;
    let cents = (amount * 100.0).round();
    (cents >= 1.0 && cents <= MAX_TARGET_CENTS as f64).then_some(cents as u64)
}

/// The most a target price may be, in cents (a million units).
const MAX_TARGET_CENTS: u64 = 100_000_000;

/// How a game came to be watched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatchSource {
    /// The user pressed "Watch price".
    #[default]
    Manual,
}

/// A watched game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WatchEntry {
    pub title: String,
    /// The store it was watched from, as shown in the alert.
    pub store: String,
    /// What GG.deals prices it by; without one the game can't be checked.
    pub steam_app_id: Option<String>,
    pub condition: WatchCondition,
    /// The price (in cents) of the last alert; cleared once the condition
    /// stops being met, so the next sale alerts again.
    pub last_alerted_cents: Option<u64>,
    pub source: WatchSource,
}

/// When the prices were last checked, and where to ask.
pub(crate) struct PriceWatchState {
    file: PathBuf,
    checked_at: Mutex<u64>,
    /// GG.deals' address (a test server's in tests).
    endpoints: Mutex<discounts::Endpoints>,
}

/// Saved in `state/price-check.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    checked_at: u64,
}

impl PriceWatchState {
    pub(crate) fn load() -> Self {
        let file = irori_core::Paths::get()
            .state_dir()
            .join("price-check.json");
        let saved: Saved = json_store::read_or_default(&file);
        Self {
            file,
            checked_at: Mutex::new(saved.checked_at),
            endpoints: Mutex::default(),
        }
    }

    fn due(&self, now: u64) -> bool {
        now.saturating_sub(*self.checked_at.lock()) >= CHECK_EVERY
    }

    fn record(&self, now: u64) {
        *self.checked_at.lock() = now;
        if let Err(e) = json_store::write(&self.file, &Saved { checked_at: now }) {
            tracing::warn!("saving when prices were checked: {e:#}");
        }
    }
}

/// What a check found out about one watched game.
struct Verdict {
    key: String,
    last_alerted_cents: Option<u64>,
    alert: Option<Notice>,
}

impl Backend {
    /// Watch `key`'s price (replacing what was watched under it).
    pub fn watch_price(&self, key: &str, entry: WatchEntry) {
        self.userdata.update_if(None, |d| {
            d.watches.insert(key.to_string(), entry.clone()) != Some(entry)
        });
    }

    /// Stop watching `key`.
    pub fn unwatch_price(&self, key: &str) {
        self.userdata
            .update_if(None, |d| d.watches.remove(key).is_some());
    }

    /// Change what `key`'s price has to do for the user to be told. The
    /// game alerts afresh under the new condition.
    pub fn set_watch_condition(&self, key: &str, condition: WatchCondition) {
        self.userdata.update_if(None, |d| {
            let Some(entry) = d.watches.get_mut(key) else {
                return false;
            };
            if entry.condition == condition {
                return false;
            }
            entry.condition = condition;
            entry.last_alerted_cents = None;
            true
        });
    }

    /// The watched games, by watch key.
    pub fn price_watches(&self) -> BTreeMap<String, WatchEntry> {
        self.userdata.snapshot().watches.clone()
    }

    /// Talk to other servers than GG.deals' (tests).
    #[cfg(test)]
    pub(crate) fn set_price_endpoints(&self, endpoints: discounts::Endpoints) {
        *self.price_watch.endpoints.lock() = endpoints;
    }

    /// The daily check, while it is due.
    pub(crate) async fn check_prices_when_due(&self) {
        self.check_prices(irori_core::util::unix_now()).await;
    }

    /// Check the watched prices at `now` (Unix seconds) if a day has passed
    /// since the last check, and tell the user of those that call for it.
    pub(crate) async fn check_prices(&self, now: u64) {
        if !self.price_watch.due(now) || !self.is_online() {
            return;
        }
        let app = self.settings.app();
        if !app.deals
            || (app.auto_update_unmetered && crate::network::is_metered().await == Some(true))
        {
            return;
        }
        self.drop_owned_watches();
        let key = self.ggdeals_api_key().await;
        let sourced: Vec<(String, WatchEntry, Source)> = self
            .userdata
            .snapshot()
            .watches
            .iter()
            .filter_map(|(k, w)| Some((k.clone(), w.clone(), Source::of(w, key.is_some())?)))
            .collect();
        if sourced.is_empty() {
            return;
        }
        self.price_watch.record(now);
        self.alert_on_prices(key.as_deref(), &app.deals_region, sourced)
            .await;
    }

    /// Games that joined the library stop being watched.
    fn drop_owned_watches(&self) {
        let owned: HashSet<String> = self
            .library()
            .games
            .iter()
            .map(|g| sort_key(&g.title))
            .collect();
        self.userdata.update_if(None, |d| {
            let before = d.watches.len();
            d.watches
                .retain(|_, w| !discounts::is_owned_base_game(&w.title, &owned));
            d.watches.len() != before
        });
    }

    /// Looks up the current prices of `watches` and tells the user of those
    /// that call for it.
    async fn alert_on_prices(
        &self,
        api_key: Option<&str>,
        region_setting: &str,
        watches: Vec<(String, WatchEntry, Source)>,
    ) {
        let region = discounts::resolve_region(region_setting, sys_locale::get_locale().as_deref());
        let endpoints = self.price_watch.endpoints.lock().clone();
        let mut offers = HashMap::new();
        if let Some(api_key) = api_key {
            let ids: Vec<String> = watches
                .iter()
                .filter(|(_, _, source)| *source == Source::GgDeals)
                .filter_map(|(_, w, _)| w.steam_app_id.clone())
                .collect();
            if !ids.is_empty() {
                match discounts::ggdeals_prices_at(&endpoints, false, api_key, region, &ids).await {
                    Ok(prices) => {
                        for (key, w, source) in &watches {
                            let price = w.steam_app_id.as_ref().and_then(|id| prices.get(id));
                            if let (Source::GgDeals, Some(price)) = (source, price) {
                                offers.insert(key.clone(), Offer::from_ggdeals(price));
                            }
                        }
                    }
                    Err(e) => tracing::warn!("checking the prices of watched games: {e:#}"),
                }
            }
        }
        let lookups: Vec<_> = watches
            .iter()
            .filter(|(_, _, source)| *source == Source::Search)
            .map(|(key, w, _)| {
                lookup_store_price(endpoints.clone(), key.clone(), w.clone(), region)
            })
            .collect();
        let found: Vec<_> = futures::stream::iter(lookups)
            .buffer_unordered(LOOKUPS_AT_ONCE)
            .collect()
            .await;
        for (key, w, found) in found {
            match found {
                Ok(Some(price)) => {
                    offers.insert(key, Offer::from_store(price));
                }
                Ok(None) => tracing::debug!("no store lists {} right now", w.title),
                Err(e) => tracing::warn!("looking up the price of {}: {e:#}", w.title),
            }
        }
        let verdicts: Vec<Verdict> = watches
            .iter()
            .filter_map(|(key, entry, _)| judge(key, entry, offers.get(key)?))
            .collect();
        self.userdata.update_if(None, |d| {
            let mut changed = false;
            for v in &verdicts {
                if let Some(entry) = d.watches.get_mut(&v.key)
                    && entry.last_alerted_cents != v.last_alerted_cents
                {
                    entry.last_alerted_cents = v.last_alerted_cents;
                    changed = true;
                }
            }
            changed
        });
        for notice in verdicts.into_iter().filter_map(|v| v.alert) {
            // The check runs while Irori starts, before the UI listens.
            self.bus.startup_notice(notice);
        }
    }
}

/// What the Steam and GOG stores list for the watched game `key` now. Owns
/// what it needs so many of these can be polled together.
async fn lookup_store_price(
    endpoints: discounts::Endpoints,
    key: String,
    entry: WatchEntry,
    region: &'static discounts::DealsRegion,
) -> (String, WatchEntry, anyhow::Result<Option<StorePrice>>) {
    let found = discounts::current_official_price(
        &endpoints,
        &entry.title,
        entry.steam_app_id.as_deref(),
        region,
    )
    .await;
    (key, entry, found)
}

/// Where a watched game's current price comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// GG.deals, by Steam app id; needs the user's key.
    GgDeals,
    /// What the Steam and GOG stores list now; a target price only.
    Search,
}

impl Source {
    fn of(entry: &WatchEntry, has_key: bool) -> Option<Self> {
        match (&entry.condition, has_key && entry.steam_app_id.is_some()) {
            (_, true) => Some(Self::GgDeals),
            (WatchCondition::Target { .. }, false) => Some(Self::Search),
            (WatchCondition::HistoricalLow, false) => None,
        }
    }
}

/// What a watched game costs right now.
struct Offer {
    cents: Option<u64>,
    currency: String,
    /// The price as the user reads it.
    shown: String,
    /// The store asking it; GG.deals prices are the best across the official
    /// stores and name none.
    store: Option<String>,
    /// The lowest price GG.deals knows of, when it was asked.
    historical_low_cents: Option<u64>,
}

impl Offer {
    fn from_ggdeals(price: &GgDealsPrice) -> Self {
        Self {
            cents: price.retail_cents,
            currency: price.currency.clone(),
            shown: price.retail.clone().unwrap_or_default(),
            store: None,
            historical_low_cents: price.historical_retail_cents,
        }
    }

    fn from_store(price: StorePrice) -> Self {
        Self {
            cents: Some(price.cents),
            currency: price.currency,
            shown: price.shown,
            store: Some(price.store.to_string()),
            historical_low_cents: None,
        }
    }
}

/// What `entry`'s condition makes of `offer`: the alert to raise, if any, and
/// the price now recorded as alerted. Nothing when the price can't be told
/// from the condition.
fn judge(key: &str, entry: &WatchEntry, offer: &Offer) -> Option<Verdict> {
    let met = match &entry.condition {
        WatchCondition::HistoricalLow => {
            discounts::is_at_historical_low(offer.cents, offer.historical_low_cents)
        }
        WatchCondition::Target { cents, currency } => {
            if !offer.currency.eq_ignore_ascii_case(currency) {
                tracing::info!(
                    "{} is priced in {}, not the {currency} of its target; not checked",
                    entry.title,
                    offer.currency
                );
                return None;
            }
            offer.cents.is_some_and(|now| now <= *cents)
        }
    };
    let Some(cents) = offer.cents.filter(|_| met) else {
        return Some(Verdict {
            key: key.to_string(),
            last_alerted_cents: None,
            alert: None,
        });
    };
    let lower = entry.last_alerted_cents.is_none_or(|last| cents < last);
    let alert = lower.then(|| {
        let shown = offer.shown.as_str();
        let title = entry.title.as_str();
        let (notice_key, text, store) = match (&entry.condition, offer.store.as_deref()) {
            (WatchCondition::HistoricalLow, Some(store)) => (
                "shell.notice.price_alert_low",
                format!("{title} is at its lowest price ever: {shown} on {store}"),
                Some(store),
            ),
            (WatchCondition::HistoricalLow, None) => (
                "shell.notice.price_alert_low_anywhere",
                format!("{title} is at its lowest price ever: {shown}"),
                None,
            ),
            (WatchCondition::Target { .. }, Some(store)) => (
                "shell.notice.price_alert_target",
                format!("{title} reached your target price: {shown} on {store}"),
                Some(store),
            ),
            (WatchCondition::Target { .. }, None) => (
                "shell.notice.price_alert_target_anywhere",
                format!("{title} reached your target price: {shown}"),
                None,
            ),
        };
        let mut args = vec![("title", title), ("price", shown)];
        args.extend(store.map(|store| ("store", store)));
        Notice::new(NoticeLevel::Info, text)
            .keys(notice_key, None, &args)
            .deal(key)
    });
    Some(Verdict {
        key: key.to_string(),
        last_alerted_cents: if lower {
            Some(cents)
        } else {
            entry.last_alerted_cents
        },
        alert,
    })
}

#[cfg(test)]
mod tests;
