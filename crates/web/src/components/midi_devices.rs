//! What MIDI devices this desk knows about, and the presses that change them.
//!
//! **One answer, rendered three ways.** The settings page names devices and sets
//! what each is for; the rules window writes the rule that finds one; the
//! traffic window lists what has been heard and offers to connect what has not.
//! All three are asking the same two questions — *what is the graph offering*
//! and *what have we stored* — and all three were about to answer them
//! separately.
//!
//! That is not a tidy-up. The first duplicate was already written and already
//! divergent: a second `retire` that could retire but not restore, beside the
//! one that could do both. **Two doors onto one decision is how a decision stops
//! being one**, and this decision in particular — that removing a device *marks*
//! its row rather than dropping it — is the one that cost every MIDI mapping the
//! user had made when it was got wrong.
//!
//! So the actions here are plain functions over [`Global`]. A window renders
//! them in its own shape and none of them owns the answer.

use api::MidiDeviceId;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::l10n::L10n;
use crate::ui::ContextMenu;

/// Every MIDI device this desk holds, **retired ones included**.
///
/// Retirement is not a filter on this list. A retired device still exists —
/// that is the whole point of marking rather than deleting — and every view has
/// a reason to see one: the settings page offers to restore it, the rules window
/// is where its rule is read, and the traffic window has to say *retired* rather
/// than leaving a device that stopped working unexplained.
///
/// What retirement changes is that nothing is listened to, which is the
/// server's business and enforced in `midi_surfaces`.
pub(crate) fn devices(global: &Global) -> Vec<(MidiDeviceId, api::MidiDevice)> {
    global
        .configs()
        .borrow()
        .iter()
        .filter_map(|(key, payload)| {
            Some((
                api::MidiDevice::id_of(key)?,
                api::MidiDevice::decode(payload)?,
            ))
        })
        .collect()
}

/// Which offers nothing stored already names.
///
/// **The stored rows are matched whether or not they are retired, and this must
/// not be "fixed" to skip a retired one.** Excluding them would offer the same
/// keyboard to add again, and adding mints a fresh identifier — which orphans
/// every mapping learned against the old one. That is the entire bug this
/// feature exists downstream of. A retired device is *restored*, not re-added;
/// that is what keeps the identifier, and the identifier is what the mappings
/// name.
pub(crate) fn unclaimed<'a>(
    offers: &'a [MidiOffer],
    devices: &[(MidiDeviceId, api::MidiDevice)],
) -> Vec<&'a MidiOffer> {
    offers
        .iter()
        .filter(|offer| !devices.iter().any(|(_, d)| offer.matched(&d.rule)))
        .collect()
}

/// Every MIDI device the graph is offering, over the two maps a window holds.
///
/// [`offers`] is the whole of it; this is that over [`Global`], so the answer
/// can be tested against the shape of a graph without anything being plugged
/// in.
pub(crate) fn offers_of(global: &Global) -> Vec<MidiOffer> {
    let nodes = global.graph_nodes().borrow();
    let ports = global.graph_ports().borrow();
    offers(nodes.values(), ports.values())
}

/// Read one device back, move it, and write the whole row.
///
/// One editor for every field, because they are one gesture apiece and the same
/// three steps either way: read the row back, move one thing, write the whole
/// row. Answers whether anything moved, so a press that changes nothing is not
/// a write and not a redraw.
pub(crate) fn edit(
    global: &Global,
    id: MidiDeviceId,
    edit: impl FnOnce(&mut api::MidiDevice) -> bool,
) -> bool {
    let key = api::MidiDevice::key(id);

    let Some(mut device) = global
        .configs()
        .borrow()
        .get(&key)
        .and_then(api::MidiDevice::decode)
    else {
        return false;
    };

    if !edit(&mut device) {
        return false;
    }

    if let Some(payload) = device.encode() {
        global.set_config(key, payload, api::MidiDevice::SCOPE);
    }

    true
}

/// Retire a device, or bring one back.
///
/// **The one door for this, and it has to stay the one door.** Removing a
/// device marks the row rather than dropping it, because a mapping names its
/// device by the identifier this row is keyed by — deleting the row orphaned
/// every mapping against an id nothing would ever match again. See
/// [`api::MidiDevice::gone`].
///
/// It takes `gone` rather than only retiring, because **restore is not a
/// settings-page gesture just because that is where it was first drawn**: any
/// window listing a retired device is a window that may offer to bring it back,
/// and a door that only shuts is half a door.
pub(crate) fn retire(global: &Global, id: MidiDeviceId, gone: bool) -> bool {
    edit(global, id, |device| {
        if device.gone == gone {
            return false;
        }

        device.gone = gone;
        true
    })
}

/// Name a new device by a rule.
///
/// The identifier is minted here and nowhere else. It is drawn at random for
/// the reason every stored identifier is, and **it names the act of adding**:
/// re-adding the same hardware makes a different device, which is why a retired
/// row is restored rather than added again.
pub(crate) fn add(global: &Global, rule: api::Rule) {
    let device = api::MidiDevice {
        rule,
        // Unnamed: a page draws what the graph calls it, so a stored copy would
        // be a second name to keep in step with the first.
        name: None,
        role: api::MidiRole::default(),
        // Off until somebody says the hardware has something to move; see
        // `api::MidiDevice::feedback`.
        feedback: false,
        // And off until somebody says other machines may listen to it.
        advertise: false,
        gone: false,
    };

    if let Some(payload) = device.encode() {
        global.set_config(
            api::MidiDevice::key(MidiDeviceId::new(crate::ui::random_u64())),
            payload,
            api::MidiDevice::SCOPE,
        );
    }
}

/// One MIDI device the graph is offering, as the settings page lists it.
pub(crate) struct MidiOffer {
    /// What to call it.
    pub(crate) label: String,
    /// The rule that names it, which is what the Add press stores. `None` for
    /// something the graph gives nothing stable to write a rule against, which
    /// is offered unpressable rather than left out: what is on the machine is
    /// what the list is for.
    pub(crate) rule: Option<api::Rule>,
    /// Each port this offer stands for, as its own properties over its node's —
    /// which is what a rule is matched against, here and in the backend that
    /// resolves one (`audio::control::matching_ports`).
    ports: Vec<api::Props>,
    /// The device this is one endpoint *of*, for an offer that is a single port
    /// rather than a whole device. `None` is the whole device.
    ///
    /// **Because a device is not always one thing you want all of.** A bridge
    /// hangs several protocols off one node, and naming the lot binds a rule
    /// that matches every one of them — so a keyboard and the control surface
    /// beside it arrive on the same ear and their messages mix. Being able to
    /// name one endpoint is what stops that, and the device name is what makes
    /// a list of endpoints readable rather than a column of near-identical
    /// aliases.
    pub(crate) device: Option<String>,
}

impl MidiOffer {
    /// Whether a stored device's rule names this one.
    ///
    /// Any port of it, because a rule is written against a *port* and a device
    /// is several: one naming what a surface listens on has still named the
    /// device, and one naming the node has named all of them.
    pub(crate) fn matched(&self, rule: &api::Rule) -> bool {
        self.ports.iter().any(|props| rule.is_match(props))
    }
}

/// Every MIDI device the graph is offering.
///
/// **A node is a device, unless the node is a bridge carrying several.** That
/// exception is not exotic: it is how every ALSA MIDI device on a Linux machine
/// arrives. PipeWire's sequencer bridge publishes *one* node, `Midi-Bridge`,
/// and puts every keyboard, every control surface and the MIDI socket on the
/// audio interface on it as port pairs — so a list built by node offered a
/// single row called `Midi-Bridge`, standing for all of them at once, and no
/// device on the machine could be named. A rule stored from that row matches
/// every keyboard plugged in, which is not what anybody pressing it meant.
///
/// What says which ports are one device is `port.group`, which is PipeWire's
/// own answer to exactly that question — one value per sequencer client — and
/// a node whose MIDI ports carry one group (or none) is the ordinary case and
/// is still offered whole. A device is split out only where the graph has said
/// there is more than one.
///
/// **The group is what it is grouped by and not what it is named by.** A
/// group is `client_28`, an ALSA sequencer client number that is drawn again on
/// the next plug, so a rule holding one names a different device after a
/// reboot. `port.alias` is what survives, so that is what the rule enumerates —
/// one alias per endpoint the device presents, both directions of each, since a
/// capture port and the playback port beside it carry the same alias and a
/// surface with motors on it is reached through the second.
pub(crate) fn offers<'a>(
    nodes: impl Iterator<Item = &'a api::GraphNode>,
    ports: impl Iterator<Item = &'a api::GraphPort>,
) -> Vec<MidiOffer> {
    let ports = ports.filter(|port| port.is_midi()).collect::<Vec<_>>();
    let mut out = Vec::new();

    for node in nodes {
        // In the order they were handed over, which is what the groups below
        // come out in and so what a device's aliases are enumerated in.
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

        // One group, or a graph that says nothing about groups at all: the node
        // is the device, which is every ordinary case — an application, a synth,
        // a keyboard that publishes a node of its own.
        if groups.len() < 2 {
            out.push(MidiOffer {
                label: node.label(),
                // Exactly what the node calls itself. A rule that *matched* on a
                // prefix would be livemix guessing which part of a name is the
                // device and which part is the session — and the rules window is
                // where somebody who knows the answer widens it.
                rule: name.map(|name| api::Rule::equals("node.name", name)),
                ports: mine.iter().map(|port| merged(node, port)).collect(),
                device: None,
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

            // A group whose ports say nothing about themselves is one no rule
            // can name — the node's name catches every other group on the
            // bridge with it, which is the fault this whole function is about.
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
            });

            // **And one per endpoint, so a device does not have to be taken
            // whole.** A bridge carrying a keyboard and a control surface on one
            // node is named by one rule today, and both arrive on the same ear
            // with their messages mixed. Naming a single `port.alias` is what
            // separates them.
            //
            // Offered *beside* the whole device rather than instead of it:
            // taking the lot is the ordinary case and the one nearly everybody
            // wants, and a list that offered only endpoints would make the
            // common gesture the fiddly one.
            //
            // Nothing here when the group has one endpoint: that offer would be
            // the device's own, said twice.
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
                        // The endpoint's half of the alias, which is what
                        // distinguishes it from its siblings; the device's half
                        // is the heading they are grouped under.
                        label: endpoint_label(alias, Some(label.as_str()))
                            .unwrap_or_else(|| (*alias).to_owned()),
                        rule: Some(api::Rule::all([
                            api::Rule::equals("node.name", name),
                            api::Rule::equals("port.alias", *alias),
                        ])),
                        ports,
                        device: Some(label.clone()),
                    });
                }
            }
        }
    }

    // Whole devices first and then their endpoints, so a list reads as a device
    // with its parts under it rather than as one flat run in which the two kinds
    // are told apart only by indentation.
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
///
/// The opposite half from [`device_label`], and for the opposite reason. That
/// one answers "which device is this", which every endpoint of a device agrees
/// on; this answers "which endpoint", which is the only thing they differ by.
///
/// **The prefix has to go or the answer is the question repeated.** The
/// sequencer bridge writes `Minilab3:Minilab3 MCU/HUI`, so the endpoint half
/// still carries the client name — and a list under a heading reading
/// `Minilab3` would say `Minilab3 MIDI` and `Minilab3 MCU/HUI` beneath it,
/// which is the device named three times and the endpoint hidden in the middle
/// of it.
///
/// Only where it is a whole word: a device called `Mini` must not turn its
/// `Minilab3 MIDI` endpoint into `lab3 MIDI`.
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
///
/// That form is the sequencer bridge's own (`<client>:<port>`, so
/// `Minilab3:Minilab3 MIDI`), and the client half is the only place the name of
/// a bridged device is written down at all — the node is called `Midi-Bridge`
/// and the port name has the endpoint and the direction on it. Where the
/// aliases disagree, or carry no colon, this answers nothing rather than
/// guessing, and the caller falls back to what a port calls itself.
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

    /// **Every ALSA MIDI device on a Linux machine arrives on one node.**
    ///
    /// This is `pw-dump` on the machine this was written against, cut down: a
    /// `Midi-Bridge` carrying a keyboard, an audio interface's MIDI socket and
    /// the kernel's own through-port, each a client of the bridge with a port
    /// each way. Listed by node it was one row called *Midi-Bridge*, which is
    /// not a device anybody has, and the rule it stored named all three at once.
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

        // The two devices on the bridge, and under the one with two endpoints,
        // those endpoints by their own names. **The bridge itself is still not
        // among them**, which is what this test has always been about.
        assert_eq!(labels, ["Midi Through", "Minilab3", "MCU/HUI", "MIDI"]);

        // A whole device carries no heading; an endpoint is headed by the device
        // it is part of, which is what makes a run of aliases readable.
        let headings = offers
            .iter()
            .map(|offer| offer.device.as_deref())
            .collect::<Vec<_>>();

        assert_eq!(
            headings,
            [None, None, Some("Minilab3"), Some("Minilab3")],
            "an endpoint must say which device it belongs to"
        );

        // **The endpoint's rule names one alias, not the device's two.** That is
        // the whole point of offering it: a bridge hangs several protocols off
        // one node, and a rule matching all of them puts a keyboard and a
        // control surface on the same ear with their messages mixed.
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

        // Both directions of that one endpoint, and only that one.
        assert_eq!(mcu.ports.len(), 2);

        let minilab = &offers[1];

        // Both endpoints and both directions of each, since a rule is what the
        // ear is linked by and a surface with motors on it is written to.
        assert_eq!(minilab.ports.len(), 4);

        // Named by what survives the next plug. `port.group` is the sequencer
        // client number and is not it.
        assert_eq!(
            minilab.rule.as_ref().map(ToString::to_string).as_deref(),
            Some(
                "node.name = \"Midi-Bridge\" and \
                 (port.alias = \"Minilab3:Minilab3 MIDI\" \
                 or port.alias = \"Minilab3:Minilab3 MCU/HUI\")"
            )
        );

        // And that rule names this device and no other on the bridge.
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
    /// What a browser test finds this by. The button is `<test>`, the menu
    /// `<test>-menu`, and each row in it `<test>-row`, which is the naming the
    /// address menu already uses: a menu named the same as the press that opens
    /// it would be a second element answering one selector.
    pub(crate) test: AttrValue,
}

/// **Naming a device, as one control drawn the same wherever it appears.**
///
/// The settings page and the traffic window both offer to connect what the graph
/// is showing, and both wrote their own list: a run of rows with a button on
/// each, which is a form and not a menu. It reads as a wall of near-identical
/// lines with no way in, it grows down the page with every device on the machine,
/// and the two copies were free to drift.
///
/// So it is a press that opens a menu, the way every other "choose one of these"
/// on the desk is. The list is as long as the machine has hardware, which is the
/// case a popover exists for.
///
/// **Retired devices are not offered.** [`unclaimed`] matches a stored rule
/// whether or not the row is retired, deliberately: adding mints a fresh
/// identifier and every mapping names the old one. A retired device comes back
/// through *restore*, and that is the whole reason this list is not simply
/// "everything the graph has".
#[function_component]
pub(crate) fn AddDevice(props: &AddDeviceProps) -> Html {
    let global = use_context::<Global>().expect_throw("missing global");
    let l10n = use_context::<L10n>().expect_throw("missing l10n");

    let open = use_state(|| false);
    let anchor = use_node_ref();

    let offers = offers_of(&global);
    let stored = devices(&global);
    let rows = unclaimed(&offers, &stored);

    // Toggles rather than only opening: the press that put a menu up is the
    // first place somebody reaches to take it down again, and a button that
    // only ever opens leaves the backdrop as the only way out.
    let onopen = {
        let open = open.clone();
        Callback::from(move |_: MouseEvent| open.set(!*open))
    };

    let on_close = {
        let open = open.clone();
        Callback::from(move |()| open.set(false))
    };

    let menu = open.then(|| {
        let choices = rows.iter().map(|offer| {
            // `None` is a device the graph gives nothing stable to write a rule
            // against. Offered unpressable rather than left out, which is the
            // settings page's own reasoning: what is on the machine is what the
            // list is for, and a device missing from it reads as one livemix
            // cannot see at all.
            let onclick = offer.rule.clone().map(|rule| {
                let global = global.clone();
                let open = open.clone();

                Callback::from(move |_: MouseEvent| {
                    add(&global, rule.clone());
                    open.set(false);
                })
            });

            // An endpoint is drawn under the device it belongs to and named by
            // its own half of the alias; a whole device is named outright. The
            // second column carries the device for an endpoint, so the run reads
            // down either side -- the same argument the address menu makes for
            // showing a name against the address it stores.
            html! {
                <button
                    type="button"
                    class={classes!("form-toggle", offer.device.is_some().then_some("endpoint"))}
                    data-test={format!(
                        "{}-{}",
                        props.test,
                        if offer.device.is_some() { "port" } else { "row" },
                    )}
                    disabled={onclick.is_none()}
                    onclick={onclick.unwrap_or_else(Callback::noop)}
                >
                    <span>{offer.label.clone()}</span>
                    if let Some(device) = offer.device.clone() {
                        <span class="form-hint">{device}</span>
                    }
                </button>
            }
        });

        let body = if rows.is_empty() {
            html! {
                <p class="config-empty" data-test={format!("{}-none", props.test)}>
                    {l10n.text("midi-add-device-none")}
                </p>
            }
        } else {
            html! { { for choices } }
        };

        html! {
            <ContextMenu
                icon="plus"
                prompt={l10n.text("midi-add-device")}
                help={l10n.text("midi-add-device-hint")}
                anchor={anchor.clone()}
                on_close={on_close.clone()}
            >
                <div
                    class="segmented-column segmented-table"
                    data-test={format!("{}-menu", props.test)}
                >
                    {body}
                </div>
            </ContextMenu>
        }
    });

    html! {
        <>
            <button
                ref={anchor.clone()}
                type="button"
                class="btn"
                data-test={props.test.clone()}
                title={l10n.text("midi-add-device-hint")}
                onclick={onopen}
            >
                <span class="icon plus" aria-hidden="true" />
                <span class="form-reading">{l10n.text("midi-add-device")}</span>
            </button>
            {menu}
        </>
    }
}

/// **What a device is for, as the one control both windows draw.**
///
/// Two answers and they are not a preference: a *control surface* drives
/// mappings and is never a strip, while an *instrument* is patched to a MIDI
/// channel like any other node and livemix has no opinion about what is on it.
/// Which one a device is decides whether it appears in the traffic window at
/// all, so being able to change it from that window is the point: the commonest
/// reason for an empty window is a device in the wrong one of these two.
///
/// Written once here rather than in each window. It was already in the settings
/// page, and the traffic window was about to grow a second copy that could
/// disagree with it about what the roles are called.
pub(crate) fn roles(
    global: &Global,
    l10n: &L10n,
    id: MidiDeviceId,
    current: api::MidiRole,
) -> Html {
    let choices = api::MidiRole::ALL.into_iter().map(|which| {
        let global = global.clone();
        let active = current == which;

        let onclick = Callback::from(move |_: MouseEvent| {
            edit(&global, id, |device| {
                if device.role == which {
                    return false;
                }

                device.role = which;
                true
            });
        });

        html! {
            <button
                type="button"
                class="btn"
                aria-pressed={active.to_string()}
                data-test={format!("midi-role-{which}")}
                {onclick}
            >
                {l10n.text(match which {
                    api::MidiRole::Surface => "midi-role-surface",
                    api::MidiRole::Port => "midi-role-port",
                })}
            </button>
        }
    });

    html! { <span class="segmented">{ for choices }</span> }
}
