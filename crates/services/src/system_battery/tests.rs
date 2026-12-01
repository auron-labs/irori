//! What the backend reports of the battery, with a fake source standing in so
//! the real battery and system bus are never read.

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use tokio::sync::mpsc;

use super::*;

/// A source whose readings the test pushes; `dropped` fires once the watching
/// stream is gone.
struct FakeBattery {
    readings: parking_lot::Mutex<Option<mpsc::UnboundedReceiver<Option<SystemBattery>>>>,
    dropped: Arc<tokio::sync::Notify>,
}

struct NotifyOnDrop(Arc<tokio::sync::Notify>);

impl Drop for NotifyOnDrop {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

impl FakeBattery {
    fn new() -> (Arc<Self>, mpsc::UnboundedSender<Option<SystemBattery>>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let fake = Arc::new(Self {
            readings: parking_lot::Mutex::new(Some(rx)),
            dropped: Arc::default(),
        });
        (fake, tx)
    }
}

impl BatterySource for FakeBattery {
    fn watch(&self) -> BoxStream<'static, Option<SystemBattery>> {
        let mut readings = self.readings.lock().take().expect("watched once");
        let guard = NotifyOnDrop(self.dropped.clone());
        stream::poll_fn(move |cx| {
            let _ = &guard;
            readings.poll_recv(cx)
        })
        .boxed()
    }
}

fn battery(percent: u8, state: BatteryState) -> Option<SystemBattery> {
    Some(SystemBattery { percent, state })
}

fn backend() -> Backend {
    crate::tests::isolate_paths();
    Backend::start_headless(|_, _| Vec::new()).unwrap()
}

#[test]
fn follows_the_battery_as_it_changes() {
    let b = backend();
    let (fake, push) = FakeBattery::new();
    b.set_battery_source(fake);
    let mut rx = b.watch_system_battery();
    let rt = b.runtime();
    rt.block_on(async {
        let mut next = async |reading| {
            push.send(reading).unwrap();
            tokio::time::timeout(Duration::from_secs(5), rx.changed())
                .await
                .expect("the change arrives")
                .unwrap();
            *rx.borrow_and_update()
        };
        assert_eq!(
            next(battery(80, BatteryState::Discharging)).await,
            battery(80, BatteryState::Discharging)
        );
        assert_eq!(
            next(battery(15, BatteryState::Charging)).await,
            battery(15, BatteryState::Charging)
        );
        // A device without a battery reads as none.
        assert_eq!(next(None).await, None);
    });
}

#[test]
fn stops_watching_when_the_receiver_is_dropped() {
    let b = backend();
    let (fake, _push) = FakeBattery::new();
    let dropped = fake.dropped.clone();
    b.set_battery_source(fake);
    let rx = b.watch_system_battery();
    drop(rx);
    b.runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(5), dropped.notified())
            .await
            .expect("the source's stream is dropped");
    });
}
