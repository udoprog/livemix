//! The sweeps that look for something dangling or off. One reads both ways:
//! a localized string the code asks for that the catalog does not define and
//! one the catalog defines that nothing asks for. A third reads one way only: a
//! test id two different files write. The stylesheet sweeps look for a legacy
//! colour call handed a custom property, an `!important` outside the
//! reduced-motion block and a selector ruled twice in one file. All are pure
//! reading - they are handed the directories to walk and report what they
//! found, so that one body of code answers both `cargo test -p web` and
//! `cargo run -p tools -- check-...`. (Which classes are written and styled is
//! `crates/web/tests/style_classes.rs`, on plinth.)
//!
//! Nothing here panics and nothing asserts. A sweep that cannot finish says so
//! as an error, because the caller that has somewhere to print it is the binary
//! and not this crate.
//!
//! Each walk carries a guard on how much it saw, and the guard is here rather
//! than in the callers: a scanner that has quietly stopped scanning finds
//! nothing wrong, which reads exactly like a pass.

mod colours;
mod duplicates;
mod important;
mod l10n;
mod sources;
mod style;
mod test_ids;

pub use self::colours::{Colours, check_colours};
pub use self::duplicates::{Duplicates, check_duplicates};
pub use self::important::{Importance, check_importance};
pub use self::l10n::{Strings, asked_for, check_l10n};
pub use self::test_ids::{TestIds, check_test_ids};

mod panic_ban;
pub use self::panic_ban::{check_panics, check_panics_at_least};
