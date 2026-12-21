use irori_core::{SourceReason, SourceState, Store as _};

use super::*;

#[test]
fn markets_are_countries_not_languages() {
    assert_eq!(region_of("pt_BR").as_deref(), Some("BR"));
    assert_eq!(region_of("en_US.UTF-8").as_deref(), Some("US"));
    assert_eq!(region_of("sr_RS.UTF-8@latin").as_deref(), Some("RS"));
    assert_eq!(region_of("zh-Hant-TW").as_deref(), Some("TW"));
    assert_eq!(region_of("en"), None);
    assert_eq!(region_of("zh_Hans"), None);
    assert_eq!(region_of("C.UTF-8"), None);
}

#[test]
fn versions_compare_numerically() {
    assert!(newer("1.2.10.0", "1.2.9.0"));
    assert!(!newer("1.2.9.0", "1.2.10.0"));
    assert!(!newer("1.0.0.0", "1.0.0.0"));
    assert!(!newer("garbage", "1.0.0.0"));
    assert!(newer("1.0.0.1", "old"));
    assert!(!newer("1.0.0.1", ""));
}

#[test]
fn da_property_from_the_window_or_bare() {
    let prop = r#"{"sDAToken":"t","sDASessionKey":"k","sDAStartTime":"s","sDAExpires":"e","sSTSInlineFlowToken":"f","sSigninName":"a@b.c","K":"0123"}"#;
    let wrapped = serde_json::json!({ "text": prop }).to_string();
    assert_eq!(parse_da_property(&wrapped).unwrap().username, "a@b.c");
    assert_eq!(parse_da_property(prop).unwrap().puid, "0123");
    assert!(parse_da_property("{}").is_err());
    assert!(parse_da_property("not json").is_err());
}

#[test]
fn licence_failures_get_their_types() {
    let limit = license_error("Licensing failed (code 501)".into());
    assert_eq!(
        XboxUnavailable::of(&limit).map(|e| e.problem),
        Some(XboxProblem::DeviceLimit)
    );
    assert!(NotEntitled::of(&license_error("Microsoft refused the licence".into())).is_some());
    assert!(XboxUnavailable::of(&license_error("timeout".into())).is_none());
}

#[test]
fn account_hash_is_stable_and_hides_the_account() {
    assert_eq!(account_hash("abc"), account_hash("abc"));
    assert_ne!(account_hash("abc"), account_hash("abd"));
    assert!(!account_hash("abc").contains("abc"));
}

/// An unchecked membership is only a gap when Game Pass games were
/// there to lose, and stays one until it is checked.
#[test]
fn an_unchecked_membership_leaves_a_game_pass_library_partial() {
    let dir = tempfile::tempdir().unwrap();
    let store = XboxStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(irori_core::AppSettings::default())),
        Layout {
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
        },
    );
    let unknown = serde_json::json!({"status": "unknown"});
    assert_eq!(store.membership_gap(&unknown), None);

    let mut library = LibraryCache::default();
    library.entries.insert(
        "9AAAAAAAAAAA".into(),
        Entry {
            product: serde_json::from_value(serde_json::json!({"productId": "9AAAAAAAAAAA"}))
                .unwrap(),
            access: Access::GamePass,
            cloud: false,
        },
    );
    store.state.write().recompose_from(&library);
    let gap = store.membership_gap(&unknown);
    store.state.write().game_pass_missing = gap;
    assert_eq!(
        store.refresh_status(&Ok(())),
        SourceState::Partial {
            skipped: 0,
            reason: SourceReason::GamePassMembership
        }
    );
    // The fetch that reported it also dropped those games.
    store.state.write().recompose_from(&LibraryCache::default());
    assert_eq!(store.membership_gap(&unknown), gap);
    assert_eq!(
        store.membership_gap(&serde_json::json!({"status": "expired"})),
        None
    );
}

/// A Game Pass catalog that fails leaves the read partial instead of
/// passing for complete; the next good one clears it.
#[tokio::test]
async fn a_failed_game_pass_catalog_leaves_the_library_partial() {
    use irori_depot::test_server::{Resp, TestServer};
    use irori_msstore_api::http::{Endpoints, StoreApi};
    use std::sync::atomic::{AtomicBool, Ordering};

    let up = Arc::new(AtomicBool::new(false));
    let server_up = up.clone();
    let server = TestServer::start(move |_| {
        if server_up.load(Ordering::SeqCst) {
            Resp::json(serde_json::json!([
                { "siglId": "fdd9e2a7-0fee-49f6-ad69-4354098401ff" },
                { "id": "9AAAAAAAAAAA" }
            ]))
        } else {
            Resp::status(500)
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let store = XboxStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(irori_core::AppSettings::default())),
        Layout {
            config: dir.path().join("config"),
            cache: dir.path().join("cache"),
        },
    );
    let _ = store.api.set(StoreApi::with_endpoints(
        irori_core::http::client(),
        Endpoints::local(&server.base()),
    ));

    let mut access = BTreeMap::new();
    store.add_pc_game_pass(&mut access, "US").await;
    assert!(access.is_empty());
    assert_eq!(
        store.refresh_status(&Ok(())),
        SourceState::Partial {
            skipped: 0,
            reason: SourceReason::GamePassCatalog
        }
    );

    up.store(true, Ordering::SeqCst);
    store.add_pc_game_pass(&mut access, "US").await;
    assert_eq!(access.len(), 1);
    assert_eq!(store.refresh_status(&Ok(())), SourceState::Complete);
}

#[test]
fn login_url_localizes_market_safely() {
    assert!(login_url().contains("mkt=en-US"));
    assert!(login_url_for_locale("pt_BR").contains("mkt=pt-BR"));
    assert!(login_url_for_locale("bad\r\nvalue").contains("mkt=en-US"));
}
