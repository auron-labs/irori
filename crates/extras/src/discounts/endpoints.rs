//! The servers the deals lookups talk to, replaceable so tests can run
//! against a local one.

const GGDEALS_PRICES_URL: &str = "https://api.gg.deals/v1/prices/by-steam-app-id/";

#[derive(Debug, Clone)]
pub struct Endpoints {
    /// GG.deals' prices by Steam app id.
    pub prices: String,
    /// Steam's search suggestions, asked first.
    pub steam_suggest: String,
    /// Steam's store search.
    pub steam_search: String,
    /// GOG's catalog.
    pub gog_catalog: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            prices: GGDEALS_PRICES_URL.into(),
            steam_suggest: super::search::STEAM_SUGGEST_URL.into(),
            steam_search: super::search::STEAM_SEARCH_URL.into(),
            gog_catalog: super::CATALOG_URL.into(),
        }
    }
}
