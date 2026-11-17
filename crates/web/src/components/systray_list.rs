//! The controls pinned to the system tray, as Settings > Systray lists them.

use plinth::{Align, Gap, Justify, cluster};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::address_field::{Standing, standing};
use crate::components::{AddressField, ControlAddress, ControlAddressExt, EntityTable};
use crate::ctx::use_ctx;
use crate::l10n::{Phrases, args};
use crate::state::use_changes;

/// What a pinned control is called here: what the MIDI mapping list calls it,
/// or its address where it names nothing on the desk now.
fn label(global: &Global, l10n: &Phrases, address: ControlAddress) -> Option<AttrValue> {
    let reading = address.read(global, l10n)?;
    Some(crate::components::midi_mapping_config::control_name(
        global, address, &reading, l10n,
    ))
}

/// **One row per pinned control, in tray order**, each with presses to move it
/// and take it off; the ghost at the foot opens a draft row whose address
/// field completes the way a MIDI mapping's does.
#[function_component]
pub(crate) fn SystrayList() -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<Phrases>();

    use_changes(|on| global.on_config(on));
    use_changes(|on| global.on_ports(on));
    use_changes(|on| global.on_buses(on));
    use_changes(|on| global.on_dcas(on));

    let draft = use_state(|| None::<String>);

    let config = global.systray_config();
    let pinned = config.pinned();
    let last = pinned.len().saturating_sub(1);

    let rows = pinned.iter().enumerate().map(|(at, &address)| {
        let text = address.to_string();
        let name = label(&global, &l10n, address);
        let missing = name.is_none();
        let name = name.unwrap_or_else(|| AttrValue::from(text.clone()));

        let shift = |by: isize| {
            let global = global.clone();
            Callback::from(move |_: MouseEvent| {
                global.update_systray_config(|config| config.shift(address, by));
            })
        };

        let onremove = {
            let global = global.clone();
            Callback::from(move |_: MouseEvent| {
                global.update_systray_config(|config| config.unpin(address));
            })
        };

        html! {
            <div class={classes!(class::ENTITY_ROW, class::JOINED_ROW)} data-test="systray-pinned" data-address={text.clone()} key={text.clone()}>
                <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::JOINED_CELL)} title={text.clone()}>
                    <span class={classes!(class::JOINED_NAME, class::SYSTRAY_NAME, missing.then_some(class::OFF))} data-test="systray-name">{name.clone()}</span>

                    if missing {
                        <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::JOINED_FACTS)}>
                            <span class={class::JOINED_FACT} data-test="systray-missing">
                                {l10n.text("systray-missing")}
                            </span>
                        </div>
                    }
                </div>

                <button
                    type="button"
                    class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS)}
                    data-test="systray-up"
                    disabled={at == 0}
                    title={l10n.text("systray-up")}
                    onclick={shift(-1)}
                >
                    <icon name="chevron-up" />
                </button>

                <button
                    type="button"
                    class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS)}
                    data-test="systray-down"
                    disabled={at == last}
                    title={l10n.text("systray-down")}
                    onclick={shift(1)}
                >
                    <icon name="chevron-down" />
                </button>

                <button
                    type="button"
                    class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS, class::JOINED_PRESS_DANGER)}
                    data-test="systray-remove"
                    title={l10n.msg("systray-remove", &args([("name", name.to_string())]))}
                    onclick={onremove}
                >
                    <icon name="x-mark" class={class::DANGER} />
                </button>
            </div>
        }
    });

    let draft_row = draft.as_ref().map(|text| {
        let parsed = text.trim().parse::<ControlAddress>().ok();

        let ready = standing(&global, &l10n, text) == Standing::Real
            && parsed.is_some_and(|address| !config.contains(address));

        let ontype = {
            let draft = draft.clone();
            Callback::from(move |text: String| draft.set(Some(text)))
        };

        let onpin = {
            let global = global.clone();
            let draft = draft.clone();

            Callback::from(move |_: MouseEvent| {
                if let Some(address) = parsed {
                    global.update_systray_config(|config| config.pin(address));
                }

                draft.set(None);
            })
        };

        let oncancel = {
            let draft = draft.clone();
            Callback::from(move |_: MouseEvent| draft.set(None))
        };

        html! {
            <div class={classes!(class::ENTITY_ROW, class::JOINED_ROW)} data-test="systray-draft">
                <AddressField
                    value={AttrValue::from(text.clone())}
                    class={class::FILL}
                    test="systray-address"
                    onchange={ontype}
                >
                    <button
                        type="button"
                        class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS)}
                        data-test="systray-pin"
                        disabled={!ready}
                        title={l10n.text("systray-pin")}
                        onclick={onpin}
                    >
                        <icon name="check" class={classes!(ready.then_some(class::PRIMARY))} />
                    </button>

                    <button
                        type="button"
                        class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS)}
                        data-test="systray-pin-cancel"
                        title={l10n.text("systray-pin-cancel")}
                        onclick={oncancel}
                    >
                        <icon name="x-mark" />
                    </button>
                </AddressField>
            </div>
        }
    });

    let onadd = draft.is_none().then(|| {
        let draft = draft.clone();
        Callback::from(move |_: MouseEvent| draft.set(Some(String::new())))
    });

    let empty = (pinned.is_empty() && draft.is_none()).then(|| l10n.text("systray-none"));

    html! {
        <EntityTable
            test="systray-table"
            class={class::JOINED_LIST}
            {empty}
            empty_test="systray-none"
            {onadd}
            add_test="systray-add"
            add_title={l10n.text("systray-add-hint")}
            add_label={l10n.text("systray-add")}
        >
            {for rows}
            {draft_row}
        </EntityTable>
    }
}
