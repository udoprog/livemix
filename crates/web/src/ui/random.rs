/// A 64-bit number nothing else is expected to have drawn.
///
/// The browser's own generator rather than `rand`, which in a wasm build means
/// arranging a `getrandom` backend to arrive at the same numbers.
///
/// This is what every identifier a browser makes up for itself is drawn from —
/// a window's, a mixer's — and it is one function rather than one per caller
/// because both are answering the same question: a session is looked at from
/// more than one screen, so an identifier picked as one past the highest is two
/// browsers choosing the same number at the same moment and each taking the
/// other's stored row for its own.
pub(crate) fn random_u64() -> u64 {
    // Two draws: `Math.random` yields a double, whose mantissa is 53 bits.
    let hi = (js_sys::Math::random() * (1u64 << 32) as f64) as u64;
    let lo = (js_sys::Math::random() * (1u64 << 32) as f64) as u64;
    (hi << 32) | lo
}
