use api::Insertion;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{Block, ControlAddress, Face, Select, insertion_choices, tap_glyph};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) current: Insertion,
    #[prop_or(true)]
    pub(crate) effects: bool,
    pub(crate) prompt: AttrValue,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<Insertion>,
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) purpose: Option<&'static str>,
}

/// Where a signal is tapped, as the one button saying where it is tapped now.
#[function_component]
pub(crate) fn TapSelect(props: &Props) -> Html {
    // Only to ask whether this control is the one being learned; see
    // `Block::address`. Read during a render the *strip* drove — a tap point is
    // drawn by its strip, and the strip is what watches the arming.
    let global = use_context::<Global>().expect_throw("missing global");

    // Which of the points this actually is. `Unknown` is a decoding sentinel
    // rather than a fifth point, and a target with no chains has only the two
    // fader-relative ones, so both are resolved before anything is drawn: the
    // glyph, the label and the point lit in the menu are then one answer rather
    // than three readings of the stored value.
    let current = if props.effects {
        Insertion::from_tap_index(props.current.tap_index())
    } else {
        props.current.to_chain()
    };

    let points = if props.effects {
        Insertion::ALL.as_slice()
    } else {
        Insertion::CHAINS.as_slice()
    };

    let options = insertion_choices(points.iter().copied());

    // On a rail, the glyph alone on a block; in a form, `Select`'s own button
    // carrying the answer. Same menu either way; see `Props::purpose`.
    let button = props.purpose.map(|purpose| {
        let prompt = props.prompt.clone();
        let address = props.address;

        Callback::from(move |face: Face| {
            let mut block = Block::new(purpose, purpose, prompt.clone())
                .body(tap_glyph(current))
                .active(face.open)
                .anchor(face.anchor)
                .onclick(face.onclick);

            if let Some(address) = address {
                block = block.address(address, &global);
            }

            block.render()
        })
    });

    html! {
        <Select<Insertion>
            {current}
            {options}
            {button}
            prompt={props.prompt.clone()}
            help={props.help.clone()}
            address={props.address}
            test={props.test.clone()}
            onchange={props.onchange.clone()}
        />
    }
}
