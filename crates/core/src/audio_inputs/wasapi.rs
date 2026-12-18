//! Microphones as WASAPI lists them, by endpoint ID.

#![expect(unsafe_code, reason = "WASAPI COM calls")]

use anyhow::{Context as _, Result};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_FriendlyName, PKEY_DeviceInterface_FriendlyName,
};
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};

use super::Microphone;

/// Blocking: asks Windows for its active capture devices.
pub fn microphones() -> Result<Vec<Microphone>> {
    // SAFETY: COM is set up on this thread around the calls below; when this
    // call set it up, it is torn down once every COM object is dropped.
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let inputs = endpoints();
    if init.is_ok() {
        // SAFETY: balances the successful `CoInitializeEx` above.
        unsafe { CoUninitialize() };
    }
    inputs
}

fn endpoints() -> Result<Vec<Microphone>> {
    // SAFETY: COM calls on interfaces COM returned; the ID string `GetId`
    // allocates is freed with `CoTaskMemFree`, as it documents.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .context("opening the list of audio devices")?;
        let devices = enumerator
            .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
            .context("listing microphones")?;
        let mut inputs = Vec::new();
        for i in 0..devices.GetCount()? {
            let device = devices.Item(i)?;
            let raw = device.GetId()?;
            let id = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast_const().cast()));
            let store = device.OpenPropertyStore(STGM_READ)?;
            // "Microphone (2- USBMIC Serial# …)" and the adapter's own name.
            let name = format!(
                "{} {}",
                store.GetValue(&PKEY_Device_FriendlyName)?,
                store.GetValue(&PKEY_DeviceInterface_FriendlyName)?
            );
            inputs.push(Microphone {
                id: id.context("reading a microphone's ID")?,
                name,
            });
        }
        Ok(inputs)
    }
}
