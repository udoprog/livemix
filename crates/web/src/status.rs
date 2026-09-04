//! What the status bar along the top of the desk is showing.

use std::collections::BTreeSet;

use api::ValueExt;
use musli::{Decode, Encode};

use crate::stored::is_default;

/// Bumped when a stored payload would be read wrongly rather than merely
/// incompletely.
const VERSION: u32 = 1;

/// One thing the status bar can be told to stop showing. The windows menu and
/// the error mark are not on the list on purpose: a menu nothing can reach and
/// a fault nobody is told about are both worse than a crowded bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum StatusItem {
    Connection,
    Clock,
    Dsp,
    Transport,
    Solo,
    Session,
    Language,
}

impl StatusItem {
    /// In the order they stand in the bar, which is the order the page that
    /// switches them lists them in.
    pub(crate) const ALL: [Self; 7] = [
        Self::Connection,
        Self::Clock,
        Self::Dsp,
        Self::Transport,
        Self::Solo,
        Self::Session,
        Self::Language,
    ];

    /// The message this item is named by where it is switched on and off.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Connection => "status-connection",
            Self::Clock => "status-clock",
            Self::Dsp => "status-dsp",
            Self::Transport => "status-transport",
            Self::Solo => "status-solo",
            Self::Session => "status-session",
            Self::Language => "status-language",
        }
    }

    /// What that row says the item is for, which is the same thing the item's
    /// own title says in the bar, said to somebody deciding whether to keep it.
    pub(crate) fn hint(self) -> &'static str {
        match self {
            Self::Connection => "status-connection-hint",
            Self::Clock => "status-clock-hint",
            Self::Dsp => "status-dsp-hint",
            Self::Transport => "status-transport-hint",
            Self::Solo => "status-solo-hint",
            Self::Session => "status-session-hint",
            Self::Language => "status-language-hint",
        }
    }

    /// What a browser test presses this item's switch by.
    pub(crate) fn test(self) -> &'static str {
        match self {
            Self::Connection => "status-connection",
            Self::Clock => "status-clock",
            Self::Dsp => "status-dsp",
            Self::Transport => "status-transport",
            Self::Solo => "status-solo",
            Self::Session => "status-session",
            Self::Language => "status-language",
        }
    }
}

/// JSON envelope, kebab-case like every other settings payload livemix stores.
/// What is written down is what is *hidden*: a bar nobody has edited stores
/// nothing, and an item this build grows later is shown until somebody says
/// otherwise.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    hidden: Vec<StatusItem>,
}

/// Which of the status bar's items this screen is showing.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct StatusConfig {
    hidden: BTreeSet<StatusItem>,
}

impl StatusConfig {
    pub(crate) const KEY: api::ConfigKey = api::ConfigField::StatusBar.key();

    /// The session's, for the reason the theme beside it is: what one screen
    /// has room for is one person's answer, not the desk's.
    pub(crate) const SCOPE: api::ConfigScope = api::ConfigScope::Session;

    /// Whether the bar is showing `item`.
    pub(crate) fn shows(&self, item: StatusItem) -> bool {
        !self.hidden.contains(&item)
    }

    /// The same bar with `item` shown or not, which is what the switch on the
    /// layout page stores.
    pub(crate) fn showing(&self, item: StatusItem, shown: bool) -> Self {
        let mut hidden = self.hidden.clone();

        if shown {
            hidden.remove(&item);
        } else {
            hidden.insert(item);
        }

        Self { hidden }
    }

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub(crate) fn decode(value: &api::Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            hidden: stored.hidden.into_iter().collect(),
        })
    }

    pub(crate) fn encode(&self) -> Option<api::Value> {
        api::value_of(&Stored {
            version: VERSION,
            hidden: self.hidden.iter().copied().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{StatusConfig, StatusItem};

    /// **A bar nobody has edited shows everything**, which is what makes the
    /// stored row optional rather than something every screen has to write
    /// before it can draw a toolbar.
    #[test]
    fn nothing_stored_shows_every_item() {
        let config = StatusConfig::default();

        for item in StatusItem::ALL {
            assert!(config.shows(item));
        }
    }

    /// And an item put away survives the round trip, while the rest stay.
    #[test]
    fn what_is_put_away_is_what_comes_back() {
        let config = StatusConfig::default().showing(StatusItem::Clock, false);

        let payload = config.encode().expect("a bar encodes");
        let read = StatusConfig::decode(&payload).expect("and reads back");

        assert!(!read.shows(StatusItem::Clock));
        assert!(read.shows(StatusItem::Dsp));
        assert_eq!(read, config);
    }
}
