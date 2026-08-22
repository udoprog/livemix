//! Whether the desk is read in the dark or in daylight.
//!
//! The palette itself is `style/_theme.scss`: two sets of custom properties, the
//! second under `:root[data-theme='light']`. All that is left here is which of
//! them is in force, and writing the attribute that says so.
//!
//! **Stored against the session**, like the layout and like which strips a mixer
//! is showing. Two people on one livemix are looking at one mixer from two
//! screens and only one of them may be in a dark room, which is exactly the
//! question a session answers; a machine-wide setting would be one person
//! turning the lights on for everybody.
//!
//! **Written onto the root element**, not the body: the browser has the ground
//! before the first paint, so switching does not flash the other desk on the way
//! past.

use api::ValueExt;
use musli::{Decode, Encode};
use wasm_bindgen::JsCast;

use crate::stored::is_default;

/// Bumped when a stored payload would be read wrongly rather than merely
/// incompletely.
const VERSION: u32 = 1;

/// The attribute the stylesheet reads, and the one value it looks for.
const ATTRIBUTE: &str = "data-theme";
const LIGHT: &str = "light";

/// Which desk this browser is looking at.
///
/// Two answers rather than a switch, and a named enum rather than a bool: a
/// third is a palette away (`style/_theme.scss` takes one call), and `theme =
/// true` would say nothing about which of them it meant.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum Theme {
    /// What livemix has always been, and still is unless somebody says
    /// otherwise: the palette every colour on the desk was picked against.
    #[default]
    #[musli(Text, name = "dark")]
    Dark,
    #[musli(Text, name = "light")]
    Light,
}

impl Theme {
    /// The message key this answer is named by on the page that switches it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Theme::Dark => "theme-dark",
            Theme::Light => "theme-light",
        }
    }

    /// What a browser test presses this answer by; see `Choice::key`.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }

    pub(crate) const ALL: [Self; 2] = [Theme::Dark, Theme::Light];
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
///
/// A struct around one field, like every other settings envelope here: the
/// version is what lets a second decision be added later without the first one
/// being read wrongly on the way.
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
///
/// The default one is the *absence* of the attribute rather than
/// `data-theme="dark"`, so a page whose stylesheet has loaded and whose settings
/// have not is already the desk it ships as. Written every time it is read back
/// rather than diffed here: setting an attribute to what it already says costs
/// nothing and is one fewer thing that can come to disagree with the model.
pub(crate) fn apply(theme: Theme) {
    let Some(root) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element())
        .and_then(|root| root.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };

    match theme {
        Theme::Dark => {
            _ = root.remove_attribute(ATTRIBUTE);
        }
        Theme::Light => {
            _ = root.set_attribute(ATTRIBUTE, LIGHT);
        }
    }
}
