//! `getifaddrs`, which is the only way to ask and has no answer in `std`. The
//! alternative was a dependency to make one call.

use std::borrow::ToOwned;
use std::ffi::CStr;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::vec::Vec;

use super::Interface;

/// Every address this machine currently has, on interfaces that are up.
pub fn interfaces() -> Vec<Interface> {
    let mut out = Vec::new();
    let mut head = ptr::null_mut();

    // SAFETY: `getifaddrs` writes a list head we own on success and nothing on
    // failure, and every pointer walked below is checked before it is read.
    unsafe {
        if libc::getifaddrs(&mut head) != 0 {
            return out;
        }

        let mut current = head;

        while !current.is_null() {
            let entry = &*current;
            current = entry.ifa_next;

            if entry.ifa_addr.is_null() || entry.ifa_name.is_null() {
                continue;
            }

            if entry.ifa_flags & libc::IFF_UP as u32 == 0 {
                continue;
            }

            let Some(address) = address_of(entry.ifa_addr) else {
                continue;
            };

            let Ok(name) = CStr::from_ptr(entry.ifa_name).to_str() else {
                continue;
            };

            out.push(Interface {
                name: name.to_owned(),
                address,
            });
        }

        libc::freeifaddrs(head);
    }

    out
}

/// The address a `sockaddr` carries, if it is one of the two families that can
/// be listened on.
///
/// `getifaddrs` also reports link-layer addresses (the interface's hardware
/// address, under `AF_PACKET`), which share this list and are not addresses
/// anything binds to.
///
/// # Safety
///
/// `addr` must be a valid `sockaddr` as `getifaddrs` reports one, whose family
/// says how much of it there is to read.
unsafe fn address_of(addr: *const libc::sockaddr) -> Option<IpAddr> {
    // Read unaligned throughout: the family is read out of a `sockaddr` and the
    // rest out of the larger structure it is the head of, which is only
    // guaranteed to be aligned for the smaller one.
    let family = unsafe { ptr::read_unaligned(addr) }.sa_family;

    match family as libc::c_int {
        libc::AF_INET => {
            let addr = unsafe { ptr::read_unaligned(addr.cast::<libc::sockaddr_in>()) };
            // `s_addr` is in network byte order, which is the order
            // `Ipv4Addr::from` wants the octets in.
            Some(IpAddr::V4(Ipv4Addr::from(
                addr.sin_addr.s_addr.to_ne_bytes(),
            )))
        }
        libc::AF_INET6 => {
            let addr = unsafe { ptr::read_unaligned(addr.cast::<libc::sockaddr_in6>()) };
            let ip = Ipv6Addr::from(addr.sin6_addr.s6_addr);

            // See the note about link-local above. `is_unicast_link_local` is
            // still unstable, so the prefix is tested directly.
            if ip.segments()[0] & 0xffc0 == 0xfe80 {
                return None;
            }

            Some(IpAddr::V6(ip))
        }
        _ => None,
    }
}
