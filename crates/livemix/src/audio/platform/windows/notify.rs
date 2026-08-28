//! Being told when the machine's audio devices change.
//!
//! The one interface livemix implements rather than calls: every other COM object
//! here belongs to Windows, where `IMMNotificationClient` has livemix write the
//! vtable and Windows call in, on a thread livemix does not own. Three
//! consequences make up this file.
//!
//! The object outlives the registration and only it knows when: Windows takes a
//! reference when it registers and gives it back when it unregisters, so the
//! object is freed by its own `Release` reaching zero. A callback in flight holds
//! its own reference, which is what makes unregistering safe.
//!
//! A callback must not touch anything the audio thread owns, since it runs
//! concurrently with a cycle. It does two atomic things — set a flag, ring the
//! doorbell — and everything that reads the change happens on the audio thread.
//!
//! And it must not block or fail: there is nothing to return a failure to, and a
//! slow callback stalls Windows' device plumbing for every process on the
//! machine. `S_OK`, always.

use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::{HANDLE, PROPERTYKEY, S_OK};
use windows_sys::Win32::System::Threading::SetEvent;
use windows_sys::core::{GUID, HRESULT, IUnknown_Vtbl, PCWSTR};

use super::com::{self, IMMDeviceEnumerator, Ptr};

/// `IMMNotificationClient`.
const IID: GUID = GUID::from_u128(0x7991eec9_7e89_4d85_8390_6c703cec60c0);

/// What a callback leaves behind for the audio thread to find.
#[derive(Default)]
pub(super) struct Changed {
    bits: AtomicU8,
}

/// What kind of change was noticed since the last look. See [`Changed`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Change {
    pub(super) endpoints: bool,
    pub(super) properties: bool,
}

impl Change {
    /// Whether anything at all was noticed.
    pub(super) fn any(self) -> bool {
        self.endpoints || self.properties
    }
}

impl Changed {
    const ENDPOINTS: u8 = 1;
    const PROPERTIES: u8 = 2;

    /// Take what has happened since it was last taken.
    pub(super) fn take(&self) -> Change {
        let bits = self.bits.swap(0, Ordering::AcqRel);

        Change {
            endpoints: bits & Self::ENDPOINTS != 0,
            properties: bits & Self::PROPERTIES != 0,
        }
    }

    fn mark(&self, bit: u8) {
        self.bits.fetch_or(bit, Ordering::Release);
    }
}

/// livemix's own COM object.
#[repr(C)]
struct Client {
    vtable: *const NotificationVtbl,
    references: AtomicU32,
    changed: Arc<Changed>,
    doorbell: HANDLE,
}

// SAFETY: Windows calls in on its own threads, so the object is shared across
// them by construction. Everything reachable through `&Client` is atomic or is
// itself `Sync`, and the handle is a kernel object the OS already serialises.
unsafe impl Sync for Client {}
// SAFETY: As above; nothing here is tied to the thread that made it.
unsafe impl Send for Client {}

/// The vtable livemix writes: `IUnknown` and then the five notifications, in the
/// order the interface declares them.
#[repr(C)]
struct NotificationVtbl {
    base: IUnknown_Vtbl,
    on_device_state_changed: unsafe extern "system" fn(*mut c_void, PCWSTR, u32) -> HRESULT,
    on_device_added: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    on_device_removed: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    on_default_device_changed: unsafe extern "system" fn(*mut c_void, i32, i32, PCWSTR) -> HRESULT,
    on_property_value_changed:
        unsafe extern "system" fn(*mut c_void, PCWSTR, PROPERTYKEY) -> HRESULT,
}

/// One table, shared by every instance, because it holds no state.
static VTABLE: NotificationVtbl = NotificationVtbl {
    base: IUnknown_Vtbl {
        QueryInterface: query_interface,
        AddRef: add_ref,
        Release: release,
    },
    on_device_state_changed: on_device_state_changed,
    on_device_added: on_device_added,
    on_device_removed: on_device_removed,
    on_default_device_changed: on_default_device_changed,
    on_property_value_changed: on_property_value_changed,
};

/// Recover the object from the pointer Windows called through.
///
/// # Safety
///
/// `this` must be a pointer to a live [`Client`], which is what every slot in
/// [`VTABLE`] is only ever reached with.
unsafe fn client<'a>(this: *mut c_void) -> &'a Client {
    // SAFETY: The caller promises a live `Client`, and the vtable pointer is its
    // first field, so the interface pointer and the object pointer are the same
    // address.
    unsafe { &*this.cast::<Client>() }
}

unsafe extern "system" fn query_interface(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    /// `E_POINTER`, for an output that is not somewhere to write.
    const E_POINTER: HRESULT = -2147467261;
    /// `E_NOINTERFACE`, the answer for anything not implemented here.
    const E_NOINTERFACE: HRESULT = -2147467262;
    /// `IUnknown`, which every COM object must answer to.
    const IID_UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);

    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }

    // SAFETY: Checked non-null just above.
    let wanted = unsafe { &*iid };

    if !com::same_guid(wanted, &IID) && !com::same_guid(wanted, &IID_UNKNOWN) {
        // **The output must be cleared on the way out.** A caller is entitled to
        // read it after a failure, and leaving whatever was there is how a
        // refused query turns into a call through a stale pointer.
        //
        // SAFETY: Checked non-null above.
        unsafe {
            *out = ptr::null_mut();
        }

        return E_NOINTERFACE;
    }

    // A reference is handed out, so one is counted: the caller will `Release` it.
    //
    // SAFETY: Reached through a live object, as the vtable guarantees.
    unsafe {
        add_ref(this);
        *out = this;
    }

    S_OK
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: Only ever called through the vtable of a live object.
    let client = unsafe { client(this) };
    client.references.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: As above.
    let client = unsafe { client(this) };

    // `Release` on an `AcqRel` so the drop below happens after every other
    // thread's use of the object, which is the ordinary refcount discipline and
    // the whole reason a callback in flight is safe while unregistering.
    let left = client.references.fetch_sub(1, Ordering::AcqRel) - 1;

    if left == 0 {
        // SAFETY: The last reference, so nothing else can reach the object, and
        // it was made by `Box::into_raw` in `Notifications::register`.
        drop(unsafe { Box::from_raw(this.cast::<Client>()) });
    }

    left
}

/// Every notification lands here: mark, ring, return.
///
/// # Safety
///
/// `this` must be a live [`Client`].
unsafe fn disturbed(this: *mut c_void, bit: u8) -> HRESULT {
    // SAFETY: The caller promises a live object.
    let client = unsafe { client(this) };

    client.changed.mark(bit);

    // Ordered after the flag, so a backend woken by this cannot look before the
    // reason to look is visible to it.
    //
    // SAFETY: A manual-reset event owned by the application, which outlives every
    // audio thread; see the field.
    unsafe {
        SetEvent(client.doorbell);
    }

    S_OK
}

unsafe extern "system" fn on_device_state_changed(this: *mut c_void, _: PCWSTR, _: u32) -> HRESULT {
    // SAFETY: Reached through the vtable of a live object.
    unsafe { disturbed(this, Changed::ENDPOINTS) }
}

unsafe extern "system" fn on_device_added(this: *mut c_void, _: PCWSTR) -> HRESULT {
    // SAFETY: As above.
    unsafe { disturbed(this, Changed::ENDPOINTS) }
}

unsafe extern "system" fn on_device_removed(this: *mut c_void, _: PCWSTR) -> HRESULT {
    // SAFETY: As above.
    unsafe { disturbed(this, Changed::ENDPOINTS) }
}

unsafe extern "system" fn on_default_device_changed(
    this: *mut c_void,
    _: i32,
    _: i32,
    _: PCWSTR,
) -> HRESULT {
    // The set is the same, but which of them the desk prefers as its clock is
    // not; see `AudioBackend::clock_candidates`.
    //
    // SAFETY: As above.
    unsafe { disturbed(this, Changed::ENDPOINTS) }
}

unsafe extern "system" fn on_property_value_changed(
    this: *mut c_void,
    _: PCWSTR,
    _: PROPERTYKEY,
) -> HRESULT {
    // A format changed under a running stream is one of these, and it is why this
    // is not ignored: an endpoint that is still there but is now mixing at
    // another rate is a stream that has to be reopened. See [`Change`] for why
    // it is told apart from an arrival.
    //
    // SAFETY: As above.
    unsafe { disturbed(this, Changed::PROPERTIES) }
}

/// A registration, unregistered when it goes.
pub(super) struct Notifications {
    enumerator: Ptr<IMMDeviceEnumerator>,
    client: *mut c_void,
    changed: Arc<Changed>,
}

impl Notifications {
    /// Ask Windows to report device changes, ringing `doorbell` for each.
    pub(super) fn register(
        enumerator: &Ptr<IMMDeviceEnumerator>,
        doorbell: HANDLE,
    ) -> Result<Self> {
        let changed = Arc::new(Changed::default());

        let client = Box::into_raw(Box::new(Client {
            vtable: &VTABLE,
            // One for the caller of this function; Windows takes its own when it
            // registers below.
            references: AtomicU32::new(1),
            changed: changed.clone(),
            doorbell,
        }))
        .cast::<c_void>();

        let enumerator = enumerator.clone();

        // SAFETY: A live enumerator, and an object whose first field is a vtable
        // beginning with `IUnknown` — which is the whole of what COM requires of
        // an interface pointer.
        let registered = unsafe {
            com::ok((enumerator.vtbl().register_endpoint_notification_callback)(
                enumerator.as_raw(),
                client,
            ))
        };

        if let Err(error) = registered {
            // Nothing took a reference, so this drops the object.
            //
            // SAFETY: Ours, and unreachable from anywhere else now.
            unsafe {
                release(client);
            }

            return Err(error).context("asking to be told when audio devices change");
        }

        Ok(Self {
            enumerator,
            client,
            changed,
        })
    }

    /// What the callbacks have left to be picked up.
    pub(super) fn changed(&self) -> &Arc<Changed> {
        &self.changed
    }
}

impl Drop for Notifications {
    fn drop(&mut self) {
        // SAFETY: The same enumerator and the same pointer that registered.
        let unregistered = unsafe {
            com::ok((self
                .enumerator
                .vtbl()
                .unregister_endpoint_notification_callback)(
                self.enumerator.as_raw(),
                self.client,
            ))
        };

        if let Err(error) = unregistered {
            // Reported and not acted on: the reference below is livemix's own,
            // and Windows keeps whatever it holds either way, so the object
            // outlives this rather than being freed underneath a callback.
            tracing::warn!("Could not stop listening for device changes: {error}");
        }

        // livemix's own reference, taken in `register`. The object is freed here
        // only if Windows has already given its own back.
        //
        // SAFETY: Ours since `register`, and nothing here reads it after this.
        unsafe {
            release(self.client);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU32;

    use windows_sys::Win32::Foundation::S_OK;
    use windows_sys::core::GUID;

    use super::{Changed, Client, IID, VTABLE, add_ref, query_interface, release};

    /// Build one exactly as `register` does, so the tests exercise the object
    /// Windows would be handed rather than a stand-in.
    fn client() -> (*mut core::ffi::c_void, Arc<Changed>) {
        let changed = Arc::new(Changed::default());

        let raw = Box::into_raw(Box::new(Client {
            vtable: &VTABLE,
            references: AtomicU32::new(1),
            changed: changed.clone(),
            // Never rung in these tests; a null handle would only be reached by
            // `disturbed`, which none of them call.
            doorbell: ptr::null_mut(),
        }))
        .cast::<core::ffi::c_void>();

        (raw, changed)
    }

    /// **The refcount is what frees the object, and nothing else does.** Getting
    /// this wrong is either a leak or a use-after-free inside Windows' own
    /// plumbing, and neither shows up at compile time.
    #[test]
    fn the_last_release_is_what_frees_it() {
        let (raw, _changed) = client();

        // SAFETY: A live object built above, reached the way the vtable does.
        unsafe {
            assert_eq!(add_ref(raw), 2);
            assert_eq!(add_ref(raw), 3);
            assert_eq!(release(raw), 2);
            assert_eq!(release(raw), 1);
            // The last one frees it, so nothing may touch `raw` after this.
            assert_eq!(release(raw), 0);
        }
    }

    /// A query for an interface this object has answers with the object and
    /// counts the reference it just handed out.
    #[test]
    fn a_supported_interface_is_answered_and_counted() {
        let (raw, _changed) = client();
        let mut out = ptr::null_mut();

        // SAFETY: A live object, and a real output pointer.
        unsafe {
            assert_eq!(query_interface(raw, &IID, &mut out), S_OK);
            assert_eq!(out, raw, "the object should answer with itself");

            // One for the query above, one for the reference `client` started
            // with — so two releases to free it.
            assert_eq!(release(raw), 1);
            assert_eq!(release(raw), 0);
        }
    }

    /// **A refused query must clear the output.** A caller is entitled to read it
    /// afterwards, and leaving whatever happened to be there is how a refusal
    /// turns into a call through a stale pointer.
    #[test]
    fn a_refused_query_clears_what_it_would_have_written() {
        let (raw, _changed) = client();

        // Deliberately not null to begin with, which is the case that catches it.
        let mut out = raw;
        let unwanted = GUID::from_u128(0xdead_beef_dead_beef_dead_beef_dead_beef);

        // SAFETY: A live object, and a real output pointer.
        unsafe {
            assert_ne!(query_interface(raw, &unwanted, &mut out), S_OK);
            assert!(out.is_null(), "a refused query left a pointer behind");

            // And it counted nothing, so one release is still all it takes.
            assert_eq!(release(raw), 0);
        }
    }

    /// **The whole callback path, called the way Windows calls it.**
    #[test]
    fn a_notification_marks_the_flag_and_rings_the_doorbell() {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{
            CreateEventW, ResetEvent, WaitForSingleObject,
        };

        // SAFETY: A nameless, manual-reset, initially-clear event: the same shape
        // `crate::wake` makes, which is what this stands in for.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        assert!(!event.is_null(), "could not make an event to be rung");

        let changed = Arc::new(Changed::default());

        let raw = Box::into_raw(Box::new(Client {
            vtable: &VTABLE,
            references: AtomicU32::new(1),
            changed: changed.clone(),
            doorbell: event,
        }))
        .cast::<core::ffi::c_void>();

        // Every slot, because each is a separate function pointer and any one of
        // them could be the one wired wrongly.
        let calls: [&dyn Fn(); 5] = [
            &|| {
                // SAFETY: A live object, reached through its own vtable.
                unsafe { (VTABLE.on_device_added)(raw, ptr::null()) };
            },
            &|| {
                // SAFETY: As above.
                unsafe { (VTABLE.on_device_removed)(raw, ptr::null()) };
            },
            &|| {
                // SAFETY: As above.
                unsafe { (VTABLE.on_device_state_changed)(raw, ptr::null(), 1) };
            },
            &|| {
                // SAFETY: As above.
                unsafe { (VTABLE.on_default_device_changed)(raw, 0, 0, ptr::null()) };
            },
            &|| {
                // SAFETY: As above. A zeroed key is never read by the slot.
                unsafe {
                    (VTABLE.on_property_value_changed)(raw, ptr::null(), core::mem::zeroed())
                };
            },
        ];

        // Which kind each slot is: the first four move the set of endpoints,
        // the last is a property of one.
        let kinds = [true, true, true, true, false];

        for (at, (call, endpoints)) in calls.iter().zip(kinds).enumerate() {
            assert!(
                !changed.take().any(),
                "slot {at} began with the flag already set"
            );

            // SAFETY: The event is ours and live for this test.
            unsafe {
                ResetEvent(event);
            }

            call();

            let change = changed.take();
            assert!(change.any(), "slot {at} did not mark the flag");
            assert_eq!(
                change.endpoints, endpoints,
                "slot {at} marked the wrong kind"
            );
            assert_eq!(
                change.properties, !endpoints,
                "slot {at} marked the wrong kind"
            );

            // Rung, and rung *without waiting*: a zero timeout is a test of the
            // state rather than a wait for it.
            //
            // SAFETY: A live event handle.
            let signalled = unsafe { WaitForSingleObject(event, 0) };
            assert_eq!(
                signalled, WAIT_OBJECT_0,
                "slot {at} did not ring the doorbell"
            );
        }

        // SAFETY: The only reference, so this frees it.
        unsafe {
            assert_eq!(release(raw), 0);
        }
    }

    /// The flag is cleared by the take that reports it, so one change is one
    /// pass rather than a pass every time it is asked about.
    #[test]
    fn a_change_is_reported_once() {
        let changed = Changed::default();

        assert!(!changed.take().any());

        changed.mark(Changed::ENDPOINTS);
        changed.mark(Changed::PROPERTIES);

        let both = changed.take();
        assert!(
            both.endpoints && both.properties,
            "both kinds should be reported together"
        );
        assert!(!changed.take().any());
    }
}
