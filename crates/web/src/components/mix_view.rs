//! What the mixer is showing, and whether it may be rearranged.
//!
//! None of this belongs to the model: it is how one browser is looking at the
//! model right now. It lives above the surface all the same, because it is
//! persisted like a setting, so the surface comes back the way it was left, and
//! because the mixer is not the only thing that has ever needed to read it.

use serde::{Deserialize, Serialize};
use yew::prelude::*;

/// Stored under the database's `mix` config key. Bumped only if the shape
/// changes incompatibly; an unrecognized version falls back to the defaults
/// rather than to a half-read setting.
///
/// Not bumped for `show_dcas`: a stored setting from before DCAs existed is
/// missing the field rather than saying something wrong with it, and `serde`'s
/// default fills it in as shown. A version bump would discard a working
/// arrangement to add a group that was not there to be hidden.
const MIX_VERSION: u32 = 1;

/// The page sizes offered, in the order they are offered. [`PAGE_ALL`] first,
/// because a surface small enough not to need paging is the normal case.
pub(crate) const PAGE_SIZES: &[usize] = &[PAGE_ALL, 4, 8, 12, 16, 24];

/// A page size meaning "however many there are".
pub(crate) const PAGE_ALL: usize = 0;

fn shown() -> bool {
    true
}

/// JSON envelope for [`MixConfig`].
#[derive(Debug, Serialize, Deserialize)]
struct StoredMix {
    version: u32,
    #[serde(default = "shown")]
    show_inputs: bool,
    #[serde(default = "shown")]
    show_outputs: bool,
    #[serde(default = "shown")]
    show_buses: bool,
    #[serde(default = "shown")]
    show_dcas: bool,
    #[serde(default)]
    page_size: usize,
}

/// Which groups of strips are on show, and how many of each at a time.
///
/// Every group is independent, so the surface can be narrowed to exactly the
/// strips being worked on rather than to one preset arrangement of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MixConfig {
    pub(crate) show_inputs: bool,
    pub(crate) show_outputs: bool,
    pub(crate) show_buses: bool,
    pub(crate) show_dcas: bool,
    /// How many strips one group shows at a time, or [`PAGE_ALL`] for all of
    /// them.
    pub(crate) page_size: usize,
}

impl Default for MixConfig {
    #[inline]
    fn default() -> Self {
        Self {
            // The ports on either side and the strip of every bus: the whole
            // signal path at a glance, without the routes inside each bus.
            show_inputs: true,
            show_outputs: true,
            show_buses: true,
            show_dcas: true,
            page_size: PAGE_ALL,
        }
    }
}

impl MixConfig {
    /// The configuration key these settings are stored under.
    pub(crate) const KEY: &'static str = "mix";

    /// Which strips are on show is the whole of what a session is for, so it is
    /// stored per session rather than once for the machine: two people on the
    /// same mixer are expected to be looking at different parts of it.
    pub(crate) const SCOPE: api::ConfigScope = api::ConfigScope::Session;

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub(crate) fn decode(payload: &str) -> Option<Self> {
        let stored: StoredMix = serde_json::from_str(payload).ok()?;

        if stored.version != MIX_VERSION {
            return None;
        }

        Some(Self {
            show_inputs: stored.show_inputs,
            show_outputs: stored.show_outputs,
            show_buses: stored.show_buses,
            show_dcas: stored.show_dcas,
            page_size: stored.page_size,
        })
    }

    pub(crate) fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&StoredMix {
            version: MIX_VERSION,
            show_inputs: self.show_inputs,
            show_outputs: self.show_outputs,
            show_buses: self.show_buses,
            show_dcas: self.show_dcas,
            page_size: self.page_size,
        })
    }

    /// How many strips fit on one page of a group of `total`, and how many
    /// pages that makes. One page always, so an empty group still has a page
    /// for its add slot to sit on.
    #[inline]
    pub(crate) fn pages(&self, total: usize) -> usize {
        if self.page_size == PAGE_ALL {
            return 1;
        }

        total.div_ceil(self.page_size).max(1)
    }

    /// The half-open range of a group's strips that page `page` shows.
    pub(crate) fn page_range(&self, page: usize, total: usize) -> (usize, usize) {
        if self.page_size == PAGE_ALL {
            return (0, total);
        }

        let start = (page * self.page_size).min(total);
        let end = (start + self.page_size).min(total);
        (start, end)
    }
}

/// The mixer's view state as everyone else sees it: the settings, whether the
/// surface is unlocked, and the two ways of changing either.
#[derive(Clone, PartialEq)]
pub(crate) struct MixView {
    config: MixConfig,
    editing: bool,
    set_config: Callback<MixConfig>,
    set_editing: Callback<bool>,
}

impl MixView {
    pub(crate) fn new(
        config: MixConfig,
        editing: bool,
        set_config: Callback<MixConfig>,
        set_editing: Callback<bool>,
    ) -> Self {
        Self {
            config,
            editing,
            set_config,
            set_editing,
        }
    }

    #[inline]
    pub(crate) fn config(&self) -> MixConfig {
        self.config
    }

    /// Whether the surface may be rearranged: strips added, removed and moved.
    ///
    /// Off by default, because every one of those actions is a mistake waiting
    /// to happen on a surface that is otherwise only ever mixed on.
    #[inline]
    pub(crate) fn editing(&self) -> bool {
        self.editing
    }

    #[inline]
    pub(crate) fn set_config(&self, config: MixConfig) {
        if self.config != config {
            self.set_config.emit(config);
        }
    }

    #[inline]
    pub(crate) fn set_editing(&self, editing: bool) {
        if self.editing != editing {
            self.set_editing.emit(editing);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MixConfig, PAGE_ALL};

    #[test]
    fn everything_is_one_page_until_a_size_is_chosen() {
        let config = MixConfig::default();

        assert_eq!(config.page_size, PAGE_ALL);
        assert_eq!(config.pages(0), 1, "an empty group still has its add slot");
        assert_eq!(config.pages(50), 1);
        assert_eq!(config.page_range(0, 50), (0, 50));
    }

    #[test]
    fn a_page_holds_its_size_and_the_last_one_holds_the_rest() {
        let config = MixConfig {
            page_size: 4,
            ..MixConfig::default()
        };

        assert_eq!(config.pages(9), 3);
        assert_eq!(config.page_range(0, 9), (0, 4));
        assert_eq!(config.page_range(2, 9), (8, 9));

        // A page past the end shows nothing rather than reaching past it, which
        // is what a group that has just lost its last strips leaves behind.
        assert_eq!(config.page_range(9, 9), (9, 9));
    }

    #[test]
    fn settings_survive_the_round_trip() {
        let config = MixConfig {
            show_inputs: false,
            show_outputs: true,
            show_buses: false,
            show_dcas: false,
            page_size: 8,
        };

        let payload = config.encode().expect("encodes");
        assert_eq!(MixConfig::decode(&payload), Some(config));
        assert_eq!(MixConfig::decode("{\"version\":999}"), None);
    }

    /// A setting stored before DCAs existed is missing the field rather than
    /// wrong about it, so it keeps the arrangement it had and shows the new
    /// group.
    #[test]
    fn a_setting_from_before_dcas_still_reads() {
        let payload = r#"{"version":1,"show_inputs":false,"show_buses":true,"page_size":4}"#;

        assert_eq!(
            MixConfig::decode(payload),
            Some(MixConfig {
                show_inputs: false,
                show_outputs: true,
                show_buses: true,
                show_dcas: true,
                page_size: 4,
            })
        );
    }
}
