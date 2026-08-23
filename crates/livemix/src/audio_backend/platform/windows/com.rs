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
use std::fmt;
use std::ptr;
use std::ptr::NonNull;

use anyhow::{Result, bail};
use windows_sys::Win32::Foundation::{HANDLE, PROPERTYKEY, S_FALSE, S_OK};
use windows_sys::Win32::Media::Audio::{AUDCLNT_SHAREMODE, EDataFlow, ERole, WAVEFORMATEX};
use windows_sys::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_sys::Win32::System::Com::{
    CLSCTX, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::core::{GUID, HRESULT, IUnknown_Vtbl, PCWSTR, PWSTR};

/// `RPC_E_CHANGED_MODE`: this thread is already in an apartment, and it is not
/// the one that was asked for. Named because it is the one outcome of
/// [`Apartment::enter`] that looks like a failure and is not.
const RPC_E_CHANGED_MODE: HRESULT = 0x80010106_u32 as HRESULT;

/// A failed `HRESULT`, carried as itself.
///
/// Kept as the raw code rather than turned into prose at the throw site: the
/// codes that matter to this backend are ones it *tests for* — an endpoint that
/// went away mid-stream, a format the device will not take — and an error that
/// has already become a sentence cannot be asked which one it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Error {
    code: HRESULT,
}

impl Error {
    #[inline]
    #[expect(dead_code, reason = "for the recovery paths that are still to come")]
    pub(super) fn code(self) -> HRESULT {
        self.code
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HRESULT 0x{:08x}", self.code as u32)
    }
}

impl core::error::Error for Error {}

/// Answer an `HRESULT`, which is the one thing every call below has in common.
///
/// `S_FALSE` counts as success, because it is: the calls here that can return it
/// mean "already so", and reading that as a fault would make entering an
/// apartment twice an error the second time.
#[inline]
pub(super) fn ok(hr: HRESULT) -> Result<(), Error> {
    if hr == S_OK || hr == S_FALSE {
        return Ok(());
    }

    Err(Error { code: hr })
}

/// The COM apartment this thread runs in, left on until the backend is done.
///
/// Multithreaded, which is what WASAPI wants and what a thread with no message
/// pump can honestly claim: a single-threaded apartment promises to dispatch
/// window messages, and the audio thread is precisely the thread that will never
/// do that.
pub(super) struct Apartment {
    /// Whether *this* is what put the thread in an apartment, and so whether it
    /// is this that has to take it back out. A host that had already chosen one
    /// keeps it — see `RPC_E_CHANGED_MODE`, which is not an error but is very
    /// much not ours to undo.
    owned: bool,
}

impl Apartment {
    pub(super) fn enter() -> Result<Self> {
        // SAFETY: No reserved pointer is wanted, which is what null means here.
        let hr = unsafe { CoInitializeEx(ptr::null(), COINIT_MULTITHREADED as u32) };

        if hr == RPC_E_CHANGED_MODE {
            tracing::debug!("Thread is already in a single-threaded apartment; leaving it there");
            return Ok(Self { owned: false });
        }

        ok(hr)?;
        Ok(Self { owned: true })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }

        // SAFETY: Balances exactly one successful `CoInitializeEx` above.
        unsafe {
            CoUninitialize();
        }
    }
}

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

/// Whether two interface identifiers are the same one.
///
/// Written out because `windows-sys` derives nothing on [`GUID`] but `Copy` and
/// `Default`, and a sub-format is compared by identity in exactly one place.
#[inline]
pub(super) fn same_guid(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}
