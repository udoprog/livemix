//! The interactive pieces of the manual: a real part of livemix, wired to a desk
//! that is not.
//!
//! A page about routing can say what a matrix is; what it cannot do in prose is
//! let somebody press a cell and see the tick appear. So a page names a demo in
//! a fenced block and gets **the application's own component**, drawn against a
//! model with a few made-up ports in it:
//!
//! ```text
//! ```livemix
//! routing
//! ```
//! ```
//!
//! # Why a dummy [`Global`] is all it takes
//!
//! Because of a rule the frontend already follows everywhere. **A mutator on
//! `Global` applies to the local model first and sends second** — the server
//! never reports a change back to the client that made it, so the local write is
//! the only record a surface has. A `Global` with no channel is therefore not an
//! inert one: every press lands, the model moves, the surface redraws, and the
//! request it would have sent queues on a connection that never opens. Nothing
//! in the component knows the difference, which is what makes the demo the real
//! control rather than a picture of one.
//!
//! It is also why the seeding is a handful of direct inserts rather than a
//! stream of made-up `StateEvent`s: what a demo needs is a model with something
//! in it, and the model is right there.
//!
//! Only `Global` is replaced. Help is drawn inside the application's own
//! providers, so the language, the meters, the portal and the rest are the ones
//! everything else uses — a demo differs from the desk in exactly one thing, and
//! that thing is the desk.

use std::collections::HashMap;

use api::{Channel, Direction, GlobalId, Insertion, Kind, Polarity, PortId, Style};
use yew::prelude::*;

use crate::components::{Inspector, Routing, Rules};
use crate::error::ErrorSink;
use crate::state::{Entry, Fader, Global, Port};

/// What a page may ask for, by the name it writes in the fence.
///
/// A closed list rather than anything a page can name: a demo is a component
/// somebody wired up, so the page and the build have to agree about which — and
/// a name this does not answer for is drawn as the block it was written as; see
/// [`crate::ui::markdown::Links::demo`].
pub(crate) fn demo(name: &str) -> Option<Html> {
    match name {
        "routing" => Some(html! { <RoutingDemo /> }),
        "rules" => Some(html! { <RulesDemo /> }),
        "inspector" => Some(html! { <InspectorDemo /> }),
        _ => None,
    }
}

/// One node on the demo graph: what it announces itself with, which way its
/// ports face, and the ports it carries as `(port.name, audio.channel)`.
struct Device {
    props: &'static [(&'static str, &'static str)],
    direction: Direction,
    ports: &'static [(&'static str, &'static str)],
}

/// The graph the demos are played against: a handful of nodes of the kinds a
/// desktop actually has, with the ports they would carry.
///
/// **These are the objects the manual's own examples name.** A page that says
/// `application.name ~ "^(Firefox|Chromium)$"` and a demo where writing that
/// matches nothing are a page teaching something that does not work; so the
/// devices, the streams and the property values here are the ones written a few
/// paragraphs above, and every example on that page can be typed into the rule
/// under it and seen to match.
///
/// A source's ports face *out* and a sink's face *in*, as they do in PipeWire —
/// which is what makes a rule on a livemix input list the microphones and one on
/// an output list the speakers, since a rule looks for the opposite of its own
/// end.
fn graph(global: &Global) {
    const DEVICES: &[Device] = &[
        Device {
            props: &[
                ("node.name", "alsa_output.pci-0000_00_1f.3.analog-stereo"),
                ("node.description", "Built-in Audio Analog Stereo"),
                ("node.nick", "Built-in Audio"),
                ("media.class", "Audio/Sink"),
                ("object.path", "alsa:pcm:0:front:0:playback"),
                ("device.description", "Built-in Audio"),
            ],
            direction: Direction::Input,
            ports: &[("playback_FL", "FL"), ("playback_FR", "FR")],
        },
        Device {
            props: &[
                (
                    "node.name",
                    "alsa_input.usb-Focusrite_Scarlett_2i2_USB-00.analog-stereo",
                ),
                ("node.description", "Scarlett 2i2"),
                ("media.class", "Audio/Source"),
                ("object.path", "alsa:pcm:1:front:1:capture"),
                ("device.description", "Scarlett 2i2"),
            ],
            direction: Direction::Output,
            ports: &[("capture_1", "FL"), ("capture_2", "FR")],
        },
        Device {
            props: &[
                ("node.name", "Firefox"),
                ("application.name", "Firefox"),
                ("media.class", "Stream/Output/Audio"),
            ],
            direction: Direction::Output,
            ports: &[("output_FL", "FL"), ("output_FR", "FR")],
        },
        Device {
            props: &[
                ("node.name", "ardour"),
                ("application.name", "Ardour"),
                ("media.class", "Stream/Output/Audio"),
            ],
            direction: Direction::Output,
            // Two it plays and two it monitors, which is what the page's last
            // example is about excluding.
            ports: &[
                ("out_FL", "FL"),
                ("out_FR", "FR"),
                ("monitor_FL", "FL"),
                ("monitor_FR", "FR"),
            ],
        },
    ];

    let mut nodes = global.graph_nodes().borrow_mut();
    let mut ports = global.graph_ports().borrow_mut();

    // Numbered as the daemon numbers them: one counter over everything, so a
    // node and its ports are near each other and nothing shares an id.
    let mut next = 30u32;

    for device in DEVICES {
        let node = GlobalId::new(next);
        next += 1;

        nodes.insert(
            node,
            api::GraphNode {
                id: node,
                props: device.props.iter().copied().collect(),
            },
        );

        for (index, (name, channel)) in device.ports.iter().enumerate() {
            let id = GlobalId::new(next);
            next += 1;

            ports.insert(
                id,
                api::GraphPort {
                    id,
                    node,
                    direction: device.direction,
                    props: [
                        ("port.name", *name),
                        ("audio.channel", *channel),
                        ("port.id", &index.to_string()),
                        ("format.dsp", "32 bit float mono audio"),
                    ]
                    .into_iter()
                    .collect(),
                },
            );
        }
    }
}

/// The desk every demo is played on: a few channels and somewhere for them to
/// go, which is the smallest thing a matrix can be read against.
///
/// Named for what they are rather than after anything real, so nothing here
/// reads as a claim about the machine the manual is being read on.
fn desk() -> Global {
    // The sink is a callback nobody hears: a demo has no server to fail to reach
    // and nothing here is an error worth putting on the page a reader is in the
    // middle of.
    //
    // Detached, which is what lets a press that *creates* something land — the
    // one edit a browser leaves to the server. See `Global::detached`.
    let global = Global::detached(ErrorSink::new(Callback::noop()));

    {
        let mut ports = global.ports().borrow_mut();

        let inputs = ["Vocal", "Guitar", "Drums"].map(|name| (name, Kind::Mono));
        let outputs = ["Main L/R", "Monitors"].map(|name| (name, Kind::Stereo));

        for (n, (name, kind)) in inputs.into_iter().chain(outputs).enumerate() {
            let direction = if n < inputs.len() {
                Direction::Input
            } else {
                Direction::Output
            };

            let id = PortId::new(n as u64 + 1);

            if let Entry::Vacant(entry) = ports.entry(id) {
                entry.insert(Port {
                    direction,
                    id,
                    order: n as u32,
                    name: name.to_owned(),
                    channel: Channel::default(),
                    kind,
                    style: Style::default(),
                    analyze: false,
                    meter: Insertion::default(),
                    trim: 1.0,
                    polarity: Polarity::default(),
                    balance: 0.0,
                    monitor: false,
                    solo_safe: false,
                    record: false,
                    fader: Fader::default(),
                    desktop: false,
                    device: false,
                    outputs: HashMap::new(),
                });
            }
        }
    }

    graph(&global);
    global
}

/// The routing matrix, on the desk above.
///
/// The whole application's own component: sources down the side, destinations
/// across the top, and a cell where they meet that can actually be pressed.
#[function_component]
fn RoutingDemo() -> Html {
    // Built once for the life of the panel, or every render would hand the
    // matrix a desk with nothing on it and undo whatever had just been pressed.
    let global = use_memo((), |()| desk());

    html! {
        <ContextProvider<Global> context={(*global).clone()}>
            // Ready, because the desk is: what that flag says is whether the
            // server has stated the model yet, and this one was stated here.
            // Nothing can raise a websocket error on a connection there is none
            // of, so the sink is a callback nobody hears.
            <Routing ready={true} onwebsocketerror={Callback::noop()} />
        </ContextProvider<Global>>
    }
}

/// The rules window, on the same desk: a rule written against a graph that is
/// not there to be broken.
///
/// Rules can be *added* here, which is the whole of what makes it a place to
/// practise: the button under each channel writes a rule matching nothing, and
/// what a reader types into it is matched against the graph above exactly as the
/// server would match it — the same `Rule::is_match`, the same properties.
#[function_component]
fn RulesDemo() -> Html {
    let global = use_memo((), |()| desk());

    html! {
        <ContextProvider<Global> context={(*global).clone()}>
            <Rules />
        </ContextProvider<Global>>
    }
}

/// Every node on the demo graph, with the properties each carries — which is
/// where the names in a rule come from.
///
/// The window itself, so what is opened here is read exactly as it is read of a
/// real machine. Nothing is remembered: the toggles are the list's own for as
/// long as the page is up, which is right for something a reader is opening to
/// look inside rather than arranging.
#[function_component]
fn InspectorDemo() -> Html {
    let global = use_memo((), |()| desk());

    html! {
        <ContextProvider<Global> context={(*global).clone()}>
            <Inspector />
        </ContextProvider<Global>>
    }
}
