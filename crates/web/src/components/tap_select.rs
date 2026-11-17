use api::Insertion;

use yew::prelude::*;

use crate::Global;
use crate::components::{Block, ControlAddress, Face, Select, insertion_choices, tap_glyph};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) current: Insertion,
    #[prop_or(true)]
    pub(crate) effects: bool,
    pub(crate) prompt: AttrValue,
    #[prop_or(true)]
    pub(crate) menu_headed: bool,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<Insertion>,
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) purpose: Option<&'static str>,
    /// The `data-test` of the block drawn for `purpose`, which is a prefixed
    /// class and so cannot name it.
    #[prop_or_default]
    pub(crate) block_test: &'static str,
    /// Whether there is nothing here to tap. Kept and greyed rather than taken
    /// away, since what reaches a strip changes as it is patched.
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// Draw the button as a soft field. See [`Select`].
    #[prop_or(true)]
    pub(crate) soft: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// Where a signal is tapped, as the one button saying where it is tapped now.
#[function_component]
pub(crate) fn TapSelect(props: &Props) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<Phrases>();

    let current = if props.effects {
        props.current.to_tap()
    } else {
        props.current.to_chain()
    };

    let points = if props.effects {
        Insertion::ALL.as_slice()
    } else {
        Insertion::CHAINS.as_slice()
    };

    let options = insertion_choices(&l10n, points.iter().copied());

    let block_test = props.block_test;
    let button = props.purpose.map(|purpose| {
        let prompt = props.prompt.clone();
        let address = props.address;

        Callback::from(move |face: Face| {
            let mut block = Block::new(purpose, block_test, prompt.clone())
                .body(tap_glyph(current))
                .active(face.open)
                .unavailable(face.disabled)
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
            menu_headed={props.menu_headed}
            help={props.help.clone()}
            address={props.address}
            test={props.test.clone()}
            disabled={props.disabled}
            soft={props.soft}
            class={props.class.clone()}
            onchange={props.onchange.clone()}
        />
    }
}
