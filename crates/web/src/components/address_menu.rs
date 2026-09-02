//! The one menu an address is picked from, wherever livemix asks for one.

use yew::prelude::*;

use crate::components::Toggle;
use crate::l10n::L10n;
use crate::ui::ContextMenu;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) host: AttrValue,
    pub(crate) addresses: Vec<api::ServerAddress>,
    pub(crate) prompt: AttrValue,
    pub(crate) anchor: NodeRef,
    pub(crate) on_pick: Callback<String>,
    pub(crate) on_close: Callback<()>,
    pub(crate) test: AttrValue,
}

/// The rows offered, as the two things each row is read across: what the choice
/// is called, and the address picking it stores.
fn offered(addresses: &[api::ServerAddress], l10n: &L10n) -> Vec<(String, String)> {
    let mut offered = vec![
        (
            api::Bind::LOOPBACK.to_owned(),
            l10n.text("address-local").to_string(),
        ),
        (
            api::Bind::ANY.to_owned(),
            l10n.text("address-any").to_string(),
        ),
    ];

    for address in addresses {
        if address.loopback {
            continue;
        }

        offered.push((address.address.clone(), address.name.clone()));
    }

    offered
}

#[function_component]
pub(crate) fn AddressMenu(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    let rows = offered(&props.addresses, &l10n);

    let known = rows.iter().any(|(address, _)| *address == props.host);
    let custom = use_state(|| !known);

    let pick = {
        let on_pick = props.on_pick.clone();
        let on_close = props.on_close.clone();
        let custom = custom.clone();

        move |address: String| {
            let on_pick = on_pick.clone();
            let on_close = on_close.clone();
            let custom = custom.clone();

            Callback::from(move |_: MouseEvent| {
                custom.set(false);
                on_pick.emit(address.clone());
                on_close.emit(());
            })
        }
    };

    let choices = rows.into_iter().map(|(address, name)| {
        let active = !*custom && address == props.host;

        html! {
            <Toggle
                class="segmented-row"
                {active}
                pressed={active}
                test={format!("{}-row", props.test)}
                onclick={pick(address.clone())}
            >
                <span class="choice-lead">{name}</span>
                <span>{address}</span>
            </Toggle>
        }
    });

    let ontype = {
        let on_pick = props.on_pick.clone();
        let on_close = props.on_close.clone();

        Callback::from(move |e: Event| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();
            on_pick.emit(input.value().trim().to_owned());

            on_close.emit(());
        })
    };

    let oncustom = {
        let custom = custom.clone();
        Callback::from(move |_: MouseEvent| custom.set(true))
    };

    let value = if *custom {
        props.host.to_string()
    } else {
        String::new()
    };

    html! {
        <ContextMenu
            icon="globe-alt"
            prompt={props.prompt.clone()}
            anchor={props.anchor.clone()}
            on_close={props.on_close.clone()}
        >
            <div class="segmented-column segmented-table" data-test={format!("{}-menu", props.test)}>
                { for choices }

                <toggle class={classes!(
                    "toggle-field",
                    "segmented-row",
                    custom.then_some("active"),
                )}>
                    <button
                        type="button"
                        class="toggle-label"
                        aria-pressed={custom.to_string()}
                        onclick={oncustom}
                    >
                        {l10n.text("address-custom")}
                    </button>
                    <input
                        class="input-text segmented-field"
                        type="text"
                        data-test={format!("{}-custom", props.test)}
                        {value}
                        onchange={ontype}
                    />
                </toggle>
            </div>
        </ContextMenu>
    }
}
