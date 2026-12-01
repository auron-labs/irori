//! Linux: UPower's display device on the system bus.

use super::*;
use anyhow::{Context as _, Result};
use ashpd::zbus::fdo::PropertiesProxy;
use ashpd::zbus::proxy::{Builder, CacheProperties};
use ashpd::zbus::{Connection, Proxy};
use futures::Stream;

const UPOWER: &str = "org.freedesktop.UPower";
/// The one device UPower makes of every battery together.
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const DEVICE: &str = "org.freedesktop.UPower.Device";
/// The properties a reading is made of.
const READ: [&str; 3] = ["IsPresent", "Percentage", "State"];

/// UPower's `State` values.
const CHARGING: u32 = 1;
const DISCHARGING: u32 = 2;
const EMPTY: u32 = 3;
const FULLY_CHARGED: u32 = 4;
const PENDING_CHARGE: u32 = 5;
const PENDING_DISCHARGE: u32 = 6;

/// What UPower's properties mean; `None` when there is no battery or its state
/// is unknown.
fn reading(present: bool, percentage: f64, state: u32) -> Option<SystemBattery> {
    if !present {
        return None;
    }
    let state = match state {
        // Plugged in but not charging (a charge limit) is still on mains.
        CHARGING | PENDING_CHARGE => BatteryState::Charging,
        DISCHARGING | EMPTY | PENDING_DISCHARGE => BatteryState::Discharging,
        FULLY_CHARGED => BatteryState::Full,
        _ => return None,
    };
    Some(SystemBattery {
        percent: percentage.round().clamp(0.0, 100.0) as u8,
        state,
    })
}

async fn read(device: &Proxy<'static>) -> Result<Option<SystemBattery>> {
    let present = device.get_property::<bool>(READ[0]).await?;
    let percentage = device.get_property::<f64>(READ[1]).await?;
    let state = device.get_property::<u32>(READ[2]).await?;
    Ok(reading(present, percentage, state))
}

/// The display device and a stream that yields whenever its battery
/// properties change.
async fn open() -> Result<(Proxy<'static>, impl Stream<Item = ()>)> {
    let system = Connection::system()
        .await
        .context("Couldn't reach the system bus")?;
    let device = Builder::<Proxy>::new(&system)
        .destination(UPOWER)?
        .path(DISPLAY_DEVICE)?
        .interface(DEVICE)?
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let changes = PropertiesProxy::builder(&system)
        .destination(UPOWER)?
        .path(DISPLAY_DEVICE)?
        .build()
        .await?
        .receive_properties_changed()
        .await?
        .filter_map(|signal| async move {
            let args = signal.args().ok()?;
            (args.interface_name() == DEVICE
                && READ
                    .iter()
                    .any(|p| args.changed_properties().contains_key(p)))
            .then_some(())
        });
    Ok((device, changes))
}

pub(super) fn watch() -> BoxStream<'static, Option<SystemBattery>> {
    stream::once(open())
        .flat_map(|opened| match opened {
            Ok((device, changes)) => stream::once(std::future::ready(()))
                .chain(changes)
                .then(move |()| {
                    let device = device.clone();
                    async move {
                        read(&device).await.unwrap_or_else(|e| {
                            tracing::debug!("reading the battery: {e:#}");
                            None
                        })
                    }
                })
                .boxed(),
            Err(e) => {
                tracing::debug!("UPower isn't available: {e:#}");
                stream::once(std::future::ready(None)).boxed()
            }
        })
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_upower_reports() {
        let battery = |percent, state| Some(SystemBattery { percent, state });
        assert_eq!(
            reading(true, 57.6, DISCHARGING),
            battery(58, BatteryState::Discharging)
        );
        assert_eq!(
            reading(true, 40.0, CHARGING),
            battery(40, BatteryState::Charging)
        );
        assert_eq!(
            reading(true, 80.0, PENDING_CHARGE),
            battery(80, BatteryState::Charging)
        );
        assert_eq!(
            reading(true, 100.0, FULLY_CHARGED),
            battery(100, BatteryState::Full)
        );
        assert_eq!(
            reading(true, 0.0, EMPTY),
            battery(0, BatteryState::Discharging)
        );
    }

    #[test]
    fn reports_nothing_without_a_battery_or_a_known_state() {
        assert_eq!(reading(false, 0.0, DISCHARGING), None);
        assert_eq!(reading(true, 50.0, 0), None);
    }
}
