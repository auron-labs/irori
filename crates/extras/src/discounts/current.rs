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

#[cfg(test)]
mod tests {
    use irori_depot::test_server::{Resp, TestServer};

    use super::*;
    use crate::discounts::resolve_region;

    /// Steam lists Hades for 12.49 euros; GOG's answer is `gog`.
    fn stores(gog: Resp) -> (TestServer, Endpoints) {
        let gog = std::sync::Mutex::new(Some(gog));
        let server = TestServer::start(move |req| {
            if req.path.starts_with("/steam/suggest/") {
                return Resp::status(404);
            }
            if req.path.starts_with("/steam/") {
                return Resp::json(serde_json::json!({ "items": [{
                    "id": 1145360,
                    "name": "Hades",
                    "price": {"currency": "EUR", "initial": 2499, "final": 1249},
                }]}));
            }
            gog.lock()
                .ok()
                .and_then(|mut gog| gog.take())
                .unwrap_or_else(|| Resp::status(500))
        });
        let endpoints = Endpoints {
            steam_suggest: server.url("/steam/suggest/"),
            steam_search: server.url("/steam/storesearch/"),
            gog_catalog: server.url("/gog/catalog"),
            ..Endpoints::default()
        };
        (server, endpoints)
    }

    async fn price(endpoints: &Endpoints) -> Result<Option<StorePrice>> {
        let region = resolve_region("DE", None);
        current_official_price(endpoints, "Hades", Some("1145360"), region).await
    }

    #[tokio::test]
    async fn one_store_failing_leaves_the_other_ones_price() {
        let (_server, endpoints) = stores(Resp::status(500));
        let found = price(&endpoints).await.unwrap().unwrap();
        assert_eq!((found.cents, found.store), (1249, "Steam"));
    }

    #[tokio::test]
    async fn the_lowest_price_of_the_stores_listing_the_game_wins() {
        let gog = Resp::json(serde_json::json!({"pages": 1, "products": [{
            "id": "1207658924", "title": "Hades",
            "price": {"final": "€9.99", "base": "€24.99", "discount": "-60%",
                "finalMoney": {"amount": "9.99", "currency": "EUR"}},
        }]}));
        let (_server, endpoints) = stores(gog);
        let found = price(&endpoints).await.unwrap().unwrap();
        assert_eq!((found.cents, found.store), (999, "GOG"));
    }

    #[tokio::test]
    async fn no_store_to_ask_is_an_error() {
        let endpoints = Endpoints {
            steam_suggest: "http://127.0.0.1:1/steam/".into(),
            steam_search: "http://127.0.0.1:1/steam/".into(),
            gog_catalog: "http://127.0.0.1:1/gog/".into(),
            ..Endpoints::default()
        };
        assert!(price(&endpoints).await.is_err());
    }
}
