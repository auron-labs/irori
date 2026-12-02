//! The daily price check against a local GG.deals, with a fixed clock.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use irori_core::{Event, Notice, Runner};
use irori_depot::test_server::{Resp, TestServer};
use irori_extras::discounts::Endpoints;
use parking_lot::Mutex;

use super::*;
use crate::tests::{ListStore, isolate_paths};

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
    rx: tokio::sync::broadcast::Receiver<Event>,
    _rt: tokio::runtime::EnterGuard<'static>,
    _shared: parking_lot::MutexGuard<'static, ()>,
}

/// A backend with Hades watched, a GG.deals key saved and `owned` in the
/// library.
fn fixture(owned: &[(&str, &str)]) -> Fixture {
    let shared = SHARED.lock();
    isolate_paths();
    let owned: Vec<(String, String)> = owned
        .iter()
        .map(|(a, t)| (a.to_string(), t.to_string()))
        .collect();
    let b = Backend::start_headless(move |_, _| {
        let games: Vec<(&str, &str)> = owned
            .iter()
            .map(|(a, t)| (a.as_str(), t.as_str()))
            .collect();
        vec![ListStore::store(Runner::Sideload, &games)]
    })
    .unwrap();
    let rt = b.runtime().enter();
    b.rebuild_library();
    b.userdata.update(None, |d| d.watches.clear());
    *b.price_watch.checked_at.lock() = 0;
    let answer = Arc::new(Mutex::new(Answer::Prices {
        now: 8.49,
        low: 8.49,
    }));
    let served = answer.clone();
    let server = TestServer::start(move |_| match *served.lock() {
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
    });
    b.set_price_endpoints(Endpoints {
        prices: server.url("/v1/prices/by-steam-app-id/"),
    });
    b.runtime()
        .block_on(b.set_ggdeals_api_key(Some("test-key".into())))
        .unwrap();
    let rx = b.subscribe();
    Fixture {
        b,
        server,
        answer,
        rx,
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
    assert_eq!(n.title_key, Some("shell.notice.price_alert_low"));
    assert_eq!(n.deal.as_deref(), Some(HADES));
    assert_eq!(
        n.args,
        [
            ("title", "Hades".to_string()),
            ("price", "€8.49".to_string()),
            ("store", "GOG".to_string()),
        ]
    );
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
