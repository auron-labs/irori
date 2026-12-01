//! What the backend reports and changes, with a fake system standing in so
//! the real power mode is never touched.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::bail;
use parking_lot::Mutex;

use super::*;

pub(super) struct FakeProfiles {
    pub(super) available: Vec<PowerMode>,
    pub(super) active: Mutex<PowerMode>,
    pub(super) refuse: AtomicBool,
}

impl FakeProfiles {
    pub(super) fn new(available: &[PowerMode], active: PowerMode) -> Arc<Self> {
        Arc::new(Self {
            available: available.to_vec(),
            active: Mutex::new(active),
            refuse: AtomicBool::new(false),
        })
    }
}

impl PowerProfiles for FakeProfiles {
    fn available(&self) -> BoxFuture<'_, Vec<PowerMode>> {
        Box::pin(async { self.available.clone() })
    }

    fn active(&self) -> BoxFuture<'_, Result<PowerMode>> {
        Box::pin(async { Ok(*self.active.lock()) })
    }

    fn set(&self, mode: PowerMode) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            if self.refuse.load(Ordering::SeqCst) {
                bail!("Permission denied");
            }
            *self.active.lock() = mode;
            Ok(())
        })
    }
}

pub(super) fn backend() -> Backend {
    crate::tests::isolate_paths();
    Backend::start_headless(|_, _| Vec::new()).unwrap()
}

pub(super) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

#[test]
fn names_modes_as_the_daemon_does() {
    for mode in PowerMode::ALL {
        assert_eq!(PowerMode::from_profile(mode.profile()), Some(mode));
    }
    assert_eq!(
        PowerMode::from_profile("power-saver"),
        Some(PowerMode::PowerSaver)
    );
    assert_eq!(PowerMode::from_profile("turbo"), None);
    assert_eq!(PowerMode::from_profile(""), None);
}

#[test]
fn offers_nothing_without_modes_to_switch_between() {
    let b = backend();
    b.set_power_profiles(FakeProfiles::new(&[], PowerMode::Balanced));
    assert_eq!(runtime().block_on(b.power_modes()), None);
}

#[test]
fn reports_the_modes_and_the_active_one() {
    let b = backend();
    b.set_power_profiles(FakeProfiles::new(&PowerMode::ALL, PowerMode::Performance));
    assert_eq!(
        runtime().block_on(b.power_modes()),
        Some(PowerModes {
            available: PowerMode::ALL.to_vec(),
            active: Some(PowerMode::Performance),
        })
    );
}

#[test]
fn switches_the_mode() {
    let b = backend();
    let fake = FakeProfiles::new(&PowerMode::ALL, PowerMode::Balanced);
    b.set_power_profiles(fake.clone());
    let rt = runtime();
    rt.block_on(b.set_power_mode(PowerMode::PowerSaver))
        .unwrap();
    assert_eq!(*fake.active.lock(), PowerMode::PowerSaver);
    assert_eq!(
        rt.block_on(b.power_modes()).and_then(|m| m.active),
        Some(PowerMode::PowerSaver)
    );
}

#[test]
fn passes_on_a_refusal() {
    let b = backend();
    let fake = Arc::new(FakeProfiles {
        available: PowerMode::ALL.to_vec(),
        active: Mutex::new(PowerMode::Balanced),
        refuse: AtomicBool::new(true),
    });
    b.set_power_profiles(fake.clone());
    let e = runtime()
        .block_on(b.set_power_mode(PowerMode::Performance))
        .unwrap_err();
    assert!(format!("{e}").contains("Permission denied"), "{e}");
    assert_eq!(*fake.active.lock(), PowerMode::Balanced);
}
