//! The COM plumbing the rest of this backend is written on top of.
//!
//! **`windows-sys` has every WASAPI constant, GUID and struct, and not one of
//! its interfaces.** Interfaces live in the `windows` crate, whose whole job is
//! to wrap them; taking that on to reach eight vtables would be trading a
//! hand-written page for a dependency that generates a few hundred thousand
//! lines. So the vtables are declared here, which is the same choice — and the
//! same trade — that `protocol` already makes against PipeWire's wire format.
//!
//! What is hand-written is only the *shape*: the layouts below are the ones
//! `mmdeviceapi.h` and `audioclient.h` publish, and getting a slot's position or
//! a parameter's width wrong is an immediate crash rather than a subtle fault, so
//! they are ordered exactly as those headers declare them and commented where a
//! slot would otherwise be a mystery.

use std::ffi::c_void;
use std::ptr;
use std::ptr::NonNull;

use anyhow::{Result, bail};
use windows_sys::Win32::Foundation::{HANDLE, PROPERTYKEY};
use windows_sys::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE, AudioClientProperties, EDataFlow, ERole,
    WAVEFORMATEX,
};
use windows_sys::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_sys::Win32::System::Com::{CLSCTX, CoCreateInstance};
use windows_sys::core::{GUID, HRESULT, IUnknown_Vtbl, PCWSTR, PWSTR};

pub(super) use system::com::{Apartment, Error, Threading, ok};

/// A COM object, which is a pointer to a pointer to a table of functions.
#[repr(C)]
pub(super) struct Object<V> {
    vtbl: *const V,
}

/// A vtable whose first three slots are `IUnknown`'s, which is every vtable
/// there is.
///
/// # Safety
///
/// An implementor must be `#[repr(C)]` and must begin with an [`IUnknown_Vtbl`]
/// field. Everything below reaches `Release` through that assumption.
pub(super) unsafe trait Vtbl: Sized + 'static {
    /// The interface this table belongs to, which is what `CoCreateInstance` and
    /// `IMMDevice::activate` ask for by name.
    const IID: GUID;

    fn unknown(&self) -> &IUnknown_Vtbl;
}

/// One reference to a COM object, released when it goes.
///
/// Not `Clone`: everything this backend holds is held once, and a reference
/// count that is only ever one is one fewer thing to be wrong about. Anything
/// that genuinely wants a second reference can call `add_ref` and say so.
pub(super) struct Ptr<V: Vtbl> {
    raw: NonNull<Object<V>>,
}

impl<V: Vtbl> Ptr<V> {
    /// Adopt a pointer a COM call just handed back.
    ///
    /// # Safety
    ///
    /// `raw` must point at an object implementing `V`, with a reference already
    /// counted for this value to take over. A call that returned success has
    /// done exactly that; one that failed has not, and its output pointer must
    /// not be passed here.
    pub(super) unsafe fn from_raw(raw: *mut c_void) -> Result<Self> {
        let Some(raw) = NonNull::new(raw.cast::<Object<V>>()) else {
            bail!("COM call succeeded but handed back nothing");
        };

        Ok(Self { raw })
    }

    /// The table of functions this object is reached through.
    #[inline]
    pub(super) fn vtbl(&self) -> &V {
        // SAFETY: A live COM object points at a vtable for as long as anything
        // holds a reference to it, which is this value's whole lifetime.
        unsafe { &*self.raw.as_ref().vtbl }
    }

    /// The `this` pointer every slot takes as its first argument.
    #[inline]
    pub(super) fn as_raw(&self) -> *mut c_void {
        self.raw.as_ptr().cast()
    }
}

impl<V: Vtbl> Clone for Ptr<V> {
    /// **Counted, not copied.** A COM pointer is a reference, so a second one has
    /// to say so: without the `AddRef` the two values would both give a reference
    /// back on drop and the second would be releasing one that was never taken.
    /// Which is also why this is written out rather than derived — a derived
    /// `Clone` would copy the pointer and nothing else.
    fn clone(&self) -> Self {
        // SAFETY: A live object, since this value holds a reference to it.
        unsafe {
            (self.vtbl().unknown().AddRef)(self.as_raw());
        }

        Self { raw: self.raw }
    }
}

impl<V: Vtbl> Drop for Ptr<V> {
    fn drop(&mut self) {
        // SAFETY: One reference was counted for this value, and this is where it
        // is given back.
        unsafe {
            (self.vtbl().unknown().Release)(self.as_raw());
        }
    }
}

/// Declare one interface's vtable.
///
/// Slots must be given in the order the header declares them and at the widths
/// it declares them with — that ordering *is* the ABI, and nothing checks it.
/// Every table implicitly begins with [`IUnknown_Vtbl`].
macro_rules! interface {
    (
        $(#[$meta:meta])*
        $name:ident($iid:literal) {
            $(
                $(#[$slot_meta:meta])*
                $slot:ident($($arg:ty),* $(,)?) -> $ret:ty,
            )*
        }
    ) => {
        $(#[$meta])*
        #[repr(C)]
        pub(super) struct $name {
            pub(super) base: IUnknown_Vtbl,
            $(
                $(#[$slot_meta])*
                pub(super) $slot: unsafe extern "system" fn(*mut c_void, $($arg),*) -> $ret,
            )*
        }

        // SAFETY: `#[repr(C)]` beginning with `IUnknown_Vtbl`, as the trait requires.
        unsafe impl Vtbl for $name {
            const IID: GUID = GUID::from_u128($iid);

            #[inline]
            fn unknown(&self) -> &IUnknown_Vtbl {
                &self.base
            }
        }
    };
}

interface! {
    /// The way in: every other object here is reached from one of these.
    IMMDeviceEnumerator(0xa95664d2_9614_4f35_a746_de8db63617e6) {
        enum_audio_endpoints(EDataFlow, u32, *mut *mut c_void) -> HRESULT,
        get_default_audio_endpoint(EDataFlow, ERole, *mut *mut c_void) -> HRESULT,
        get_device(PCWSTR, *mut *mut c_void) -> HRESULT,
        /// Endpoint arrival and removal, which livemix does not subscribe to
        /// yet. Declared because the slots after it would move if it were not.
        register_endpoint_notification_callback(*mut c_void) -> HRESULT,
        unregister_endpoint_notification_callback(*mut c_void) -> HRESULT,
    }
}

interface! {
    IMMDeviceCollection(0x0bd7a1be_7a1a_44db_8397_cc5392387b5e) {
        get_count(*mut u32) -> HRESULT,
        item(u32, *mut *mut c_void) -> HRESULT,
    }
}

interface! {
    IMMDevice(0xd666063f_1587_4e43_81f1_b948e807363f) {
        /// How an `IAudioClient` is obtained: the endpoint is asked for an
        /// interface by IID, which is what [`Vtbl::IID`] is for.
        activate(*const GUID, CLSCTX, *const PROPVARIANT, *mut *mut c_void) -> HRESULT,
        open_property_store(u32, *mut *mut c_void) -> HRESULT,
        get_id(*mut PWSTR) -> HRESULT,
        get_state(*mut u32) -> HRESULT,
    }
}

interface! {
    IPropertyStore(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99) {
        get_count(*mut u32) -> HRESULT,
        get_at(u32, *mut PROPERTYKEY) -> HRESULT,
        get_value(*const PROPERTYKEY, *mut PROPVARIANT) -> HRESULT,
        set_value(*const PROPERTYKEY, *const PROPVARIANT) -> HRESULT,
        commit() -> HRESULT,
    }
}

interface! {
    /// One endpoint's stream: what it will carry, how much of it the device
    /// holds, and when the next block is due.
    IAudioClient(0x1cb9ad4c_dbfa_4c32_b178_c2f568a703b2) {
        init(AUDCLNT_SHAREMODE, u32, i64, i64, *const WAVEFORMATEX, *const GUID) -> HRESULT,
        get_buffer_size(*mut u32) -> HRESULT,
        get_stream_latency(*mut i64) -> HRESULT,
        get_current_padding(*mut u32) -> HRESULT,
        is_format_supported(
            AUDCLNT_SHAREMODE,
            *const WAVEFORMATEX,
            *mut *mut WAVEFORMATEX,
        ) -> HRESULT,
        get_mix_format(*mut *mut WAVEFORMATEX) -> HRESULT,
        get_device_period(*mut i64, *mut i64) -> HRESULT,
        start() -> HRESULT,
        stop() -> HRESULT,
        reset() -> HRESULT,
        /// What makes a stream event-driven, and so what puts the cycle inside
        /// the same wait the doorbells are heard on.
        set_event_handle(HANDLE) -> HRESULT,
        get_service(*const GUID, *mut *mut c_void) -> HRESULT,
    }
}

interface! {
    /// The same stream, told what kind of stream it is before it is opened.
    ///
    /// **The whole reason this is here is `set_client_properties`**, and there
    /// are two things livemix says through it: which signal-processing mode the
    /// endpoint should put this stream through, and whether the engine may run
    /// at the format being asked for rather than converting to its own. Both
    /// have to be said *before* `get_shared_mode_engine_period` — the periods an
    /// endpoint will take are per mode, and raw's are usually the driver's
    /// smallest — which is why this is not simply folded into the newer
    /// interface below.
    ///
    /// Present since Windows 8. Older machines answer `E_NOINTERFACE` and run
    /// the stream through whatever the endpoint's default mode is.
    ///
    /// Everything above `is_offload_capable` is inherited from `IAudioClient`
    /// and is declared only because the slots after it would move if it were
    /// not. `is_offload_capable` and `get_buffer_size_limits` are typed loosely
    /// for the same reason: they are never called, and their argument types
    /// would drag in offload structures nothing here has any use for.
    IAudioClient2(0x726778cd_f60a_4eda_82de_e47610cd78aa) {
        init(AUDCLNT_SHAREMODE, u32, i64, i64, *const WAVEFORMATEX, *const GUID) -> HRESULT,
        get_buffer_size(*mut u32) -> HRESULT,
        get_stream_latency(*mut i64) -> HRESULT,
        get_current_padding(*mut u32) -> HRESULT,
        is_format_supported(
            AUDCLNT_SHAREMODE,
            *const WAVEFORMATEX,
            *mut *mut WAVEFORMATEX,
        ) -> HRESULT,
        get_mix_format(*mut *mut WAVEFORMATEX) -> HRESULT,
        get_device_period(*mut i64, *mut i64) -> HRESULT,
        start() -> HRESULT,
        stop() -> HRESULT,
        reset() -> HRESULT,
        set_event_handle(HANDLE) -> HRESULT,
        get_service(*const GUID, *mut *mut c_void) -> HRESULT,
        is_offload_capable(i32, *mut i32) -> HRESULT,
        /// What kind of stream this is: the category, and the options that pick
        /// raw processing and format matching. Refused with
        /// `AUDCLNT_E_ALREADY_INITIALIZED` once the stream is open, so it is
        /// only ever the first thing said to a fresh client.
        set_client_properties(*const AudioClientProperties) -> HRESULT,
        get_buffer_size_limits(*const WAVEFORMATEX, i32, *mut i64, *mut i64) -> HRESULT,
    }
}

interface! {
    /// The same stream, asked for a period of livemix's choosing.
    ///
    /// **The whole reason this is here is `initialize_shared_audio_stream`.**
    /// `IAudioClient::init` takes the engine's own period and nothing else — in
    /// shared, event-driven mode naming any other duration is
    /// `AUDCLNT_E_BUFDURATION_PERIOD_NOT_EQUAL` — so on that interface alone the
    /// quantum is whatever the device happens to want. This one takes a period in
    /// *frames*, within the range `get_shared_mode_engine_period` answers with,
    /// which is what a wanted quantum means on Windows.
    ///
    /// Present since Windows 10 1703. Older machines answer `E_NOINTERFACE` and
    /// go on running at the engine's period, which is what they have always done.
    ///
    /// Everything above `get_shared_mode_engine_period` is inherited — twelve
    /// slots from `IAudioClient` and three from `IAudioClient2` — and is declared
    /// only because the slots after it would move if it were not. The three
    /// inherited from `IAudioClient2` are typed loosely for the same reason: they
    /// are never called, and their argument types would drag in offload
    /// structures nothing here has any use for.
    IAudioClient3(0x7ed4ee07_8e67_4cd4_8c1a_2b7a5987ad42) {
        init(AUDCLNT_SHAREMODE, u32, i64, i64, *const WAVEFORMATEX, *const GUID) -> HRESULT,
        get_buffer_size(*mut u32) -> HRESULT,
        get_stream_latency(*mut i64) -> HRESULT,
        get_current_padding(*mut u32) -> HRESULT,
        is_format_supported(
            AUDCLNT_SHAREMODE,
            *const WAVEFORMATEX,
            *mut *mut WAVEFORMATEX,
        ) -> HRESULT,
        get_mix_format(*mut *mut WAVEFORMATEX) -> HRESULT,
        get_device_period(*mut i64, *mut i64) -> HRESULT,
        start() -> HRESULT,
        stop() -> HRESULT,
        reset() -> HRESULT,
        set_event_handle(HANDLE) -> HRESULT,
        get_service(*const GUID, *mut *mut c_void) -> HRESULT,
        /// `IAudioClient2::IsOffloadCapable`.
        is_offload_capable(i32, *mut i32) -> HRESULT,
        /// `IAudioClient2::SetClientProperties`.
        set_client_properties(*const c_void) -> HRESULT,
        /// `IAudioClient2::GetBufferSizeLimits`.
        get_buffer_size_limits(*const WAVEFORMATEX, i32, *mut i64, *mut i64) -> HRESULT,
        /// The periods this endpoint will accept for a format, in frames:
        /// default, fundamental, minimum, maximum. Anything asked for has to sit
        /// between the last two and be a multiple of the fundamental.
        get_shared_mode_engine_period(
            *const WAVEFORMATEX,
            *mut u32,
            *mut u32,
            *mut u32,
            *mut u32,
        ) -> HRESULT,
        get_current_shared_mode_engine_period(*mut *mut WAVEFORMATEX, *mut u32) -> HRESULT,
        /// Open the stream at a period of our own choosing. Always event-driven:
        /// there is no polled form of this call.
        initialize_shared_audio_stream(
            u32,
            u32,
            *const WAVEFORMATEX,
            *const GUID,
        ) -> HRESULT,
    }
}

interface! {
    IAudioRenderClient(0xf294acfc_3146_4483_a7bf_addca7c260e2) {
        get_buffer(u32, *mut *mut u8) -> HRESULT,
        release_buffer(u32, u32) -> HRESULT,
    }
}

interface! {
    IAudioCaptureClient(0xc8adbd64_e71e_48a0_a4de_185c395cd317) {
        get_buffer(*mut *mut u8, *mut u32, *mut u32, *mut u64, *mut u64) -> HRESULT,
        release_buffer(u32) -> HRESULT,
        get_next_packet_size(*mut u32) -> HRESULT,
    }
}

/// Make the object a class id names.
pub(super) fn create<V: Vtbl>(clsid: &GUID, context: CLSCTX) -> Result<Ptr<V>> {
    let mut raw = ptr::null_mut();

    // SAFETY: `V::IID` names the interface `V` describes, so the pointer handed
    // back is one `Ptr<V>` may adopt. Nothing is being aggregated, hence the
    // null outer object.
    unsafe {
        ok(CoCreateInstance(
            clsid,
            ptr::null_mut(),
            context,
            &V::IID,
            &mut raw,
        ))?;

        Ptr::from_raw(raw)
    }
}

/// Ask an endpoint for one of its interfaces.
pub(super) fn activate<V: Vtbl>(device: &Ptr<IMMDevice>, context: CLSCTX) -> Result<Ptr<V>> {
    let mut raw = ptr::null_mut();

    // SAFETY: As `create`; no activation parameters are wanted, which is what
    // the null means.
    unsafe {
        ok((device.vtbl().activate)(
            device.as_raw(),
            &V::IID,
            context,
            ptr::null(),
            &mut raw,
        ))?;

        Ptr::from_raw(raw)
    }
}

/// Ask one object for another of its interfaces.
///
/// **The same object, reached a second way**, so what comes back is a reference
/// of its own and the caller ends up holding two. Which is exactly what is
/// wanted where a newer interface only adds slots to an older one: initializing
/// through the newer pointer initializes the object the older one names.
///
/// An interface the object does not implement answers `E_NOINTERFACE`, which is
/// an ordinary answer rather than a fault — it is how "this machine is older
/// than that call" is asked.
pub(super) fn cast<W: Vtbl, V: Vtbl>(object: &Ptr<V>) -> Result<Ptr<W>> {
    let mut raw = ptr::null_mut();

    // SAFETY: A live object, since `object` holds a reference to it, and
    // `W::IID` names the interface `W` describes.
    unsafe {
        ok((object.vtbl().unknown().QueryInterface)(
            object.as_raw(),
            &W::IID,
            &mut raw,
        ))?;

        Ptr::from_raw(raw)
    }
}

/// Ask an initialized `IAudioClient` for one of its services — the render or
/// capture half of the stream.
pub(super) fn service<V: Vtbl>(client: &Ptr<IAudioClient>) -> Result<Ptr<V>> {
    let mut raw = ptr::null_mut();

    // SAFETY: As `activate`. `GetService` before `Initialize` answers
    // `AUDCLNT_E_NOT_INITIALIZED` rather than misbehaving, so the ordering is
    // the caller's to get right and not a safety condition.
    unsafe {
        ok((client.vtbl().get_service)(
            client.as_raw(),
            &V::IID,
            &mut raw,
        ))?;

        Ptr::from_raw(raw)
    }
}

/// Whether an error is the endpoint saying it is not there any more.
///
/// `AUDCLNT_E_DEVICE_INVALIDATED` is what every call on a stream answers once
/// the device behind it has been unplugged, disabled, or had its format changed
/// out from under it. It is not a fault in the caller, and it is fatal to that
/// one stream and to nothing else — which is the whole reason it is asked about
/// rather than propagated: an interface being unplugged used to take every other
/// endpoint down with it and the desk came back only through the backoff around
/// the audio thread.
///
/// Asked of an [`anyhow::Error`] because that is what a caller is holding by the
/// time it can do anything about it. The code is carried whole through whatever
/// context was added on the way up — see [`system::com::Error`], which is kept
/// as the raw `HRESULT` for exactly this — and the chain is walked because the
/// context is what is on the outside.
pub(super) fn invalidated(error: &anyhow::Error) -> bool {
    error
        .chain()
        .filter_map(|error| error.downcast_ref::<Error>())
        .any(|error| error.code() == AUDCLNT_E_DEVICE_INVALIDATED)
}

/// Whether two interface identifiers are the same one.
///
/// Written out because `windows-sys` derives nothing on [`GUID`] but `Copy` and
/// `Default`, and a sub-format is compared by identity in exactly one place.
#[inline]
pub(super) fn same_guid(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;
    use windows_sys::Win32::Media::Audio::{
        AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_UNSUPPORTED_FORMAT,
    };

    use super::{invalidated, ok};

    /// **A device that went away has to be told apart from a device that
    /// refused**, and by the time anybody can act on it the code is several
    /// layers of context down. One is a stream to retire and a repatch; the
    /// other is a fault, and reading them the same way either drops endpoints
    /// that are fine or takes the whole desk down with one that is not.
    #[test]
    fn a_device_that_went_away_is_recognised_through_the_context() {
        let gone = ok(AUDCLNT_E_DEVICE_INVALIDATED).unwrap_err();
        let gone = anyhow::Error::from(gone)
            .context("taking a block from a capture endpoint")
            .context("reading the endpoints");

        assert!(invalidated(&gone));

        // Any other refusal is a fault and stays one.
        let refused = ok(AUDCLNT_E_UNSUPPORTED_FORMAT).unwrap_err();
        let refused = anyhow::Error::from(refused).context("opening an endpoint");

        assert!(!invalidated(&refused));

        // And so is an error that never came from COM at all.
        assert!(!invalidated(&anyhow!("a wait failed")));
    }
}
