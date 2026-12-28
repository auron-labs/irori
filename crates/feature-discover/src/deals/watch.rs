//! Deals: watching a game's price. The "Watch price" toggle on deal cards and
//! the price comparison panel, and the list on the Watched tab.

mod wishlist;

use std::collections::{BTreeMap, HashMap};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div,
};
use irori_core::{Runner, sort_key};
use irori_extras::discounts::{
    CatalogProduct, DealStore, format_money, gg_deals_browse_url, watch_key,
};
use irori_services::price_watch::{WatchCondition, WatchEntry, parse_target_amount};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::{
    DealsCache, DealsScopeTab, DealsSection, DealsState, PAGE, SearchState, active_region,
    open_ggdeals_key_dialog, run_global_search, store_label,
};
use crate::common::backend_op;

/// Watched games shown before "Show more".
const COLLAPSED_ROWS: usize = 6;

/// A watched game as the Watched section lists it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct WatchedRow {
    key: String,
    title: SharedString,
    store: SharedString,
    /// The lowest current price the loaded deals know, as the store shows it.
    price: Option<SharedString>,
    /// The price it is watched for, when not the lowest ever (`$9.99`).
    target: Option<SharedString>,
    /// That price as the goal editor starts from it (`9.99`), when it is in
    /// the deals currency the editor sets prices in.
    target_amount: Option<String>,
    /// Without a Steam app id GG.deals can't price the game.
    no_steam_id: bool,
}

impl WatchedRow {
    /// Whether alerts for this game need a GG.deals key.
    fn needs_key(&self) -> bool {
        self.target.is_none()
    }
}

/// What the Deals tab knows about the watched games.
#[derive(Default)]
pub(super) struct WatchList {
    entries: BTreeMap<String, WatchEntry>,
    rows: Vec<WatchedRow>,
    /// Rows asked for beyond the first [`COLLAPSED_ROWS`], a page at a time.
    extra: usize,
    /// Signed in to GOG, so its wishlist can be imported.
    gog: bool,
    keep_gog_wishlist: bool,
    importing: bool,
}

impl WatchList {
    /// The watched games, by watch key.
    pub(super) fn entries(&self) -> &BTreeMap<String, WatchEntry> {
        &self.entries
    }

    /// The key the game `key` / `title` is watched under, if it is.
    fn watched_key(&self, key: &str, title: &str) -> Option<String> {
        watched_key(&self.entries, key, title)
    }
}

/// The key the game with watch `key` is watched under: its own, or the title
/// key it was watched under before its Steam or GOG id was known. Deals from
/// IsThereAnyDeal carry no GOG product id, so a `gog:` watch also matches by
/// title.
fn watched_key(entries: &BTreeMap<String, WatchEntry>, key: &str, title: &str) -> Option<String> {
    let by_title = watch_key(None, None, title);
    [key, by_title.as_str()]
        .into_iter()
        .find(|k| entries.contains_key(*k))
        .map(str::to_string)
        .or_else(|| {
            let wanted = sort_key(title);
            entries
                .iter()
                .find(|(k, entry)| k.starts_with("gog:") && sort_key(&entry.title) == wanted)
                .map(|(k, _)| k.clone())
        })
}

/// Whether the deal `p` is of a watched game.
pub(super) fn is_watched(
    entries: &BTreeMap<String, WatchEntry>,
    p: &CatalogProduct,
    resolved: &HashMap<String, String>,
) -> bool {
    watched_key(entries, &product_key(p, resolved), &p.title).is_some()
}

fn product_final_cents(p: &CatalogProduct, expected_currency: &str) -> Option<u64> {
    let m = p.price.final_money.as_ref()?;
    if !m.currency.trim().eq_ignore_ascii_case(expected_currency) {
        return None;
    }
    let amt: f64 = m.amount.trim().parse().ok()?;
    (amt.is_finite() && amt >= 0.0).then(|| (amt * 100.0).round() as u64)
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
    // IsThereAnyDeal ids don't name a GOG product.
    let gog = (p.store == DealStore::Gog && p.itad_id.is_none()).then_some(p.id.as_str());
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
        let Some(key) = watched_key(entries, &product_key(p, resolved), &p.title) else {
            continue;
        };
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
            target: match &entry.condition {
                WatchCondition::Target { cents, currency } => {
                    Some(format_money(*cents as f64 / 100.0, currency).into())
                }
                WatchCondition::HistoricalLow => None,
            },
            target_amount: match &entry.condition {
                WatchCondition::Target {
                    cents,
                    currency: target_currency,
                } if target_currency.eq_ignore_ascii_case(currency) => {
                    Some(format!("{:.2}", *cents as f64 / 100.0))
                }
                _ => None,
            },
            no_steam_id: entry.steam_app_id.is_none(),
        })
        .collect();
    rows.sort_by_cached_key(|r| sort_key(&r.title));
    rows
}

/// The deal lists the Deals tab has loaded: the deals and the search results.
fn loaded_lists(cache: &DealsCache) -> Vec<&[CatalogProduct]> {
    let mut lists: Vec<&[CatalogProduct]> = Vec::new();
    if let DealsState::Loaded { products, .. } = &cache.state {
        lists.push(products.as_slice());
    }
    if let SearchState::Loaded { results, .. } = &cache.search_state {
        lists.push(results.as_slice());
    }
    lists
}

impl DealsSection {
    /// Reads the watched games again (after user data, settings or accounts
    /// changed).
    pub(super) fn refresh_watch(&mut self, cx: &mut Context<Self>) {
        let models = models(cx);
        self.watch.gog = models
            .accounts
            .read(cx)
            .users
            .get(&Runner::Gog)
            .is_some_and(Option::is_some);
        self.watch.keep_gog_wishlist = models.settings.read(cx).app.watch_gog_wishlist;
        let entries = backend(cx).price_watches();
        let changed = entries != self.watch.entries;
        self.watch.entries = entries;
        self.rebuild_watch_rows(cx);
        if changed && self.scope_tab == DealsScopeTab::Wishlist {
            self.refilter(cx);
        }
    }

    /// Prices the watched games from the loaded deals (after they changed).
    pub(super) fn rebuild_watch_rows(&mut self, cx: &mut Context<Self>) {
        let region = active_region(cx);
        let rows = {
            let c = self.cache.read(cx);
            watched_rows(
                &self.watch.entries,
                &loaded_lists(c),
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
        self.scope_tab = DealsScopeTab::Sales;
        self.refilter(cx);
        run_global_search(self.cache.clone(), entry.title, active_region(cx), cx);
        cx.notify();
    }

    /// The "Watch price" toggle of a deal row.
    pub(super) fn watch_toggle(&self, mode: &str, p: &CatalogProduct, cx: &App) -> AnyElement {
        let cache = self.cache.read(cx);
        let key = product_key(p, &cache.resolved_steam_ids);
        let watched_as = self.watch.watched_key(&key, &p.title);
        let watching = watched_as.is_some();
        let id = p.id.clone();
        let key_saved = cache.ggdeals_key_saved;
        let cache_entity = self.cache.clone();
        let region = active_region(cx);
        let selector = format!("watch-{mode}-{}", p.id);
        Button::new(ElementId::Name(selector.clone().into()))
            .debug_selector(move || selector.clone())
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(if watching {
                IconName::BellRing
            } else {
                IconName::Bell
            })
            .selected(watching)
            .accessibility_label(if watching {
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
                // The card underneath opens the price comparison.
                cx.stop_propagation();
                if let Some(watched_as) = watched_as.clone() {
                    backend_op(cx, move |b| b.unwatch_price(&watched_as));
                    return;
                }
                let cache = cache_entity.read(cx);
                let Some(product) = loaded_lists(cache)
                    .into_iter()
                    .flatten()
                    .find(|p| p.id == id)
                else {
                    return;
                };
                let entry = product_entry(product, &cache.resolved_steam_ids);
                let (title, no_steam_id) = (entry.title.clone(), entry.steam_app_id.is_none());
                let (key, entry) = (key.clone(), entry);
                // Once the game has an id, one watch stands for it.
                let by_title = watch_key(None, None, &title);
                backend_op(cx, move |b| {
                    if by_title != key {
                        b.unwatch_price(&by_title);
                    }
                    b.watch_price(&key, entry);
                });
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

    /// The Watched section; nothing while no game is watched and there is no
    /// GOG wishlist to import.
    pub(super) fn render_watched(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.watch.rows.is_empty() && !self.watch.gog {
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
        let shown = total.min(COLLAPSED_ROWS + self.watch.extra);
        let needs_key = !key_saved && self.watch.rows.iter().any(WatchedRow::needs_key);
        let rows = self.watch.rows.iter().take(shown).map(|row| {
            let key = row.key.clone();
            let goal = GoalEdit {
                key: row.key.clone(),
                title: row.title.clone(),
                target: row.target.is_some(),
                amount: row.target_amount.clone(),
                currency: region.currency_code,
            };
            let selector = format!("watched-{}", row.key);
            h_flex()
                .id(ElementId::Name(selector.clone().into()))
                .debug_selector(move || selector.clone())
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
                            if row.no_steam_id && row.target.is_none() {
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
                    Button::new(ElementId::Name(format!("watch-goal-{}", row.key).into()))
                        .ghost()
                        .small()
                        .icon(IconName::Pencil)
                        .label(match &row.target {
                            Some(target) => t_args(
                                "manage.deals.watch.goal_target",
                                &[("price", target.as_ref())],
                            ),
                            None => t("manage.deals.watch.goal_lowest"),
                        })
                        .tooltip(t("manage.deals.watch.goal_tooltip"))
                        .on_click(move |_, window, cx| {
                            open_goal_dialog(goal.clone(), window, cx);
                        }),
                )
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
                .when(self.watch.gog, |col| {
                    col.child(self.render_gog_wishlist(cx))
                })
                .when(needs_key, |col| {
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
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .when(total > shown, |row| {
                                row.child(
                                    Button::new("watched-more")
                                        .ghost()
                                        .small()
                                        .label(t_args(
                                            "manage.deals.more",
                                            &[("count", &(total - shown).to_string())],
                                        ))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.watch.extra += PAGE;
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(self.watch.extra > 0, |row| {
                                row.child(
                                    Button::new("watched-fewer")
                                        .ghost()
                                        .small()
                                        .label(t("manage.deals.watch.show_fewer"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.watch.extra = 0;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                })
                .into_any_element(),
        )
    }
}

/// What the goal editor of a watched game starts from.
#[derive(Clone)]
struct GoalEdit {
    key: String,
    title: SharedString,
    /// Whether it has a target price now.
    target: bool,
    /// That target as the editor starts from it (`9.99`).
    amount: Option<String>,
    /// The deals currency the new target is in.
    currency: &'static str,
}

/// Lets the user choose what a watched game's price has to do for them to be
/// told: reach a target price, or the lowest price ever.
fn open_goal_dialog(goal: GoalEdit, window: &mut Window, cx: &mut App) {
    let input = cx.new(|cx| {
        let state =
            InputState::new(window, cx).placeholder(t("manage.deals.watch.target_placeholder"));
        match &goal.amount {
            Some(amount) => state.default_value(amount.clone()),
            None => state,
        }
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let GoalEdit {
            key,
            title,
            target,
            amount: _,
            currency,
        } = goal.clone();
        let (save_input, save_key) = (input.clone(), key.clone());
        dialog
            .title(t_args(
                "manage.deals.watch.goal_title",
                &[("title", title.as_ref())],
            ))
            .child(
                v_flex()
                    .gap_3()
                    .child(div().text_sm().child(t_args(
                        "manage.deals.watch.target_description",
                        &[("currency", currency)],
                    )))
                    .child(Input::new(&input).suffix(div().text_xs().pr_2().child(currency))),
            )
            .footer(
                DialogFooter::new()
                    .when(target, |footer| {
                        footer.child(
                            Button::new("watch-goal-lowest")
                                .outline()
                                .label(t("manage.deals.watch.use_lowest"))
                                .on_click(move |_, window, cx| {
                                    let key = key.clone();
                                    backend_op(cx, move |b| {
                                        b.set_watch_condition(&key, WatchCondition::HistoricalLow);
                                    });
                                    window.close_dialog(cx);
                                }),
                        )
                    })
                    .child(
                        Button::new("watch-goal-save")
                            .primary()
                            .label(t("manage.deals.watch.save_target"))
                            .on_click(move |_, window, cx| {
                                let text = save_input.read(cx).value().to_string();
                                let Some(cents) = parse_target_amount(&text) else {
                                    window.push_notification(
                                        Notification::error(t("manage.deals.watch.target_invalid")),
                                        cx,
                                    );
                                    return;
                                };
                                let key = save_key.clone();
                                let condition = WatchCondition::Target {
                                    cents,
                                    currency: currency.to_string(),
                                };
                                backend_op(cx, move |b| b.set_watch_condition(&key, condition));
                                window.close_dialog(cx);
                            }),
                    ),
            )
    });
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
mod tests;
