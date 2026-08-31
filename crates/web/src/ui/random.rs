/// A 64-bit number nothing else is expected to have drawn.
pub(crate) fn random_u64() -> u64 {
    let hi = (js_sys::Math::random() * (1u64 << 32) as f64) as u64;
    let lo = (js_sys::Math::random() * (1u64 << 32) as f64) as u64;
    (hi << 32) | lo
}
