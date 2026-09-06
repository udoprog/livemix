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

use web_sys::MouseEvent;
use yew::prelude::*;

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
    /// A second press meaning something the first does not: a strip's gain
    /// readout snaps the fader to unity when it is pressed, and opens as a
    /// field when it is pressed twice.
    #[prop_or_default]
    pub(crate) ondblclick: Option<Callback<MouseEvent>>,
    pub(crate) children: Html,
}

#[function_component(PressReadout)]
pub(crate) fn press_readout(props: &Props) -> Html {
    html! {
        <readout
            class={classes!("clickable", props.class.clone())}
            data-test={props.test.clone()}
            title={props.title.clone()}
            role="button"
            tabindex="0"
            onclick={props.onclick.clone()}
            ondblclick={props.ondblclick.clone()}
            oncontextmenu={props.oncontextmenu.clone()}
            onkeydown={press()}
        >
            { props.children.clone() }
        </readout>
    }
}
