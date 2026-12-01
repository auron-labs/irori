//! Linux: power-profiles-daemon on the system bus.

use super::*;
use anyhow::Context as _;
use ashpd::zbus::proxy::{Builder, CacheProperties};
use ashpd::zbus::zvariant::OwnedValue;
use ashpd::zbus::{Connection, Proxy};
use std::collections::HashMap;

/// A name power-profiles-daemon answers to.
struct Daemon {
    name: &'static str,
    path: &'static str,
    interface: &'static str,
}

/// The current name, then the one older releases (before 0.20) use.
const DAEMONS: [Daemon; 2] = [
    Daemon {
        name: "org.freedesktop.UPower.PowerProfiles",
        path: "/org/freedesktop/UPower/PowerProfiles",
        interface: "org.freedesktop.UPower.PowerProfiles",
    },
    Daemon {
        name: "net.hadess.PowerProfiles",
        path: "/net/hadess/PowerProfiles",
        interface: "net.hadess.PowerProfiles",
    },
];

type Profiles = Vec<HashMap<String, OwnedValue>>;

/// The modes in a `Profiles` property, in [`PowerMode::ALL`]'s order. A
/// profile Irori doesn't know is left out.
fn modes_in(profiles: &Profiles) -> Vec<PowerMode> {
    let named: Vec<&str> = profiles
        .iter()
        .filter_map(|p| p.get("Profile").and_then(|v| <&str>::try_from(v).ok()))
        .collect();
    PowerMode::ALL
        .into_iter()
        .filter(|m| named.contains(&m.profile()))
        .collect()
}

async fn proxy_for(system: &Connection, daemon: &Daemon) -> Result<Proxy<'static>> {
    Ok(Builder::<Proxy>::new(system)
        .destination(daemon.name)?
        .path(daemon.path)?
        .interface(daemon.interface)?
        .cache_properties(CacheProperties::No)
        .build()
        .await?)
}

/// The daemon's proxy and the modes it offers, from the first name that
/// answers.
async fn daemon() -> Result<(Proxy<'static>, Vec<PowerMode>)> {
    let system = Connection::system()
        .await
        .context("Couldn't reach the system bus")?;
    let mut last = None;
    for daemon in &DAEMONS {
        let proxy = proxy_for(&system, daemon).await?;
        match proxy.get_property::<Profiles>("Profiles").await {
            Ok(profiles) => return Ok((proxy, modes_in(&profiles))),
            Err(e) => last = Some(anyhow::Error::from(e).context(daemon.name)),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no power-profiles-daemon name to ask")))
}

pub(super) async fn available() -> Vec<PowerMode> {
    match daemon().await {
        Ok((_, modes)) => modes,
        Err(e) => {
            tracing::debug!("power-profiles-daemon isn't available: {e:#}");
            Vec::new()
        }
    }
}

pub(super) async fn active() -> Result<PowerMode> {
    let (proxy, _) = daemon().await?;
    let name = proxy
        .get_property::<String>("ActiveProfile")
        .await
        .context("Couldn't read the power mode")?;
    PowerMode::from_profile(&name).with_context(|| format!("Unknown power mode {name:?}"))
}

pub(super) async fn set(mode: PowerMode) -> Result<()> {
    let (proxy, _) = daemon()
        .await
        .context("Couldn't reach the system's power profiles service")?;
    proxy
        .set_property("ActiveProfile", mode.profile())
        .await
        .map_err(|e| {
            tracing::warn!("setting the power mode to {}: {e}", mode.profile());
            anyhow::anyhow!("The system refused to change the power mode: {e}")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashpd::zbus::zvariant::Value;

    fn profile(name: &str) -> HashMap<String, OwnedValue> {
        let mut p = HashMap::new();
        p.insert(
            "Profile".to_string(),
            OwnedValue::try_from(Value::from(name)).unwrap(),
        );
        p.insert(
            "Driver".to_string(),
            OwnedValue::try_from(Value::from("placeholder")).unwrap(),
        );
        p
    }

    #[test]
    fn reads_modes_from_the_daemons_profiles_in_a_fixed_order() {
        let profiles = vec![
            profile("performance"),
            profile("balanced"),
            profile("turbo-experimental"),
            profile("power-saver"),
        ];
        assert_eq!(modes_in(&profiles), PowerMode::ALL);
        assert_eq!(modes_in(&vec![profile("balanced")]), [PowerMode::Balanced]);
        assert!(modes_in(&Vec::new()).is_empty());
    }
}
