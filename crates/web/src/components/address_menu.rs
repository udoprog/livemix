//! The one menu an address is picked from, wherever livemix asks for one.

use yew::prelude::*;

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

    // Whether the field is being typed into rather than a row picked.
    //
    // A mode rather than a draft, for the reason the Address page's own used to
    // be: an address that *is* one of the offered ones is not custom, so
    // pressing Custom while livemix is on `localhost` would otherwise open a
    // field that closed again in the same breath. It starts open where the
    // stored address is one the list does not hold — typed here once, or typed
    // on a machine that had an interface this one does not — because otherwise
    // the setting would be one nothing in the menu could show.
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
            // `.form-toggle`, not `.form-toggle-label`: the label class is the text
            // of a row whose value is a field, stripped of its box because the box
            // is the `.form-toggle` around it. Worn directly it has no ground and
            // its halves land in one cell. The custom row below is a `<div>` only
            // because a button may not hold an `<input>`.
            <button
                type="button"
                class={classes!("form-toggle", active.then_some("active"))}
                data-test={format!("{}-row", props.test)}
                aria-pressed={active.to_string()}
                onclick={pick(address.clone())}
            >
                <span>{name}</span>
                <span>{address}</span>
            </button>
        }
    });

    // `onchange` rather than `oninput`: an address is only an address once it
    // has been finished, and storing every keystroke would write `1`, `19`,
    // `192` and so on to a row every other browser is watching.
    let ontype = {
        let on_pick = props.on_pick.clone();
        let on_close = props.on_close.clone();

        Callback::from(move |e: Event| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();
            on_pick.emit(input.value().trim().to_owned());

            // Closed, exactly as picking a row closes it. Committing a typed
            // address is the same gesture as choosing an offered one — somebody
            // has decided — and a menu that stayed open for one of the two ways
            // of deciding would be a menu whose catcher swallowed the next
            // press, on a page where the thing you want to press next is
            // usually the setting you just changed.
            on_close.emit(());
        })
    };

    let oncustom = {
        let custom = custom.clone();
        Callback::from(move |_: MouseEvent| custom.set(true))
    };

    // The field carries the address only while Custom is what is picked:
    // showing the offered address that is actually stored would be the same
    // value said twice, once on its own row and once here.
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
            // `-menu`, not the bare name: the press that opens this is named
            // for the setting, and a menu named the same would be a second
            // element answering to the selector a test finds that press by.
            //
            // **Segmented on purpose, and not a `menu-group`.** A `menu-group`
            // is a list of things that can be *done*; this is one setting —
            // which address to bind to — divided into the values it can take,
            // with exactly one pressed and the rest standing as the
            // alternatives to it. That is why the custom row is a press *and* a
            // field: the field is the value of the row, not a thing the row
            // leads to. The setting is closed elsewhere, on the press that
            // opens this and shows what it currently reads.
            <div class="segmented-column segmented-table" data-test={format!("{}-menu", props.test)}>
                { for choices }

                // The custom row is a press *and* a field, so the field is
                // always there to be typed into rather than appearing once the
                // row is chosen — a field that has to be summoned before it can
                // be filled in is two gestures where there is one.
                <div class={classes!("form-toggle", custom.then_some("active"))}>
                    <button
                        type="button"
                        class="form-toggle-label"
                        aria-pressed={custom.to_string()}
                        onclick={oncustom}
                    >
                        {l10n.text("address-custom")}
                    </button>
                    <input
                        class="input-text"
                        type="text"
                        data-test={format!("{}-custom", props.test)}
                        {value}
                        onchange={ontype}
                    />
                </div>
            </div>
        </ContextMenu>
    }
}
