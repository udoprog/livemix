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

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use api::{
    ChainHost, Channel as ChannelLabel, Direction, GlobalId, Insertion, Kind, MeterLevels,
    PluginId, PluginKind, Polarity, PortId, SampleTarget, Signal, Style,
};
use sockel::{Align, ClusterProps, Gap, Justify, stack};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use yew::prelude::*;

use crate::class;
use crate::components::{
    BarHost, Channel, ClearSolo, Drag, FIRST_VIEW, Inspector, MixConfigs, MixView, MixViewId,
    Plugins, RelatedItem, RelatedToolbar, Routing, Rules, SampleSource, Strip, StripTarget,
};
use crate::ctx::use_ctx;
use crate::error::ErrorSink;
use crate::l10n::{Phrases, args};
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
        "compressor" => Some(html! { <CompressorDemo /> }),
        "related-toolbar" => Some(html! { <RelatedToolbarDemo /> }),
        name => super::figure::figure(name),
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
            ports: &[
                ("out_FL", "FL"),
                ("out_FR", "FR"),
                ("monitor_FL", "FL"),
                ("monitor_FR", "FR"),
            ],
        },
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
        kind: if signal.is_midi() { Kind::None } else { kind },
        midi_enabled: signal.is_midi(),
        carries: api::Carries::of(signal),
        style: Style::default(),
        controllers: Vec::new(),
        analyze: false,
        meter: api::MeterTaps::DEFAULT,
        trim: 1.0,
        output_gain: 1.0,
        output_delay: 0,
        report_latency: None,
        auto_output_delay: false,
        polarity: Polarity::default(),
        balance: 0.0,
        monitor: false,
        connected: true,
        disconnectable: false,
        record: false,
        fader: Fader::default(),
        desktop: false,
        device: false,
        app_hold: api::AppHold::Suggest,
        width: api::STRIP_UNITS,
        layout: None,
        outputs: HashMap::new(),
    }
}

/// The desk every demo is played on: a few channels and somewhere for them to
/// go, which is the smallest thing a matrix can be read against.
fn desk() -> Global {
    let global = Global::detached(ErrorSink::new(Callback::noop()));

    {
        let mut ports = global.ports().borrow_mut();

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
                    name: String::new(),
                    insertion: *insertion,
                    order: n as u32,
                    enabled: true,
                    width: api::PluginWidth::FOLLOW,
                    settings: BTreeMap::new(),
                    keys: Vec::new(),
                    ports: api::ChainPorts::DEFAULT,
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

    let shape = ((0.6 * slow + 0.4 * fast) + 1.0) * 0.5;

    crate::gain::from_db(-42.0 + shape * 39.0)
}

/// What a MIDI meter reads at `frame`: a note now and then, and nothing in
/// between.
fn note(frame: u64, seed: u64) -> f32 {
    let period = 13 + seed * 5;

    if !frame.is_multiple_of(period) {
        return 0.0;
    }

    let nth = (frame / period + seed) % 5;
    0.45 + nth as f32 * 0.11
}

/// Which key the demo just struck, so the strip's reading names something a
/// hand could have played rather than one note for ever.
fn played(frame: u64, seed: u64, velocity: f32) -> api::MeterMessage {
    let pitch = 48 + ((frame / 7 + seed) % 24) as u8;
    let velocity = ((velocity * 127.0) as u8).clamp(1, 127);

    api::MeterMessage::of(&[0x90, pitch, velocity])
}

/// Which desk a demo is played on.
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
    #[prop_or_default]
    desk: Desk,
}

#[function_component]
fn Bench(props: &BenchProps) -> Html {
    let global = use_memo(props.desk, |desk| desk.build());
    let samples = use_state(GlobalSamples::new);

    {
        let global = global.clone();
        let samples = samples.clone();

        use_effect_with((), move |()| {
            let targets = global
                .ports()
                .borrow()
                .values()
                .map(|port| {
                    (
                        port.id,
                        if port.midi_enabled {
                            Signal::Midi
                        } else {
                            Signal::Audio
                        },
                    )
                })
                .collect::<Vec<_>>();

            let frame = Cell::new(0u64);
            let struck = RefCell::new(vec![api::MeterMessage::default(); targets.len()]);

            let tick = Closure::<dyn FnMut()>::new(move || {
                let at = frame.get();
                frame.set(at.wrapping_add(1));

                let mut struck = struck.borrow_mut();

                let levels = targets
                    .iter()
                    .enumerate()
                    .map(|(n, (id, signal))| {
                        let levels = match signal {
                            Signal::Midi => {
                                let midi = note(at, n as u64);

                                if midi > 0.0
                                    && let Some(held) = struck.get_mut(n)
                                {
                                    *held = played(at, n as u64, midi);
                                }

                                MeterLevels {
                                    left: 0.0,
                                    right: 0.0,
                                    midi,
                                    message: struck.get(n).copied().unwrap_or_default(),
                                }
                            }
                            Signal::Audio => MeterLevels {
                                left: programme(at, n as f32),
                                right: programme(at.wrapping_add(4), n as f32),
                                midi: 0.0,
                                message: api::MeterMessage::default(),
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

    let configs = use_state(|| Rc::new(MixConfigs::default()));
    let editing = use_state(|| Rc::new(BTreeSet::<MixViewId>::new()));
    let drag = use_state(|| Option::<Drag>::None);

    let view = MixView::new(
        (*configs).clone(),
        api::SessionId::default(),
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
/// where the names in a rule come from. Its menus stand nowhere: a demo is a
/// picture of a page rather than of a window, and a View square above the
/// example is chrome belonging to a window the reader is not in.
#[function_component]
fn InspectorDemo() -> Html {
    html! { <Bench><Inspector menus={BarHost::Nowhere} /></Bench> }
}

/// Three channels and the warning that one of them is soloed.
#[function_component]
fn SoloDemo() -> Html {
    html! {
        <Bench>
            <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::End, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::DEMO_TOOLBAR)}>
                <ClearSolo ready={true} />
            </div>
            <div class={class::DEMO_STRIPS}>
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
            <div class={class::DEMO_STRIPS}>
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
            <div class={stack(Gap::Tight)}>
                {
                    for MIDI_STRIPS.iter().enumerate().map(|(n, (name, signal))| {
                        let id = PortId::new(n as u64 + 1);

                        html! {
                            <Channel
                                key={n}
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

/// The compressor out of that chain, opened: its parameters and the transfer
/// curve they add up to.
#[function_component]
fn CompressorDemo() -> Html {
    html! {
        <Bench desk={Desk::Effects}>
            <Plugins host={EFFECTS_HOST} focus={COMPRESSOR} />
        </Bench>
    }
}

/// The band of a settings window, standing on the same desk as the vocal
/// channel's would: the File menu it opens with and a few of the squares for
/// what is related to the channel, so a reader meets the same row here as in
/// the window. The presses are
/// readouts only - a demo window cannot open another window or a menu - so
/// pressing one lights it and says what it is for, which is what a demo
/// teaches without pretending. Stacks the toolbar over the line naming what
/// the pressed square would have opened.
#[function_component]
fn RelatedToolbarDemo() -> Html {
    let l10n = use_ctx::<Phrases>();
    let pressed = use_state(|| Option::<AttrValue>::None);

    let noun = l10n.text("config-noun-port");
    let noun = args([("noun", noun.as_ref())]);

    let item = |test: &'static str, icon: &'static str, tooltip: AttrValue| {
        let pressed = pressed.clone();
        let answer = tooltip.clone();

        RelatedItem {
            test,
            icon,
            tooltip,
            onpress: Callback::from(move |_: MouseEvent| pressed.set(Some(answer.clone()))),
            ..Default::default()
        }
    };

    let menu =
        |test: &'static str, icon: &'static str, label: &str, tooltip: AttrValue| RelatedItem {
            label: Some(l10n.text(label).into()),
            opens: true,
            ..item(test, icon, tooltip)
        };

    let items = vec![
        menu(
            "demo-related-file",
            "document",
            "config-file",
            l10n.msg("config-remove-hint", &noun).into(),
        ),
        item(
            "demo-related-feeds",
            "adjustments-vertical",
            l10n.text("config-related-feeds-hint").into(),
        ),
        item(
            "demo-related-routes-in",
            "arrows-right-left",
            l10n.msg("config-routes-in-hint", &noun).into(),
        ),
        item(
            "demo-related-rules",
            "bolt",
            l10n.msg("config-related-rules-hint", &noun).into(),
        ),
    ];

    html! {
        <Bench>
            <div class={stack(Gap::Tight)}>
                <RelatedToolbar label={l10n.text("config-related-label")} {items} />
                <p class={class::DEMO_RELATED_ANSWER}>
                    {for (*pressed).clone().map(|what| html! {
                        <span data-test="demo-related-pressed">{what}</span>
                    })}
                </p>
            </div>
        </Bench>
    }
}
