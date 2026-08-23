use super::Interface;

/// Straight through to `getifaddrs`, which `system` already wraps for the same
/// reason everything else in that crate exists.
pub(crate) fn interfaces() -> Vec<Interface> {
    system::interfaces()
        .into_iter()
        .map(|interface| Interface {
            name: interface.name,
            address: interface.address,
        })
        .collect()
}
