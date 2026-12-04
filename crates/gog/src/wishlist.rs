//! The account's wishlist, and what GOG says about a product on it.

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::Value;

use crate::content::Client;

/// Cap on one wishlist, GamesDB or product answer.
const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024;
/// Most wishlist entries read.
const MAX_WISHLIST: usize = 1000;

/// A product's title and the same game's Steam app id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub title: String,
    pub steam_app_id: Option<String>,
}

/// Product and app ids are numbers; anything else stays out of URLs.
fn is_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
}

/// `{"wishlist": {"<product id>": true}}`; an empty one may be `[]`.
fn parse_wishlist(answer: &Value) -> Result<Vec<String>> {
    match answer.get("wishlist") {
        Some(Value::Object(products)) => Ok(products
            .iter()
            .filter(|(id, wished)| **wished != Value::Bool(false) && is_id(id))
            .map(|(id, _)| id.clone())
            .take(MAX_WISHLIST)
            .collect()),
        Some(Value::Array(products)) if products.is_empty() => Ok(Vec::new()),
        _ => bail!("unexpected GOG wishlist data"),
    }
}

/// A GamesDB `external_releases` record as a [`Listing`].
fn parse_release(record: &Value) -> Option<Listing> {
    let title = [
        "/title/*",
        "/title/en-US",
        "/game/title/*",
        "/game/title/en-US",
    ]
    .iter()
    .find_map(|at| record.pointer(at).and_then(Value::as_str))
    .map(str::trim)
    .filter(|t| !t.is_empty())?;
    let steam_app_id = record
        .pointer("/game/releases")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("platform_id").and_then(Value::as_str) == Some("steam"))
        .filter_map(|r| r.get("external_id").and_then(Value::as_str))
        .find(|id| is_id(id))
        .map(str::to_string);
    Some(Listing {
        title: title.to_string(),
        steam_app_id,
    })
}

impl Client {
    /// Product ids on the signed-in account's wishlist (needs a token).
    pub async fn wishlist(&self) -> Result<Vec<String>> {
        let url = format!("{}/user/wishlist.json", self.endpoints.embed);
        let answer = self.capped_json(&url).await?;
        parse_wishlist(&answer.context("GOG has no wishlist for this account")?)
    }

    /// Product `id` from GamesDB, else (title only) from the product API.
    /// Both are public.
    pub async fn listing(&self, id: &str) -> Result<Listing> {
        let url = format!(
            "{}/platforms/gog/external_releases/{id}",
            self.endpoints.gamesdb
        );
        if let Some(listing) = self
            .capped_json(&url)
            .await?
            .as_ref()
            .and_then(parse_release)
        {
            return Ok(listing);
        }
        let url = format!("{}/products/{id}", self.endpoints.api);
        let product = self.capped_json(&url).await?;
        let title = product
            .as_ref()
            .and_then(|p| p.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .with_context(|| format!("GOG does not know product {id}"))?;
        Ok(Listing {
            title: title.to_string(),
            steam_app_id: None,
        })
    }

    /// The JSON at `url`, at most [`MAX_ANSWER_BYTES`]; `None` for a 404.
    async fn capped_json(&self, url: &str) -> Result<Option<Value>> {
        let net_err = |e: reqwest::Error| anyhow!("Could not reach GOG ({})", e.without_url());
        let mut response = self.get(url).send().await.map_err(net_err)?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            bail!("GOG answered {}", response.status());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(net_err)? {
            if body.len() + chunk.len() > MAX_ANSWER_BYTES {
                bail!("GOG's answer is too large");
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body)
            .map(Some)
            .context("unexpected answer from GOG")
    }
}
