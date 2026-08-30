//! Typing a control address, with the desk offering what it could be.
//!
//! **Not [`crate::components::address_menu`]**, which is about *network*
//! addresses -- where livemix binds and which machine a peer is. Same word, and
//! the only thing the two have in common is that a person has to name something.
//! This one names a control of the mixer: `in:7/gain`.
//!
//! # It completes a segment at a time, and keeps no list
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

/// **What could come next**, given what has been typed.
///
/// Offers whole addresses rather than fragments: a list of endings a person has
/// to assemble is a puzzle, where a list of addresses is a choice. They are
/// filtered by what is typed so far, so the field narrows as it is filled in.
pub(crate) fn offers(global: &Global, text: &str) -> Vec<ControlAddress> {
    let typed = text.trim();

    let mut out = Vec::new();

    // Every strip the desk holds now, crossed with every control that needs
    // nothing else said about it. `Polarity` is left out on purpose -- it names
    // a channel, and how many there are is the strip's business; see
    // `StripControl::ALL`.
    let strips = {
        let ports = global.ports().borrow();
        let buses = global.buses().borrow();
        let dcas = global.dcas().borrow();

        let mut strips = Vec::new();

        for port in ports.values() {
            strips.push(api::ControlStrip::Port {
                direction: port.direction,
                port: port.id,
            });
        }

        for bus in buses.values() {
            strips.push(api::ControlStrip::Bus { bus: bus.id });
        }

        for dca in dcas.values() {
            strips.push(api::ControlStrip::Dca { dca: dca.id });
        }

        strips
    };

    for strip in strips {
        for control in api::StripControl::ALL {
            out.push(ControlAddress::Strip { strip, control });
        }
    }

    for control in api::GlobalControl::ALL {
        out.push(ControlAddress::Global { control });
    }

    // **Only what the desk can actually move.** An address built above out of a
    // strip that does not carry the control -- a monitor on an input, a take of
    // a DCA -- reads as nothing, and offering it would be offering a mapping
    // that never fires.
    out.retain(|address| address.read(global).is_some());

    // **Narrowed by what somebody would actually type, which is rarely the
    // address.** An identifier is printed as base64 (`in:AAAAAAAAAAc/gain`), so
    // matching the printed form alone means typing `in:7` offers nothing at all
    // -- the field would only complete for a person who already had the answer
    // on their clipboard. What is worth typing is the *name*: "kick" finds the
    // Kick channel's controls.
    //
    // Both, because pasting an address is the other half of this and has to keep
    // working; see `control-copy-address`.
    if !typed.is_empty() {
        let needle = typed.to_lowercase();

        out.retain(|address| {
            if address.to_string().starts_with(typed) {
                return true;
            }

            address
                .read(global)
                .is_some_and(|look| look.label.to_lowercase().contains(&needle))
        });
    }

    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use api::{Channel, Direction, Insertion, Kind, MidiMeter, Polarity, PortId, Signal, Style};

    use super::{Standing, offers, standing};
    use crate::Global;
    use crate::error::ErrorSink;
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

        let all = offers(&global, "")
            .into_iter()
            .map(|address| address.to_string())
            .collect::<Vec<_>>();

        assert!(all.contains(&gain()), "{all:?}");

        // The desk's own controls, which stand on no strip.
        assert!(all.iter().any(|a| a.starts_with("global/")), "{all:?}");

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

    /// Typing narrows the list, which is the whole of what makes it usable on a
    /// desk with a hundred strips.
    #[test]
    fn what_is_typed_narrows_what_is_offered() {
        let global = desk();

        // **By name, which is what a person has.** An identifier prints as
        // base64, so a field that matched only the printed address would
        // complete for nobody who did not already have it.
        let by_name = offers(&global, "kick")
            .into_iter()
            .map(|address| address.to_string())
            .collect::<Vec<_>>();

        assert!(by_name.contains(&gain()), "{by_name:?}");
        assert!(by_name.iter().all(|a| a.starts_with("in:")), "{by_name:?}");
        assert_eq!(offers(&global, "KICK").len(), by_name.len(), "case");

        // And by the address itself, so a pasted one still narrows.
        let printed = gain();
        let half = &printed[..printed.len() - 2];

        assert!(
            offers(&global, half)
                .iter()
                .any(|a| a.to_string() == printed),
            "a pasted address does not narrow to itself"
        );

        // A prefix nothing answers to offers nothing, rather than falling back
        // to everything.
        assert!(offers(&global, "nonesuch").is_empty());
    }
}

/// A field for typing a control address, which offers what it could be and says
/// when it is not one.
#[function_component]
pub(crate) fn AddressField(props: &Props) -> Html {
    let global = use_context::<Global>().expect("missing global");
    let l10n = use_context::<L10n>().expect("missing l10n");

    let text = props.value.to_string();
    let standing = standing(&global, &text);
    let offers = offers(&global, &text);

    let oninput = {
        let onchange = props.onchange.clone();

        Callback::from(move |e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            onchange.emit(input.value());
        })
    };

    // **One list, and the field is what points into it.** A `datalist` is the
    // browser's own completion: it filters as the field is typed, it is
    // reachable by keyboard without this component growing a focus model of its
    // own, and picking from it is an ordinary input event. What it is *not* is a
    // rich menu -- see the note in TODO.md; the description each row wants is
    // the reason to grow one.
    let list = props.test.as_ref().map(|test| format!("{test}-offers"));

    html! {
        <span class="segmented address-field">
            <input
                type="text"
                class={classes!(
                    "input-text",
                    "fill",
                    matches!(standing, Standing::Absent).then_some("mistake"),
                )}
                list={list.clone()}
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

            if let Some(list) = list {
                <datalist id={list} data-test="address-field-offers">
                    { for offers.iter().map(|address| {
                        let text = address.to_string();

                        // The name beside the address, which is what makes this
                        // a choice rather than a list of tokens. `named` is the
                        // same naming every other window uses.
                        let label = address
                            .read(&global)
                            .map(|look| crate::components::named(*address, &look, &l10n).name);

                        html! { <option value={text}>{label}</option> }
                    }) }
                </datalist>
            }
        </span>
    }
}
