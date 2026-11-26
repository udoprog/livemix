use api::{Insertion, MeterTaps};

use yew::prelude::*;

use crate::components::{
    Block, ControlAddress, Face, Select, insertion_choices, menu_tap_glyph, tap_glyph,
};
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::ContextMenu;
use crate::{Global, class};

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

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct SetProps {
    pub(crate) current: MeterTaps,
    pub(crate) prompt: AttrValue,
    #[prop_or(true)]
    pub(crate) menu_headed: bool,
    #[prop_or_default]
    pub(crate) help: Option<AttrValue>,
    pub(crate) onchange: Callback<MeterTaps>,
    #[prop_or_default]
    pub(crate) address: Option<ControlAddress>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) purpose: Option<&'static str>,
    #[prop_or_default]
    pub(crate) block_test: &'static str,
    #[prop_or_default]
    pub(crate) disabled: bool,
    #[prop_or(true)]
    pub(crate) soft: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// The taps a strip meters at, any number of them ticked in one menu. The last
/// one ticked cannot be unticked: a strip always has a meter.
#[function_component]
pub(crate) fn TapSetSelect(props: &SetProps) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<Phrases>();
    let open = use_state(|| false);
    let anchor = use_node_ref();

    let current = props.current;
    let disabled = props.disabled;

    let onclick = {
        let open = open.clone();
        Callback::from(move |_: MouseEvent| {
            if !disabled {
                open.set(true);
            }
        })
    };

    let on_close = {
        let open = open.clone();
        Callback::from(move |()| open.set(false))
    };

    let glyphs = current.iter().map(tap_glyph).collect::<Html>();
    let label = current
        .iter()
        .map(|tap| l10n.text(tap.label()).to_string())
        .collect::<Vec<_>>()
        .join(", ");

    let button = match props.purpose {
        Some(purpose) => {
            let mut block = Block::new(purpose, props.block_test, props.prompt.clone())
                .body(glyphs)
                .active(*open)
                .unavailable(disabled)
                .anchor(anchor.clone())
                .onclick(onclick);

            if let Some(address) = props.address {
                block = block.address(address, &global);
            }

            block.render()
        }
        None => {
            let attributes = props
                .address
                .map(|a| ("data-control", AttrValue::from(a.to_string())));

            html! {
                <sockel::Button
                    class={classes!(class::VALUE_SELECT, class::FILL, props.soft.then_some(class::SOFT_FIELD), props.class.clone(), disabled.then_some(class::DISABLED))}
                    icon={html! { <icon name="chevron-down" class={class::VALUE_SELECT_GLYPH} /> }}
                    trailing=true
                    spread=true
                    node_ref={anchor.clone()}
                    haspopup="menu"
                    expanded={*open}
                    {disabled}
                    data={attributes.into_iter().collect::<Vec<_>>()}
                    testid={props.test.clone()}
                    title={props.prompt.clone()}
                    {onclick}
                >
                    <span class={class::VALUE_SELECT_FACE}>
                        {glyphs}
                        <span class={class::TRUNCATE}>{label}</span>
                    </span>
                </sockel::Button>
            }
        }
    };

    let only = current.iter().count() == 1;

    let rows = Insertion::ALL.into_iter().map(|tap| {
        let checked = current.contains(tap);
        let onchange = props.onchange.clone();

        html! {
            <sockel::MenuCheck
                {checked}
                disabled={checked && only}
                testid="select-option"
                class={classes!(class::MENU_CHOICE, checked.then_some(class::ACTIVE))}
                on_change={Callback::from(move |on: bool| onchange.emit(current.with(tap, on)))}
            >
                <span class={class::MENU_LINE}>
                    {menu_tap_glyph(tap)}
                    <span>{l10n.text(tap.label())}</span>
                </span>
            </sockel::MenuCheck>
        }
    });

    html! {
        <>
            {button}

            if *open && !disabled {
                <ContextMenu
                    prompt={props.menu_headed.then(|| props.prompt.clone())}
                    help={props.menu_headed.then(|| props.help.clone()).flatten()}
                    {anchor}
                    {on_close}
                >
                    <menu-group>{ for rows }</menu-group>
                </ContextMenu>
            }
        </>
    }
}
