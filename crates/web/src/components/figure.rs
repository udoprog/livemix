//! The manual's diagrams, drawn from the desk's own pieces rather than shipped
//! as pictures: a picture cannot follow the theme, nor the colours the desk
//! gives a new mixer's strips.

use api::{Direction, Style};
use yew::prelude::*;

use crate::class;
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
            <span class={classes!(class::FLOW_LABEL, class)}>
                <icon name={group.icon()} class={class::FLOW_LABEL_GLYPH} aria-hidden="true" />
                <span>{l10n.text(key)}</span>
            </span>
        }
    };

    let strip = |style: Style, name: String, class: Classes| {
        html! {
            <span class={classes!(class::FLOW_STRIP, class)} style={style.port_style().to_string()}>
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
            html! { <span class={classes!(class::FLOW_BRANCH, end.then_some(class::FLOW_BRANCH_END))} /> }
        })
        .collect::<Html>();

    html! {
        <figure class={class::FLOW_FIGURE} role="img" aria-label={l10n.text("help-figure-signal-path")}>
            {label(Group::Ports(Direction::Input), "mix-group-inputs", classes!(class::FLOW_AT_INPUTS))}
            {label(Group::Buses, "mix-group-buses", classes!(class::FLOW_AT_BUS))}
            {label(Group::Ports(Direction::Output), "mix-group-outputs", classes!(class::FLOW_AT_OUTPUT))}

            <span class={class::FLOW_INPUTS}>{inputs}</span>

            <span class={class::FLOW_MERGE}>
                {branches}
                <span class={class::FLOW_JOIN} />
                <span class={class::FLOW_FEED} />
            </span>

            {strip(Style::seeded(INPUTS), String::from("main"), classes!(class::FLOW_BUS))}
            <span class={class::FLOW_ONWARD} />
            {strip(Style::seeded(INPUTS + 1), String::from("main"), classes!(class::FLOW_OUTPUT))}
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
            <span class={classes!(class::TAPS_STAGE, class)}>{l10n.text(key)}</span>
        }
    };

    let tap = |key: &str| {
        html! {
            <>
                <span class={class::TAPS_POINT} />
                <span class={class::TAPS_NAME}>{l10n.text(key)}</span>
            </>
        }
    };

    html! {
        <figure class={class::TAPS_FIGURE} role="img" aria-label={l10n.text("help-figure-taps")}>
            <span class={class::TAPS_SPINE} />
            {stage("help-figure-input", Classes::new())}
            {tap("insertion-pre-fader")}
            {stage("help-figure-pre-fx", classes!(class::TAPS_PRE))}
            {tap("insertion-pre-fader-fx")}
            {stage("help-figure-fader", Classes::new())}
            {tap("insertion-post-fader")}
            {stage("help-figure-post-fx", classes!(class::TAPS_POST))}
            {tap("insertion-post-fader-fx")}
        </figure>
    }
}
