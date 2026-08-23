use super::Interface;

/// Nothing, which is what "cannot ask" already looks like to a caller. See the
/// module doc: this list is suggestions, and an empty one is a valid answer
/// rather than a failure to give one.
pub(crate) fn interfaces() -> Vec<Interface> {
    Vec::new()
}
