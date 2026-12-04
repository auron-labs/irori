//! Installs the user queued for this device in RomM's web interface
//! ("Install on device", RomM 5.4+).
//!
//! RomM offers it only for a device that declared it
//! ([`Client::accept_installs`]). The device then takes what is queued
//! ([`Client::claim_installs`]) and says how each ended
//! ([`Client::report_install`]). A taken request RomM hears nothing about
//! expires after a couple of days. A server whose admin turned the feature
//! off answers claim and report with 404.

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::api::{Client, small_body};

/// One queued install, reduced to the fields Irori reads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PushedInstall {
    pub id: String,
    pub rom_id: u64,
}

/// How a pushed install ended, as RomM takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushedEnd {
    Done,
    AlreadyInstalled,
    Failed,
}

impl Client {
    /// `/api/devices/{device_id}` with `more` segments, each one escaped.
    fn device_url(&self, device_id: &str, more: &[&str]) -> Result<Url> {
        let mut url = Url::parse(&crate::join(self.base(), "/api/devices"))?;
        url.path_segments_mut()
            .ok()
            .context("the RomM address cannot hold a path")?
            .push(device_id)
            .extend(more);
        Ok(url)
    }

    /// Tell RomM this device takes installs pushed to it.
    pub async fn accept_installs(&self, device_id: &str) -> Result<()> {
        let url = self.device_url(device_id, &[])?;
        let body = serde_json::json!({ "capabilities": { "remote_install": true } });
        self.send(self.http().put(url).json(&body)).await?;
        Ok(())
    }

    /// Take what is queued for this device: every install taken and not yet
    /// reported, oldest first.
    pub async fn claim_installs(&self, device_id: &str) -> Result<Vec<PushedInstall>> {
        let url = self.device_url(device_id, &["installs", "claim"])?;
        let resp = self.send(self.http().post(url)).await?;
        serde_json::from_slice(&small_body(resp).await?)
            .context("unexpected answer from RomM for its queued installs")
    }

    /// End the taken install `request_id` with its outcome.
    pub async fn report_install(
        &self,
        device_id: &str,
        request_id: &str,
        end: PushedEnd,
    ) -> Result<()> {
        let url = self.device_url(device_id, &["installs", request_id])?;
        let body = serde_json::json!({ "status": end });
        self.send(self.http().put(url).json(&body)).await?;
        Ok(())
    }
}
