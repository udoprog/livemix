//! The endpoints Windows is offering, and what they are called.

use std::ffi::c_void;
use std::ptr;
use std::slice;

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::{PROPERTYKEY, VARIANT_TRUE};
use windows_sys::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, EDataFlow, MMDeviceEnumerator, eCapture, eConsole, eRender,
};
use windows_sys::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear};
use windows_sys::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree, STGM_READ};
use windows_sys::Win32::System::Variant::{VT_BOOL, VT_LPWSTR};
use windows_sys::core::{GUID, PWSTR};

use super::com::{self, IMMDevice, IMMDeviceCollection, IMMDeviceEnumerator, IPropertyStore, Ptr};

/// `PKEY_Device_FriendlyName`, the name a device calls itself in every list the
/// user has ever seen it in.
const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

/// `PKEY_Devices_AudioDevice_RawProcessingSupported`, which is the one thing
/// that says whether this endpoint will carry a stream with the vendor's signal
/// processing taken out of the way. See [`Endpoint::raw`].
const PKEY_DEVICE_RAW_PROCESSING_SUPPORTED: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x8943b373_388c_4395_b557_bc6dbaffafdb),
    pid: 2,
};

/// Which way audio travels through an endpoint, said in livemix's terms rather
/// than Windows'.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flow {
    Render,
    Capture,
}

impl Flow {
    #[inline]
    fn data_flow(self) -> EDataFlow {
        match self {
            Flow::Render => eRender,
            Flow::Capture => eCapture,
        }
    }
}

/// One endpoint, as much of it as can be read without opening a stream.
pub(super) struct Endpoint {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) flow: Flow,
    pub(super) raw: bool,
    pub(super) device: Ptr<IMMDevice>,
}

/// The way in to everything Windows knows about audio.
pub(super) struct Devices {
    enumerator: Ptr<IMMDeviceEnumerator>,
}

impl Devices {
    /// The enumerator itself, for the one thing that needs it beyond enumerating:
    /// registering to be told when what it enumerates changes.
    pub(super) fn enumerator(&self) -> &Ptr<IMMDeviceEnumerator> {
        &self.enumerator
    }

    pub(super) fn new() -> Result<Self> {
        let enumerator = com::create::<IMMDeviceEnumerator>(&MMDeviceEnumerator, CLSCTX_ALL)
            .context("opening the multimedia device enumerator")?;

        Ok(Self { enumerator })
    }

    /// Every endpoint of one direction that is plugged in and switched on.
    pub(super) fn endpoints(&self, flow: Flow) -> Result<Vec<Endpoint>> {
        let mut raw = ptr::null_mut();

        let collection = unsafe {
            com::ok((self.enumerator.vtbl().enum_audio_endpoints)(
                self.enumerator.as_raw(),
                flow.data_flow(),
                DEVICE_STATE_ACTIVE,
                &mut raw,
            ))
            .context("enumerating audio endpoints")?;

            Ptr::<IMMDeviceCollection>::from_raw(raw)?
        };

        let mut count = 0;

        unsafe {
            com::ok((collection.vtbl().get_count)(
                collection.as_raw(),
                &mut count,
            ))
            .context("counting audio endpoints")?;
        }

        let mut endpoints = Vec::with_capacity(count as usize);

        for index in 0..count {
            let mut raw = ptr::null_mut();

            let device = unsafe {
                com::ok((collection.vtbl().item)(
                    collection.as_raw(),
                    index,
                    &mut raw,
                ))
                .context("taking an audio endpoint from the collection")?;

                Ptr::<IMMDevice>::from_raw(raw)?
            };

            endpoints.push(endpoint(device, flow)?);
        }

        Ok(endpoints)
    }

    /// The endpoint the system would use if nobody chose one.
    pub(super) fn default(&self, flow: Flow) -> Result<Endpoint> {
        let mut raw = ptr::null_mut();

        let device = unsafe {
            com::ok((self.enumerator.vtbl().get_default_audio_endpoint)(
                self.enumerator.as_raw(),
                flow.data_flow(),
                eConsole,
                &mut raw,
            ))
            .context("asking for the default audio endpoint")?;

            Ptr::<IMMDevice>::from_raw(raw)?
        };

        endpoint(device, flow)
    }

    /// The endpoint with this identifier, whichever way it faces.
    pub(super) fn by_id(&self, id: &str, flow: Flow) -> Result<Endpoint> {
        let wide = id.encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut raw = ptr::null_mut();

        let device = unsafe {
            com::ok((self.enumerator.vtbl().get_device)(
                self.enumerator.as_raw(),
                wide.as_ptr(),
                &mut raw,
            ))
            .with_context(|| format!("asking for the endpoint {id}"))?;

            Ptr::<IMMDevice>::from_raw(raw)?
        };

        endpoint(device, flow)
    }
}

/// Read the two strings an endpoint can be identified by.
fn endpoint(device: Ptr<IMMDevice>, flow: Flow) -> Result<Endpoint> {
    let id = device_id(&device).context("reading an endpoint's identifier")?;

    let name = match friendly_name(&device) {
        Ok(name) => name,
        Err(error) => {
            tracing::warn!(%id, "Endpoint would not say what it is called: {error}");
            id.clone()
        }
    };

    let raw = raw_processing_supported(&device).unwrap_or_else(|error| {
        tracing::debug!(%id, "Endpoint would not say whether it takes a raw stream: {error}");
        false
    });

    Ok(Endpoint {
        id,
        name,
        flow,
        raw,
        device,
    })
}

/// Open an endpoint's property store for reading.
fn property_store(device: &Ptr<IMMDevice>) -> Result<Ptr<IPropertyStore>> {
    let mut raw = ptr::null_mut();

    unsafe {
        com::ok((device.vtbl().open_property_store)(
            device.as_raw(),
            STGM_READ,
            &mut raw,
        ))?;

        Ptr::<IPropertyStore>::from_raw(raw)
    }
}

/// Whether this endpoint will carry a stream in raw processing mode.
fn raw_processing_supported(device: &Ptr<IMMDevice>) -> Result<bool> {
    let properties = property_store(device)?;

    let mut value = PROPVARIANT::default();

    unsafe {
        com::ok((properties.vtbl().get_value)(
            properties.as_raw(),
            &PKEY_DEVICE_RAW_PROCESSING_SUPPORTED,
            &mut value,
        ))?;
    }

    let supported = unsafe {
        let anonymous = &value.Anonymous.Anonymous;
        anonymous.vt == VT_BOOL && anonymous.Anonymous.boolVal == VARIANT_TRUE
    };

    unsafe {
        PropVariantClear(&mut value);
    }

    Ok(supported)
}

fn device_id(device: &Ptr<IMMDevice>) -> Result<String> {
    let mut raw: PWSTR = ptr::null_mut();

    unsafe {
        com::ok((device.vtbl().get_id)(device.as_raw(), &mut raw))?;
    }

    let id = unsafe { wide_to_string(raw) };

    unsafe {
        CoTaskMemFree(raw.cast::<c_void>());
    }

    Ok(id)
}

fn friendly_name(device: &Ptr<IMMDevice>) -> Result<String> {
    let properties = property_store(device)?;

    let mut value = PROPVARIANT::default();

    unsafe {
        com::ok((properties.vtbl().get_value)(
            properties.as_raw(),
            &PKEY_DEVICE_FRIENDLY_NAME,
            &mut value,
        ))?;
    }

    let name = unsafe {
        let anonymous = &value.Anonymous.Anonymous;

        if anonymous.vt == VT_LPWSTR {
            Some(wide_to_string(anonymous.Anonymous.pwszVal))
        } else {
            None
        }
    };

    unsafe {
        PropVariantClear(&mut value);
    }

    name.context("endpoint named itself with something that is not a string")
}

/// Copy a null-terminated wide string out of Windows and into a `String`.
unsafe fn wide_to_string(raw: PWSTR) -> String {
    if raw.is_null() {
        return String::new();
    }

    let mut len = 0;

    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }

    String::from_utf16_lossy(unsafe { slice::from_raw_parts(raw, len) })
}

#[cfg(test)]
mod tests {
    use super::super::com::{Apartment, Threading};
    use super::{Devices, Flow};

    /// **The vtables in `com` are hand-written, and nothing checks them.** A slot
    /// declared in the wrong order or at the wrong width is not a compile error;
    /// it is a call through the wrong function pointer, at runtime, on the audio
    /// thread. This walks the whole chain — enumerator, collection, endpoint,
    /// property store — so that a layout that has drifted from `mmdeviceapi.h` is
    /// caught here instead.
    #[test]
    fn every_endpoint_can_be_asked_what_it_is() {
        let _apartment = Apartment::enter(Threading::Multi).expect("a multithreaded apartment");
        let devices = Devices::new().expect("a device enumerator");

        for flow in [Flow::Render, Flow::Capture] {
            for endpoint in devices.endpoints(flow).expect("endpoints of one flow") {
                assert!(
                    !endpoint.id.is_empty(),
                    "endpoint on {flow:?} has no identifier"
                );
                assert_eq!(endpoint.flow, flow);
            }
        }
    }
}
