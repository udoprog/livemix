//! A reading you can press.
//!
//! A `<readout>` that does something when pressed is not an icon standing
//! outside a form, so it is not [`InlineToggle`]; and it is not a form control,
//! so it is not `Toggle`. It is the element the readouts beside it already are,
//! made pressable — a specialization in the way `Switch` is one, rather than a
//! fourth primitive.
//!
//! What it ends is the hand-rolled version: `class="clickable"`, `role="button"`,
//! `tabindex="0"` and an `onkeydown={press()}` written out at each site, which
//! is a press's whole accessibility story spelled from memory. Two readouts sit
//! in one column on every strip — the gain and the peak — and they were spelling
//! it separately.
//!
//! [`InlineToggle`]: crate::components::InlineToggle

use web_sys::{KeyboardEvent, MouseEvent};
use yew::prelude::*;

use crate::class;
use crate::ui::press;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    pub(crate) title: AttrValue,
    pub(crate) onclick: Callback<MouseEvent>,
    /// A reading with a menu of its own behind it: the transport clock's, which
    /// chooses what the grid counts in.
    #[prop_or_default]
    pub(crate) oncontextmenu: Option<Callback<MouseEvent>>,
    #[prop_or_default]
    pub(crate) onmenukey: Option<Callback<KeyboardEvent>>,
    pub(crate) children: Html,
}

#[function_component(PressReadout)]
pub(crate) fn press_readout(props: &Props) -> Html {
    let onkeydown = use_callback(props.onmenukey.clone(), |event: KeyboardEvent, onmenu| {
        if let Some(onmenu) = onmenu
            && menu_key(
                &event.key(),
                event.shift_key(),
                event.ctrl_key() || event.alt_key() || event.meta_key(),
            )
        {
            event.prevent_default();
            event.stop_propagation();
            onmenu.emit(event);
        } else {
            press().emit(event);
        }
    });

    html! {
        <readout
            class={classes!(class::CLICKABLE, props.class.clone())}
            data-test={props.test.clone()}
            title={props.title.clone()}
            role="button"
            tabindex="0"
            onclick={props.onclick.clone()}
            oncontextmenu={props.oncontextmenu.clone()}
            aria-haspopup={props.oncontextmenu.is_some().then_some("menu")}
            {onkeydown}
        >
            { props.children.clone() }
        </readout>
    }
}

/// Whether a key press is the keyboard's way of asking for a context menu:
/// the menu key, or Shift+F10, with no other modifier held.
pub(crate) fn menu_key(key: &str, shift: bool, other_modifier: bool) -> bool {
    !other_modifier && (key == "ContextMenu" || key == "F10" && shift)
}

#[cfg(test)]
mod tests {
    use super::menu_key;

    #[test]
    fn the_standard_menu_keys_do_not_take_over_the_press_keys() {
        assert!(menu_key("ContextMenu", false, false));
        assert!(menu_key("F10", true, false));
        for key in ["Enter", " ", "F10", "Escape", "a"] {
            assert!(!menu_key(key, false, false), "{key}");
        }
        assert!(!menu_key("F10", true, true));
        assert!(!menu_key("ContextMenu", false, true));
    }
}
