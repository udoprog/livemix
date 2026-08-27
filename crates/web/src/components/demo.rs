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

use std::cell::Cell;
use std::collections::HashMap;

use api::{
    Channel, Direction, GlobalId, Insertion, Kind, MeterLevels, Polarity, PortId, SampleTarget,
    Signal, Style,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use yew::prelude::*;

use crate::components::{GraphLinks, Inspector, Routing, Rules};
use crate::error::ErrorSink;
use crate::state::{Entry, Fader, Global, GlobalSamples, Port};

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
        "patchbay" => Some(html! { <PatchbayDemo /> }),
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
                // **As long as a real one.** What PipeWire publishes as a
                // description is a device's own words for itself, and they run
                // to a line — *Scarlett 2i2 USB Analog Stereo*, *Family 17h/19h
                // HD Audio Controller Analog Stereo*. A demo whose names are all
                // one word is one that looks nothing like the machine it is
                // teaching, and it is the one place the patchbay's cap on how
                // wide a name may be can be seen doing anything.
                ("node.description", "Scarlett 2i2 USB Analog Stereo"),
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
        // **And one device publishing a single port**, which is what a webcam,
        // a headset or a phone plugged in actually is. The page's own table of
        // properties names `MONO` as a value `audio.channel` takes, and until
        // this was here nothing on the demo graph published one.
        //
        // It is also the only row where the press that opens a run out has
        // nothing to open, so it is the one place that press can be seen saying
        // so — see `GraphLinks::open_press`.
        Device {
            props: &[
                (
                    "node.name",
                    "alsa_input.usb-046d_HD_Pro_Webcam_C920-02.mono-fallback",
                ),
                ("node.description", "Webcam Mono"),
                ("media.class", "Audio/Source"),
                ("object.path", "alsa:pcm:2:front:2:capture"),
                ("device.description", "HD Pro Webcam C920"),
            ],
            direction: Direction::Output,
            ports: &[("capture_MONO", "MONO")],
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

    // **And one pairing wired by something that is not livemix**, so the
    // patchbay's third state is on the page that explains it. A rule is what the
    // manual is teaching, and the case a reader most needs to recognise is the
    // one where the signal really is travelling and nothing here asked for it:
    // Firefox's left channel into the first strip, as a patchbay or `pw-link`
    // would leave it.
    global
        .foreign_links()
        .borrow_mut()
        .insert((PortId::new(1), 0, GlobalId::new(37)), GlobalId::new(200));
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

        // **One of them stereo**, because a desk of nothing but mono strips is
        // one where the matrices never draw the thing they are mostly read for:
        // a run of channels under one name, and the press that opens it. An
        // overhead pair is what a stereo input on a small desk actually is.
        let inputs = [
            ("Vocal", Kind::Mono),
            ("Guitar", Kind::Mono),
            ("Drums", Kind::Stereo),
        ];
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
                    fader: Fader::default(),
                    desktop: false,
                    device: false,
                    midi: api::MidiMeter::Auto,
                    control_port: false,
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
/// How often a demo states a meter frame.
///
/// Half the rate the real one arrives at, which is still smooth for a meter with
/// ballistics on it — a meter's motion is drawn *between* frames, so what the
/// rate decides is how often the target moves rather than how often the bar
/// does. This is a panel somebody is reading, and a manual doing sixty frames a
/// second of arithmetic behind the paragraph being read is a manual that costs
/// more than the desk.
const FRAME_MS: i32 = 33;

/// A level for one strip at one frame, as a linear gain.
///
/// **Programme material rather than a test tone.** Two slow waves whose periods
/// do not divide into each other, so the loud moments land somewhere new each
/// time round and nothing reads as a two-second loop; `seed` moves each strip
/// along its own, so a desk does not pump in unison. No clock and no randomness:
/// the frame number is the whole of the state, which is what makes a demo draw
/// the same thing in the same place twice.
fn programme(frame: u64, seed: f32) -> f32 {
    let t = frame as f32 * (FRAME_MS as f32 / 1000.0);

    let slow = (t * 0.41 + seed * 2.3).sin();
    let fast = (t * 1.70 + seed).sin();

    // Weighted toward the slow one, so a peak is something that builds.
    let shape = ((0.6 * slow + 0.4 * fast) + 1.0) * 0.5;

    // Up to a few dB below the top, and down to where a meter reads as quiet
    // rather than as nothing: a bar that empties every couple of seconds is one
    // a reader sees as broken.
    crate::gain::from_db(-42.0 + shape * 39.0)
}

/// A desk with something going through it: the demo's model, and a meter frame
/// stated over it on a timer.
///
/// **A meter with nothing arriving reads as a mixer that is not working**, which
/// is the wrong thing for a manual to be showing beside the paragraph explaining
/// what a meter is. Everything else about a demo is the real component on a
/// model that happens to be made up; this is that said about the one part of the
/// model that is not stored anywhere, and arrives.
///
/// It provides *both* contexts, so a demo is one element and the three of them
/// cannot come to disagree about what they are played on.
#[derive(Properties, PartialEq)]
struct BenchProps {
    children: Html,
}

#[function_component]
fn Bench(props: &BenchProps) -> Html {
    // Built once for the life of the panel, or every render would hand the
    // component a desk with nothing on it and undo whatever had just been
    // pressed.
    let global = use_memo((), |()| desk());
    let samples = use_state(GlobalSamples::new);

    {
        let global = global.clone();
        let samples = samples.clone();

        use_effect_with((), move |()| {
            // Every strip on the desk, in the order the surface draws them —
            // which is what `values` answers — so which of them is loud is a
            // fact about the strip rather than about when the page was opened.
            let targets = global
                .ports()
                .borrow()
                .values()
                .map(|port| port.id)
                .collect::<Vec<_>>();

            let frame = Cell::new(0u64);

            let tick = Closure::<dyn FnMut()>::new(move || {
                let at = frame.get();
                frame.set(at.wrapping_add(1));

                let levels = targets
                    .iter()
                    .enumerate()
                    .map(|(n, id)| {
                        let left = programme(at, n as f32);

                        (
                            SampleTarget::Port { id: *id },
                            // The second channel is the same signal a moment
                            // later, which is what two microphones in one room
                            // sound like and what keeps a stereo meter from
                            // reading as one bar drawn twice.
                            MeterLevels {
                                left,
                                right: programme(at.wrapping_add(4), n as f32),
                                // The demo desk is an audio desk.
                                midi: 0.0,
                            },
                        )
                    })
                    .collect::<Vec<_>>();

                let mut next = (*samples).clone();
                next.samples().borrow_mut().replace(&levels);
                next.bump();
                samples.set(next);
            });

            let handle = web_sys::window().and_then(|window| {
                window
                    .set_interval_with_callback_and_timeout_and_arguments_0(
                        tick.as_ref().unchecked_ref(),
                        FRAME_MS,
                    )
                    .ok()
                    .map(|id| (window, id))
            });

            move || {
                if let Some((window, id)) = handle {
                    window.clear_interval_with_handle(id);
                }

                drop(tick);
            }
        });
    }

    html! {
        <ContextProvider<Global> context={(*global).clone()}>
            <ContextProvider<GlobalSamples> context={(*samples).clone()}>
                {props.children.clone()}
            </ContextProvider<GlobalSamples>>
        </ContextProvider<Global>>
    }
}

/// The whole application's own component: sources down the side, destinations
/// across the top, and a cell where they meet that can actually be pressed.
#[function_component]
fn RoutingDemo() -> Html {
    html! {
        <Bench>
            // Ready, because the desk is: what that flag says is whether the
            // server has stated the model yet, and this one was stated here.
            // Nothing can raise a websocket error on a connection there is none
            // of, so the sink is a callback nobody hears.
            <Routing ready={true} onwebsocketerror={Callback::noop()} />
        </Bench>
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
    html! { <Bench><Rules /></Bench> }
}

/// The patchbay, on the same desk: what the graph is wired to livemix's inputs,
/// and the one window a rule's answer actually shows up in.
///
/// **The page that teaches rules had no picture of what a rule makes.** It shows
/// the properties a rule is written against (the inspector) and the place it is
/// written (the rules window), and stopped there — where what a rule *is* is a
/// link on this matrix, made and unmade as the graph moves.
///
/// The input side, because that is the direction the page's own examples are
/// written in: a rule naming Firefox is a rule about something feeding livemix.
#[function_component]
fn PatchbayDemo() -> Html {
    html! {
        <Bench>
            <GraphLinks
                ready={true}
                direction={Direction::Input}
                onwebsocketerror={Callback::noop()} />
        </Bench>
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
    html! { <Bench><Inspector /></Bench> }
}
