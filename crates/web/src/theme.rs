//! Whether the desk is read in the dark or in daylight.

use api::ValueExt;
use musli::{Decode, Encode};
use wasm_bindgen::JsCast;

use crate::stored::is_default;

/// Bumped when a stored payload would be read wrongly rather than merely
/// incompletely.
const VERSION: u32 = 1;

/// The attribute the stylesheet reads, and the values it looks for.
const ATTRIBUTE: &str = "data-theme";
const DARK: &str = "dark";
const LIGHT: &str = "light";

/// Which desk this browser is looking at. `Default` leaves the attribute off
/// entirely, so the stylesheet falls through to `prefers-color-scheme` — a
/// browser or OS answer rather than one livemix stores an opinion about.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum Theme {
    #[default]
    #[musli(Text, name = "default")]
    Default,
    #[musli(Text, name = "dark")]
    Dark,
    #[musli(Text, name = "light")]
    Light,
}

impl Theme {
    /// The message key this answer is named by on the page that switches it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Theme::Default => "theme-default",
            Theme::Dark => "theme-dark",
            Theme::Light => "theme-light",
        }
    }

    /// What a browser test presses this answer by; see `Choice::key`.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Theme::Default => "default",
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }

    pub(crate) const ALL: [Self; 3] = [Theme::Default, Theme::Dark, Theme::Light];
}

/// JSON envelope, kebab-case like every other settings payload livemix stores.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    theme: Theme,
}

/// What the desk looks like, as one stored row.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThemeConfig {
    pub(crate) theme: Theme,
}

impl ThemeConfig {
    pub(crate) const KEY: api::ConfigKey = api::ConfigField::Theme.key();

    /// The session's, for the reason the layout beside it is: which desk a
    /// screen is reading is one person's answer.
    pub(crate) const SCOPE: api::ConfigScope = api::ConfigScope::Session;

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub(crate) fn decode(value: &api::Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            theme: stored.theme,
        })
    }

    pub(crate) fn encode(&self) -> Option<api::Value> {
        api::value_of(&Stored {
            version: VERSION,
            theme: self.theme,
        })
    }
}

/// Put the desk in force.
pub(crate) fn apply(theme: Theme) {
    let Some(root) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element())
        .and_then(|root| root.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };

    match theme {
        Theme::Default => {
            _ = root.remove_attribute(ATTRIBUTE);
        }
        Theme::Dark => {
            _ = root.set_attribute(ATTRIBUTE, DARK);
        }
        Theme::Light => {
            _ = root.set_attribute(ATTRIBUTE, LIGHT);
        }
    }
}
