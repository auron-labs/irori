//! A game's power mode over a session, with a fake system standing in so the
//! real power mode is never touched.

use std::sync::Arc;

use parking_lot::{Mutex, MutexGuard};

use super::tests::{FakeProfiles, backend, runtime};
use super::*;
use irori_core::{Event, GameId, Runner};

/// The state file is one per Irori, so tests of it take turns.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn record_path() -> std::path::PathBuf {
    super::session::record_path()
}

fn start(
    available: &[PowerMode],
    active: PowerMode,
) -> (MutexGuard<'static, ()>, Backend, Arc<FakeProfiles>) {
    let turn = ONE_AT_A_TIME.lock();
    let b = backend();
    let _ = std::fs::remove_file(record_path());
    let fake = FakeProfiles::new(available, active);
    b.set_power_profiles(fake.clone());
    (turn, b, fake)
}

fn game(n: &str) -> GameId {
    GameId::new(Runner::Gog, n)
}

fn notices(rx: &mut tokio::sync::broadcast::Receiver<Event>) -> Vec<&'static str> {
    let mut keys = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let Event::Notice(notice) = event
            && let Some(key) = notice.title_key
        {
            keys.push(key);
        }
    }
    keys
}

#[test]
fn applies_the_games_mode_and_puts_the_previous_one_back() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Balanced);
    let rt = runtime();
    let hold = rt
        .block_on(b.hold_power_mode(&game("a"), "performance"))
        .expect("a hold while the game runs");
    assert_eq!(*fake.active.lock(), PowerMode::Performance);
    assert!(record_path().exists(), "recorded for a crash");
    rt.block_on(hold.end());
    assert_eq!(*fake.active.lock(), PowerMode::Balanced);
    assert!(!record_path().exists());
}

#[test]
fn leaves_the_mode_alone_without_a_setting_or_when_already_in_it() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Balanced);
    let rt = runtime();
    for setting in ["", "  ", "turbo", "balanced"] {
        assert!(
            rt.block_on(b.hold_power_mode(&game("a"), setting))
                .is_none()
        );
        assert_eq!(*fake.active.lock(), PowerMode::Balanced);
        assert!(!record_path().exists());
    }
}

#[test]
fn does_nothing_where_the_system_has_no_modes() {
    let (_turn, b, fake) = start(&[], PowerMode::Balanced);
    let mut rx = b.subscribe();
    assert!(
        runtime()
            .block_on(b.hold_power_mode(&game("a"), "performance"))
            .is_none()
    );
    assert_eq!(*fake.active.lock(), PowerMode::Balanced);
    assert!(!record_path().exists());
    assert!(notices(&mut rx).is_empty());
}

#[test]
fn does_nothing_for_a_mode_the_system_does_not_offer() {
    let (_turn, b, fake) = start(
        &[PowerMode::PowerSaver, PowerMode::Balanced],
        PowerMode::Balanced,
    );
    assert!(
        runtime()
            .block_on(b.hold_power_mode(&game("a"), "performance"))
            .is_none()
    );
    assert_eq!(*fake.active.lock(), PowerMode::Balanced);
}

#[test]
fn keeps_a_mode_changed_by_hand_during_the_session() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Balanced);
    let rt = runtime();
    let hold = rt
        .block_on(b.hold_power_mode(&game("a"), "performance"))
        .unwrap();
    *fake.active.lock() = PowerMode::PowerSaver;
    rt.block_on(hold.end());
    assert_eq!(*fake.active.lock(), PowerMode::PowerSaver);
    assert!(!record_path().exists());
}

#[test]
fn the_last_of_overlapping_sessions_restores() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Balanced);
    let rt = runtime();
    let first = rt
        .block_on(b.hold_power_mode(&game("a"), "performance"))
        .unwrap();
    let second = rt
        .block_on(b.hold_power_mode(&game("b"), "performance"))
        .unwrap();
    rt.block_on(first.end());
    assert_eq!(*fake.active.lock(), PowerMode::Performance);
    assert!(record_path().exists());
    rt.block_on(second.end());
    assert_eq!(*fake.active.lock(), PowerMode::Balanced);
    assert!(!record_path().exists());
}

#[test]
fn overlapping_sessions_with_other_modes_still_restore_the_first_previous() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Balanced);
    let rt = runtime();
    let first = rt
        .block_on(b.hold_power_mode(&game("a"), "performance"))
        .unwrap();
    let second = rt
        .block_on(b.hold_power_mode(&game("b"), "power-saver"))
        .unwrap();
    assert_eq!(*fake.active.lock(), PowerMode::PowerSaver);
    rt.block_on(second.end());
    assert_eq!(*fake.active.lock(), PowerMode::PowerSaver);
    rt.block_on(first.end());
    assert_eq!(*fake.active.lock(), PowerMode::Balanced);
}

#[test]
fn a_hold_dropped_by_a_failed_launch_restores() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Balanced);
    b.runtime().block_on(async {
        let hold = b.hold_power_mode(&game("a"), "performance").await.unwrap();
        drop(hold);
        for _ in 0..100 {
            if *fake.active.lock() == PowerMode::Balanced {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    assert_eq!(*fake.active.lock(), PowerMode::Balanced);
    assert!(!record_path().exists());
}

#[test]
fn a_refusal_warns_and_does_not_block_the_launch() {
    let (_turn, b, _) = start(&PowerMode::ALL, PowerMode::Balanced);
    let refusing = Arc::new(FakeProfiles {
        available: PowerMode::ALL.to_vec(),
        active: Mutex::new(PowerMode::Balanced),
        refuse: std::sync::atomic::AtomicBool::new(true),
    });
    b.set_power_profiles(refusing.clone());
    let mut rx = b.subscribe();
    assert!(
        runtime()
            .block_on(b.hold_power_mode(&game("a"), "performance"))
            .is_none()
    );
    assert_eq!(*refusing.active.lock(), PowerMode::Balanced);
    assert!(!record_path().exists(), "nothing to restore");
    assert_eq!(notices(&mut rx), ["shell.notice.power_mode_failed"]);
}

#[test]
fn a_failed_restore_keeps_the_original_mode_for_the_next_session() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Balanced);
    let rt = runtime();
    let first = rt
        .block_on(b.hold_power_mode(&game("a"), "performance"))
        .unwrap();
    fake.refuse.store(true, std::sync::atomic::Ordering::SeqCst);
    rt.block_on(first.end());
    assert_eq!(*fake.active.lock(), PowerMode::Performance);
    assert!(record_path().exists(), "kept for the next start");

    fake.refuse
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let second = rt
        .block_on(b.hold_power_mode(&game("b"), "performance"))
        .expect("a hold for the second session");
    rt.block_on(second.end());
    assert_eq!(*fake.active.lock(), PowerMode::Balanced);
    assert!(!record_path().exists());
}

#[test]
fn a_leftover_record_is_restored_and_cleared_at_the_next_start() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Balanced);
    let rt = runtime();
    let hold = rt
        .block_on(b.hold_power_mode(&game("a"), "performance"))
        .unwrap();
    // Irori goes away with the game running.
    std::mem::forget(hold);
    assert_eq!(*fake.active.lock(), PowerMode::Performance);
    rt.block_on(b.restore_power_mode());
    assert_eq!(*fake.active.lock(), PowerMode::Balanced);
    assert!(!record_path().exists());
}

#[test]
fn a_leftover_record_does_not_override_a_mode_chosen_since() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Balanced);
    let rt = runtime();
    std::mem::forget(
        rt.block_on(b.hold_power_mode(&game("a"), "performance"))
            .unwrap(),
    );
    *fake.active.lock() = PowerMode::PowerSaver;
    rt.block_on(b.restore_power_mode());
    assert_eq!(*fake.active.lock(), PowerMode::PowerSaver);
    assert!(!record_path().exists());
}

#[test]
fn starting_without_a_leftover_record_changes_nothing() {
    let (_turn, b, fake) = start(&PowerMode::ALL, PowerMode::Performance);
    runtime().block_on(b.restore_power_mode());
    assert_eq!(*fake.active.lock(), PowerMode::Performance);
}
