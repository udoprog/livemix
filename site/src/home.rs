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
        "Low-latency local engine",
        "Runs a real-time Rust audio engine on PipeWire (Linux) or WASAPI (Windows), with control over buffer size, sample rate and per-device latency compensation.",
    ),
    (
        -20,
        "Browser interface, local audio",
        "Control channels, submixes, solo listening and level meters from any browser tab. The audio engine runs in the background, so closing the tab does not interrupt your sound.",
    ),
    (
        20,
        "Built-in effects and synths",
        "Add EQ, compression, reverb, delay, saturation, de-essing and more to any channel or bus, before or after the fader. Built-in synthesizers turn incoming MIDI notes into audio on inputs and buses.",
    ),
    (
        60,
        "Record and edit",
        "Record audio and MIDI clips from any point in a strip's signal path. Trim recordings, crossfade overlaps, snap MIDI notes to a grid and play them back into the mixer.",
    ),
    (
        100,
        "Hardware and custom controls",
        "Map hardware MIDI knobs, buttons and faders to any mixer control, with feedback for motorised faders and lights. Without hardware, collect the controls you use most onto a custom on-screen grid.",
    ),
    (
        140,
        "Networking and scripting",
        "Link livemix instances on your local network to share audio, MIDI and hardware controllers between machines. Automate any control from the command line with livemixctl or over the optional HTTP API.",
    ),
];

/// The way a signal goes through livemix, as the introduction draws it.
const FLOW: &[(&str, &[&str])] = &[
    (
        "Inputs",
        &["Microphone", "Guitar", "Browser", "Remote peer"],
    ),
    ("Buses", &["main", "monitor", "stream"]),
    ("Outputs", &["Speakers", "Headphones", "Streaming app"]),
];

/// Chapters of the manual worth a first look.
const TOUR: &[(&str, &str, &str)] = &[
    (
        "mixer",
        "The mixer",
        "Channel strips, submix sends, fader groups (DCAs), solo listening and metering.",
    ),
    (
        "effects",
        "Effects",
        "Arrange effects on a strip, edit parameters and trigger a compressor from another signal.",
    ),
    (
        "tracks",
        "Tracks",
        "Record audio and MIDI clips, trim and crossfade takes, edit MIDI notes and export.",
    ),
    (
        "midi",
        "MIDI",
        "Route musical notes to synths or hardware, and map MIDI controllers to mixer controls.",
    ),
    (
        "control-surfaces",
        "Control surfaces",
        "Build a custom on-screen grid containing only the controls you want close at hand.",
    ),
    (
        "peers",
        "Networking",
        "Connect livemix on another machine to share audio, MIDI and hardware controllers.",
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
                    <span class={class::EYEBROW}>{ "Audio and MIDI mixer · Linux (PipeWire) and Windows (WASAPI)" }</span>
                    <h1 class={class::HERO_TITLE}>
                        { "Mix your audio and MIDI " }
                        <span class={class::HERO_ACCENT}>{ "from a browser." }</span>
                    </h1>
                    <p class={class::LEAD}>
                        { "livemix is a low-latency audio and MIDI mixer that runs locally on your \
                           machine and opens in your browser. Route microphones, instruments and \
                           applications to speakers, headphones or other apps, add built-in \
                           effects, record audio and MIDI, and connect hardware MIDI controllers." }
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
                        { "Each source—a microphone, instrument, app or remote peer—arrives on an \
                           input strip where you adjust its level and effects. Strips send into \
                           buses that combine them into separate mixes (such as a main mix and a \
                           headphone mix), and buses feed your speakers, headphones or other apps. \
                           All connections live in one routing matrix." }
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
                    <p>{ "On Linux (x86_64), install the latest release of livemix and livemixctl:" }</p>
                    <Cluster nowrap=true class={class::COMMAND}>
                        <CodeSnippet code={INSTALL} class={classes!(class::TERMINAL, sockel::class::GROW)} />
                        <CopyButton text={INSTALL} />
                    </Cluster>
                    <p class={class::MUTED}>
                        { "On Windows, download the zip archive from the " }
                        <a href={format!("{GITHUB}/releases")}>{ "releases" }</a>
                        { ". Start livemix with " }<code>{ "livemix --open" }</code>
                        { " to launch the local server and open the mixer in your browser; the tray icon reopens it anytime." }
                    </p>
                    <p>
                        { "Or build from source with Cargo and " }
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
