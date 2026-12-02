//! A game's current official price, as the Steam and GOG stores list it.

use anyhow::Result;
use irori_core::sort_key;

use super::search::{gog_search_at, steam_search_at};
use super::{CatalogProduct, DealsRegion, Endpoints, Money, format_money};

/// What a store asks for a game right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorePrice {
    pub cents: u64,
    pub currency: String,
    /// The price as the user reads it (`€8.49`).
    pub shown: String,
    pub store: &'static str,
}

/// The lowest current price of `title` on Steam and GOG in `region`, or
/// `None` when neither lists it. Steam's listing is matched by `steam_app_id`
/// when it is known, both by title. Fails only when no store could be asked.
pub async fn current_official_price(
    endpoints: &Endpoints,
    title: &str,
    steam_app_id: Option<&str>,
    region: &DealsRegion,
) -> Result<Option<StorePrice>> {
    let (steam, gog) = futures::join!(
        steam_search_at(endpoints, title, region),
        gog_search_at(endpoints, title, region)
    );
    let (steam, gog) = match (steam, gog) {
        (Err(e), Err(_)) => return Err(e),
        (steam, gog) => (steam, gog),
    };
    for failed in [steam.as_ref().err(), gog.as_ref().err()]
        .into_iter()
        .flatten()
    {
        tracing::debug!("looking up the price of {title}: {failed:#}");
    }
    let wanted = sort_key(title);
    let on_steam = steam
        .unwrap_or_default()
        .into_iter()
        .filter(|p| match steam_app_id {
            Some(id) => p.steam_app_id.as_deref() == Some(id),
            None => sort_key(&p.title) == wanted,
        });
    let on_gog = gog
        .unwrap_or_default()
        .into_iter()
        .filter(|p| sort_key(&p.title) == wanted);
    Ok(on_steam
        .filter_map(|p| store_price(&p, "Steam"))
        .chain(on_gog.filter_map(|p| store_price(&p, "GOG")))
        .min_by_key(|p| p.cents))
}

fn store_price(p: &CatalogProduct, store: &'static str) -> Option<StorePrice> {
    let Money { amount, currency } = p.price.final_money.as_ref()?;
    let amount: f64 = amount.trim().parse().ok()?;
    amount.is_finite().then_some(())?;
    (amount >= 0.0).then(|| StorePrice {
        cents: (amount * 100.0).round() as u64,
        currency: currency.trim().to_uppercase(),
        shown: format_money(amount, currency),
        store,
    })
}
