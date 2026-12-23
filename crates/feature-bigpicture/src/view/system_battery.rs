//! The computer's own battery in the header, next to the controller's. It is
//! followed from the backend (UPower on Linux) and shown only when the
//! computer has one.

use gpui_kit::assets::IconName;
use gpui_kit::{Context, SharedString, Task};
use irori_services::{BatteryState, SystemBattery};
use irori_ui::i18n::t_args;

use super::BigPictureView;
use irori_ui::gamepad::Battery;
use irori_ui_bigpicture::gamepad_ext::BatteryExt as _;

/// What the header shows of the computer's battery.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BatteryStatus {
    pub icon: IconName,
    /// "80%" or "Charging 40%".
    pub label: String,
    /// What assistive tech reads in place of the icon.
    pub aria: SharedString,
    /// Low enough to warn about, by the controller battery's rule.
    pub low: bool,
}

/// The icon for a charge state; `None` when it has no level to show.
pub(super) fn battery_icon(battery: Battery) -> Option<IconName> {
    match battery {
        Battery::Charging(_) => Some(IconName::BatteryCharging),
        Battery::Full => Some(IconName::BatteryFull),
        b if b.is_low() => Some(IconName::BatteryLow),
        Battery::Discharging(_) => Some(IconName::BatteryMedium),
        Battery::Unknown | Battery::Wired => None,
    }
}

fn status(battery: SystemBattery) -> Option<BatteryStatus> {
    let level = match battery.state {
        BatteryState::Discharging => Battery::Discharging(battery.percent),
        BatteryState::Charging => Battery::Charging(battery.percent),
        BatteryState::Full => Battery::Full,
    };
    let label = level.label()?;
    Some(BatteryStatus {
        icon: battery_icon(level)?,
        aria: t_args(
            "bigpicture.system_battery.status",
            &[("battery", label.as_str())],
        ),
        low: level.is_low(),
        label,
    })
}

impl BigPictureView {
    /// What the header shows of the computer's battery; `None` when it has none.
    pub(super) fn system_battery_status(&self) -> Option<BatteryStatus> {
        self.system_battery.and_then(status)
    }

    /// Follow the computer's battery for as long as the view lives: dropping
    /// the task drops the receiver, which ends the backend's watching.
    pub(super) fn follow_system_battery(cx: &mut Context<Self>) -> Task<()> {
        let mut battery = irori_ui::backend(cx).watch_system_battery();
        cx.spawn(async move |this, cx| {
            loop {
                let reading = *battery.borrow_and_update();
                let updated = this.update(cx, |this, cx| {
                    if this.system_battery != reading {
                        this.system_battery = reading;
                        cx.notify();
                    }
                });
                if updated.is_err() || battery.changed().await.is_err() {
                    break;
                }
            }
        })
    }
}
