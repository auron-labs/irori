use irori_extras::discounts::{CatalogPrice, Money};

use super::*;

fn product(
    id: &str,
    title: &str,
    store: DealStore,
    steam: Option<&str>,
    price: &str,
) -> CatalogProduct {
    CatalogProduct {
        id: id.into(),
        title: title.into(),
        store,
        steam_app_id: steam.map(str::to_string),
        price: CatalogPrice {
            r#final: format!("${price}"),
            final_money: Some(Money {
                amount: price.into(),
                currency: "USD".into(),
            }),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn watching(products: &[&CatalogProduct]) -> BTreeMap<String, WatchEntry> {
    let none = HashMap::new();
    products
        .iter()
        .map(|p| (product_key(p, &none), product_entry(p, &none)))
        .collect()
}

#[test]
fn the_same_game_in_two_stores_is_one_watch() {
    let none = HashMap::new();
    let steam = product(
        "steam-1145360",
        "Hades",
        DealStore::Steam,
        Some("1145360"),
        "12.49",
    );
    let gog = product(
        "1207658924",
        "Hades",
        DealStore::Gog,
        Some("1145360"),
        "12.99",
    );
    assert_eq!(product_key(&steam, &none), "steam:1145360");
    assert_eq!(product_key(&steam, &none), product_key(&gog, &none));
    let gog_only = product("1207658924", "Hades", DealStore::Gog, None, "12.99");
    assert_eq!(product_key(&gog_only, &none), "gog:1207658924");
    let resolved = HashMap::from([("1207658924".to_string(), "1145360".to_string())]);
    assert_eq!(product_key(&gog_only, &resolved), "steam:1145360");
    let mut shop = product("itad-abc-gog", "Hades", DealStore::Gog, None, "9.00");
    shop.itad_id = Some("abc".into());
    assert!(product_key(&shop, &none).starts_with("title:"));
    assert!(is_watched(&watching(&[&gog_only]), &shop, &none));
}

#[test]
fn watched_rows_show_the_lowest_known_price_and_what_cannot_be_priced() {
    let hades = product(
        "steam-1145360",
        "Hades",
        DealStore::Steam,
        Some("1145360"),
        "12.49",
    );
    let cheaper = product(
        "1207658924",
        "Hades",
        DealStore::Gog,
        Some("1145360"),
        "9.99",
    );
    let humble = product("humble-celeste", "Celeste", DealStore::Humble, None, "4.99");
    let unlisted = product("steam-1", "Abzu", DealStore::Steam, Some("384190"), "9.99");
    let entries = watching(&[&hades, &humble]);
    let rows = watched_rows(
        &entries,
        &[&[hades, cheaper, humble.clone(), unlisted]],
        &HashMap::new(),
        "USD",
    );
    let by_title: Vec<(&str, Option<&str>, bool)> = rows
        .iter()
        .map(|r| (r.title.as_ref(), r.price.as_deref(), r.no_steam_id))
        .collect();
    assert_eq!(
        by_title,
        vec![
            ("Celeste", Some("$4.99"), true),
            ("Hades", Some("$9.99"), false)
        ]
    );
}

#[test]
fn a_watched_game_with_no_loaded_deal_has_no_price() {
    let hades = product(
        "steam-1145360",
        "Hades",
        DealStore::Steam,
        Some("1145360"),
        "12.49",
    );
    let entries = watching(&[&hades]);
    let rows = watched_rows(&entries, &[], &HashMap::new(), "USD");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].price, None);
    assert!(watched_rows(&BTreeMap::new(), &[&[hades]], &HashMap::new(), "USD").is_empty());
}

#[test]
fn a_game_watched_by_title_stays_watched_once_its_steam_id_resolves() {
    let resolved = HashMap::from([("1207658924".to_string(), "1145360".to_string())]);
    let gog_only = product("1207658924", "Hades", DealStore::Gog, None, "9.99");
    let title_key = watch_key(None, None, "Hades");

    // Watched before any id was known: only the title says which game.
    let by_title: BTreeMap<String, WatchEntry> = BTreeMap::from([(
        title_key.clone(),
        WatchEntry {
            title: "Hades".into(),
            ..WatchEntry::default()
        },
    )]);
    let new_key = product_key(&gog_only, &resolved);
    assert_eq!(new_key, "steam:1145360");
    assert_eq!(
        watched_key(&by_title, &new_key, "Hades"),
        Some(title_key.clone())
    );
    let rows = watched_rows(
        &by_title,
        &[std::slice::from_ref(&gog_only)],
        &resolved,
        "USD",
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].price.as_deref(), Some("$9.99"));

    // Its own key wins, and an unwatched game is not watched.
    let both = BTreeMap::from([
        (title_key, WatchEntry::default()),
        (new_key.clone(), WatchEntry::default()),
    ]);
    assert_eq!(watched_key(&both, &new_key, "Hades"), Some(new_key));
    assert_eq!(watched_key(&by_title, "steam:1", "Celeste"), None);
}

#[test]
fn the_target_editor_starts_from_the_target_in_the_deals_currency() {
    let celeste = product("humble-celeste", "Celeste", DealStore::Humble, None, "4.99");
    let mut entries = watching(&[&celeste]);
    entries.values_mut().next().unwrap().condition = WatchCondition::Target {
        cents: 950,
        currency: "USD".into(),
    };
    let amount = |currency| {
        watched_rows(&entries, &[], &HashMap::new(), currency)[0]
            .target_amount
            .clone()
    };
    assert_eq!(amount("USD").as_deref(), Some("9.50"));
    assert_eq!(amount("EUR"), None);
}

#[test]
fn a_game_with_a_target_price_needs_no_ggdeals_key() {
    let celeste = product("humble-celeste", "Celeste", DealStore::Humble, None, "4.99");
    let mut entries = watching(&[&celeste]);
    let key = product_key(&celeste, &HashMap::new());
    let rows = watched_rows(&entries, &[], &HashMap::new(), "USD");
    assert_eq!(rows[0].target, None);
    assert!(rows[0].needs_key());

    entries.get_mut(&key).unwrap().condition = WatchCondition::Target {
        cents: 999,
        currency: "USD".into(),
    };
    let rows = watched_rows(&entries, &[], &HashMap::new(), "USD");
    assert_eq!(rows[0].target.as_deref(), Some("$9.99"));
    assert!(!rows[0].needs_key());
}
