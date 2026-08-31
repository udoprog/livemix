//! Typing a control address, with the desk offering what it could be.
//!
//! **Not [`crate::components::address_menu`]**, which is about *network*
//! addresses -- where livemix binds and which machine a peer is. Same word, and
//! the only thing the two have in common is that a person has to name something.
//! This one names a control of the mixer: `in:7/gain`.
//!
//! # It completes a segment at a time, and keeps no list
//!
//! **A menu, and not a `datalist`.** The browser's own completion filters on the
//! option's *value* -- the machine address -- rather than on the name beside it,
//! groups nothing, and has no notion of one component and then the next. So what
//! it drew was a column of `in:...` tokens with names attached somewhere the
//! browser chose, which is a list of everything rather than a way through.
//!
//! An address is a strip and a control. This offers the strips by the names
//! somebody knows them by, appends the one chosen, and then offers the controls
//! that strip has. Two presses and no typing, and typing still works throughout
//! for a pasted address.
//!
//! There is deliberately no registry of addressable controls anywhere in the
//! application. The control menu reaches every control by *delegation* and says
//! so: "the delegation is what makes that true, and there is no list here to
//! keep up with it". Building one here would be a second thing to keep in step
//! with the first, and it would go stale the day a control was added.
//!
//! So the offers are derived, one segment at a time, from state that already
//! exists: the kinds are [`api::ControlStrip`]'s own vocabulary, the identifiers
//! are whatever `ports()`, `buses()` and `dcas()` hold right now, and the
//! controls after the `/` come off the per-kind enums. Nothing here knows what a
//! control *is* -- only how an address is spelled and where the pieces come
//! from.
//!
//! # Naming a thing that is not there is not an error while it is being typed
//!
//! Half an address is always unreadable, and a field that shouted at every
//! keystroke would shout through the whole of every edit. So the mark is drawn
//! for an address that *parses* and names nothing -- which is a real mistake and
//! the one worth catching -- and never for one that is merely unfinished.

use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::components::{ControlAddress, ControlAddressExt};
use crate::l10n::L10n;
use crate::ui::ContextMenu;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// What is in the field, which is text rather than an address: half of one
    /// is a perfectly good thing to be holding mid-edit.
    pub(crate) value: AttrValue,
    pub(crate) onchange: Callback<String>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) disabled: bool,
}

/// How an address a person is typing reads against the desk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Nothing typed yet.
    Empty,
    /// Not an address at all -- which is what half of one looks like, so it is
    /// drawn as nothing rather than as a fault.
    Unfinished,
    /// An address, naming a control this desk has.
    Real,
    /// An address, naming nothing. **The one worth marking**: it is spelled
    /// correctly and there is no such control, which is what a mapping left
    /// behind by a removed strip looks like.
    Absent,
}

/// What the desk makes of some text in the field.
pub(crate) fn standing(global: &Global, text: &str) -> Standing {
    if text.trim().is_empty() {
        return Standing::Empty;
    }

    let Ok(address) = text.parse::<ControlAddress>() else {
        return Standing::Unfinished;
    };

    // **`read` is the existence test and always was.** It is the same question
    // the mapping window asks to mark a control as gone, so a field and a row
    // cannot disagree about whether something is there.
    match address.read(global).is_some() {
        true => Standing::Real,
        false => Standing::Absent,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use api::{Channel, Direction, Insertion, Kind, MidiMeter, Polarity, PortId, Signal, Style};

    use super::{Standing, controls, standing, step, strips};
    use crate::Global;
    use crate::error::ErrorSink;
    use crate::l10n::L10n;
    use crate::state::{Fader, Port};

    /// A desk with one input port on it, which is enough to have a control that
    /// exists and a great many that do not.
    fn desk() -> Global {
        let global = Global::new(ErrorSink::new(yew::Callback::noop()));

        let mut ports = global.ports().borrow_mut();

        let crate::state::Entry::Vacant(vacant) = ports.entry(PortId::new(7)) else {
            panic!("a fresh desk already had this port");
        };

        vacant.insert(Port {
            direction: Direction::Input,
            id: PortId::new(7),
            order: 0,
            name: String::from("Kick"),
            channel: Channel::default(),
            kind: Kind::Mono,
            signal: Signal::Audio,
            style: Style::default(),
            analyze: false,
            meter: Insertion::default(),
            trim: 1.0,
            polarity: Polarity::default(),
            balance: 0.0,
            monitor: false,
            solo_safe: false,
            record: false,
            desktop: false,
            device: false,
            midi: MidiMeter::Auto,
            fader: Fader::default(),
            outputs: HashMap::new(),
        });

        drop(ports);
        global
    }

    /// The one control this desk has, spelled the way the desk spells it --
    /// which is base64, not the decimal a person types.
    fn gain() -> String {
        crate::components::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(7),
            },
            control: api::StripControl::Gain,
        }
        .to_string()
    }

    /// **Half an address is not a mistake.** The field is typed into, so it
    /// spends most of its life holding something unreadable; marking that would
    /// be marking the whole of every edit. What is worth marking is an address
    /// that reads perfectly and names nothing.
    #[test]
    fn only_an_address_that_names_nothing_is_marked() {
        let global = desk();

        assert_eq!(standing(&global, ""), Standing::Empty);
        assert_eq!(standing(&global, "   "), Standing::Empty);

        // Every prefix of a real address, none of which is a fault.
        for half in ["i", "in", "in:", "in:7", "in:7/"] {
            assert_eq!(
                standing(&global, half),
                Standing::Unfinished,
                "{half} was called a mistake while it was being typed"
            );
        }

        // A decimal identifier parses even though the desk prints base64, so
        // both spellings of the same control read as real.
        assert_eq!(standing(&global, "in:7/gain"), Standing::Real);
        assert_eq!(standing(&global, &gain()), Standing::Real);

        // Spelled correctly, names nothing: a port this desk does not have, and
        // a control this strip does not carry.
        assert_eq!(standing(&global, "in:99/gain"), Standing::Absent);
        assert_eq!(standing(&global, "in:7/monitor"), Standing::Absent);
    }

    /// **What is offered is what the desk can actually move**, not every address
    /// that can be spelled. A monitor is an output's, so offering it on an input
    /// would be offering a mapping that never fires.
    #[test]
    fn nothing_is_offered_that_the_desk_would_not_move() {
        let global = desk();
        let l10n = L10n::new(crate::l10n::Locale::EN_US);

        let strip = strips(&global, &l10n, "")
            .first()
            .map(|(strip, _)| *strip)
            .expect("the desk has a strip");

        let all = controls(&global, strip)
            .into_iter()
            .map(|(address, _)| address.to_string())
            .collect::<Vec<_>>();

        assert!(all.contains(&gain()), "{all:?}");

        // And nothing this strip does not carry: a monitor is an output's.
        assert!(
            !all.iter().any(|a| a.ends_with("/monitor")),
            "a monitor was offered on an input: {all:?}"
        );

        for address in &all {
            assert!(
                address.parse::<crate::components::ControlAddress>().is_ok(),
                "{address} is offered and does not parse"
            );
        }
    }

    /// Typing narrows the list, which is the whole of what makes a menu usable
    /// on a desk with a hundred strips.
    #[test]
    fn what_is_typed_narrows_what_is_offered() {
        let global = desk();
        let l10n = L10n::new(crate::l10n::Locale::EN_US);

        // **By name, which is what a person has.** An identifier prints as
        // base64, so a list that matched only the printed address would narrow
        // for nobody who did not already have it.
        let by_name = strips(&global, &l10n, "kick");

        assert!(!by_name.is_empty(), "nothing matched a name that is there");

        assert!(
            by_name
                .iter()
                .all(|(strip, _)| strip.to_string().starts_with("in:")),
            "{by_name:?}"
        );

        assert_eq!(
            strips(&global, &l10n, "KICK").len(),
            by_name.len(),
            "matching is case-sensitive"
        );

        // And by the address itself, so a pasted one still narrows.
        let printed = gain();
        let head = printed.split('/').next().expect("an address has a strip");

        assert!(
            strips(&global, &l10n, head)
                .iter()
                .any(|(strip, _)| strip.to_string() == head),
            "a pasted address does not narrow to itself"
        );

        // A prefix nothing answers to narrows to nothing, rather than falling
        // back to everything.
        assert!(strips(&global, &l10n, "nonesuch").is_empty());
    }

    /// **The picker knows which half of an address is done.** Until the strip is
    /// known there is nothing useful to say about the control, which is the
    /// whole of what makes this a picker rather than a list.
    #[test]
    fn the_step_is_whether_a_strip_has_been_named() {
        assert_eq!(step(""), None, "nothing typed names no strip");
        assert_eq!(step("in"), None, "half a strip is not one");
        assert_eq!(step("nonesuch/gain"), None, "a strip that does not parse");

        let printed = gain();
        let head = printed.split('/').next().expect("an address has a strip");

        assert_eq!(
            step(&printed).map(|s| s.to_string()),
            Some(head.to_owned()),
            "a whole address names its strip"
        );

        assert_eq!(
            step(&format!("{head}/")).map(|s| s.to_string()),
            Some(head.to_owned()),
            "a strip and the separator is what a pick writes"
        );
    }
}

/// **One strip the desk holds, and what it is called.**
///
/// The identifier prints as base64, so a list of them is a list of nothing a
/// person recognises; the name is what somebody has. Ports, buses and DCAs are
/// asked of the live collections rather than of a registry, for the reason the
/// module header gives.
pub(crate) fn strips(
    global: &Global,
    l10n: &L10n,
    typed: &str,
) -> Vec<(api::ControlStrip, String)> {
    let mut out = Vec::new();

    {
        let ports = global.ports().borrow();

        for port in ports.values() {
            let strip = api::ControlStrip::Port {
                direction: port.direction,
                port: port.id,
            };

            out.push((strip, port.name.clone()));
        }
    }

    {
        let buses = global.buses().borrow();

        for bus in buses.values() {
            out.push((api::ControlStrip::Bus { bus: bus.id }, bus.name.clone()));
        }
    }

    {
        let dcas = global.dcas().borrow();

        for dca in dcas.values() {
            out.push((api::ControlStrip::Dca { dca: dca.id }, dca.name.clone()));
        }
    }

    // A strip nobody has named is drawn by what it is rather than by an empty
    // row: the identifier is not a name, but it is what there is.
    for (strip, name) in &mut out {
        if name.trim().is_empty() {
            *name = strip.to_string();
        }
    }

    let _ = l10n;

    // **Narrowed by what is typed, by name and by address alike.** An identifier
    // prints as base64, so a list that matched only the printed address would
    // narrow for nobody who did not already have it -- and a pasted address must
    // still find itself.
    //
    // **Only the head of it**, which is the half this step is about. A field
    // holding a whole address narrowed by the whole of it matched nothing, and an
    // empty first step is a picker that cannot be started -- which is what a
    // mapping arriving on `global/play` did.
    let typed = typed
        .trim()
        .split('/')
        .next()
        .unwrap_or_default()
        .to_lowercase();

    if !typed.is_empty() {
        out.retain(|(strip, name)| {
            name.to_lowercase().contains(&typed)
                || strip.to_string().to_lowercase().contains(&typed)
        });
    }

    out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    out
}

/// **The desk's own controls**, which stand on no strip and so have no first
/// step to choose: the whole address is one press.
///
/// `offers` had these and the picker must not lose them -- a mapping onto the
/// transport is what a new mapping arrives holding.
pub(crate) fn globals(global: &Global, typed: &str) -> Vec<ControlAddress> {
    let typed = typed
        .trim()
        .split('/')
        .next()
        .unwrap_or_default()
        .to_lowercase();

    api::GlobalControl::ALL
        .into_iter()
        .map(|control| ControlAddress::Global { control })
        .filter(|address| address.read(global).is_some())
        .filter(|address| typed.is_empty() || address.to_string().to_lowercase().contains(&typed))
        .collect()
}

/// **What one strip actually carries.**
///
/// Not every control that can be spelled: a monitor is an output's, a take is a
/// lane's, and an address built out of a strip that does not carry the control
/// reads as nothing. Offering one would be offering a mapping that never fires,
/// which is what `nothing_is_offered_that_the_desk_would_not_move` is for.
///
/// `read` is the existence test, the same question the field's own mark asks --
/// so a control offered here and a control the desk says is gone cannot
/// disagree.
pub(crate) fn controls(
    global: &Global,
    strip: api::ControlStrip,
) -> Vec<(ControlAddress, api::StripControl)> {
    api::StripControl::ALL
        .into_iter()
        .map(|control| (ControlAddress::Strip { strip, control }, control))
        .filter(|(address, _)| address.read(global).is_some())
        .collect()
}

/// **Which half of an address has been typed**, so the picker knows what to
/// offer next.
///
/// This is the whole of what makes it a picker rather than a list: an address is
/// a strip and a control, and until the strip is known there is nothing useful
/// to say about the control.
pub(crate) fn step(text: &str) -> Option<api::ControlStrip> {
    let (head, _) = text.trim().split_once('/')?;
    head.parse().ok()
}

/// A field for typing a control address, which offers what it could be and says
/// when it is not one.
#[function_component]
pub(crate) fn AddressField(props: &Props) -> Html {
    let global = use_context::<Global>().expect("missing global");
    let l10n = use_context::<L10n>().expect("missing l10n");

    let text = props.value.to_string();
    let standing = standing(&global, &text);

    let oninput = {
        let onchange = props.onchange.clone();

        Callback::from(move |e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            onchange.emit(input.value());
        })
    };

    // **The menu, and where it has got to.** An address is a strip and a
    // control; until the strip is known there is nothing useful to say about the
    // control, so `step` is what decides which list is offered.
    let open = use_state(|| false);
    let chosen = step(&text);

    let toggle = {
        let open = open.clone();
        Callback::from(move |_: MouseEvent| open.set(!*open))
    };

    let close = {
        let open = open.clone();
        Callback::from(move |()| open.set(false))
    };

    // Picking a strip writes it and the separator, which parses as unfinished --
    // no mark, and the menu moves on to the controls that strip has.
    let pick_strip = {
        let onchange = props.onchange.clone();

        Callback::from(move |strip: api::ControlStrip| {
            onchange.emit(format!("{strip}/"));
        })
    };

    let pick_control = {
        let onchange = props.onchange.clone();
        let open = open.clone();

        Callback::from(move |address: ControlAddress| {
            onchange.emit(address.to_string());
            open.set(false);
        })
    };

    // **A complete address is not a filter.** A field holding one and narrowing
    // the first step by it shows only what it already says -- and a mapping
    // arrives holding `global/play`, so the picker opened on nothing but the
    // desk's own controls. An address that is finished means "start again".
    let needle = match standing {
        Standing::Real | Standing::Absent => String::new(),
        _ => text.clone(),
    };

    let rows = match chosen {
        // The second step: what this strip has, by name.
        Some(strip) => controls(&global, strip)
            .into_iter()
            .map(|(address, control)| {
                let label = address
                    .read(&global)
                    .map(|look| crate::components::named(address, &look, &l10n).name)
                    .unwrap_or_else(|| AttrValue::from(control.to_string()));

                let pick = pick_control.clone();

                html! {
                    <button
                        type="button"
                        class="menu-item"
                        data-test="address-offer"
                        data-address={address.to_string()}
                        onclick={Callback::from(move |_: MouseEvent| pick.emit(address))}
                    >
                        {label}
                    </button>
                }
            })
            .collect::<Html>(),
        // The first: every strip the desk holds, by the name somebody has for
        // it rather than by the base64 its identifier prints as -- and the
        // desk's own controls beside them, which stand on no strip and so are
        // one press rather than two.
        None => {
            let strips = strips(&global, &l10n, &needle)
                .into_iter()
                .map(|(strip, name)| {
                    let pick = pick_strip.clone();

                    html! {
                        <button
                            type="button"
                            class="menu-item"
                            data-test="address-offer"
                            data-address={strip.to_string()}
                            onclick={Callback::from(move |_: MouseEvent| pick.emit(strip))}
                        >
                            {name}
                        </button>
                    }
                })
                .collect::<Html>();

            let globals = globals(&global, &needle)
                .into_iter()
                .map(|address| {
                    let label = address
                        .read(&global)
                        .map(|look| crate::components::named(address, &look, &l10n).name)
                        .unwrap_or_else(|| AttrValue::from(address.to_string()));

                    let pick = pick_control.clone();

                    html! {
                        <button
                            type="button"
                            class="menu-item"
                            data-test="address-offer"
                            data-address={address.to_string()}
                            onclick={Callback::from(move |_: MouseEvent| pick.emit(address))}
                        >
                            {label}
                        </button>
                    }
                })
                .collect::<Html>();

            html! { <>{strips}{globals}</> }
        }
    };

    let anchor = use_node_ref();

    html! {
        <span class="segmented address-field">
            <input
                type="text"
                class={classes!(
                    "input-text",
                    "fill",
                    matches!(standing, Standing::Absent).then_some("mistake"),
                )}
                value={props.value.clone()}
                disabled={props.disabled}
                data-test={props.test.clone()}
                data-standing={match standing {
                    Standing::Empty => "empty",
                    Standing::Unfinished => "unfinished",
                    Standing::Real => "real",
                    Standing::Absent => "absent",
                }}
                title={l10n.text("address-field-hint")}
                {oninput}
            />

            <button
                ref={anchor.clone()}
                type="button"
                class="btn"
                data-test="address-field-open"
                disabled={props.disabled}
                title={l10n.text("address-field-pick")}
                onclick={toggle}
            >
                <span class="icon chevron-down" />
            </button>

            if *open {
                <ContextMenu
                    icon="cursor-arrow-rays"
                    prompt={l10n.text(match chosen {
                        Some(_) => "address-field-control",
                        None => "address-field-strip",
                    })}
                    anchor={anchor.clone()}
                    on_close={close}
                >
                    <menu-group data-test="address-field-offers">{rows}</menu-group>
                </ContextMenu>
            }
        </span>
    }
}
