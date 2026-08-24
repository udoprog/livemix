//! The endpoints Windows is offering, and what they are called.
//!
//! **An endpoint is not a strip.** What a livemix port *is* on Windows is still
//! an open question — PipeWire answers it by publishing a node per strip and
//! letting a patchbay wire the desk up, and WASAPI has nothing of the kind — so
//! nothing here decides anything about the desk. It reads what the machine has,
//! which is the one part of the answer that is the same whatever the rest turns
//! out to be.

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
///
/// Spelled out rather than imported: `windows-sys` publishes this key only as a
/// `DEVPROPKEY`, which is the same fmtid and pid under a type `IPropertyStore`
/// will not take.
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
///
/// The two vocabularies are mirror images and it is worth being explicit about
/// it: a *render* endpoint is one applications play into, so what livemix takes
/// from it is a capture — the same inversion the PipeWire backend spells out
/// between a sink and a livemix input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flow {
    /// Audio leaving the machine: speakers, headphones, a virtual cable's input.
    Render,
    /// Audio entering it: microphones, line inputs, loopback.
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
    /// The stable string Windows knows this endpoint by, which is what a stored
    /// choice of device has to be written down as: a friendly name is what the
    /// user renamed last week, and an index is whatever happened to be plugged
    /// in at the time.
    pub(super) id: String,
    /// What the endpoint calls itself, for anything a person reads.
    pub(super) name: String,
    pub(super) flow: Flow,
    /// Whether this endpoint says it will take a raw stream — one with the
    /// vendor's own signal processing taken out from in front of it.
    ///
    /// **Read here rather than at open time** because it is a fact about the
    /// device that does not change while it is plugged in, and because the
    /// property store is a second object to open and a second thing to fail.
    ///
    /// Absent is `false`, which is the useful reading of a device that does not
    /// answer: raw is asked for only where something said yes. See
    /// [`super::stream::Stream::open`].
    pub(super) raw: bool,
    /// The endpoint itself, kept so a stream can be opened on it without going
    /// back through the enumerator.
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
    ///
    /// Active only. An endpoint that is disabled, unplugged or not present is
    /// one nothing can be opened on, and a device list that offers those is a
    /// list where most of the entries fail when chosen.
    pub(super) fn endpoints(&self, flow: Flow) -> Result<Vec<Endpoint>> {
        let mut raw = ptr::null_mut();

        // SAFETY: The collection is handed over with a reference counted for it,
        // which `Ptr` takes over below.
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

        // SAFETY: A live collection, and an output that is written before the
        // call returns success.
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

            // SAFETY: As above; `index` is inside the count just read.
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
    ///
    /// `eConsole` rather than `eCommunications` or `eMultimedia`: those are the
    /// roles a *voice chat* and a *media player* are supposed to follow, and a
    /// mixer is neither. It is the desk the machine is plugged into.
    pub(super) fn default(&self, flow: Flow) -> Result<Endpoint> {
        let mut raw = ptr::null_mut();

        // SAFETY: As `endpoints`.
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
    ///
    /// **Looked up rather than searched for.** An identifier is what a stored
    /// patch is written down as, and asking the enumerator for it directly is
    /// both cheaper than walking every endpoint and correct for one that is
    /// present but not `ACTIVE` — which a device being reconfigured briefly is.
    ///
    /// The flow is passed in rather than asked of the device: which way an
    /// endpoint faces follows from which side of the desk is patched to it — an
    /// output of the desk is played into a render endpoint — and reading it back
    /// would mean declaring `IMMEndpoint` to be told something already known.
    pub(super) fn by_id(&self, id: &str, flow: Flow) -> Result<Endpoint> {
        let wide = id.encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut raw = ptr::null_mut();

        // SAFETY: A nul-terminated string that outlives the call, and an output
        // written before success is returned.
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

    // **A device with no readable name is still a device.** The property store
    // is a separate object that can fail on its own, and an endpoint livemix
    // could open but refused to list because it could not read a label off it is
    // a worse answer than one listed by its identifier.
    let name = match friendly_name(&device) {
        Ok(name) => name,
        Err(error) => {
            tracing::warn!(%id, "Endpoint would not say what it is called: {error}");
            id.clone()
        }
    };

    // **A device that will not say is a device that does not support it.** The
    // key is absent on plenty of endpoints, and an absent key and a `false` are
    // the same instruction: open this one the ordinary way.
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

    // SAFETY: Read-only access to a live endpoint's property store.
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
///
/// See [`Endpoint::raw`]; the caller decides what a refusal means, because a
/// property store that would not open and a device that answered no are the same
/// answer here and only one of them is worth a line in the log.
fn raw_processing_supported(device: &Ptr<IMMDevice>) -> Result<bool> {
    let properties = property_store(device)?;

    let mut value = PROPVARIANT::default();

    // SAFETY: A live store, and a zeroed variant for it to write into.
    unsafe {
        com::ok((properties.vtbl().get_value)(
            properties.as_raw(),
            &PKEY_DEVICE_RAW_PROCESSING_SUPPORTED,
            &mut value,
        ))?;
    }

    // SAFETY: `get_value` succeeded, so the variant is initialized and its tag
    // says which arm of the union to read. `VT_EMPTY` is what an endpoint
    // without the key answers, and reads as no.
    let supported = unsafe {
        let anonymous = &value.Anonymous.Anonymous;
        anonymous.vt == VT_BOOL && anonymous.Anonymous.boolVal == VARIANT_TRUE
    };

    // SAFETY: The variant owns whatever it was filled with, and this is the only
    // place it is given back. A boolean owns nothing, but the type does not say
    // so and the next key read here might not be one.
    unsafe {
        PropVariantClear(&mut value);
    }

    Ok(supported)
}

fn device_id(device: &Ptr<IMMDevice>) -> Result<String> {
    let mut raw: PWSTR = ptr::null_mut();

    // SAFETY: A live endpoint, and an output written before success is returned.
    unsafe {
        com::ok((device.vtbl().get_id)(device.as_raw(), &mut raw))?;
    }

    // SAFETY: `GetId` allocates with the task allocator and hands ownership
    // over, so the string is ours to read and ours to free.
    let id = unsafe { wide_to_string(raw) };

    // SAFETY: As above, and nothing reads `raw` after this.
    unsafe {
        CoTaskMemFree(raw.cast::<c_void>());
    }

    Ok(id)
}

fn friendly_name(device: &Ptr<IMMDevice>) -> Result<String> {
    let properties = property_store(device)?;

    let mut value = PROPVARIANT::default();

    // SAFETY: A live store, and a zeroed variant for it to write into — which is
    // what `PROPVARIANT::default` is.
    unsafe {
        com::ok((properties.vtbl().get_value)(
            properties.as_raw(),
            &PKEY_DEVICE_FRIENDLY_NAME,
            &mut value,
        ))?;
    }

    // SAFETY: `get_value` succeeded, so the variant is initialized and its tag
    // says which arm of the union to read. Anything other than a wide string is
    // a device answering the friendly-name key with something that is not a
    // name, which is not this code's to interpret.
    let name = unsafe {
        let anonymous = &value.Anonymous.Anonymous;

        if anonymous.vt == VT_LPWSTR {
            Some(wide_to_string(anonymous.Anonymous.pwszVal))
        } else {
            None
        }
    };

    // SAFETY: The variant owns whatever it was filled with, and this is the only
    // place it is given back. Done before the `?` below so a device that answered
    // with the wrong type does not also leak.
    unsafe {
        PropVariantClear(&mut value);
    }

    name.context("endpoint named itself with something that is not a string")
}

/// Copy a null-terminated wide string out of Windows and into a `String`.
///
/// Lossy, deliberately. This is a name for a person to read and an identifier to
/// match on, and an endpoint whose name contains an unpaired surrogate — which
/// Windows permits and Rust does not — is one that should appear in the device
/// list with a replacement character in it, not one that should fail to appear.
///
/// # Safety
///
/// `raw` must be null, or point at a null-terminated wide string that stays put
/// for the duration of the call.
unsafe fn wide_to_string(raw: PWSTR) -> String {
    if raw.is_null() {
        return String::new();
    }

    let mut len = 0;

    // SAFETY: The caller promises a null terminator, so the walk stops inside
    // the allocation.
    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }

    // SAFETY: `len` units before the terminator, all of them inside the string
    // the caller promised.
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
    ///
    /// Deliberately not asserting that any endpoints came back. A build machine
    /// with no sound card is a real thing, and what is under test is the calling,
    /// not the machine.
    #[test]
    fn every_endpoint_can_be_asked_what_it_is() {
        let _apartment = Apartment::enter(Threading::Multi).expect("a multithreaded apartment");
        let devices = Devices::new().expect("a device enumerator");

        for flow in [Flow::Render, Flow::Capture] {
            for endpoint in devices.endpoints(flow).expect("endpoints of one flow") {
                // An identifier is the one thing every endpoint must have: it is
                // what a stored choice of device is written down as, and an empty
                // one would make two endpoints the same endpoint.
                assert!(
                    !endpoint.id.is_empty(),
                    "endpoint on {flow:?} has no identifier"
                );
                assert_eq!(endpoint.flow, flow);
            }
        }
    }
}
