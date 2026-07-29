//! What a stored payload leaves out.
//!
//! Every application-level setting is a JSON envelope read with `#[serde(default)]`
//! on each field, so a key that is not there reads as the value livemix would
//! have used anyway. That makes the other half free: a field that *is* the
//! default has nothing to say, and writing it says it anyway — a stored
//! arrangement full of `"name": ""`, `"hidden": []` and `"maximized": false`,
//! one row per window, where the handful of things somebody actually changed is
//! what the row is for.
//!
//! It is also the difference between a raw payload that can be read by eye and
//! one that has to be searched. That page (`components::settings`'s raw page) is
//! the reason this rule is worth stating rather than applying by taste.
//!
//! **A skipped field must be defaulted on the way back in, and to the same
//! value.** [`is_default`] and `#[serde(default)]` are the two halves of that,
//! which is why they are written together. Where a field's default is not
//! `Default::default()` — a flag that ships on rather than off — the predicate
//! has to say so itself, beside the `#[serde(default = "…")]` that answers it.

/// Whether a value is the one a payload that never mentioned it would read as.
///
/// One predicate rather than `Option::is_none`, `Vec::is_empty`,
/// `std::ops::Not::not` and a closure per enum: those are four ways of asking
/// the same question, and a field spelled with the wrong one of them is a field
/// that quietly goes on being written.
pub(crate) fn is_default<T>(value: &T) -> bool
where
    T: Default + PartialEq,
{
    *value == T::default()
}
