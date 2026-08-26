use api::Insertion;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{Block, ControlAddress, Face, Select, insertion_choices, tap_glyph};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The point being read now. The sentinel decodes to the point it behaves
    /// as before it is drawn, so the button never shows a fifth answer.
    pub(crate) current: Insertion,
    /// Whether there are chains for a point to sit either side of: four points
    /// where the strip has chains, the two fader-relative ones where it has
    /// none.
    #[prop_or(true)]
    pub(crate) effects: bool,
    /// The heading of the menu, which is also what the button is called: it is
    /// the same question asked twice, once as a reading and once as a list.
    pub(crate) prompt: AttrValue,
    /// The sentence explaining the choice, behind the mark in the menu's
    /// heading. Not on the button, for the reason it is not a line of prose in
    /// the menu either; see [`crate::ui::ContextMenu`]'s own `help`.
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<Insertion>,
    /// Which control this button *is*, for the surface to borrow and the
    /// right-click menu to find by walking up from what was pressed.
    ///
    /// The same attribute [`Block`] carries, and it is here for the same reason:
    /// a strip's tap point is a control a surface can hold, and it says so
    /// wherever it happens to be drawn. `None` on a form row that is a setting
    /// and nothing a hand reaches for mid-mix — the solo page's.
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    /// What a browser test presses it by. The setting's own key, on the pages
    /// that have one.
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    /// Drawn as a strip's block rather than as a form's button: the glyph alone,
    /// tinted by the purpose named here.
    ///
    /// **A strip's rail is one control wide**, so a tap standing in one is its
    /// picture and nothing else — which is what a tap on a strip always was
    /// before it moved into the menu, and what a surface cell still draws. Its
    /// presence is the mode, because what it carries is the only thing that
    /// differs beyond the shape: `meter-tap` is tinted with the analyzer it
    /// reads for, `source-tap` with the routes it decides.
    #[prop_or_default]
    pub(crate) purpose: Option<&'static str>,
}

/// Where a signal is tapped, as the one button saying where it is tapped now.
///
/// **[`Select`] with the four points filled in.** What a form row does with a
/// closed set of answers is that component's to say; what is here is only what
/// is true of *tap points* — which four there are, that a target with no chains
/// has two of them, that the stored `Unknown` is a decoding sentinel rather than
/// a fifth, and that each one has a picture of itself.
///
/// **The button carries its text here where the strip's does not.** A strip's
/// rail is one control wide and a form's control column is not, so the glyph
/// stands alone on the strip and stands beside the point's name in a form. Same
/// widget, same picture, same menu; only the room differs.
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
