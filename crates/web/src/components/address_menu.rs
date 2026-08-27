//! The one menu an address is picked from, wherever livemix asks for one.
//!
//! There are two places somebody says which address livemix should listen on —
//! the address browsers reach it at, and the socket UDP arrives on — and until
//! there were two, the list lived inline on the Address page as a table of
//! interfaces. A second copy of that table under the UDP setting would have
//! been the same list written twice and free to drift, which is the argument
//! [`crate::components::Confirm`] makes about confirmations: one gesture that
//! looks like two different gestures depending on where it is met.
//!
//! **A menu rather than a table on the page**, because the list is as long as
//! the machine has interfaces. A laptop on a stage with a wired port, a wireless
//! one and a couple of virtual bridges is five rows of table sitting underneath
//! a setting whose answer is one line, and it is five rows on every page that
//! asks. Behind a press, the setting reads as what it is — one address — and the
//! list is there when it is wanted.

use yew::prelude::*;

use crate::l10n::L10n;
use crate::ui::ContextMenu;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The address stored now, which is the row drawn as picked.
    pub(crate) host: AttrValue,
    /// What this machine actually has, as the server reports it.
    ///
    /// Loopback interfaces are dropped here rather than by each caller: the
    /// first named choice already is one, and `127.0.0.1` offered twice — once
    /// under livemix's word for it and once under the interface's — is two rows
    /// that pick the same thing.
    pub(crate) addresses: Vec<api::ServerAddress>,
    /// What the menu is about, as a heading, in the words of whatever asked for
    /// it. The menu is the same in both places; the question is not.
    pub(crate) prompt: AttrValue,
    /// The button the menu is placed against, which is the one that opened it.
    pub(crate) anchor: NodeRef,
    /// An address was chosen. The host only — a port belongs to the setting
    /// rather than to the address, and the two places asking have different
    /// ones.
    pub(crate) on_pick: Callback<String>,
    /// Put it away without choosing, which is also what pressing anywhere else
    /// means.
    pub(crate) on_close: Callback<()>,
    /// What a browser test names these rows by, since two of these menus can be
    /// on one surface and `address-row` would name both.
    pub(crate) test: AttrValue,
}

/// The rows offered, as the two things each row is read across: what the choice
/// is called, and the address picking it stores.
///
/// Both columns on every row, because the run is read down either one — an
/// interface against the address it offers, and livemix's named choices against
/// the numbers they stand for. A row saying only one of the two would be the one
/// row in the list whose value has to be guessed at.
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
            // **`.form-toggle`, not `.form-toggle-label`.** The label class is
            // the *text* of a row whose value is a field -- stripped of its box
            // on purpose, because the box is the `.form-toggle` around it. Worn
            // directly, a choice had no ground, no fill and no pressed state,
            // and as a plain grid item its two halves landed in one cell rather
            // than in the two columns `.segmented-table` draws its divider
            // between. That is the whole of why the menu did not read as a list.
            //
            // A `<button>` is what `.form-toggle` is meant to be. The custom row
            // below is a `<div>` only because a button may not hold an `<input>`.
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
