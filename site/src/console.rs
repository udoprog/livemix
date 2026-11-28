//! The site's audio motifs: a little desk whose meters dance, a scrolling
//! waveform and the logo. All of it is decoration, hidden from assistive
//! technology, and still when the reader asks for reduced motion.

use std::fmt::Write as _;

use yew::prelude::*;

use crate::class;

struct Strip {
    name: &'static str,
    /// Peak level of each meter, from 0 to 1.
    levels: [f32; 2],
    /// How long one bounce takes, in seconds.
    beat: f32,
    /// The fader's position, from 0 (bottom) to 1.
    fader: f32,
    /// The knob's turn, in degrees from straight up.
    turn: i32,
    accent: bool,
}

const STRIPS: &[Strip] = &[
    Strip {
        name: "Mic",
        levels: [0.72, 0.66],
        beat: 0.9,
        fader: 0.7,
        turn: -40,
        accent: false,
    },
    Strip {
        name: "Guitar",
        levels: [0.58, 0.62],
        beat: 1.3,
        fader: 0.6,
        turn: 30,
        accent: false,
    },
    Strip {
        name: "Synth",
        levels: [0.84, 0.8],
        beat: 0.7,
        fader: 0.75,
        turn: 95,
        accent: false,
    },
    Strip {
        name: "Peer",
        levels: [0.5, 0.46],
        beat: 1.7,
        fader: 0.5,
        turn: -90,
        accent: false,
    },
    Strip {
        name: "Main",
        levels: [0.9, 0.88],
        beat: 1.1,
        fader: 0.8,
        turn: 0,
        accent: true,
    },
];

#[function_component]
pub fn Console() -> Html {
    html! {
        <div class={class::CONSOLE} aria-hidden="true">
            { for STRIPS.iter().map(|strip| {
                let strip_class = classes!(class::STRIP, strip.accent.then_some(class::STRIP_MAIN));

                html! {
                    <div class={strip_class}>
                        <span class={class::KNOB} style={format!("--site-turn: {}deg", strip.turn)} />
                        <div class={class::STRIP_BODY}>
                            <div class={class::METER}>
                                { for strip.levels.iter().enumerate().map(|(at, level)| html! {
                                    <span class={class::METER_BAR} style={format!(
                                        "--site-level: {level}; --site-beat: {}s",
                                        strip.beat + at as f32 * 0.13
                                    )} />
                                }) }
                            </div>
                            <div class={class::FADER}>
                                <span class={class::FADER_CAP}
                                    style={format!("--site-fader: {}", strip.fader)} />
                            </div>
                        </div>
                        <span class={class::STRIP_NAME}>{ strip.name }</span>
                    </div>
                }
            }) }
        </div>
    }
}

/// The waveform's path over `width`, repeating exactly once per `width` so
/// two copies side by side scroll without a seam.
fn wave(width: u32, height: f32) -> String {
    let mut d = String::new();
    let mid = height / 2.0;
    let tau = std::f32::consts::TAU;

    for x in 0..=width {
        let t = x as f32 / width as f32;
        let envelope = 0.55 + 0.45 * (tau * t * 2.0).sin().abs();
        let y = (tau * t * 9.0).sin() * 0.6
            + (tau * t * 23.0).sin() * 0.3
            + (tau * t * 4.0).sin() * 0.1;
        let y = mid - y * envelope * (mid - 2.0);
        let _ = write!(d, "{}{x} {y:.1}", if x == 0 { "M" } else { " L" });
    }

    d
}

#[function_component]
pub fn Waveform() -> Html {
    let path = use_memo((), |()| wave(600, 64.0));

    html! {
        <div class={class::WAVEFORM} aria-hidden="true">
            <svg class={class::WAVEFORM_TRACK} viewBox="0 0 1200 64" preserveAspectRatio="none">
                <path d={(*path).clone()} />
                <path d={(*path).clone()} transform="translate(600 0)" />
            </svg>
        </div>
    }
}

/// Three meters of a fader bank: livemix's mark.
#[function_component]
pub fn Logo() -> Html {
    html! {
        <svg class={class::LOGO} viewBox="0 0 24 24" aria-hidden="true">
            <rect x="3" y="10" width="4" height="11" rx="1" />
            <rect x="10" y="4" width="4" height="17" rx="1" />
            <rect x="17" y="13" width="4" height="8" rx="1" />
        </svg>
    }
}
