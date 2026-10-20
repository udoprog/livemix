//! The manual's diagrams, drawn from the desk's own pieces rather than shipped
//! as pictures: a picture cannot follow the theme, nor the colours the desk
//! gives a new mixer's strips.

use api::{Direction, Style};
use yew::prelude::*;

use crate::components::Group;
use crate::ctx::use_ctx;
use crate::l10n::Phrases;

/// The diagram a manual page names in a `livemix` fence, if it names one.
pub(crate) fn figure(name: &str) -> Option<Html> {
    match name {
        "signal-path" => Some(html! { <SignalPath /> }),
        "taps" => Some(html! { <Taps /> }),
        _ => None,
    }
}

/// How many inputs a new mixer has, each coloured `Style::seeded(n)` the way
/// `Config::default_desk` colours them.
const INPUTS: u64 = 4;

/// A new mixer as the path its signal takes: the inputs merge into the main
/// bus, which feeds the main output.
#[function_component]
fn SignalPath() -> Html {
    let l10n = use_ctx::<Phrases>();

    let label = |group: Group, key: &str, class: Classes| {
        html! {
            <span class={classes!("flow-label", class)}>
                <icon name={group.icon()} class="flow-label-glyph" aria-hidden="true" />
                <span>{l10n.text(key)}</span>
            </span>
        }
    };

    let strip = |style: Style, name: String, class: Classes| {
        html! {
            <span class={classes!("flow-strip", class)} style={style.port_style().to_string()}>
                {name}
            </span>
        }
    };

    let inputs = (0..INPUTS)
        .map(|n| strip(Style::seeded(n), format!("Ch {}", n + 1), Classes::new()))
        .collect::<Html>();

    let branches = (0..INPUTS)
        .map(|n| {
            let end = n == 0 || n + 1 == INPUTS;
            html! { <span class={classes!("flow-branch", end.then_some("flow-branch-end"))} /> }
        })
        .collect::<Html>();

    html! {
        <figure class="flow-figure" role="img" aria-label={l10n.text("help-figure-signal-path")}>
            {label(Group::Ports(Direction::Input), "mix-group-inputs", classes!("flow-at-inputs"))}
            {label(Group::Buses, "mix-group-buses", classes!("flow-at-bus"))}
            {label(Group::Ports(Direction::Output), "mix-group-outputs", classes!("flow-at-output"))}

            <span class="flow-inputs">{inputs}</span>

            <span class="flow-merge">
                {branches}
                <span class="flow-join" />
                <span class="flow-feed" />
            </span>

            {strip(Style::seeded(INPUTS), String::from("main"), classes!("flow-bus"))}
            <span class="flow-onward" />
            {strip(Style::seeded(INPUTS + 1), String::from("main"), classes!("flow-output"))}
        </figure>
    }
}

/// One strip's signal path from top to bottom, with the four points along it
/// that meters, routes, recordings and solo can read.
#[function_component]
fn Taps() -> Html {
    let l10n = use_ctx::<Phrases>();

    let stage = |key: &str, class: Classes| {
        html! {
            <span class={classes!("taps-stage", class)}>{l10n.text(key)}</span>
        }
    };

    let tap = |key: &str| {
        html! {
            <>
                <span class="taps-point" />
                <span class="taps-name">{l10n.text(key)}</span>
            </>
        }
    };

    html! {
        <figure class="taps-figure" role="img" aria-label={l10n.text("help-figure-taps")}>
            <span class="taps-spine" />
            {stage("help-figure-input", Classes::new())}
            {tap("insertion-pre-fader")}
            {stage("help-figure-pre-fx", classes!("taps-pre"))}
            {tap("insertion-pre-fader-fx")}
            {stage("help-figure-fader", Classes::new())}
            {tap("insertion-post-fader")}
            {stage("help-figure-post-fx", classes!("taps-post"))}
            {tap("insertion-post-fader-fx")}
        </figure>
    }
}
