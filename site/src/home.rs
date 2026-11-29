use wasm_bindgen_futures::{JsFuture, spawn_local};
use yew::prelude::*;

use sockel::{
    Button, ButtonVariant, Card, CardGrid, Cluster, CodeSnippet, Gap, GridSize, SectionHead, Stack,
};

use crate::console::{Console, Waveform};
use crate::{GITHUB, class};

const INSTALL: &str = "curl -fsSL https://udoprog.github.io/livemix/install.sh | sh";

const FROM_SOURCE: &str = "git clone https://github.com/udoprog/livemix
cd livemix
trug build --release
cargo install --path crates/livemix --locked --features bundle
cargo install --path crates/cli --locked";

/// What livemix is good at, each with the turn of the knob drawn beside it.
const STRENGTHS: &[(i32, &str, &str)] = &[
    (
        -60,
        "Low latency, all the way",
        "A real-time Rust audio engine on PipeWire or WASAPI, with buffer size, sample rate and per-device latency compensation under your control.",
    ),
    (
        -20,
        "A whole desk in a tab",
        "Channels, buses, sends, DCAs, solo and tap-point metering, drawn in your browser. Close the tab and the audio keeps flowing.",
    ),
    (
        20,
        "Effects built in",
        "Compressors, de-essers, saturation, chorus, phaser, stereo width and synthesizers on every strip, pre or post fader.",
    ),
    (
        60,
        "Record and edit",
        "Record audio and MIDI takes from any tap, then trim, crossfade, quantize and play them back on the timeline.",
    ),
    (
        100,
        "Hands on",
        "Map MIDI controllers to faders and parameters with motorised feedback, or gather what you touch most on an on-screen control surface.",
    ),
    (
        140,
        "Plays well with others",
        "Share controllers, MIDI and audio with livemix on other machines, and drive it from scripts with livemixctl or the HTTP API.",
    ),
];

/// The way a signal goes through livemix, as the introduction draws it.
const FLOW: &[(&str, &[&str])] = &[
    ("Inputs", &["Microphone", "Guitar", "Browser", "A peer"]),
    ("Buses", &["main", "monitor", "stream"]),
    ("Outputs", &["Speakers", "Headphones", "Streaming app"]),
];

/// Chapters of the manual worth a first look.
const TOUR: &[(&str, &str, &str)] = &[
    (
        "mixer",
        "The mixer",
        "Strips, sends, DCAs, solo and where to tap a meter.",
    ),
    (
        "effects",
        "Effects",
        "Build a chain, edit parameters, key a compressor from another signal.",
    ),
    (
        "tracks",
        "Tracks",
        "Record takes, edit them and MIDI notes, and export the result.",
    ),
    (
        "midi",
        "MIDI",
        "Route notes and map controllers to anything with a value.",
    ),
    (
        "control-surfaces",
        "Control surfaces",
        "An on-screen grid of exactly the controls you need.",
    ),
    (
        "peers",
        "Networking",
        "Connect two machines and share what is plugged into them.",
    ),
];

#[function_component]
fn CopyButton(props: &CopyProps) -> Html {
    let label = use_state(|| "Copy");

    let onclick = {
        let label = label.clone();
        let text = props.text.clone();

        Callback::from(move |_: MouseEvent| {
            let Some(window) = web_sys::window() else {
                return;
            };

            let promise = window.navigator().clipboard().write_text(&text);
            let label = label.clone();

            spawn_local(async move {
                match JsFuture::from(promise).await {
                    Ok(_) => label.set("Copied"),
                    Err(_) => label.set("Press Ctrl+C"),
                }
            });
        })
    };

    html! {
        <Button {onclick}>{ *label }</Button>
    }
}

#[derive(Properties, PartialEq)]
struct CopyProps {
    text: AttrValue,
}

#[function_component]
pub fn Home() -> Html {
    html! {
        <main class={class::HOME}>
            <section class={class::HERO}>
                <Stack gap={Gap::Loose}>
                    <span class={class::EYEBROW}>{ "Audio and MIDI mixer · PipeWire and Windows" }</span>
                    <h1 class={class::HERO_TITLE}>
                        { "Push the faders. " }
                        <span class={class::HERO_ACCENT}>{ "Hear it now." }</span>
                    </h1>
                    <p class={class::LEAD}>
                        { "livemix is a low-latency mixer you play from the browser. Plug in \
                           microphones, instruments and applications, mix them on buses with \
                           effects, record what you hear, and reach for a MIDI controller when \
                           a mouse won't do." }
                    </p>
                    <Cluster>
                        <Button variant={ButtonVariant::Primary} href="#install">{ "Install livemix" }</Button>
                        <Button href="#/manual/">{ "Read the manual" }</Button>
                        <Button variant={ButtonVariant::Ghost} href={GITHUB}>{ "GitHub" }</Button>
                    </Cluster>
                </Stack>
                <Console />
            </section>

            <Waveform />

            <section class={class::SECTION}>
                <Stack gap={Gap::Loose}>
                    <SectionHead title={html! { "Why livemix" }} />
                    <CardGrid size={GridSize::Wide}>
                        { for STRENGTHS.iter().map(|(turn, title, text)| html! {
                            <Card tag="li" gap={Gap::Snug}>
                                <Cluster gap={Gap::Snug} nowrap=true>
                                    <span class={class::KNOB} aria-hidden="true"
                                        style={format!("--site-turn: {turn}deg")} />
                                    <strong>{ *title }</strong>
                                </Cluster>
                                <p class={class::MUTED}>{ *text }</p>
                            </Card>
                        }) }
                    </CardGrid>
                </Stack>
            </section>

            <section class={class::SECTION}>
                <Stack gap={Gap::Loose}>
                    <SectionHead title={html! { "Follow the signal" }} />
                    <p class={class::MUTED}>
                        { "Every source lands on a channel strip, strips send to buses, and buses \
                           feed whatever is listening: speakers, headphones, or another \
                           application. Connect them all in one routing matrix." }
                    </p>
                    <ol class={class::FLOW}>
                        { for FLOW.iter().enumerate().map(|(at, (stage, nodes))| html! {
                            <>
                            if at > 0 {
                                <li class={class::FLOW_ARROW} aria-hidden="true">{ "→" }</li>
                            }
                            <li class={class::FLOW_STAGE}>
                                <Stack gap={Gap::Snug}>
                                    <span class={class::EYEBROW}>{ *stage }</span>
                                    <Cluster gap={Gap::Snug}>
                                        { for nodes.iter().map(|node| html! {
                                            <span class={class::FLOW_NODE}>{ *node }</span>
                                        }) }
                                    </Cluster>
                                </Stack>
                            </li>
                            </>
                        }) }
                    </ol>
                    <p>
                        <a href="#/manual/concepts">{ "Concepts and vocabulary →" }</a>
                    </p>
                </Stack>
            </section>

            <section class={class::SECTION}>
                <Stack gap={Gap::Loose}>
                    <SectionHead title={html! { "Take the tour" }} />
                    <CardGrid size={GridSize::Wide}>
                        { for TOUR.iter().map(|(id, title, text)| html! {
                            <Card tag="li" gap={Gap::Snug}>
                                <a href={format!("#/manual/{id}")}><strong>{ format!("{title} →") }</strong></a>
                                <p class={class::MUTED}>{ *text }</p>
                            </Card>
                        }) }
                    </CardGrid>
                </Stack>
            </section>

            <section class={class::SECTION} id="install">
                <Stack gap={Gap::Loose} flush=true>
                    <SectionHead title={html! { "Install" }} />
                    <p>{ "On Linux, install the latest release:" }</p>
                    <Cluster nowrap=true class={class::COMMAND}>
                        <CodeSnippet code={INSTALL} class={classes!(class::TERMINAL, sockel::class::GROW)} />
                        <CopyButton text={INSTALL} />
                    </Cluster>
                    <p class={class::MUTED}>
                        { "On Windows, download it from the " }
                        <a href={format!("{GITHUB}/releases")}>{ "releases" }</a>
                        { ". Then run " }<code>{ "livemix --open" }</code>
                        { " to start it and open the mixer in your browser; the tray icon reopens it." }
                    </p>
                    <p>
                        { "Or build it from source with cargo and " }
                        <a href="https://github.com/udoprog/trug">{ "trug" }</a>
                        { ":" }
                    </p>
                    <Cluster nowrap=true class={class::COMMAND}>
                        <CodeSnippet code={FROM_SOURCE} class={classes!(class::TERMINAL, sockel::class::GROW)} />
                        <CopyButton text={FROM_SOURCE} />
                    </Cluster>
                    <p>
                        <a href="#/manual/running">{ "Running livemix →" }</a>
                    </p>
                </Stack>
            </section>
        </main>
    }
}
