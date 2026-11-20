//! What MIDI hardware this machine is offering, and the press that names one.

use std::rc::Rc;

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::{ContextMenu, press};

/// Which offers no rule already names.
pub(crate) fn unclaimed<'a>(offers: &'a [MidiOffer], rules: &[api::Rule]) -> Vec<&'a MidiOffer> {
    offers
        .iter()
        .filter(|offer| !rules.iter().any(|rule| offer.matched(rule)))
        .collect()
}

/// Every MIDI device the graph is offering, over the two maps a window holds.
pub(crate) fn offers_of(global: &Global) -> Vec<MidiOffer> {
    let nodes = global.graph_nodes().borrow();
    let ports = global.graph_ports().borrow();
    offers(nodes.values(), ports.values())
}

/// One MIDI device the graph is offering, as a window lists it.
///
/// `internal` is whether livemix made the device rather than found it, read off
/// the node's identifier where the program minted it; see
/// [`api::is_synthetic`].
pub(crate) struct MidiOffer {
    pub(crate) label: String,
    pub(crate) rule: Option<api::Rule>,
    ports: Vec<api::Props>,
    pub(crate) device: Option<String>,
    pub(crate) internal: bool,
}

impl MidiOffer {
    /// Whether a stored device's rule names this one.
    pub(crate) fn matched(&self, rule: &api::Rule) -> bool {
        self.ports.iter().any(|props| rule.is_match(props))
    }
}

/// Every MIDI device the graph is offering.
pub(crate) fn offers<'a>(
    nodes: impl Iterator<Item = &'a api::GraphNode>,
    ports: impl Iterator<Item = &'a api::GraphPort>,
) -> Vec<MidiOffer> {
    let ports = ports.filter(|port| port.is_midi()).collect::<Vec<_>>();
    let mut out = Vec::new();

    for node in nodes {
        let mine = ports
            .iter()
            .copied()
            .filter(|port| port.node == node.id)
            .collect::<Vec<_>>();

        if mine.is_empty() {
            continue;
        }

        let mut groups = Vec::new();

        for port in &mine {
            let group = port.props.get("port.group");

            if !groups.contains(&group) {
                groups.push(group);
            }
        }

        let name = node.name();
        let internal = api::is_synthetic(node.id);

        if groups.len() < 2 {
            out.push(MidiOffer {
                label: node.label(),
                rule: name.map(|name| api::Rule::equals("node.name", name)),
                ports: mine.iter().map(|port| merged(node, port)).collect(),
                device: None,
                internal,
            });

            continue;
        }

        for group in groups {
            let members = mine
                .iter()
                .copied()
                .filter(|port| port.props.get("port.group") == group)
                .collect::<Vec<_>>();

            let mut aliases = Vec::new();

            for port in &members {
                if let Some(alias) = port.props.get("port.alias")
                    && !aliases.contains(&alias)
                {
                    aliases.push(alias);
                }
            }

            let rule = match (name, aliases.is_empty()) {
                (Some(name), false) => Some(api::Rule::all([
                    api::Rule::equals("node.name", name),
                    api::Rule::any(
                        aliases
                            .iter()
                            .map(|alias| api::Rule::equals("port.alias", *alias)),
                    ),
                ])),
                _ => None,
            };

            let label = device_label(&aliases)
                .or_else(|| members.first().map(|port| port.label()))
                .unwrap_or_else(|| node.label());

            out.push(MidiOffer {
                label: label.clone(),
                rule,
                ports: members.iter().map(|port| merged(node, port)).collect(),
                device: None,
                internal,
            });

            if aliases.len() > 1 {
                for alias in &aliases {
                    let Some(name) = name else {
                        continue;
                    };

                    let ports = members
                        .iter()
                        .filter(|port| port.props.get("port.alias") == Some(*alias))
                        .map(|port| merged(node, port))
                        .collect::<Vec<_>>();

                    out.push(MidiOffer {
                        label: endpoint_label(alias, Some(label.as_str()))
                            .unwrap_or_else(|| (*alias).to_owned()),
                        rule: Some(api::Rule::all([
                            api::Rule::equals("node.name", name),
                            api::Rule::equals("port.alias", *alias),
                        ])),
                        ports,
                        device: Some(label.clone()),
                        internal,
                    });
                }
            }
        }
    }

    out.sort_by(|a, b| {
        let a_key = (
            a.device.clone().unwrap_or_else(|| a.label.clone()),
            a.device.is_some(),
            a.label.clone(),
        );
        let b_key = (
            b.device.clone().unwrap_or_else(|| b.label.clone()),
            b.device.is_some(),
            b.label.clone(),
        );
        a_key.cmp(&b_key)
    });
    out
}

/// The endpoint half of a bridged alias: what follows the colon in
/// `<client>:<port>`, with the client's own name taken off the front of it.
fn endpoint_label(alias: &str, device: Option<&str>) -> Option<String> {
    let (client, endpoint) = alias.split_once(':')?;
    let endpoint = endpoint.trim();

    let device = device.unwrap_or(client);

    let endpoint = match endpoint.strip_prefix(device) {
        Some(rest) if rest.starts_with([' ', '-', '_']) => rest.trim_start_matches([' ', '-', '_']),
        _ => endpoint,
    };

    (!endpoint.is_empty()).then(|| endpoint.to_owned())
}

/// What a bridged device is called: the half of `port.alias` before the colon,
/// where every alias of the device agrees on it.
fn device_label(aliases: &[&str]) -> Option<String> {
    let mut named: Option<&str> = None;

    for alias in aliases {
        let (client, _) = alias.split_once(':')?;

        if client.is_empty() || *named.get_or_insert(client) != client {
            return None;
        }
    }

    named.map(str::to_owned)
}

/// One port's properties over its node's, owned, which is what a rule is
/// matched against. [`api::GraphPort::matched`] is the same union borrowed, and
/// the port's own win there for the reason they win here.
fn merged(node: &api::GraphNode, port: &api::GraphPort) -> api::Props {
    let mut props = node.props.clone();

    for (key, value) in &port.props {
        props.insert(key.clone(), value.clone());
    }

    props
}

#[cfg(test)]
mod tests {
    use super::{device_label, offers};

    /// One MIDI port as the sequencer bridge publishes it: what it carries,
    /// which client of the bridge it belongs to, and the two names it goes by.
    fn midi_port(
        at: u32,
        node: u32,
        direction: api::Direction,
        group: &str,
        name: &str,
        alias: &str,
    ) -> api::GraphPort {
        api::GraphPort {
            id: api::GlobalId::new(at),
            node: api::GlobalId::new(node),
            direction,
            props: [
                ("format.dsp", "8 bit raw midi"),
                ("port.group", group),
                ("port.name", name),
                ("port.alias", alias),
            ]
            .into_iter()
            .collect(),
        }
    }

    /// A bare node, for the graph shapes that are only about their ports.
    fn named(at: u32, name: &str) -> api::GraphNode {
        api::GraphNode {
            id: api::GlobalId::new(at),
            props: [("node.name", name)].into_iter().collect(),
        }
    }

    /// **What livemix supplies is told from what it found by the identifier it
    /// minted**, which is what lets the picker separate the two under headings.
    /// Nothing in a node's properties is asked: a hardware maker can write any
    /// of them, and the reserved identifier is the one thing that cannot be
    /// claimed by accident.
    #[test]
    fn the_picker_knows_which_devices_livemix_supplies() {
        let instrument = api::GraphNode {
            id: api::VIRTUAL_INSTRUMENT_NODE,
            props: [
                ("node.name", api::VIRTUAL_INSTRUMENT_NAME),
                ("node.description", "Virtual Instrument"),
            ]
            .into_iter()
            .collect(),
        };

        let nodes = [instrument, named(51, "Minilab3")];

        let ports = [
            midi_port(
                api::VIRTUAL_INSTRUMENT_PORT.get(),
                api::VIRTUAL_INSTRUMENT_NODE.get(),
                api::Direction::Output,
                "own",
                "playback",
                "livemix:playback",
            ),
            midi_port(
                154,
                51,
                api::Direction::Output,
                "client_28",
                "Minilab3: MIDI (capture)",
                "Minilab3:Minilab3 MIDI",
            ),
        ];

        let offers = offers(nodes.iter(), ports.iter());

        let split = |internal: bool| {
            offers
                .iter()
                .filter(|offer| offer.internal == internal)
                .map(|offer| offer.label.as_str())
                .collect::<Vec<_>>()
        };

        assert_eq!(split(true), ["Virtual Instrument"]);
        assert_eq!(split(false), ["Minilab3"]);
    }

    /// **Every ALSA MIDI device on a Linux machine arrives on one node.**
    #[test]
    fn a_bridge_offers_each_device_on_it_and_not_itself() {
        let nodes = [named(51, "Midi-Bridge")];

        let ports = [
            midi_port(
                52,
                51,
                api::Direction::Input,
                "client_14",
                "Midi Through: Port-0 (playback)",
                "Midi Through:Midi Through Port-0",
            ),
            midi_port(
                54,
                51,
                api::Direction::Output,
                "client_14",
                "Midi Through: Port-0 (capture)",
                "Midi Through:Midi Through Port-0",
            ),
            midi_port(
                235,
                51,
                api::Direction::Input,
                "client_28",
                "Minilab3: MIDI (playback)",
                "Minilab3:Minilab3 MIDI",
            ),
            midi_port(
                154,
                51,
                api::Direction::Output,
                "client_28",
                "Minilab3: MIDI (capture)",
                "Minilab3:Minilab3 MIDI",
            ),
            midi_port(
                173,
                51,
                api::Direction::Input,
                "client_28",
                "Minilab3: MCU/HUI (playback)",
                "Minilab3:Minilab3 MCU/HUI",
            ),
            midi_port(
                279,
                51,
                api::Direction::Output,
                "client_28",
                "Minilab3: MCU/HUI (capture)",
                "Minilab3:Minilab3 MCU/HUI",
            ),
        ];

        let offers = offers(nodes.iter(), ports.iter());

        let labels = offers
            .iter()
            .map(|offer| offer.label.as_str())
            .collect::<Vec<_>>();

        assert_eq!(labels, ["Midi Through", "Minilab3", "MCU/HUI", "MIDI"]);

        let headings = offers
            .iter()
            .map(|offer| offer.device.as_deref())
            .collect::<Vec<_>>();

        assert_eq!(
            headings,
            [None, None, Some("Minilab3"), Some("Minilab3")],
            "an endpoint must say which device it belongs to"
        );

        let mcu = offers
            .iter()
            .find(|offer| offer.label == "MCU/HUI")
            .expect("the MCU endpoint");

        assert_eq!(
            mcu.rule.as_ref().map(ToString::to_string).as_deref(),
            Some(
                "node.name = \"Midi-Bridge\" and \
                 port.alias = \"Minilab3:Minilab3 MCU/HUI\""
            )
        );

        assert_eq!(mcu.ports.len(), 2);

        let minilab = &offers[1];

        assert_eq!(minilab.ports.len(), 4);

        assert_eq!(
            minilab.rule.as_ref().map(ToString::to_string).as_deref(),
            Some(
                "node.name = \"Midi-Bridge\" and \
                 (port.alias = \"Minilab3:Minilab3 MIDI\" \
                 or port.alias = \"Minilab3:Minilab3 MCU/HUI\")"
            )
        );

        let rule = minilab.rule.clone().unwrap();
        assert!(minilab.matched(&rule));
        assert!(!offers[0].matched(&rule));
    }

    /// **A node carrying one device is still that device**, which is every
    /// other MIDI node there is: an application, a synth, a BLE server whose
    /// two ports are one thing. Splitting on `port.alias` alone would have made
    /// this two devices, each reachable in one direction.
    #[test]
    fn a_node_carrying_one_device_is_offered_whole() {
        let nodes = [named(56, "bluez_midi.server")];

        let ports = [
            midi_port(57, 56, api::Direction::Input, "group.0", "in", "in"),
            midi_port(58, 56, api::Direction::Output, "group.0", "out", "out"),
        ];

        let offers = offers(nodes.iter(), ports.iter());

        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].label, "bluez_midi.server");
        assert_eq!(offers[0].ports.len(), 2);

        assert_eq!(
            offers[0].rule.as_ref().map(ToString::to_string).as_deref(),
            Some("node.name = \"bluez_midi.server\"")
        );
    }

    /// **A second `Midi/Bridge` node is a second bridge, not a second group on
    /// the first one.** A running daemon can publish `Midi-Bridge` (the ALSA
    /// sequencer, grouped by `port.group`) beside `bluez_midi.server` (one
    /// ungrouped device) at once, and every fixture above only ever put one
    /// bridge kind in the graph at a time. `offers` walks nodes one at a time,
    /// so nothing here should need to change to keep them apart - this proves
    /// it rather than assuming it.
    #[test]
    fn two_bridges_on_the_same_graph_are_kept_apart() {
        let nodes = [named(51, "Midi-Bridge"), named(56, "bluez_midi.server")];

        let ports = [
            midi_port(
                52,
                51,
                api::Direction::Input,
                "client_14",
                "Midi Through: Port-0 (playback)",
                "Midi Through:Midi Through Port-0",
            ),
            midi_port(
                54,
                51,
                api::Direction::Output,
                "client_14",
                "Midi Through: Port-0 (capture)",
                "Midi Through:Midi Through Port-0",
            ),
            midi_port(
                235,
                51,
                api::Direction::Input,
                "client_28",
                "Minilab3: MIDI (playback)",
                "Minilab3:Minilab3 MIDI",
            ),
            midi_port(
                154,
                51,
                api::Direction::Output,
                "client_28",
                "Minilab3: MIDI (capture)",
                "Minilab3:Minilab3 MIDI",
            ),
            midi_port(57, 56, api::Direction::Input, "group.0", "in", "in"),
            midi_port(58, 56, api::Direction::Output, "group.0", "out", "out"),
        ];

        let offers = offers(nodes.iter(), ports.iter());

        let labels = offers
            .iter()
            .map(|offer| offer.label.as_str())
            .collect::<Vec<_>>();

        assert_eq!(labels, ["Midi Through", "Minilab3", "bluez_midi.server"]);

        let bluez = offers
            .iter()
            .find(|offer| offer.label == "bluez_midi.server")
            .expect("the BLE server");

        assert_eq!(
            bluez.rule.as_ref().map(ToString::to_string).as_deref(),
            Some("node.name = \"bluez_midi.server\"")
        );

        let minilab = offers
            .iter()
            .find(|offer| offer.label == "Minilab3")
            .expect("the keyboard on the ALSA bridge");

        assert_eq!(
            minilab.rule.as_ref().map(ToString::to_string).as_deref(),
            Some(
                "node.name = \"Midi-Bridge\" and \
                 port.alias = \"Minilab3:Minilab3 MIDI\""
            )
        );

        let bluez_rule = bluez.rule.clone().unwrap();
        assert!(bluez.matched(&bluez_rule));
        assert!(
            !minilab.matched(&bluez_rule),
            "the BLE server's rule must not also claim the ALSA bridge's keyboard"
        );

        let minilab_rule = minilab.rule.clone().unwrap();
        assert!(minilab.matched(&minilab_rule));
        assert!(
            !bluez.matched(&minilab_rule),
            "the keyboard's rule must not also claim the BLE server"
        );
    }

    /// A node with nothing but audio on it is not a MIDI device, and a node
    /// with no ports at all is nothing to offer.
    #[test]
    fn only_a_node_with_a_midi_port_is_offered() {
        let nodes = [named(1, "an-interface"), named(2, "a-silent-thing")];

        let ports = [api::GraphPort {
            id: api::GlobalId::new(3),
            node: api::GlobalId::new(1),
            direction: api::Direction::Output,
            props: [
                ("format.dsp", "32 bit float mono audio"),
                ("port.name", "capture_FL"),
            ]
            .into_iter()
            .collect(),
        }];

        assert!(offers(nodes.iter(), ports.iter()).is_empty());
    }

    /// The client half of `port.alias` is the only place a bridged device's
    /// name is written down — and it is read only where every endpoint of the
    /// device agrees on it, since a disagreement means the form is not the one
    /// this is reading.
    #[test]
    fn a_bridged_device_is_named_by_what_its_aliases_agree_on() {
        assert_eq!(
            device_label(&["Minilab3:Minilab3 MIDI", "Minilab3:Minilab3 ALV"]),
            Some("Minilab3".to_owned())
        );

        assert_eq!(
            device_label(&["AG06/AG03:AG06/AG03 MIDI 1"]),
            Some("AG06/AG03".to_owned())
        );

        assert_eq!(device_label(&["in", "out"]), None);
        assert_eq!(device_label(&["a:one", "b:two"]), None);
        assert_eq!(device_label(&[":one"]), None);
        assert_eq!(device_label(&[]), None);
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct AddDeviceProps {
    pub(crate) port: api::PortId,
    pub(crate) channel: u32,
    pub(crate) rules: Rc<Vec<api::Rule>>,
    pub(crate) test: AttrValue,
}

/// **Naming hardware, as one control drawn the same wherever it appears.**
#[function_component]
pub(crate) fn AddDevice(props: &AddDeviceProps) -> Html {
    let global = use_ctx::<Global>();
    let l10n = use_ctx::<Phrases>();

    let open = use_state(|| false);
    let anchor = use_node_ref();

    let offers = offers_of(&global);
    let rows = unclaimed(&offers, &props.rules);

    let onopen = {
        let open = open.clone();
        use_callback(*open, move |_: MouseEvent, now| open.set(!*now))
    };

    let on_close = {
        let open = open.clone();
        use_callback((), move |(), ()| open.set(false))
    };

    let menu = open.then(|| {
        let choice = |offer: &&MidiOffer| {
            let onclick = offer.rule.clone().map(|rule| {
                let global = global.clone();
                let open = open.clone();
                let port = props.port;
                let channel = props.channel;

                Callback::from(move |_: MouseEvent| {
                    global.add_graph_link(port, channel, rule.clone());
                    open.set(false);
                })
            });

            let live = onclick.is_some();

            html! {
                <menu-item
                    class={classes!(sockel::class::MENU_ITEM, class::MENU_OFFER)}
                    tabindex="0"
                    aria-disabled={(!live).then_some(AttrValue::from("true"))}
                    data-test={format!(
                        "{}-{}",
                        props.test,
                        if offer.device.is_some() { "port" } else { "row" },
                    )}
                    {onclick}
                    onkeydown={live.then(press)}
                >
                    <span class={classes!(
                        class::MENU_LEAD,
                        offer.device.is_some().then_some(class::MENU_LEAD_INSET),
                    )}>{offer.label.clone()}</span>
                    if let Some(device) = offer.device.clone() {
                        <menu-note>{device}</menu-note>
                    }
                </menu-item>
            }
        };

        let (own, hardware): (Vec<_>, Vec<_>) =
            rows.iter().copied().partition(|offer| offer.internal);

        let split = !own.is_empty() && !hardware.is_empty();

        let group = |offers: &[&MidiOffer], heading: &'static str, rule: bool| {
            html! {
                <>
                    if split {
                        if rule {
                            <separator />
                        }
                        <menu-label>{l10n.text(heading)}</menu-label>
                    }
                    <menu-group class={class::COLUMNS}>{for offers.iter().map(&choice)}</menu-group>
                </>
            }
        };

        let body = if rows.is_empty() {
            html! {
                <p class={class::EMPTY_PAGE} data-test={format!("{}-none", props.test)}>
                    {l10n.text("midi-add-device-none")}
                </p>
            }
        } else {
            html! {
                <>
                    if !own.is_empty() {
                        {group(&own, "midi-add-device-own", false)}
                    }
                    if !hardware.is_empty() {
                        {group(&hardware, "midi-add-device-hardware", true)}
                    }
                </>
            }
        };

        html! {
            <ContextMenu
                icon="plus"
                prompt={l10n.text("midi-add-device")}
                help={l10n.text("midi-add-device-hint")}
                anchor={anchor.clone()}
                test={format!("{}-menu", props.test)}
                on_close={on_close.clone()}
            >
                {body}
            </ContextMenu>
        }
    });

    html! {
        <>
            <button
                ref={anchor.clone()}
                type="button"
                class={class::ADD_DEVICE}
                data-test={props.test.clone()}
                title={l10n.text("midi-add-device-hint")}
                onclick={onopen}
            >
                <icon name="cpu-chip" aria-hidden="true" />
            </button>
            {menu}
        </>
    }
}
