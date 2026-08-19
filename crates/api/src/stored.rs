//! What a stored payload leaves out.

/// Whether a value is the one a payload that never mentioned it would read as.
///
/// Every application-level setting is a JSON envelope read with
/// `#[musli(default)]` on each field, so a key that is not there reads as the
/// value livemix would have used anyway. That makes the other half free: a field
/// that *is* the default has nothing to say, and writing it says it anyway — a
/// stored arrangement full of `"name": ""`, `"hidden": []` and
/// `"maximized": false`, one row per window, where the handful of things
/// somebody actually changed is what the row is for.
///
/// **A skipped field must be defaulted on the way back in, and to the same
/// value.** `#[musli(skip_encoding_if = is_default)]` and `#[musli(default)]`
/// are the two halves of that, which is why they are written together on the one
/// field. Where a field's default is not
/// `Default::default()` (a flag that ships on rather than off), the predicate
/// has to say so itself, beside the `#[musli(default = …)]` that answers it.
///
/// One predicate rather than `Option::is_none`, `Vec::is_empty`,
/// `std::ops::Not::not` and a closure per enum: those are four ways of asking
/// the same question, and a field spelled with the wrong one of them is a field
/// that quietly goes on being written. It lives here rather than beside the
/// envelopes in the web crate because three of them are here — the settings the
/// server acts on as well as draws — and two copies of the one predicate is the
/// very thing having one is for.
pub fn is_default<T>(value: &T) -> bool
where
    T: Default + PartialEq,
{
    *value == T::default()
}
