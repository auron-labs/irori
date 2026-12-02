//! Deals: watching a game's price. The "Watch price" toggle on deal rows and
//! the "Watched" section above the deals.

use std::collections::{BTreeMap, HashMap};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use irori_core::sort_key;
use irori_extras::discounts::{CatalogProduct, DealStore, gg_deals_browse_url, watch_key};
use irori_services::price_watch::WatchEntry;
use irori_ui::backend;
use irori_ui::components::SectionTitle;
use irori_ui::i18n::{t, t_args};

use super::{
    DealsSection, DealsState, PAGE, SearchState, active_region, open_ggdeals_key_dialog,
    product_final_cents, run_global_search, store_label,
};
use crate::common::backend_op;

/// Watched games shown before "Show all".
const COLLAPSED_ROWS: usize = 6;

/// A watched game as the Watched section lists it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct WatchedRow {
    key: String,
    title: SharedString,
    store: SharedString,
    /// The lowest current price the loaded deals know, as the store shows it.
    price: Option<SharedString>,
    /// Without a Steam app id GG.deals can't price the game.
    no_steam_id: bool,
}

/// What the Deals tab knows about the watched games.
#[derive(Default)]
pub(super) struct WatchList {
    entries: BTreeMap<String, WatchEntry>,
    rows: Vec<WatchedRow>,
    expanded: bool,
}

impl WatchList {
    fn is_watching(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }
}

/// The Steam app id GG.deals prices `p` by: the store's own, else the one
/// ProtonDB lookups resolved for it.
fn steam_id<'a>(p: &'a CatalogProduct, resolved: &'a HashMap<String, String>) -> Option<&'a str> {
    p.steam_app_id
        .as_deref()
        .or_else(|| resolved.get(&p.id).map(String::as_str))
        .filter(|id| !id.is_empty())
}

/// The watch key of `p`, shared with the price check.
fn product_key(p: &CatalogProduct, resolved: &HashMap<String, String>) -> String {
    // CheapShark ids are per-deal and don't name a GOG product.
    let gog = (p.store == DealStore::Gog && !p.id.starts_with("cs-")).then_some(p.id.as_str());
    watch_key(steam_id(p, resolved), gog, &p.title)
}

fn product_entry(p: &CatalogProduct, resolved: &HashMap<String, String>) -> WatchEntry {
    WatchEntry {
        title: p.title.clone(),
        store: store_label(p.store, p.store_name.as_deref()),
        steam_app_id: steam_id(p, resolved).map(str::to_string),
        ..WatchEntry::default()
    }
}

/// The Watched section's rows, by title, each with the lowest price among
/// `products` in `currency`.
fn watched_rows(
    entries: &BTreeMap<String, WatchEntry>,
    products: &[&[CatalogProduct]],
    resolved: &HashMap<String, String>,
    currency: &str,
) -> Vec<WatchedRow> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut best: HashMap<String, (u64, &str)> = HashMap::new();
    for p in products.iter().flat_map(|list| list.iter()) {
        let Some(cents) = product_final_cents(p, currency) else {
            continue;
        };
        let key = product_key(p, resolved);
        if !entries.contains_key(&key) {
            continue;
        }
        let slot = best.entry(key).or_insert((cents, &p.price.r#final));
        if cents < slot.0 {
            *slot = (cents, &p.price.r#final);
        }
    }
    let mut rows: Vec<WatchedRow> = entries
        .iter()
        .map(|(key, entry)| WatchedRow {
            key: key.clone(),
            title: entry.title.clone().into(),
            store: entry.store.clone().into(),
            price: best.get(key).map(|(_, shown)| (*shown).to_string().into()),
            no_steam_id: entry.steam_app_id.is_none(),
        })
        .collect();
    rows.sort_by_cached_key(|r| sort_key(&r.title));
    rows
}

impl DealsSection {
    /// Reads the watched games again (after user data changed).
    pub(super) fn refresh_watch(&mut self, cx: &mut Context<Self>) {
        self.watch.entries = backend(cx).price_watches();
        self.rebuild_watch_rows(cx);
    }

    /// Prices the watched games from the loaded deals (after they changed).
    pub(super) fn rebuild_watch_rows(&mut self, cx: &mut Context<Self>) {
        let region = active_region(cx);
        let rows = {
            let c = self.cache.read(cx);
            let mut lists: Vec<&[CatalogProduct]> = Vec::new();
            if let DealsState::Loaded { products, .. } = &c.state {
                lists.push(products.as_slice());
            }
            if let SearchState::Loaded { results, .. } = &c.search_state {
                lists.push(results.as_slice());
            }
            watched_rows(
                &self.watch.entries,
                &lists,
                &c.resolved_steam_ids,
                region.currency_code,
            )
        };
        self.watch.rows = rows;
    }

    /// Searches Deals for the watched game `key`, as a deal notice's click does.
    pub(crate) fn show_watched(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = backend(cx).price_watches().remove(key) else {
            return;
        };
        self.search
            .update(cx, |s, cx| s.set_value(entry.title.clone(), window, cx));
        self.shown = PAGE;
        self.refilter(cx);
        run_global_search(self.cache.clone(), entry.title, active_region(cx), cx);
        cx.notify();
    }

    /// The "Watch price" toggle of a deal row.
    pub(super) fn watch_toggle(&self, mode: &str, p: &CatalogProduct, cx: &App) -> AnyElement {
        let cache = self.cache.read(cx);
        let key = product_key(p, &cache.resolved_steam_ids);
        let entry = product_entry(p, &cache.resolved_steam_ids);
        let watching = self.watch.is_watching(&key);
        let key_saved = cache.ggdeals_key_saved;
        let cache_entity = self.cache.clone();
        let region = active_region(cx);
        Button::new(ElementId::Name(format!("watch-{mode}-{}", p.id).into()))
            .ghost()
            .small()
            .icon(if watching {
                IconName::BellRing
            } else {
                IconName::Bell
            })
            .selected(watching)
            .label(if watching {
                t("manage.deals.watch.active")
            } else {
                t("manage.deals.watch.action")
            })
            .tooltip(if watching {
                t("manage.deals.watch.active_tooltip")
            } else {
                t("manage.deals.watch.action_tooltip")
            })
            .on_click(move |_, window, cx| {
                if watching {
                    let key = key.clone();
                    backend_op(cx, move |b| b.unwatch_price(&key));
                    return;
                }
                let (title, no_steam_id) = (entry.title.clone(), entry.steam_app_id.is_none());
                let (key, entry) = (key.clone(), entry.clone());
                backend_op(cx, move |b| b.watch_price(&key, entry));
                notify_watching(
                    &title,
                    no_steam_id,
                    key_saved,
                    cache_entity.clone(),
                    gg_deals_browse_url(region),
                    window,
                    cx,
                );
            })
            .into_any_element()
    }

    /// The Watched section; nothing while no game is watched.
    pub(super) fn render_watched(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.watch.rows.is_empty() {
            return None;
        }
        let (muted, border, group_box, radius) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.border,
                theme.group_box,
                theme.radius,
            )
        };
        let (key_saved, region) = (self.cache.read(cx).ggdeals_key_saved, active_region(cx));
        let cache_entity = self.cache.clone();
        let total = self.watch.rows.len();
        let shown = if self.watch.expanded {
            total
        } else {
            COLLAPSED_ROWS.min(total)
        };
        let rows = self.watch.rows.iter().take(shown).map(|row| {
            let key = row.key.clone();
            h_flex()
                .id(ElementId::Name(format!("watched-{}", row.key).into()))
                .w_full()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(group_box)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .truncate()
                                .child(row.title.clone()),
                        )
                        .child(div().text_xs().text_color(muted).truncate().child(
                            if row.no_steam_id {
                                t("manage.deals.watch.no_steam_id")
                            } else {
                                row.store.clone()
                            },
                        )),
                )
                .when_some(row.price.clone(), |r, price| {
                    r.child(div().text_sm().font_semibold().child(price))
                })
                .child(
                    Button::new(ElementId::Name(format!("unwatch-{}", row.key).into()))
                        .ghost()
                        .small()
                        .icon(IconName::X)
                        .label(t("manage.deals.watch.remove"))
                        .on_click(move |_, _, cx| {
                            let key = key.clone();
                            backend_op(cx, move |b| b.unwatch_price(&key));
                        }),
                )
        });
        Some(
            v_flex()
                .gap_3()
                .child(SectionTitle::new(t("manage.deals.watch.title")))
                .when(!key_saved, |col| {
                    col.child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(t("manage.deals.watch.needs_key")),
                            )
                            .child(
                                Button::new("watched-add-key")
                                    .small()
                                    .outline()
                                    .icon(IconName::KeyRound)
                                    .label(t("manage.deals.watch.add_key"))
                                    .on_click(move |_, window, cx| {
                                        open_ggdeals_key_dialog(
                                            cache_entity.clone(),
                                            false,
                                            gg_deals_browse_url(region),
                                            window,
                                            cx,
                                        );
                                    }),
                            ),
                    )
                })
                .child(v_flex().gap_2().children(rows))
                .when(total > COLLAPSED_ROWS, |col| {
                    col.child(
                        div().child(
                            Button::new("watched-toggle-all")
                                .ghost()
                                .small()
                                .label(if self.watch.expanded {
                                    t("manage.deals.watch.show_fewer")
                                } else {
                                    t_args(
                                        "manage.deals.watch.show_all",
                                        &[("count", &total.to_string())],
                                    )
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.watch.expanded = !this.watch.expanded;
                                    cx.notify();
                                })),
                        ),
                    )
                })
                .into_any_element(),
        )
    }
}

/// Confirms a game is watched, and says when alerts can't reach the user yet,
/// with the way to fix it.
fn notify_watching(
    title: &str,
    no_steam_id: bool,
    key_saved: bool,
    cache: gpui_kit::Entity<super::DealsCache>,
    browse_url: String,
    window: &mut Window,
    cx: &mut App,
) {
    let mut note = Notification::info(t_args("manage.deals.watch.started", &[("title", title)]));
    if no_steam_id {
        note = note.message(t("manage.deals.watch.no_steam_id"));
    } else if !key_saved {
        note = note
            .message(t("manage.deals.watch.needs_key"))
            .action(move |_, _, cx| {
                let (cache, browse_url) = (cache.clone(), browse_url.clone());
                Button::new("watch-add-key")
                    .small()
                    .ghost()
                    .label(t("manage.deals.watch.add_key"))
                    .on_click(cx.listener(move |note, _, window, cx| {
                        open_ggdeals_key_dialog(
                            cache.clone(),
                            false,
                            browse_url.clone(),
                            window,
                            cx,
                        );
                        note.dismiss(window, cx);
                    }))
            });
    }
    window.push_notification(note, cx);
}

#[cfg(test)]
mod tests {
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
        let shop = product("cs-abc", "Hades", DealStore::Gog, None, "9.00");
        assert!(product_key(&shop, &none).starts_with("title:"));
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
}
