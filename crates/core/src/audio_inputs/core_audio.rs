//! Microphones as Core Audio lists them, by device UID.

#![expect(unsafe_code, reason = "Core Audio calls")]

use std::mem::size_of;
use std::ptr::{NonNull, null};

use anyhow::{Result, bail};
use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
    AudioObjectPropertyAddress, AudioObjectPropertyScope, AudioObjectPropertySelector,
    kAudioDevicePropertyDeviceUID, kAudioDevicePropertyStreams, kAudioHardwarePropertyDevices,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyScopeInput, kAudioObjectSystemObject,
};
use objc2_core_foundation::{CFRetained, CFString};

use super::Microphone;

/// Blocking: asks Core Audio for the devices with input streams.
pub fn microphones() -> Result<Vec<Microphone>> {
    let devices: Vec<AudioObjectID> = list(
        kAudioObjectSystemObject as AudioObjectID,
        kAudioHardwarePropertyDevices,
        kAudioObjectPropertyScopeGlobal,
    )?;
    Ok(devices
        .into_iter()
        .filter(|&device| {
            list::<AudioObjectID>(
                device,
                kAudioDevicePropertyStreams,
                kAudioObjectPropertyScopeInput,
            )
            .is_ok_and(|streams| !streams.is_empty())
        })
        .filter_map(|device| {
            Some(Microphone {
                id: string(device, kAudioDevicePropertyDeviceUID)?,
                name: string(device, kAudioObjectPropertyName)?,
            })
        })
        .collect())
}

fn address(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

/// A property of `object` holding an array of `T`.
fn list<T: Copy + Default>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Result<Vec<T>> {
    let mut address = address(selector, scope);
    let mut size = 0u32;
    // SAFETY: `address` and `size` outlive the call.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            object,
            NonNull::from(&mut address),
            0,
            null(),
            NonNull::from(&mut size),
        )
    };
    if status != 0 {
        bail!("Core Audio error {status}");
    }
    let mut items = vec![T::default(); size as usize / size_of::<T>()];
    // SAFETY: `items` holds `size` bytes for Core Audio to fill.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&mut address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(items.as_mut_slice()).cast(),
        )
    };
    if status != 0 {
        bail!("Core Audio error {status}");
    }
    items.truncate(size as usize / size_of::<T>());
    Ok(items)
}

/// A string property of `object`.
fn string(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<String> {
    let mut address = address(selector, kAudioObjectPropertyScopeGlobal);
    let mut value: *const CFString = null();
    let mut size = size_of::<*const CFString>() as u32;
    // SAFETY: Core Audio writes one CFStringRef into `value`.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&mut address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    let value = NonNull::new(value.cast_mut()).filter(|_| status == 0)?;
    // SAFETY: Core Audio hands over a retained string; dropping releases it.
    Some(unsafe { CFRetained::from_raw(value) }.to_string())
}
