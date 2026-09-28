use yew::prelude::*;

use api::Style;

use crate::components::{ColorSelect, TextInput};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) value: AttrValue,
    #[prop_or_default]
    pub(crate) placeholder: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) oninput: Callback<String>,
    #[prop_or_default]
    pub(crate) onchange: Callback<String>,
    #[prop_or_default]
    pub(crate) onblur: Callback<()>,
    #[prop_or_default]
    pub(crate) onkeydown: Callback<KeyboardEvent>,
    #[prop_or_default]
    pub(crate) onreset: Option<Callback<()>>,
    #[prop_or_default]
    pub(crate) reset_title: Option<AttrValue>,
    /// The colours the thing carries now.
    pub(crate) style: Style,
    /// What it wears before anyone chose.
    #[prop_or(Style::EMPTY)]
    pub(crate) auto: Style,
    /// Whether it carries a text colour as well as a band.
    #[prop_or(true)]
    pub(crate) text: bool,
    #[prop_or_default]
    pub(crate) colour_title: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) colour_test: Option<AttrValue>,
    pub(crate) onstyle: Callback<Style>,
}

/// **A name and its colour in one field**: the name typed in a [`TextInput`],
/// the colour picked from a [`ColorSelect`] tap joined at its end, the way a
/// route picker joins its insertion point to its target.
#[function_component]
pub(crate) fn NameColour(props: &Props) -> Html {
    let trailing = html! {
        <ColorSelect
            tap=true
            style={props.style}
            auto={props.auto}
            text={props.text}
            title={props.colour_title.clone()}
            test={props.colour_test.clone()}
            onchange={props.onstyle.clone()} />
    };

    html! {
        <TextInput
            value={props.value.clone()}
            placeholder={props.placeholder.clone()}
            test={props.test.clone()}
            oninput={props.oninput.clone()}
            onchange={props.onchange.clone()}
            onblur={props.onblur.clone()}
            onkeydown={props.onkeydown.clone()}
            onreset={props.onreset.clone()}
            reset_title={props.reset_title.clone()}
            {trailing} />
    }
}
