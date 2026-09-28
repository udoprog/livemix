//! Typing a control address, with the desk offering what it could be.

use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::components::{ControlAddress, ControlAddressExt};
use crate::ctx::use_ctx;
use crate::l10n::L10n;
use crate::ui::{ContextMenu, MenuItem};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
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
    Empty,
    Unfinished,
    Real,
    Absent,
}

/// What the desk makes of some text in the field.
pub(crate) fn standing(global: &Global, l10n: &L10n, text: &str) -> Standing {
    if text.trim().is_empty() {
        return Standing::Empty;
    }

    let Ok(address) = text.parse::<ControlAddress>() else {
        return Standing::Unfinished;
    };

    match address.read(global, l10n).is_some() {
        true => Standing::Real,
        false => Standing::Absent,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use api::{Channel, Direction, Insertion, Kind, Polarity, PortId, Signal, Style};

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
            midi_enabled: false,
            carries: api::Carries::of(Signal::Audio),
            style: Style::default(),
            controllers: Vec::new(),
            analyze: false,
            meter: Insertion::PostFaderEffects,
            trim: 1.0,
            output_gain: 1.0,
            output_delay: 0,
            report_latency: None,
            polarity: Polarity::default(),
            balance: 0.0,
            monitor: false,
            record: false,
            desktop: false,
            device: false,
            width: api::STRIP_UNITS,
            layout: None,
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
        let l10n = L10n::new(crate::l10n::Locale::EN_US);

        assert_eq!(standing(&global, &l10n, ""), Standing::Empty);
        assert_eq!(standing(&global, &l10n, "   "), Standing::Empty);

        for half in ["i", "in", "in:", "in:7", "in:7/"] {
            assert_eq!(
                standing(&global, &l10n, half),
                Standing::Unfinished,
                "{half} was called a mistake while it was being typed"
            );
        }

        assert_eq!(standing(&global, &l10n, "in:7/gain"), Standing::Real);
        assert_eq!(standing(&global, &l10n, &gain()), Standing::Real);

        assert_eq!(standing(&global, &l10n, "in:99/gain"), Standing::Absent);
        assert_eq!(standing(&global, &l10n, "in:7/monitor"), Standing::Absent);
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

        let all = controls(&global, &l10n, strip)
            .into_iter()
            .map(|(address, _)| address.to_string())
            .collect::<Vec<_>>();

        assert!(all.contains(&gain()), "{all:?}");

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

        let printed = gain();
        let head = printed.split('/').next().expect("an address has a strip");

        assert!(
            strips(&global, &l10n, head)
                .iter()
                .any(|(strip, _)| strip.to_string() == head),
            "a pasted address does not narrow to itself"
        );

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

    for (strip, name) in &mut out {
        if name.trim().is_empty() {
            *name = strip.to_string();
        }
    }

    let _ = l10n;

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
pub(crate) fn globals(global: &Global, l10n: &L10n, typed: &str) -> Vec<ControlAddress> {
    let typed = typed
        .trim()
        .split('/')
        .next()
        .unwrap_or_default()
        .to_lowercase();

    api::GlobalControl::ALL
        .into_iter()
        .map(|control| ControlAddress::Global { control })
        .filter(|address| address.read(global, l10n).is_some())
        .filter(|address| typed.is_empty() || address.to_string().to_lowercase().contains(&typed))
        .collect()
}

/// **What one strip actually carries.**
pub(crate) fn controls(
    global: &Global,
    l10n: &L10n,
    strip: api::ControlStrip,
) -> Vec<(ControlAddress, api::StripControl)> {
    api::StripControl::ALL
        .into_iter()
        .map(|control| (ControlAddress::Strip { strip, control }, control))
        .filter(|(address, _)| address.read(global, l10n).is_some())
        .collect()
}

/// **Which half of an address has been typed**, so the picker knows what to
/// offer next.
pub(crate) fn step(text: &str) -> Option<api::ControlStrip> {
    let (head, _) = text.trim().split_once('/')?;
    head.parse().ok()
}

/// A field for typing a control address, which offers what it could be and says
/// when it is not one.
#[function_component]
pub(crate) fn AddressField(props: &Props) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<L10n>();

    let text = props.value.to_string();
    let standing = standing(&global, &l10n, &text);

    let oninput = use_callback(props.onchange.clone(), move |e: InputEvent, onchange| {
        let input: HtmlInputElement = e.target_unchecked_into();
        onchange.emit(input.value());
    });

    let open = use_state(|| false);
    let chosen = step(&text);

    let toggle = {
        let open = open.clone();
        use_callback(*open, move |_: MouseEvent, now| open.set(!*now))
    };

    let close = {
        let open = open.clone();
        use_callback((), move |(), ()| open.set(false))
    };

    let pick_strip = use_callback(
        props.onchange.clone(),
        move |strip: api::ControlStrip, onchange| {
            onchange.emit(format!("{strip}/"));
        },
    );

    let pick_control = {
        let open = open.clone();

        use_callback(
            props.onchange.clone(),
            move |address: ControlAddress, onchange| {
                onchange.emit(address.to_string());
                open.set(false);
            },
        )
    };

    let needle = match standing {
        Standing::Real | Standing::Absent => String::new(),
        _ => text.clone(),
    };

    let rows = match chosen {
        Some(strip) => controls(&global, &l10n, strip)
            .into_iter()
            .map(|(address, control)| {
                let label = address
                    .read(&global, &l10n)
                    .map(|look| crate::components::named(address, &look, &l10n).name)
                    .unwrap_or_else(|| AttrValue::from(control.to_string()));

                let pick = pick_control.clone();

                html! {
                    <MenuItem
                        test="address-offer"
                        address={address.to_string()}
                        onclick={Callback::from(move |_: MouseEvent| pick.emit(address))}
                    >
                        {label}
                    </MenuItem>
                }
            })
            .collect::<Html>(),
        None => {
            let strips = strips(&global, &l10n, &needle)
                .into_iter()
                .map(|(strip, name)| {
                    let pick = pick_strip.clone();

                    html! {
                        <MenuItem
                            test="address-offer"
                            address={strip.to_string()}
                            onclick={Callback::from(move |_: MouseEvent| pick.emit(strip))}
                        >
                            {name}
                        </MenuItem>
                    }
                })
                .collect::<Html>();

            let globals = globals(&global, &l10n, &needle)
                .into_iter()
                .map(|address| {
                    let label = address
                        .read(&global, &l10n)
                        .map(|look| crate::components::named(address, &look, &l10n).name)
                        .unwrap_or_else(|| AttrValue::from(address.to_string()));

                    let pick = pick_control.clone();

                    html! {
                        <MenuItem
                            test="address-offer"
                            address={address.to_string()}
                            onclick={Callback::from(move |_: MouseEvent| pick.emit(address))}
                        >
                            {label}
                        </MenuItem>
                    }
                })
                .collect::<Html>();

            html! { <>{strips}{globals}</> }
        }
    };

    let anchor = use_node_ref();

    html! {
        <span class="segmented">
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
                <icon name="chevron-down" />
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
                    {rows}
                </ContextMenu>
            }
        </span>
    }
}
