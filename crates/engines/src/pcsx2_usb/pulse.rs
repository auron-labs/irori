//! Microphones as PulseAudio (or PipeWire's Pulse server) lists them:
//! PCSX2's audio library names one by its source name.

use std::collections::HashMap;
use std::io::Read as _;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};

use super::AudioInput;

const TIMEOUT: Duration = Duration::from_secs(3);
const MAX_OUTPUT_BYTES: u64 = 4 << 20;

#[derive(serde::Deserialize)]
struct Source {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    properties: HashMap<String, serde_json::Value>,
}

pub(super) fn audio_inputs() -> Result<Vec<AudioInput>> {
    parse(&pactl(&["-f", "json", "list", "sources"])?)
}

fn parse(json: &[u8]) -> Result<Vec<AudioInput>> {
    let sources: Vec<Source> =
        serde_json::from_slice(json).context("reading pactl's list of microphones")?;
    Ok(sources
        .into_iter()
        // A speaker's monitor records what it plays.
        .filter(|s| !s.name.ends_with(".monitor"))
        .map(|s| {
            // PulseAudio writes `1415`, PipeWire `0x1415`.
            let id = |key: &str| {
                let value = s.properties.get(key)?.as_str()?;
                u16::from_str_radix(value.trim_start_matches("0x"), 16).ok()
            };
            AudioInput {
                usb: id("device.vendor.id").zip(id("device.product.id")),
                name: s.description,
                id: s.name,
            }
        })
        .collect())
}

/// `pactl args`, run on the host when Irori is a Flatpak.
fn pactl(args: &[&str]) -> Result<Vec<u8>> {
    let mut command = if irori_core::host::is_flatpak() {
        let mut command = Command::new("flatpak-spawn");
        command.args(["--host", "pactl"]);
        command
    } else {
        Command::new("pactl")
    };
    let mut child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("starting pactl")?;
    let stdout = child.stdout.take().context("reading pactl's output")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let read = stdout
            .take(MAX_OUTPUT_BYTES)
            .read_to_end(&mut out)
            .map(|_| out);
        // Nobody listens after a timeout; the result is dropped then.
        tx.send(read).ok();
    });
    let Ok(read) = rx.recv_timeout(TIMEOUT) else {
        if let Err(e) = child.kill().and_then(|()| child.wait().map(drop)) {
            tracing::warn!("stopping pactl: {e}");
        }
        bail!("pactl didn't answer within {} seconds", TIMEOUT.as_secs());
    };
    let out = read.context("reading pactl's output")?;
    let status = child.wait().context("waiting for pactl")?;
    if !status.success() {
        bail!("pactl failed ({status})");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_carry_their_usb_ids() {
        let json = br#"[
            {"name": "alsa_output.pci.monitor", "description": "Monitor", "properties": {}},
            {"name": "alsa_input.usb-Nam_Tai_USBMIC-00.analog-stereo", "description": "USBMIC Analog Stereo",
             "properties": {"device.vendor.id": "0x1415", "device.product.id": "0x0000"}},
            {"name": "alsa_input.usb-old", "description": "Old",
             "properties": {"device.vendor.id": "046d", "device.product.id": "0825"}},
            {"name": "bluez_input", "properties": {"device.api": "bluez5"}}
        ]"#;
        let inputs = parse(json).unwrap();
        assert_eq!(inputs.len(), 3);
        assert_eq!(
            inputs[0].id,
            "alsa_input.usb-Nam_Tai_USBMIC-00.analog-stereo"
        );
        assert_eq!(inputs[0].usb, Some((0x1415, 0x0000)));
        assert_eq!(inputs[1].usb, Some((0x046d, 0x0825)));
        assert_eq!(inputs[2].usb, None);
    }
}
