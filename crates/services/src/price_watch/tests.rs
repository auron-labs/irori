//! The daily price check against a local GG.deals, Steam and GOG, with a
//! fixed clock.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use irori_core::{Event, Notice, Runner, WishlistGame};
use irori_depot::test_server::{Resp, TestServer};
use irori_extras::discounts::Endpoints;
use parking_lot::Mutex;

use super::*;
use crate::tests::{ListStore, Wishlist, isolate_paths};

const DAY: u64 = 24 * 60 * 60;
const START: u64 = 1_800_000_000;
const HADES: &str = "steam:1145360";

/// The key and the user data are shared by every backend of the test run.
static SHARED: Mutex<()> = Mutex::new(());

/// What the fake GG.deals answers: the current and the lowest price, or a
/// failure.
#[derive(Clone, Copy)]
enum Answer {
    Prices { now: f64, low: f64 },
    Failing,
}

struct Fixture {
    b: Backend,
    server: TestServer,
    answer: Arc<Mutex<Answer>>,
    /// What Steam asks for Hades, in euros; `None` when it isn't listed.
    steam_price: Arc<Mutex<Option<f64>>>,
    rx: tokio::sync::broadcast::Receiver<Event>,
    /// The GOG account's wishlist.
    wishlist: Arc<Wishlist>,
    _rt: tokio::runtime::EnterGuard<'static>,
    _shared: parking_lot::MutexGuard<'static, ()>,
}

/// A backend with a GG.deals key saved and `owned` in the library, whose UI
/// is listening.
fn fixture(owned: &[(&str, &str)]) -> Fixture {
    let f = starting_fixture(owned);
    f.b.bus.ui_listening();
    f
}

/// As [`fixture`], but the UI has not subscribed yet, as while Irori starts.
fn starting_fixture(owned: &[(&str, &str)]) -> Fixture {
    let shared = SHARED.lock();
    isolate_paths();
    let owned: Vec<(String, String)> = owned
        .iter()
        .map(|(a, t)| (a.to_string(), t.to_string()))
        .collect();
    let wishlist: Arc<Wishlist> = Arc::default();
    let gog_wishlist = wishlist.clone();
    let b = Backend::start_headless(move |_, _| {
        let games: Vec<(&str, &str)> = owned
            .iter()
            .map(|(a, t)| (a.as_str(), t.as_str()))
            .collect();
        vec![
            ListStore::store(Runner::Sideload, &games),
            ListStore::wishing(Runner::Gog, &[], gog_wishlist),
        ]
    })
    .unwrap();
    let rt = b.runtime().enter();
    b.rebuild_library();
    b.userdata.update(None, |d| d.watches.clear());
    b.settings.update_app(|app| {
        app.deals = true;
        app.watch_gog_wishlist = false;
    });
    *b.price_watch.saved.lock() = Saved::default();
    let answer = Arc::new(Mutex::new(Answer::Prices {
        now: 8.49,
        low: 8.49,
    }));
    let served = answer.clone();
    let steam_price = Arc::new(Mutex::new(None));
    let steam_served = steam_price.clone();
    let server = TestServer::start(move |req| {
        if req.path.starts_with("/steam/suggest/") {
            return Resp::status(404);
        }
        if req.path.starts_with("/steam/") {
            let items: Vec<_> = steam_served
                .lock()
                .iter()
                .map(|euros: &f64| {
                    serde_json::json!({
                        "id": 1145360,
                        "name": "Hades",
                        "price": {
                            "currency": "EUR",
                            "initial": 2499,
                            "final": (euros * 100.0).round() as u64,
                        },
                    })
                })
                .collect();
            return Resp::json(serde_json::json!({ "items": items }));
        }
        if req.path.starts_with("/gog/") {
            return Resp::json(serde_json::json!({ "pages": 1, "products": [] }));
        }
        match *served.lock() {
            Answer::Failing => Resp::status(500),
            Answer::Prices { now, low } => Resp::json(serde_json::json!({
                "success": true,
                "data": {"1145360": {
                    "url": "https://gg.deals/game/hades/",
                    "prices": {
                        "currency": "EUR",
                        "currentRetail": now.to_string(),
                        "historicalRetail": low.to_string(),
                    }
                }}
            })),
        }
    });
    b.set_price_endpoints(Endpoints {
        prices: server.url("/v1/prices/by-steam-app-id/"),
        steam_suggest: server.url("/steam/suggest/"),
        steam_search: server.url("/steam/storesearch/"),
        gog_catalog: server.url("/gog/catalog"),
    });
    b.runtime()
        .block_on(b.set_ggdeals_api_key(Some("test-key".into())))
        .unwrap();
    let rx = b.subscribe();
    Fixture {
        b,
        server,
        answer,
        steam_price,
        rx,
        wishlist,
        _rt: rt,
        _shared: shared,
    }
}

impl Fixture {
    fn watch_hades(&self) {
        self.b.watch_price(
            HADES,
            WatchEntry {
                title: "Hades".into(),
                store: "GOG".into(),
                steam_app_id: Some("1145360".into()),
                ..Default::default()
            },
        );
    }

    /// Watches Hades for a price of 8.99 euros or less.
    fn watch_hades_at_target(&self) {
        self.b.watch_price(
            HADES,
            WatchEntry {
                title: "Hades".into(),
                store: "GOG".into(),
                steam_app_id: Some("1145360".into()),
                condition: WatchCondition::Target {
                    cents: 899,
                    currency: "EUR".into(),
                },
                ..Default::default()
            },
        );
    }

    fn drop_ggdeals_key(&self) {
        self.b
            .runtime()
            .block_on(self.b.set_ggdeals_api_key(None))
            .unwrap();
    }

    fn set(&self, now: f64, low: f64) {
        *self.answer.lock() = Answer::Prices { now, low };
    }

    /// Check at `now`, and the price alerts that came of it.
    fn check(&mut self, now: u64) -> Vec<Notice> {
        self.b.runtime().block_on(self.b.check_prices(now));
        let mut alerts = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            if let Event::Notice(n) = event {
                alerts.push(n);
            }
        }
        alerts
    }

    fn requests(&self) -> usize {
        self.server.requests().len()
    }

    fn last_alerted(&self) -> Option<u64> {
        self.b.price_watches()[HADES].last_alerted_cents
    }
}

#[test]
fn a_game_at_its_lowest_price_alerts_once_and_again_only_when_cheaper() {
    let mut f = fixture(&[]);
    f.watch_hades();

    let alerts = f.check(START);
    assert_eq!(alerts.len(), 1);
    let n = &alerts[0];
    assert_eq!(n.title_key, Some("shell.notice.price_alert_low_anywhere"));
    assert_eq!(n.deal.as_deref(), Some(HADES));
    assert_eq!(
        n.args,
        [
            ("title", "Hades".to_string()),
            ("price", "€8.49".to_string()),
        ]
    );
    assert_eq!(n.title, "Hades is at its lowest price ever: €8.49");
    assert_eq!(f.last_alerted(), Some(849));

    // Not due again within the day, and the same price the next day is old news.
    assert!(f.check(START + DAY / 2).is_empty());
    assert_eq!(f.requests(), 1);
    assert!(f.check(START + DAY).is_empty());
    assert_eq!(f.requests(), 2);

    // A lower price during the same sale alerts again.
    f.set(7.99, 7.99);
    assert_eq!(f.check(START + 2 * DAY).len(), 1);
    assert_eq!(f.last_alerted(), Some(799));
}

#[test]
fn a_sale_that_ended_alerts_again_at_the_next_one() {
    let mut f = fixture(&[]);
    f.watch_hades();
    assert_eq!(f.check(START).len(), 1);

    f.set(14.99, 8.49);
    assert!(f.check(START + DAY).is_empty());
    assert_eq!(f.last_alerted(), None);

    f.set(8.49, 8.49);
    assert_eq!(f.check(START + 2 * DAY).len(), 1);
}

#[test]
fn a_game_that_joined_the_library_is_dropped_without_an_alert() {
    let mut f = fixture(&[("hades", "Hades")]);
    f.watch_hades();
    f.b.watch_price(
        "title:celeste",
        WatchEntry {
            title: "Celeste".into(),
            ..Default::default()
        },
    );
    assert!(f.check(START).is_empty());
    assert_eq!(
        f.b.price_watches().keys().collect::<Vec<_>>(),
        ["title:celeste"]
    );
    assert_eq!(f.requests(), 0);
}

#[test]
fn nothing_is_asked_while_nothing_can_be_checked() {
    let mut f = fixture(&[]);
    // Nothing watched.
    assert!(f.check(START).is_empty());
    assert_eq!(f.requests(), 0);

    // No GG.deals key.
    f.watch_hades();
    f.b.runtime()
        .block_on(f.b.set_ggdeals_api_key(None))
        .unwrap();
    assert!(f.check(START).is_empty());
    assert_eq!(f.requests(), 0);
}

#[test]
fn nothing_is_asked_while_deals_are_off() {
    let mut f = fixture(&[]);
    f.watch_hades();
    f.b.settings.update_app(|app| app.deals = false);
    assert!(f.check(START).is_empty());
    assert_eq!(f.requests(), 0);

    f.b.settings.update_app(|app| app.deals = true);
    assert_eq!(f.check(START).len(), 1);
}

#[test]
fn an_alert_raised_while_starting_waits_for_the_ui() {
    let mut f = starting_fixture(&[]);
    f.watch_hades();
    assert!(f.check(START).is_empty());
    assert_eq!(f.last_alerted(), Some(849));

    f.b.bus.ui_listening();
    let held: Vec<Notice> = std::iter::from_fn(|| f.rx.try_recv().ok())
        .filter_map(|e| match e {
            Event::Notice(n) => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].deal.as_deref(), Some(HADES));
}

#[test]
fn offline_skips_quietly_and_checks_when_back() {
    let mut f = fixture(&[]);
    f.watch_hades();
    f.b.online.store(false, Ordering::Relaxed);
    assert!(f.check(START).is_empty());
    assert_eq!(f.requests(), 0);

    f.b.online.store(true, Ordering::Relaxed);
    assert_eq!(f.check(START).len(), 1);
}

#[test]
fn a_failing_price_source_raises_no_notice_and_is_tried_tomorrow() {
    let mut f = fixture(&[]);
    f.watch_hades();
    *f.answer.lock() = Answer::Failing;
    assert!(f.check(START).is_empty());
    assert!(f.check(START + 60).is_empty());
    assert_eq!(f.requests(), 1);
    assert_eq!(f.last_alerted(), None);

    f.set(8.49, 8.49);
    assert_eq!(f.check(START + DAY).len(), 1);
}

#[test]
fn when_prices_were_checked_is_kept_on_this_computer() {
    let mut f = fixture(&[]);
    f.watch_hades();
    f.check(START);
    let saved: Saved = json_store::read_or_default(&f.b.price_watch.file);
    assert_eq!(saved.checked_at, START);
}

#[test]
fn a_target_price_alerts_at_or_below_it_once_and_again_when_cheaper() {
    let mut f = fixture(&[]);
    f.watch_hades_at_target();

    f.set(9.99, 5.00);
    assert!(f.check(START).is_empty());
    assert_eq!(f.last_alerted(), None);

    f.set(8.99, 5.00);
    let alerts = f.check(START + DAY);
    assert_eq!(alerts.len(), 1);
    assert_eq!(
        alerts[0].title_key,
        Some("shell.notice.price_alert_target_anywhere")
    );
    assert_eq!(alerts[0].deal.as_deref(), Some(HADES));
    assert_eq!(
        alerts[0].args,
        [
            ("title", "Hades".to_string()),
            ("price", "€8.99".to_string()),
        ]
    );
    assert_eq!(f.last_alerted(), Some(899));

    assert!(f.check(START + 2 * DAY).is_empty());

    f.set(7.99, 5.00);
    assert_eq!(f.check(START + 3 * DAY).len(), 1);
    assert_eq!(f.last_alerted(), Some(799));

    // Back above the target, the next time it is reached alerts again.
    f.set(12.00, 5.00);
    assert!(f.check(START + 4 * DAY).is_empty());
    assert_eq!(f.last_alerted(), None);
    f.set(8.50, 5.00);
    assert_eq!(f.check(START + 5 * DAY).len(), 1);
}

#[test]
fn a_target_price_is_watched_through_the_stores_without_a_ggdeals_key() {
    let mut f = fixture(&[]);
    f.drop_ggdeals_key();
    f.watch_hades_at_target();

    *f.steam_price.lock() = Some(12.49);
    assert!(f.check(START).is_empty());

    *f.steam_price.lock() = Some(8.49);
    let alerts = f.check(START + DAY);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].title_key, Some("shell.notice.price_alert_target"));
    assert_eq!(
        alerts[0].args,
        [
            ("title", "Hades".to_string()),
            ("price", "€8.49".to_string()),
            ("store", "Steam".to_string()),
        ]
    );
    assert_eq!(
        alerts[0].title,
        "Hades reached your target price: €8.49 on Steam"
    );
    assert_eq!(f.last_alerted(), Some(849));
    assert!(f.check(START + 2 * DAY).is_empty());

    let asked: Vec<String> = f.server.requests().into_iter().map(|r| r.path).collect();
    assert!(!asked.is_empty());
    assert!(asked.iter().all(|path| !path.starts_with("/v1/")));
}

#[test]
fn a_target_price_in_another_currency_than_the_stores_does_not_alert() {
    let mut f = fixture(&[]);
    f.b.watch_price(
        HADES,
        WatchEntry {
            title: "Hades".into(),
            steam_app_id: Some("1145360".into()),
            condition: WatchCondition::Target {
                cents: 1500,
                currency: "USD".into(),
            },
            ..Default::default()
        },
    );
    assert!(f.check(START).is_empty());
    assert_eq!(f.requests(), 1);
    assert_eq!(f.last_alerted(), None);

    f.drop_ggdeals_key();
    *f.steam_price.lock() = Some(8.49);
    assert!(f.check(START + DAY).is_empty());
    assert_eq!(f.last_alerted(), None);
}

#[test]
fn changing_what_is_watched_for_alerts_afresh() {
    let mut f = fixture(&[]);
    f.watch_hades();
    assert_eq!(f.check(START).len(), 1);
    assert_eq!(f.last_alerted(), Some(849));

    f.b.set_watch_condition(
        HADES,
        WatchCondition::Target {
            cents: 899,
            currency: "EUR".into(),
        },
    );
    assert_eq!(f.last_alerted(), None);
    assert_eq!(f.check(START + DAY).len(), 1);
}

#[test]
fn a_target_amount_is_what_a_price_looks_like() {
    assert_eq!(parse_target_amount("9.99"), Some(999));
    assert_eq!(parse_target_amount(" 9,99 "), Some(999));
    assert_eq!(parse_target_amount("10"), Some(1000));
    assert_eq!(parse_target_amount("19.99"), Some(1999));
    for bad in ["", "abc", "0", "0.001", "-5", "NaN", "inf", "9999999999"] {
        assert_eq!(parse_target_amount(bad), None, "{bad:?}");
    }
}

#[test]
fn watches_saved_before_target_prices_still_load_as_lowest_price() {
    let old = r#"{"title":"Hades","store":"GOG","steamAppId":"1145360","condition":{"kind":"historicalLow"},"lastAlertedCents":849}"#;
    let entry: WatchEntry = serde_json::from_str(old).unwrap();
    assert_eq!(entry.condition, WatchCondition::HistoricalLow);
    let target = WatchCondition::Target {
        cents: 899,
        currency: "EUR".into(),
    };
    let round: WatchCondition =
        serde_json::from_str(&serde_json::to_string(&target).unwrap()).unwrap();
    assert_eq!(round, target);
}

fn wished(app_name: &str, title: &str, steam_app_id: Option<&str>) -> WishlistGame {
    WishlistGame {
        app_name: app_name.into(),
        title: title.into(),
        steam_app_id: steam_app_id.map(str::to_string),
    }
}

impl Fixture {
    fn wish(&self, games: &[WishlistGame]) {
        *self.wishlist.games.lock() = games.to_vec();
    }

    fn import(&self) -> usize {
        self.import_counts().0
    }

    /// How many an import added, and how many it could not look up.
    fn import_counts(&self) -> (usize, usize) {
        self.b
            .runtime()
            .block_on(self.b.import_gog_wishlist())
            .unwrap()
    }

    fn keep_wishlist_watched(&self) {
        self.b
            .settings
            .update_app(|app| app.watch_gog_wishlist = true);
    }

    fn wishlist_reads(&self) -> usize {
        self.wishlist.reads.load(Ordering::SeqCst)
    }

    fn watched(&self) -> Vec<String> {
        self.b.price_watches().into_keys().collect()
    }
}

#[test]
fn importing_the_gog_wishlist_watches_each_game_once() {
    let f = fixture(&[("hollow", "Hollow Knight")]);
    // Already watched by hand, for a price of the user's own.
    f.watch_hades_at_target();
    f.wish(&[
        wished("1", "Hades", Some("1145360")),
        wished("2", "Celeste", Some("504230")),
        wished("3", "Tunic", None),
        wished("4", "Hollow Knight", Some("367520")),
    ]);

    assert_eq!(f.import(), 2);
    assert_eq!(f.watched(), ["gog:3", HADES, "steam:504230"]);
    let watches = f.b.price_watches();
    assert_eq!(
        watches["steam:504230"],
        WatchEntry {
            title: "Celeste".into(),
            store: "GOG".into(),
            steam_app_id: Some("504230".into()),
            source: WatchSource::GogWishlist,
            ..Default::default()
        }
    );
    // The hand-made watch is left as it was.
    assert_eq!(watches[HADES].source, WatchSource::Manual);
    assert!(matches!(
        watches[HADES].condition,
        WatchCondition::Target { cents: 899, .. }
    ));

    assert_eq!(f.import(), 0);
    assert_eq!(f.watched().len(), 3);
}

#[test]
fn the_daily_check_reads_the_wishlist_only_when_told_to() {
    let mut f = fixture(&[]);
    f.wish(&[wished("1", "Hades", Some("1145360"))]);
    assert!(f.check(START).is_empty());
    assert_eq!(f.wishlist_reads(), 0);
    assert!(f.watched().is_empty());

    f.keep_wishlist_watched();
    // Imported and priced in the same check, once a day.
    assert_eq!(f.check(START + DAY).len(), 1);
    assert_eq!(f.watched(), [HADES]);
    assert!(f.check(START + DAY + 60).is_empty());
    assert_eq!(f.wishlist_reads(), 1);
}

#[test]
fn a_game_the_user_stopped_watching_stays_off_until_imported_again() {
    let mut f = fixture(&[]);
    f.keep_wishlist_watched();
    f.wish(&[wished("3", "Tunic", None)]);
    f.check(START);
    f.b.unwatch_price("gog:3");

    f.wish(&[
        wished("3", "Tunic", None),
        wished("2", "Celeste", Some("504230")),
    ]);
    f.check(START + DAY);
    assert_eq!(f.watched(), ["steam:504230"]);

    assert_eq!(f.import(), 1);
    assert_eq!(f.watched(), ["gog:3", "steam:504230"]);
}

#[test]
fn an_empty_wishlist_is_read_once_a_day() {
    let mut f = fixture(&[]);
    f.keep_wishlist_watched();
    f.check(START);
    f.check(START + 60);
    assert_eq!(f.wishlist_reads(), 1);
    assert_eq!(f.requests(), 0);
}

#[test]
fn offline_or_with_deals_off_the_wishlist_is_left_alone() {
    let mut f = fixture(&[]);
    f.keep_wishlist_watched();
    f.b.online.store(false, Ordering::Relaxed);
    f.check(START);
    assert!(f.b.runtime().block_on(f.b.import_gog_wishlist()).is_err());
    f.b.online.store(true, Ordering::Relaxed);
    f.b.settings.update_app(|app| app.deals = false);
    f.check(START);
    assert_eq!(f.wishlist_reads(), 0);
}

#[test]
fn a_check_still_running_is_not_started_again() {
    let f = fixture(&[]);
    f.keep_wishlist_watched();
    f.wish(&[wished("1", "Hades", Some("1145360"))]);
    f.b.runtime().block_on(async {
        tokio::join!(f.b.check_prices(START), f.b.check_prices(START + 60));
    });
    assert_eq!(f.wishlist_reads(), 1);
    assert_eq!(f.requests(), 1);
}

#[test]
fn a_later_import_fills_in_a_steam_id_that_was_missing() {
    let f = fixture(&[]);
    f.wish(&[wished("3", "Tunic", None)]);
    assert_eq!(f.import(), 1);

    f.wish(&[wished("3", "Tunic", Some("553420"))]);
    assert_eq!(f.import(), 0);
    assert_eq!(f.watched(), ["gog:3"]);
    assert_eq!(
        f.b.price_watches()["gog:3"].steam_app_id.as_deref(),
        Some("553420")
    );
}

#[test]
fn an_import_says_how_many_games_it_could_not_look_up() {
    let f = fixture(&[]);
    f.wishlist.skipped.store(2, Ordering::SeqCst);
    assert_eq!(f.import_counts(), (0, 2));
    f.wish(&[wished("3", "Tunic", None)]);
    assert_eq!(f.import_counts(), (1, 2));
}
