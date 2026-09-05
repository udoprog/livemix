//! A press that is only its glyph, standing in a row of them.

use yew::prelude::*;

use crate::ui::{press, said};

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) node_ref: NodeRef,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) pressed: Option<bool>,
    /// **Whether the menu this opens is up.** A press that opens a menu is not a
    /// press that says whether something is on, so it says `aria-expanded` and
    /// not `aria-pressed`, and says `aria-haspopup` beside it -- a reader that
    /// is told a menu will open does not read the press as an action taken.
    #[prop_or_default]
    pub(crate) expanded: Option<bool>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) control: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) live: bool,
    #[prop_or_default]
    pub(crate) aria_disabled: bool,
    #[prop_or_default]
    pub(crate) onclick: Option<Callback<MouseEvent>>,
    pub(crate) children: Html,
}

/// A `<toggle>` is dressed as a form control, and a press made of nothing but
/// its icon has to undo that skin property by property -- which it cannot do
/// for `min-height`, a clamp no selector outranks. This is the same protocol on
/// an element the form rules never claim, so there is nothing to undo: the
/// focus stop, the keyboard activation and the word for being out of play are
/// supplied here, and the stylesheet dresses it as the glyph.
#[function_component(InlineToggle)]
pub(crate) fn inline_toggle(props: &Props) -> Html {
    let live = !props.aria_disabled;

    html! {
        <inline-toggle
            ref={props.node_ref.clone()}
            class={props.class.clone()}
            tabindex="0"
            data-test={props.test.clone()}
            data-live={props.live.then(|| said(true))}
            data-control={props.control.clone()}
            aria-disabled={props.aria_disabled.then(|| said(true))}
            title={props.title.clone()}
            aria-pressed={props.pressed.map(said)}
            aria-haspopup={props.expanded.map(|_| AttrValue::from("menu"))}
            aria-expanded={props.expanded.map(said)}
            onclick={props.onclick.clone().filter(|_| live)}
            onkeydown={live.then(press)}
        >
            { props.children.clone() }
        </inline-toggle>
    }
}
