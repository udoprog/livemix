//! Whether a key press is the application's to act on.

use wasm_bindgen::JsCast;
use web_sys::{Element, EventTarget, HtmlElement};

/// Whether the press landed in something that has the keyboard on purpose.
///
/// A document-level listener sees every key the page sees, so it has to stand
/// down for more than fields being typed into: a custom control carrying
/// `tabindex` and a widget role — the fader's `role="slider"` — holds the
/// keyboard exactly as an input does, and its own handler has already had the
/// key by the time the event reaches the document.
pub(crate) fn is_typing(target: Option<EventTarget>) -> bool {
    let Some(element) = target.and_then(|target| target.dyn_into::<Element>().ok()) else {
        return false;
    };

    holds_keyboard(
        element.tag_name().as_str(),
        element
            .dyn_ref::<HtmlElement>()
            .is_some_and(|element| element.is_content_editable()),
        element.get_attribute("role").as_deref(),
    )
}

/// The roles that say a control has the keyboard on purpose: a slider takes
/// its arrows and its ends, and an application takes whatever it likes - the
/// virtual instrument's keyboard, where the letters are notes.
const HOLDS: [&str; 2] = ["slider", "application"];

/// The rule for the answers the DOM gives, apart from the DOM: a field is
/// typing, so is editable text, and so is a widget role that takes the
/// keyboard.
fn holds_keyboard(tag: &str, editable: bool, role: Option<&str>) -> bool {
    matches!(tag, "INPUT" | "TEXTAREA" | "SELECT")
        || editable
        || role.is_some_and(|role| HOLDS.contains(&role))
}

#[cfg(test)]
mod tests {
    use super::holds_keyboard;

    /// **A field still holds the keyboard**, whichever way it is spelled.
    #[test]
    fn a_field_holds_the_keyboard() {
        for tag in ["INPUT", "TEXTAREA", "SELECT"] {
            assert!(holds_keyboard(tag, false, None), "{tag} does not");
        }

        assert!(holds_keyboard("DIV", true, None), "editable text does not");
    }

    /// **And so does a custom control with a widget role.** `Home` and `End`
    /// on a focused fader belong to the fader, whose own handler takes the key
    /// before the event reaches the document; the transport's listener must
    /// not answer for it as well. The role is what is read and the element is
    /// not, which is what lets `<fader>` and `<slider>` both be answered for
    /// without either being named here.
    #[test]
    fn a_focused_slider_holds_the_keyboard() {
        assert!(holds_keyboard("FADER", false, Some("slider")));
        assert!(holds_keyboard("SLIDER", false, Some("slider")));
    }

    /// **And so does a surface that answers for every letter.** The virtual
    /// instrument's keyboard plays `A` through `L` and moves its octave on
    /// `Z` and `X`, so a document listener answering for any of them would
    /// take a key out of a note.
    #[test]
    fn a_focused_application_holds_the_keyboard() {
        assert!(holds_keyboard("DIV", false, Some("application")));
    }

    /// **Nothing else does.** A custom element carrying no widget role is not
    /// holding the keyboard on purpose, and a document-level listener keeps
    /// its keys while the press is on it.
    #[test]
    fn the_page_around_the_typing_does_not() {
        assert!(!holds_keyboard("DIV", false, None));
        assert!(!holds_keyboard("FADER", false, None));
    }
}
