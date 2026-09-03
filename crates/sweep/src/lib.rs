//! The two sweeps that look for something left dangling: a class the markup
//! writes that no rule styles, and a localized string with nothing on the other
//! side of the pair. Both are pure reading - they are handed the directories to
//! walk and report what they found, so that one body of code answers both
//! `cargo test -p web` and `cargo run -p tools -- check-classes`.
//!
//! Nothing here panics and nothing asserts. A sweep that cannot finish says so
//! as an error, because the caller that has somewhere to print it is the binary
//! and not this crate.
//!
//! Each walk carries a guard on how much it saw, and the guard is here rather
//! than in the callers: a scanner that has quietly stopped scanning finds
//! nothing wrong, which reads exactly like a pass.

mod classes;
mod l10n;
mod sources;

pub use self::classes::{Classes, check_classes};
pub use self::l10n::{Strings, asked_for, check_l10n, keys};
