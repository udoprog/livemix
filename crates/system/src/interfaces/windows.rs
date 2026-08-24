use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::slice;
use std::string::String;
use std::vec;
use std::vec::Vec;

use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    IP_ADAPTER_ADDRESSES_LH,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;

use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
};
use windows_sys::core::PWSTR;

/// How many times the table is asked for before giving up.
///
/// **The size is a race, not an answer.** `GetAdaptersAddresses` reports how much
/// it needs and then the caller allocates that much and asks again — by which
/// time an interface may have arrived and the answer grown. Twice is the usual
/// advice and a third is free insurance; a machine whose adapter table changes
/// three times inside one call is one this can give up on, because the answer is
/// a list of suggestions.
const ATTEMPTS: usize = 3;

/// A first guess at the table's size, so the common case is one call rather than
/// two. 16 KiB covers a machine with a good handful of adapters.
const INITIAL: usize = 16 * 1024;

pub fn interfaces() -> Vec<super::Interface> {
    let Some(buffer) = adapters() else {
        return Vec::new();
    };

    let mut out = Vec::new();

    // SAFETY: `adapters` returns a buffer the API filled and reported success
    // for, so the list is well formed and every `Next` is either null or points
    // inside it.
    unsafe {
        let mut adapter = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();

        while !adapter.is_null() {
            let entry = &*adapter;
            adapter = entry.Next;

            // Down, disconnected, or a tunnel that has not come up. An address
            // that cannot be bound is not a choice to offer.
            if entry.OperStatus != IfOperStatusUp {
                continue;
            }

            // The name a person recognises — "Ethernet", "Wi-Fi" — rather than
            // `AdapterName`, which is the adapter's GUID and means nothing to
            // anybody reading a settings page.
            let name = wide_to_string(entry.FriendlyName);
            let mut unicast = entry.FirstUnicastAddress;

            while !unicast.is_null() {
                let address = &*unicast;
                unicast = address.Next;

                let Some(address) = socket_address(address.Address.lpSockaddr.cast()) else {
                    continue;
                };

                // See the module doc: a link-local address means one thing on
                // this link and another on the next, so storing one is storing
                // an address that stops being true when the machine moves.
                if let IpAddr::V6(v6) = address
                    && (v6.is_unicast_link_local() || v6.is_unspecified())
                {
                    continue;
                }

                out.push(super::Interface {
                    name: name.clone(),
                    address,
                });
            }
        }
    }

    out
}

/// Ask for the adapter table, growing the buffer until it fits.
fn adapters() -> Option<Vec<u8>> {
    let mut size = INITIAL as u32;

    for _ in 0..ATTEMPTS {
        // Zeroed rather than uninitialized: the API writes a linked list whose
        // pointers are read back below, and a short write followed by a read
        // through whatever was already in the allocation is not a fault this
        // should be arranging for.
        let mut buffer = vec![0u8; size as usize];

        // SAFETY: The buffer is at least `size` bytes and stays put for the
        // call, which is the whole of what the API asks.
        let result = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                // Only unicast addresses are wanted; the rest of the table is
                // work the kernel would do for nobody.
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER,
                ptr::null(),
                buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
                &mut size,
            )
        };

        match result {
            NO_ERROR => return Some(buffer),
            // `size` now holds what it actually wanted, so the next pass asks
            // for that.
            ERROR_BUFFER_OVERFLOW => continue,
            error => {
                tracing::debug!(error, "Could not read the adapter table");
                return None;
            }
        }
    }

    tracing::debug!("Adapter table kept growing while it was being read");
    None
}

/// Read one address out of the socket address the table points at.
///
/// # Safety
///
/// `raw` must be null, or point at a `sockaddr` whose family says which of the
/// two layouts follows.
unsafe fn socket_address(raw: *const u16) -> Option<IpAddr> {
    if raw.is_null() {
        return None;
    }

    // The family is the first field of every `sockaddr`, whichever one this is,
    // which is what makes reading it before knowing the layout sound.
    //
    // SAFETY: The caller promises a live `sockaddr`.
    let family = unsafe { ptr::read_unaligned(raw) };

    match family {
        // SAFETY: The family says this is the layout that follows.
        AF_INET => unsafe {
            let addr = ptr::read_unaligned(raw.cast::<SOCKADDR_IN>());
            Some(IpAddr::V4(Ipv4Addr::from(
                addr.sin_addr.S_un.S_addr.to_ne_bytes(),
            )))
        },
        // SAFETY: As above.
        AF_INET6 => unsafe {
            let addr = ptr::read_unaligned(raw.cast::<SOCKADDR_IN6>());
            Some(IpAddr::V6(Ipv6Addr::from(addr.sin6_addr.u.Byte)))
        },
        _ => None,
    }
}

/// Copy a null-terminated wide string out of Windows and into a `String`.
///
/// Lossy for the same reason the endpoint names in the audio backend are: this
/// is a label to read, and an adapter somebody renamed to something Windows
/// permits and Rust does not should appear in the list with a replacement
/// character in it rather than not appear.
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

    // SAFETY: `len` units before the terminator, all inside the string the
    // caller promised.
    String::from_utf16_lossy(unsafe { slice::from_raw_parts(raw, len) })
}
