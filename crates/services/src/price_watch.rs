//! Watched game prices: the games the user wants to hear about when they get
//! cheap, and the once-a-day check that tells them.
//!
//! The list is user data ([`WatchEntry`] by watch key: `steam:<app id>`,
//! `gog:<id>` or `title:<sort key>`), so it follows sync and backups. When
//! the check last ran is this computer's own (`state/price-check.json`).
//!
//! The check asks GG.deals, with the user's own key, whether a watched game
//! is at its historical low (official stores only). It asks nothing while no
//! game is watched, the Deals tab is off, Irori is offline or on a metered
//! connection it was told to spare, or no key is saved. A game alerts once
//! per price drop: again only when the price is lower than the one last
//! alerted, or after the price has gone up and come down again. Failures are
//! logged and retried at the next due time, with no notice.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use anyhow::Result;
use irori_core::{Notice, NoticeLevel, json_store, sort_key};
use irori_extras::discounts::{self, GgDealsPrice};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::Backend;

/// How often the prices are checked, in seconds.
const CHECK_EVERY: u64 = 24 * 60 * 60;

/// What a watched game's price should do for the user to be told.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WatchCondition {
    /// At the lowest price the game has had.
    #[default]
    HistoricalLow,
}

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
        let ids: Vec<String> = self
            .userdata
            .snapshot()
            .watches
            .values()
            .filter(|w| w.condition == WatchCondition::HistoricalLow)
            .filter_map(|w| w.steam_app_id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let Some(key) = self.ggdeals_api_key().await else {
            return;
        };
        self.price_watch.record(now);
        if let Err(e) = self.alert_on_prices(&key, &app.deals_region, &ids).await {
            tracing::warn!("checking the prices of watched games: {e:#}");
        }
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

    async fn alert_on_prices(
        &self,
        api_key: &str,
        region_setting: &str,
        ids: &[String],
    ) -> Result<()> {
        let region = discounts::resolve_region(region_setting, sys_locale::get_locale().as_deref());
        let endpoints = self.price_watch.endpoints.lock().clone();
        let prices = discounts::ggdeals_prices_at(&endpoints, false, api_key, region, ids).await?;
        let verdicts: Vec<Verdict> = self
            .userdata
            .snapshot()
            .watches
            .iter()
            .filter_map(|(key, entry)| {
                let price = prices.get(entry.steam_app_id.as_ref()?)?;
                Some(judge(key, entry, price))
            })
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
            self.bus.notice(notice);
        }
        Ok(())
    }
}

/// What `entry`'s condition makes of `price`: the alert to raise, if any, and
/// the price now recorded as alerted.
fn judge(key: &str, entry: &WatchEntry, price: &GgDealsPrice) -> Verdict {
    let met = match entry.condition {
        WatchCondition::HistoricalLow => {
            discounts::is_at_historical_low(price.retail_cents, price.historical_retail_cents)
        }
    };
    let Some(cents) = price.retail_cents.filter(|_| met) else {
        return Verdict {
            key: key.to_string(),
            last_alerted_cents: None,
            alert: None,
        };
    };
    let lower = entry.last_alerted_cents.is_none_or(|last| cents < last);
    let alert = lower.then(|| {
        let shown = price.retail.as_deref().unwrap_or_default();
        let store = if entry.store.is_empty() {
            "GG.deals"
        } else {
            &entry.store
        };
        Notice::new(
            NoticeLevel::Info,
            format!(
                "{} is at its lowest price ever: {shown} on {store}",
                entry.title
            ),
        )
        .keys(
            "shell.notice.price_alert_low",
            None,
            &[("title", &entry.title), ("price", shown), ("store", store)],
        )
        .deal(key)
    });
    Verdict {
        key: key.to_string(),
        last_alerted_cents: if lower {
            Some(cents)
        } else {
            entry.last_alerted_cents
        },
        alert,
    }
}

#[cfg(test)]
mod tests;
