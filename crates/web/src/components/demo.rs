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

use api::{Channel, Direction, Insertion, Kind, Polarity, PortId, Style};
use yew::prelude::*;

use crate::components::{Routing, Rules};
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
        _ => None,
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
    let global = Global::new(ErrorSink::new(Callback::noop()));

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

/// The rules window, on the same desk: a rule written against ports that are not
/// there to be broken.
#[function_component]
fn RulesDemo() -> Html {
    let global = use_memo((), |()| desk());

    html! {
        <ContextProvider<Global> context={(*global).clone()}>
            <Rules />
        </ContextProvider<Global>>
    }
}
