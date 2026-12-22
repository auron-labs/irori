use super::*;
use irori_core::StoreAccount;
use irori_ui::source_problems::store_enabled;

fn empty_card(runner: Runner) -> StoreCard {
    StoreCard {
        runner,
        user: None,
        games: 0,
        installed: 0,
        disabled: false,
        steam_local: true,
        expired: None,
        source: None,
        local: !runner.has_account(),
        accounts: Vec::new(),
        can_add: false,
        steam_client: None,
        steam_hidden: None,
        steam_hidden_chip: None,
        steam_waiting: None,
        xbox_live_connected: false,
    }
}

#[test]
fn classifies_stores_by_state() {
    let mut connected = empty_card(Runner::Gog);
    connected.user = Some("player".into());
    assert_eq!(classify_card(&connected), AccountSection::Connected);

    let available = empty_card(Runner::Nile);
    assert_eq!(classify_card(&available), AccountSection::Available);

    // Logged-out multi-account store that still remembers an installed game
    // must sit in Available ("Add a store"), never in Connected.
    let mut logged_out_with_install = empty_card(Runner::Gog);
    logged_out_with_install.accounts = vec![StoreAccount {
        slot: irori_core::MAIN_ACCOUNT.into(),
        account_id: "1".into(),
        display_name: "Alice".into(),
        signed_in: false,
        installed: 2,
        ..Default::default()
    }];
    assert_eq!(
        classify_card(&logged_out_with_install),
        AccountSection::Available
    );

    let mut turned_off = empty_card(Runner::Itch);
    turned_off.disabled = true;
    assert_eq!(classify_card(&turned_off), AccountSection::Inactive);

    let steam_missing = empty_card(Runner::Steam);
    assert_eq!(classify_card(&steam_missing), AccountSection::Available);

    // Steam with local detection turned off stays Available even if Steam
    // was found on disk.
    let mut steam_disconnected = empty_card(Runner::Steam);
    steam_disconnected.steam_local = false;
    steam_disconnected.user = Some("On disk".into());
    assert_eq!(
        classify_card(&steam_disconnected),
        AccountSection::Available
    );

    let mut steam_expired = empty_card(Runner::Steam);
    steam_expired.user = Some("On disk".into());
    steam_expired.expired = Some("Token expired".into());
    assert_eq!(classify_card(&steam_expired), AccountSection::Connected);
}

#[test]
fn summarizes_connected_stores_only() {
    crate::i18n::register();
    let mut epic = empty_card(Runner::Legendary);
    epic.user = Some("Player".into());
    epic.games = 588;

    let mut gog = empty_card(Runner::Gog);
    gog.user = Some("Player".into());
    gog.games = 439;

    let mut turned_off = empty_card(Runner::Itch);
    turned_off.user = Some("Player".into());
    turned_off.disabled = true;
    turned_off.games = 50;

    let disconnected = empty_card(Runner::Zoom);

    let summary = connected_summary_text(&[epic, gog, turned_off, disconnected]).unwrap();
    assert!(summary.contains("2 stores"), "got {summary}");
    assert!(summary.contains("1027 games"), "got {summary}");
    assert_eq!(connected_summary_text(&[empty_card(Runner::Nile)]), None);
}

#[test]
fn sorts_and_reorders_connected_stores_by_priority() {
    use super::model::{reordered_after_drop, reordered_after_shift};

    let mut cards = vec![
        empty_card(Runner::Legendary),
        empty_card(Runner::Gog),
        empty_card(Runner::Steam),
    ];
    let priority = [Runner::Steam, Runner::Gog, Runner::Legendary];
    sort_connected_by_priority(&mut cards, &priority);
    let runners: Vec<Runner> = cards.iter().map(|c| c.runner).collect();
    assert_eq!(runners, vec![Runner::Steam, Runner::Gog, Runner::Legendary]);

    let full = Runner::ALL.to_vec();
    let visible = vec![Runner::Legendary, Runner::Gog, Runner::Steam];

    // Dropping a store onto itself is a no-op.
    assert_eq!(
        reordered_after_drop(&full, &visible, Runner::Gog, Runner::Gog),
        None
    );

    // Dragging Steam onto Epic places Steam first and preserves disconnected stores below.
    let moved_up = reordered_after_drop(&full, &visible, Runner::Steam, Runner::Legendary)
        .expect("drop should reorder");
    assert_eq!(
        &moved_up[..4],
        &[Runner::Steam, Runner::Legendary, Runner::Gog, Runner::Nile]
    );
    assert_eq!(moved_up.len(), Runner::ALL.len());

    // Dragging Epic onto Steam moves Epic to the end of connected stores.
    let moved_down = reordered_after_drop(&full, &visible, Runner::Legendary, Runner::Steam)
        .expect("drop down should reorder");
    assert_eq!(
        &moved_down[..4],
        &[Runner::Gog, Runner::Steam, Runner::Legendary, Runner::Nile]
    );

    // Shift up/down respects bounds.
    assert_eq!(
        reordered_after_shift(&full, &visible, Runner::Legendary, -1),
        None
    );
    assert_eq!(
        reordered_after_shift(&full, &visible, Runner::Steam, 1),
        None
    );
    let shifted = reordered_after_shift(&full, &visible, Runner::Gog, -1)
        .expect("shift up should swap with Epic");
    assert_eq!(
        &shifted[..3],
        &[Runner::Gog, Runner::Legendary, Runner::Steam]
    );
}

#[test]
fn psn_is_opt_in_and_read_only() {
    let mut app = irori_core::AppSettings::default();
    assert!(!store_enabled(&app, Runner::Psn));
    model::set_store_enabled(&mut app, Runner::Psn, true);
    assert!(store_enabled(&app, Runner::Psn));
    assert!(Runner::Psn.is_read_only());

    let mut psn_disabled = empty_card(Runner::Psn);
    psn_disabled.disabled = true;
    assert_eq!(classify_card(&psn_disabled), AccountSection::Inactive);

    let mut psn_connected = empty_card(Runner::Psn);
    psn_connected.user = Some("KratosPSN".into());
    assert_eq!(classify_card(&psn_connected), AccountSection::Connected);
}

#[gpui_kit::test]
fn accounts_selecting_xbox_app_renders_xbox_detail_and_card(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use irori_core::{AppSettings, EventBus};
    use irori_launchers::LaunchersStore;
    use std::sync::Arc;

    crate::ui_tests::setup(cx);
    let dir = tempfile::tempdir().expect("temp dir").keep();
    let app = Arc::new(AppSettings::default());
    let store = LaunchersStore::with_dirs(
        EventBus::new(),
        Arc::new(move || app.clone()),
        dir.join("config"),
        dir.join("cache"),
    );
    cx.update(|cx| crate::install_launchers_store(crate::test_ports::launchers_port(store), cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1280.), px(820.)),
        ))),
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let launchers = cx.new(|cx| crate::launchers::LaunchersSection::new(window, cx));
            cx.new(|cx| AccountsView::new_embedded(launchers, window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.select_xbox_app(cx);
        });
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();

    assert!(
        vcx.debug_bounds("launcher-detail-xbox").is_some(),
        "selecting SourceSelection::XboxApp renders the Xbox app detail hero"
    );
    assert!(
        vcx.debug_bounds("launcher-xbox-card").is_some(),
        "selecting SourceSelection::XboxApp renders the Xbox app card"
    );
}
