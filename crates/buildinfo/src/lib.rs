//! Which build of livemix this is, for `--version` to say.
//!
//! A crate version cannot tell one build of a working tree from another, and
//! telling them apart is the whole question somebody is asking when they run
//! `--version` on a desk that is misbehaving.

/// The commit this was built from, empty where there was no repository to read.
const COMMIT: &str = env!("LIVEMIX_COMMIT");

/// Whether tracked files differed from [`COMMIT`] when this was built.
const MODIFIED: &str = env!("LIVEMIX_MODIFIED");

/// What `--version` says after the binary's name.
///
/// `crate_version` is the caller's own, so each binary reports the version it
/// was built with rather than this crate's, and the two cannot drift apart if
/// one of them is ever given a version of its own.
pub fn describe(crate_version: &str) -> String {
    compose(crate_version, COMMIT, MODIFIED == "1")
}

/// Compose the reading from the three facts it is made of. Apart from
/// [`describe`] so the tests reach every case rather than whichever one the
/// build running them happens to be in.
fn compose(crate_version: &str, commit: &str, modified: bool) -> String {
    if commit.is_empty() {
        return format!("{crate_version} (commit unknown)");
    }

    match modified {
        true => format!("{crate_version} ({commit}, modified)"),
        false => format!("{crate_version} ({commit})"),
    }
}

#[cfg(test)]
mod tests {
    use super::compose;

    /// **A build of a clean tree is the commit it names.**
    #[test]
    fn a_clean_build_reads_as_its_commit() {
        assert_eq!(
            compose("0.0.0", "aada6bdf5345", false),
            "0.0.0 (aada6bdf5345)"
        );
    }

    /// **A modified tree says so**, which is most of what the flag is for: it
    /// is the ordinary state while developing, and the commit on its own would
    /// claim the build IS that commit when it is that commit plus whatever has
    /// not been committed.
    #[test]
    fn a_modified_tree_says_so() {
        assert_eq!(
            compose("0.0.0", "aada6bdf5345", true),
            "0.0.0 (aada6bdf5345, modified)"
        );
    }

    /// **No repository is answered in words rather than with a blank.** A build
    /// from a tarball has no commit to read, and leaving the space empty would
    /// read as a clean build of a commit nobody wrote down instead of as no
    /// answer at all.
    #[test]
    fn no_repository_says_so() {
        assert_eq!(compose("0.0.0", "", false), "0.0.0 (commit unknown)");
    }

    /// **And nothing can be modified away from a commit that is not there**, so
    /// the marker never appears with no commit to attach it to however the
    /// facts arrive.
    #[test]
    fn no_repository_never_reads_as_modified() {
        assert_eq!(compose("0.0.0", "", true), "0.0.0 (commit unknown)");
    }

    /// **The caller's version is the one reported**, since each binary passes
    /// its own.
    #[test]
    fn the_callers_version_is_the_one_reported() {
        assert_eq!(
            compose("1.2.3", "abcdef123456", false),
            "1.2.3 (abcdef123456)"
        );
    }
}
