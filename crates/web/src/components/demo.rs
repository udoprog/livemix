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
//! Only the desk is replaced: `Global`, and the `MixView` that says which of its
//! strips are on show. Help is drawn inside the application's own providers, so
//! the language, the meters, the portal and the rest are the ones everything
//! else uses.
//!
//! The view is in that list because a strip reads out of it whether it is hidden
//! and whether its mixer is unlocked. Left ambient, a demo would be drawn one way
//! for a reader who happened to have unlocked their own mixer and another for
//! everybody else, which is the one thing a manual cannot afford.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use api::{
    ChainHost, Channel as ChannelLabel, Direction, GlobalId, Insertion, Kind, MeterLevels,
    PluginId, PluginKind, Polarity, PortId, SampleTarget, Sidechain, Signal, Style,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use yew::prelude::*;

use crate::components::{
    Channel, ClearSolo, Drag, FIRST_VIEW, Inspector, MixConfigs, MixView, MixViewId, Plugins,
    PluginsMode, Routing, Rules, SampleSource, Strip, StripTarget,
};
use crate::error::ErrorSink;
use crate::state::{Entry, Fader, Global, GlobalSamples, Plugin, Port};

/// What a page may ask for, by the name it writes in the fence.
pub(crate) fn demo(name: &str) -> Option<Html> {
    match name {
        "routing" => Some(html! { <RoutingDemo /> }),
        "rules" => Some(html! { <RulesDemo /> }),
        "inspector" => Some(html! { <InspectorDemo /> }),
        "solo" => Some(html! { <SoloDemo /> }),
        "midi" => Some(html! { <MidiDemo /> }),
        "midi-channel" => Some(html! { <MidiBandsDemo /> }),
        "effects" => Some(html! { <EffectsDemo /> }),
        "compressor" => Some(html! { <CompressorDemo /> }),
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
                // teaching, and it is the one place the matrix's cap on how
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
    // matrix's third state is on the page that explains it. A rule is what the
    // manual is teaching, and the case a reader most needs to recognise is the
    // one where the signal really is travelling and nothing here asked for it:
    // Firefox's left channel into the first strip, as a patchbay or `pw-link`
    // would leave it.
    global
        .foreign_links()
        .borrow_mut()
        .insert((PortId::new(1), 0, GlobalId::new(37)), GlobalId::new(200));
}

/// One strip of a demo desk. Everything a demo does not care about is the
/// default, so what each desk below writes down is only what it is teaching.
fn strip(
    id: u64,
    direction: Direction,
    order: u32,
    name: &str,
    kind: Kind,
    signal: Signal,
) -> Port {
    Port {
        direction,
        id: PortId::new(id),
        order,
        name: name.to_owned(),
        channel: ChannelLabel::default(),
        kind,
        signal,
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
        outputs: HashMap::new(),
    }
}

/// The desk every demo is played on: a few channels and somewhere for them to
/// go, which is the smallest thing a matrix can be read against.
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

            let id = n as u64 + 1;

            if let Entry::Vacant(entry) = ports.entry(PortId::new(id)) {
                entry.insert(strip(id, direction, n as u32, name, kind, Signal::Audio));
            }
        }
    }

    graph(&global);
    global
}

/// The desk the MIDI page is drawn on: one audio channel and two MIDI ones.
///
/// Both kinds of meter are on the page at once deliberately. The difference
/// between a green ladder that says *how loud* and a yellow bar that says
/// *something went past* is the whole of what that section is explaining, and it
/// is a difference a reader can see in a second and would take a paragraph to be
/// told.
fn midi_desk() -> Global {
    let global = Global::detached(ErrorSink::new(Callback::noop()));

    {
        let mut ports = global.ports().borrow_mut();

        for (n, (name, signal)) in MIDI_STRIPS.iter().enumerate() {
            let id = n as u64 + 1;

            if let Entry::Vacant(entry) = ports.entry(PortId::new(id)) {
                entry.insert(strip(
                    id,
                    Direction::Input,
                    n as u32,
                    name,
                    Kind::Mono,
                    *signal,
                ));
            }
        }
    }

    global
}

/// The channels on that desk, in the order they are drawn. Shared with
/// [`MidiBandsDemo`], which draws the same desk as bands and would otherwise be
/// restating names it does not own.
const MIDI_STRIPS: &[(&str, Signal)] = &[
    ("Vocal", Signal::Audio),
    ("Keys", Signal::Midi),
    ("Drum pads", Signal::Midi),
];

/// The one channel the effects pages are drawn on, and the host its chain hangs
/// from.
const EFFECTS_PORT: PortId = PortId::new(1);
const EFFECTS_HOST: ChainHost = ChainHost::Port { id: EFFECTS_PORT };

/// The compressor in that chain, which is the one the editor opens on.
const COMPRESSOR: PluginId = PluginId::new(2);

/// The desk the effects pages are drawn on: one channel with a chain already on
/// it, since an empty chain teaches nothing.
///
/// **Both sides of the fader are used.** Which side a plugin runs on is the one
/// thing its place in the chain decides, so a demo chain that sat entirely on
/// one side would draw the fader as a line with nothing on the far side of it.
fn effects_desk() -> Global {
    let global = Global::detached(ErrorSink::new(Callback::noop()));

    {
        let mut ports = global.ports().borrow_mut();

        if let Entry::Vacant(entry) = ports.entry(EFFECTS_PORT) {
            entry.insert(strip(
                1,
                Direction::Input,
                0,
                "Vocal",
                Kind::Mono,
                Signal::Audio,
            ));
        }
    }

    {
        const CHAIN: &[(PluginKind, Insertion)] = &[
            (PluginKind::Eq, Insertion::PreFader),
            (PluginKind::Compressor, Insertion::PreFader),
            (PluginKind::Reverb, Insertion::PostFader),
        ];

        let mut plugins = global.plugins().borrow_mut();

        for (n, (kind, insertion)) in CHAIN.iter().enumerate() {
            plugins.update(
                EFFECTS_HOST,
                Plugin {
                    id: PluginId::new(n as u64 + 1),
                    kind: *kind,
                    insertion: *insertion,
                    order: n as u32,
                    enabled: true,
                    // Empty is not unset: a parameter nothing has written reads
                    // as its descriptor's default, so a seeded plugin is one at
                    // its factory settings rather than one at zero.
                    settings: BTreeMap::new(),
                    sidechain: Sidechain::NONE,
                    output: 0,
                    in_chain: true,
                    taps: Vec::new(),
                },
            );
        }
    }

    global
}

/// The routing matrix, on the desk above.
const FRAME_MS: i32 = 33;

/// A level for one strip at one frame, as a linear gain.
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

/// What a MIDI meter reads at `frame`: a note now and then, and nothing in
/// between.
///
/// A MIDI bar is driven by velocity rather than by a level, and zero is the
/// reserved *nothing arrived* — so what makes it look like MIDI is the gaps. A
/// bar held up continuously would be the audio meter drawn in yellow, which is
/// exactly the reading the page is trying to talk a reader out of.
fn note(frame: u64, seed: u64) -> f32 {
    // Coprime-ish periods, so the two MIDI strips drift against each other
    // instead of striking together for ever like one part played twice.
    let period = 13 + seed * 5;

    if frame % period != 0 {
        return 0.0;
    }

    // A player's range, not the whole of it: velocities that vary a little are
    // what a phrase looks like, and a bar that hits the top every time reads as
    // a stuck meter.
    let nth = (frame / period + seed) % 5;
    0.45 + nth as f32 * 0.11
}

/// Which desk a demo is played on.
///
/// A page about strips wants different ports from a page about the matrix, and
/// seeding the union of them would leave every demo drawing the parts of the
/// desk that belong to somewhere else.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Desk {
    #[default]
    Matrix,
    Midi,
    Effects,
}

impl Desk {
    fn build(self) -> Global {
        match self {
            Desk::Matrix => desk(),
            Desk::Midi => midi_desk(),
            Desk::Effects => effects_desk(),
        }
    }
}

/// A desk with something going through it: the demo's model, and a meter frame
/// stated over it on a timer.
#[derive(Properties, PartialEq)]
struct BenchProps {
    children: Html,
    /// The desk to play on.
    #[prop_or_default]
    desk: Desk,
}

#[function_component]
fn Bench(props: &BenchProps) -> Html {
    // Built once for the life of the panel, or every render would hand the
    // component a desk with nothing on it and undo whatever had just been
    // pressed.
    let global = use_memo(props.desk, |desk| desk.build());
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
                .map(|port| (port.id, port.signal))
                .collect::<Vec<_>>();

            let frame = Cell::new(0u64);

            let tick = Closure::<dyn FnMut()>::new(move || {
                let at = frame.get();
                frame.set(at.wrapping_add(1));

                let levels = targets
                    .iter()
                    .enumerate()
                    .map(|(n, (id, signal))| {
                        let levels = match signal {
                            // A MIDI strip carries no level at all, so the two
                            // readings are not two views of one number: a note
                            // arrives or it does not.
                            Signal::Midi => MeterLevels {
                                left: 0.0,
                                right: 0.0,
                                midi: note(at, n as u64),
                            },
                            // The second channel is the same signal a moment
                            // later, which is what two microphones in one room
                            // sound like and what keeps a stereo meter from
                            // reading as one bar drawn twice.
                            Signal::Audio => MeterLevels {
                                left: programme(at, n as f32),
                                right: programme(at.wrapping_add(4), n as f32),
                                midi: 0.0,
                            },
                        };

                        (SampleTarget::Port { id: *id }, levels)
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

    // **The view is the demo's own.** A strip reads out of the ambient
    // `MixView` whether it is on show and whether its mixer is unlocked, so a
    // demo drawn against the reader's session would come out one way for a
    // reader who had left their own mixer unlocked and another for everyone
    // else. It is still the real state, kept here rather than in the session.
    let configs = use_state(|| Rc::new(MixConfigs::default()));
    let editing = use_state(|| Rc::new(BTreeSet::<MixViewId>::new()));
    let drag = use_state(|| Option::<Drag>::None);

    let view = MixView::new(
        (*configs).clone(),
        (*editing).clone(),
        *drag,
        {
            let configs = configs.clone();
            Callback::from(move |next: MixConfigs| configs.set(Rc::new(next)))
        },
        {
            let editing = editing.clone();

            Callback::from(move |(id, unlocked): (MixViewId, bool)| {
                let mut next = (**editing).clone();

                if unlocked {
                    next.insert(id);
                } else {
                    next.remove(&id);
                }

                editing.set(Rc::new(next));
            })
        },
        {
            let drag = drag.clone();
            Callback::from(move |next: Option<Drag>| drag.set(next))
        },
    );

    html! {
        <ContextProvider<Global> context={(*global).clone()}>
            <ContextProvider<GlobalSamples> context={(*samples).clone()}>
                <ContextProvider<MixView> context={view}>
                    {props.children.clone()}
                </ContextProvider<MixView>>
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
#[function_component]
fn RulesDemo() -> Html {
    html! { <Bench><Rules /></Bench> }
}

/// Every node on the demo graph, with the properties each carries — which is
/// where the names in a rule come from.
#[function_component]
fn InspectorDemo() -> Html {
    html! { <Bench><Inspector /></Bench> }
}

/// Three channels and the warning that one of them is soloed.
///
/// The lamp is the point. `ClearSolo` draws nothing at all until something on
/// the desk is soloed, so a page that only described it would be describing a
/// control the reader cannot find, and the way to find it is to press solo and
/// watch it arrive.
#[function_component]
fn SoloDemo() -> Html {
    html! {
        <Bench>
            <div class="demo-toolbar">
                <ClearSolo ready={true} />
            </div>
            <div class="demo-strips">
                {
                    for [1u64, 2, 3].into_iter().map(|id| html! {
                        <Strip
                            key={id}
                            target={StripTarget::Port(Direction::Input, PortId::new(id))}
                            view={FIRST_VIEW} />
                    })
                }
            </div>
        </Bench>
    }
}

/// An audio channel and two MIDI ones, metered side by side.
#[function_component]
fn MidiDemo() -> Html {
    html! {
        <Bench desk={Desk::Midi}>
            <div class="demo-strips">
                {
                    for [1u64, 2, 3].into_iter().map(|id| html! {
                        <Strip
                            key={id}
                            target={StripTarget::Port(Direction::Input, PortId::new(id))}
                            view={FIRST_VIEW} />
                    })
                }
            </div>
        </Bench>
    }
}

/// The same two MIDI channels as bands rather than as strips, which is the shape
/// they take everywhere they are named away from the mixer.
#[function_component]
fn MidiBandsDemo() -> Html {
    html! {
        <Bench desk={Desk::Midi}>
            <div class="demo-bands">
                {
                    for MIDI_STRIPS.iter().enumerate().map(|(n, (name, signal))| {
                        let id = PortId::new(n as u64 + 1);

                        html! {
                            <Channel
                                key={n}
                                class="demo-band"
                                source={SampleSource::Port(id)}
                                midi={signal.is_midi()}
                            >
                                <span>{ *name }</span>
                            </Channel>
                        }
                    })
                }
            </div>
        </Bench>
    }
}

/// A chain with something in it, on both sides of the fader.
#[function_component]
fn EffectsDemo() -> Html {
    html! {
        <Bench desk={Desk::Effects}>
            <Plugins host={EFFECTS_HOST} mode={PluginsMode::Chain} />
        </Bench>
    }
}

/// The compressor out of that chain, opened: its parameters and the transfer
/// curve they add up to.
#[function_component]
fn CompressorDemo() -> Html {
    html! {
        <Bench desk={Desk::Effects}>
            <Plugins
                host={EFFECTS_HOST}
                mode={PluginsMode::Editor}
                focus={COMPRESSOR} />
        </Bench>
    }
}
