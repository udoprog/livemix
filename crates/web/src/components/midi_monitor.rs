//! What the desk's controllers are actually sending.
//!
//! **The one question about a controller nothing else can answer.** A
//! fader that will not move has four possible faults and they look identical
//! from the fader: the device is not named, the cable carries nothing, the
//! controller sends a message nobody expected, or the mapping listens for a
//! different one. The mappings window says what livemix is *listening* for; this
//! says what it *heard*, and the two together turn that guess into a reading.
//!
//! # Two halves, because there are two questions
//!
//! **What is being done** is the top half: every source, and under each of them
//! every control it has touched with where that control is now. This is what
//! answers "is this knob sending anything at all" — turn it, and a row moves.
//!
//! **What has been done** is the bottom half: the messages themselves, newest
//! last, exactly as they arrived. This is what answers "what did it send when I
//! pressed that", which a folded table cannot: the fold is where a control
//! ended up, and the fault is usually in how it got there.
//!
//! Grouped by source in the first, and *narrowable* to one in the second —
//! pressing a source's row filters the log to it. One log rather than a log per
//! source, because the question a log answers is often about order: a knob that
//! sends a controller and then a note is a knob whose mapping catches the wrong
//! one of them, and two lists side by side is exactly where that is invisible.
//!
//! # It asks, and it asks on a clock
//!
//! The log window's shape and for its first reason (see [`api::LogsRequest`]):
//! nobody is watching MIDI traffic most of the time, and a controller with a clock
//! on it is forty messages a second that every connected browser would be handed
//! to drop. Faster than the log's second, because a knob being turned is a thing
//! somebody is doing *now* and a table that answered a second later would read
//! as one that does not work.
//!
//! What is kept is the window's own and goes when it closes. The desk's own
//! record outlives it (`livemix`'s `shared::monitor`), which is what lets a
//! window opened after the fault still hold it.

use std::collections::VecDeque;

use wasm_bindgen::{JsValue, UnwrapThrowExt};
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use crate::Global;
use crate::components::{Note, controllers};
use crate::components::midi_devices::{self};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::Ticker;

/// How often the traffic is asked for, in milliseconds.
///
/// **A tenth of the log's second**, because the two are read at different
/// speeds: a log is read at reading speed, and this is watched while somebody
/// wiggles a knob to find out whether it does anything. Ten a second is under
/// what a fader sweep sends anyway, so what a poll costs is one request and one
/// render of whatever arrived in between — and a poll that brings nothing
/// redraws nothing, which is every poll on a desk nobody is touching.
const POLL_MS: i32 = 100;

/// How many messages this window keeps.
///
/// Matched to the server's own ring (`livemix`'s `shared::monitor::KEEP_EVENTS`)
/// rather than derived from it, since it is not on the wire: what it has to be
/// is *at least* as many, or a window following a busy controller would drop
/// messages the server was still willing to hand over and there would be no way
/// to tell that from a server that had rolled.
const KEEP_EVENTS: usize = 2_000;

/// How close to the bottom still counts as being at the bottom, in pixels. The
/// log window's own, and for the reason stated there: a browser's scroll
/// arithmetic is fractional.
const AT_BOTTOM: f64 = 4.0;

/// How long after a message a control still reads as *moving*, in milliseconds.
///
/// What this marks is "somebody is doing this right now", which is the whole of
/// the top half's job — so it is about as long as the gap between two messages
/// of a gesture rather than about how long a person looks at the screen. A
/// sweep, a held key and a wheel all keep sending; a knob let go stops.
const MOVING_MS: u64 = 400;

pub(crate) enum Msg {
    SetL10n(L10n),
    /// The clock says ask again.
    Poll,
    /// And the answer.
    Arrived(api::MidiMonitorResponse),
    /// The connection is new, so anything asked for over the last one is gone.
    Reconnected,
    /// Show only this controller's messages, or all of them again.
    Only(Option<api::ControllerId>),
    /// Throw away the log, and only the log.
    ///
    /// **Where the controls are is a different question**, and one press used
    /// to answer both: somebody who wanted a controller's stale rows gone had to
    /// throw away the evidence of how they got there. See [`Msg::ClearState`].
    Clear,
    /// And it has, with the numbering to go on from.
    Cleared(api::ClearMidiMonitorResponse),
    /// Forget where one controller's controls are, leaving its messages in the
    /// log.
    ClearState(api::ControllerId),
    /// Follow the foot of the log, or stop.
    SetFollow(bool),
    /// The list was scrolled, which is the other half of the same answer.
    Scrolled,
    /// Something the device list reads has moved: the graph, or a stored row.
    Changed,
    /// A config row moved that this window does not read. A message rather than
    /// a filtered listener because a [`Callback`] has to answer with one.
    Ignore,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {}

pub(crate) struct MidiMonitor {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Held because dropping a listener is how you stop watching.
    _connection: Listener<()>,
    /// The device list is a reading of the graph and of the stored rows, so it
    /// has to redraw when either moves. Ports and graph for what is *there*,
    /// config for what has been *named*.
    _ports: Listener<Change<api::PortId>>,
    _graph: Listener<()>,
    _config: Listener<Change<api::ConfigKey>>,
    /// The traffic as it has been handed over, oldest first.
    events: VecDeque<api::MidiEvent>,
    /// Every source and what it is doing, as the server last folded it.
    sources: Vec<api::MidiSource>,
    /// The sequence this window already holds, which is what it asks after.
    after: u64,
    /// How many messages before the oldest one here the server no longer keeps.
    missed: u64,
    /// The desk's clock as of the last answer, which is what every `at` is read
    /// against. **Not the newest stamp in view**: that only advances when a
    /// message arrives, so a control swept once and let go went on reading as
    /// moving until something else moved.
    now: u64,
    /// Which source the log is narrowed to, if any.
    only: Option<api::ControllerId>,
    /// Whether the foot of the log is where the window stays.
    follow: bool,
    /// The scrolling box, so that following it is something that can be done.
    list: NodeRef,
    /// Whether a scroll to the foot is owed, having drawn something new.
    scroll: bool,
    /// The clock this window asks on, and the one-at-a-time guard that goes with
    /// asking; see [`Ticker`].
    ticker: Ticker,
}

impl Component for MidiMonitor {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let _connection = global.on_connection(ctx.link().callback(|()| Msg::Reconnected));

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        // Only the controller rows, because every other config write on the
        // desk would redraw this window for nothing. `Change::All` is
        // everything restated at once, which the list has to read again
        // whatever it holds.
        let _config =
            global.on_config(
                ctx.link()
                    .callback(|change: Change<api::ConfigKey>| match &change {
                        Change::One(key) if api::Controller::id_of(key).is_none() => Msg::Ignore,
                        _ => Msg::Changed,
                    }),
            );

        let ticker = Ticker::every(ctx, POLL_MS, || Msg::Poll);

        // Opened rather than waited a tick for: what a reader wants first is
        // whatever has already happened, which on this window is usually the
        // message they came here about.
        ctx.link().send_message(Msg::Poll);

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _connection,
            _ports,
            _graph,
            _config,
            events: VecDeque::new(),
            sources: Vec::new(),
            after: 0,
            missed: 0,
            now: 0,
            only: None,
            follow: true,
            list: NodeRef::default(),
            scroll: false,
            ticker,
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.ticker.stop();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Poll => {
                if !self.ticker.claim() {
                    return false;
                }

                self.global
                    .midi_monitor(self.after, ctx.link().callback(Msg::Arrived));
                false
            }
            Msg::Arrived(response) => {
                self.ticker.release();
                self.take(response)
            }
            Msg::Reconnected => {
                // The turn has to be given back here or the window would go
                // quiet for the life of the page; what it holds is not thrown
                // away, and a restarted server is caught by `take`. The log
                // window's own reasoning.
                self.ticker.release();
                ctx.link().send_message(Msg::Poll);
                false
            }
            Msg::Only(only) => {
                if self.only == only {
                    return false;
                }

                self.only = only;
                self.scroll = self.follow;
                true
            }
            Msg::Clear => {
                // Nothing is thrown away here. The desk holds the log, so the
                // window asks and redraws when it is told what happened --
                // clearing locally first would show an empty list that the very
                // next poll could refill, which is worse than a moment's wait.
                self.global
                    .clear_midi_monitor(ctx.link().callback(Msg::Cleared));
                false
            }
            Msg::ClearState(controller) => {
                // Nothing is thrown away here either, and for the reason the
                // log's own clear gives: the desk holds the fold, and the next
                // poll is what says it has gone.
                self.global.clear_controller_state(controller);
                false
            }
            Msg::Cleared(response) => {
                self.events.clear();

                // **The fold is left alone.** Where the controls are is not
                // something the log was holding, so clearing the log must not
                // wipe the table beside it -- that was one press answering two
                // questions. The next poll restates the fold anyway; clearing
                // it here would blink it out and back.

                // Ask from where the desk now is rather than from `0`. Both ask
                // for the same nothing, but `0` would also be told that every
                // message of the run had been missed -- see
                // `api::ClearMidiMonitorResponse`.
                self.after = response.next;
                self.missed = 0;
                self.scroll = self.follow;
                true
            }
            Msg::SetFollow(follow) => {
                if self.follow == follow {
                    return false;
                }

                self.follow = follow;
                // Pressing it is asking to be taken there, where letting go of
                // it is only asking to be left alone.
                self.scroll = follow;
                true
            }
            Msg::Scrolled => {
                let follow = self.at_bottom();

                if self.follow == follow {
                    return false;
                }

                self.follow = follow;
                true
            }
            Msg::Changed => true,
            Msg::Ignore => false,
        }
    }

    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        if !self.scroll {
            return;
        }

        self.scroll = false;

        if let Some(list) = self.list.cast::<Element>() {
            list.set_scroll_top(list.scroll_height());
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        // What the newest message is stamped, which is what "moving" and "how
        // long ago" are measured against. The *server's* clock rather than the
        // browser's: the two are on different machines as often as not, and a
        // page whose own clock is a minute ahead would draw every control as
        // idle however hard somebody was working the controller.
        let now = self.now;

        // **The filter narrows both halves.** The whole window becomes about
        // one controller, which is why somebody narrowed it: a list of controllers
        // left standing over a log showing one of them is the window half
        // answering the question it was asked.
        let listed = self
            .sources
            .iter()
            .filter(|source| self.only.is_none_or(|only| source.controller == only))
            .collect::<Vec<_>>();

        let sources = if listed.is_empty() {
            html! {
                <p class="config-empty" data-test="midi-monitor-silent">
                    {self.l10n.text("midi-monitor-silent")}
                </p>
            }
        } else {
            listed
                .into_iter()
                .map(|source| self.source(ctx, source, now))
                .collect()
        };

        let shown = self
            .events
            .iter()
            .filter(|event| self.only.is_none_or(|only| event.controller == only))
            .collect::<Vec<_>>();

        // What the count is a count *of*, said before the list rather than as a
        // list that is quietly shorter than it was: a narrowing that has hidden
        // everything and a desk that has heard nothing look the same otherwise.
        let count = self.l10n.msg(
            "midi-monitor-count",
            &args([
                ("shown", shown.len().to_string()),
                ("kept", self.events.len().to_string()),
            ]),
        );

        // Only where something actually rolled out of the server's ring. What it
        // says is that this is a tail rather than the whole run.
        let missed = (self.missed > 0).then(|| {
            html! {
                <span class="form-hint" data-test="midi-monitor-missed">
                    {self.l10n.msg(
                        "midi-monitor-missed",
                        &args([("missed", self.missed.to_string())]),
                    )}
                </span>
            }
        });

        let body = if shown.is_empty() {
            // **Two ways to have nothing to show, and they want different
            // sentences.** Narrowed to a device that has said nothing is about
            // that device; an empty list with nothing narrowed is about the
            // desk, and saying "this device" there names one nobody picked.
            // Reachable on a fresh desk and, since the press beside the count
            // landed, every time somebody clears the log.
            let empty = match self.only {
                Some(_) => "midi-monitor-empty",
                None => "midi-monitor-empty-all",
            };

            html! {
                <p class="config-empty" data-test="midi-monitor-empty">
                    {self.l10n.text(empty)}
                </p>
            }
        } else {
            shown.into_iter().map(|event| self.line(event)).collect()
        };

        html! {
            <div class="rows midi-monitor-page">
                <Note
                    test="midi-monitor-hint"
                    text={self.l10n.text("midi-monitor-hint")}
                    detail={self.l10n.text("midi-monitor-hint-detail")}
                />

                {self.device_list(ctx)}

                <div class="midi-sources" data-test="midi-sources">
                    {sources}
                </div>

                <div class="midi-monitor-bar">
                    <span class="form-hint" data-test="midi-monitor-count">{count}</span>
                    {missed}

                    // The narrowing is taken back here as well as by pressing
                    // the source again, because a filter whose only way off is
                    // the row that set it is one somebody has to scroll back up
                    // to find. Inert rather than absent when nothing is
                    // narrowed, so the bar does not reflow under the pointer.
                    <button
                        type="button"
                        class="form-toggle"
                        data-test="midi-monitor-all"
                        disabled={self.only.is_none()}
                        title={self.l10n.text("midi-monitor-all-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Only(None))}
                    >
                        {self.l10n.text("midi-monitor-all")}
                    </button>

                    // Inert rather than absent when there is nothing kept,
                    // which is the rule the press beside it follows and for the
                    // same reason: a bar that reflowed as the last message
                    // rolled away would move the other presses under the
                    // pointer. A disabled `.form-toggle` now says so on its own
                    // (`_input.scss`), so this reads as off rather than ignored.
                    <button
                        type="button"
                        class="form-toggle"
                        data-test="midi-monitor-clear"
                        disabled={self.events.is_empty()}
                        title={self.l10n.text("midi-monitor-clear-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Clear)}
                    >
                        {self.l10n.text("midi-monitor-clear")}
                    </button>

                    <button
                        type="button"
                        class={classes!("form-toggle", self.follow.then_some("active"))}
                        data-test="midi-monitor-follow"
                        aria-pressed={self.follow.to_string()}
                        title={self.l10n.text("midi-monitor-follow-hint")}
                        onclick={link.callback({
                            let follow = self.follow;
                            move |_: MouseEvent| Msg::SetFollow(!follow)
                        })}
                    >
                        <span class={classes!("icon", if self.follow { "pause" } else { "play" })} />
                        <span>{self.l10n.text("midi-monitor-follow")}</span>
                    </button>
                </div>

                <div
                    ref={self.list.clone()}
                    class="midi-log"
                    data-test="midi-log"
                    onscroll={link.callback(|_: Event| Msg::Scrolled)}
                >
                    {body}
                </div>
            </div>
        }
    }
}

impl MidiMonitor {
    /// Take what the server answered with.
    ///
    /// Answers whether anything is drawn differently, which for a quiet tenth of
    /// a second is `false` — and on a desk nobody is touching that is every one
    /// of them.
    fn take(&mut self, response: api::MidiMonitorResponse) -> bool {
        // **The run this window was reading is not the run answering.** A
        // restart closes the socket, and both runs count their sequences from
        // one — read as a continuation, the new run's first messages would be
        // dropped as ones already held. The log window's own guard.
        if response.next < self.after {
            self.events.clear();
            self.after = 0;
            self.missed = 0;
        }

        let mut moved = response.missed != self.missed;
        self.missed = response.missed;

        // **The clock moves every poll even when nothing else does**, and that
        // has to redraw: a control marked as moving stops being so by the clock
        // running on, not by anything arriving. Only while something is still
        // within the window, or an idle desk would redraw ten times a second
        // saying the same thing.
        if self.now != response.now {
            // Both clocks: a control going *dark* is a redraw as much as one
            // lighting, and asking only about the new reading means the poll
            // that ends the last one decides nothing changed.
            let lit = |at: u64| {
                self.sources
                    .iter()
                    .flat_map(|source| source.state.iter())
                    .any(|state| at.saturating_sub(state.at) <= MOVING_MS)
            };

            let watching = lit(response.now) || lit(self.now);

            self.now = response.now;
            moved |= watching;
        }

        // The fold is republished whole every poll, so this is a comparison
        // rather than a merge: a controller nobody is touching answers with the
        // same table it answered with last time, and redrawing that is a table
        // that flickers ten times a second for no reason.
        if self.sources != response.sources {
            self.sources = response.sources;
            moved = true;
        }

        for event in response.events {
            if event.seq <= self.after {
                continue;
            }

            self.after = event.seq;

            while self.events.len() >= KEEP_EVENTS {
                self.events.pop_front();
            }

            self.events.push_back(event);
            moved = true;
        }

        if moved && self.follow {
            self.scroll = true;
        }

        moved
    }

    /// One source: what it is called, what it has sent, and where every control
    /// it has touched is now.
    fn source(&self, ctx: &Context<Self>, source: &api::MidiSource, now: u64) -> Html {
        let device = source.controller;
        let only = self.only == Some(device);

        // A press narrows the log to this source, and a second press takes the
        // narrowing off — the same gesture both ways, since what it means is
        // "this one" and pressing the one already chosen is asking for
        // something else.
        let onclick = ctx.link().callback(move |_: MouseEvent| {
            Msg::Only(match only {
                true => None,
                false => Some(device),
            })
        });

        let controls = if source.state.is_empty() {
            html! {
                <span class="data-empty" data-test="midi-source-quiet">
                    {self.l10n.text("midi-monitor-no-controls")}
                </span>
            }
        } else {
            source
                .state
                .iter()
                .map(|state| self.control(state, now))
                .collect()
        };

        // **The colour it was given, looked up rather than sent.** The browser
        // holds the controllers itself and draws every other view of one from that
        // row, so a colour on the wire would be a second copy to keep in step.
        // A controller that has been removed keeps its name, which the server
        // resolved, and wears the default.
        let style = controllers::controllers(&self.global)
            .into_iter()
            .find(|&(id, _)| id == device)
            .map(|(_, held)| held.style())
            .unwrap_or_default();

        html! {
            <div class="midi-source" data-test="midi-source" key={device.to_string()}>
                <div class="columns columns-center">
                    <button
                        type="button"
                        class={classes!("midi-source-head", "fill", only.then_some("active"))}
                        data-test="midi-source-only"
                        aria-pressed={only.to_string()}
                        style={style.port_style()}
                        title={self.l10n.text("midi-monitor-only-hint")}
                        {onclick}
                    >
                        <span class="midi-source-name">{source.label.clone()}</span>
                        <span class="midi-source-count">
                            {self.l10n.msg(
                                "midi-monitor-source-count",
                                &args([("count", source.count.to_string())]),
                            )}
                        </span>
                    </button>

                    // What it is saying and what it is being told, which is
                    // the reading this window is for: a row that has gone quiet
                    // and one that never spoke look the same in a table of
                    // numbers.
                    <controllers::ControllerMeters controller={device} />

                    // **This controller's state, and nothing else's.** The log is
                    // cleared by the press in the titlebar; this forgets where
                    // one controller's controls are and leaves every message it
                    // sent where it is. They are two questions, and one press
                    // used to answer both.
                    <button
                        type="button"
                        class="btn"
                        data-test="midi-source-clear"
                        title={self.l10n.text("midi-monitor-clear-state-hint")}
                        onclick={ctx.link().callback(move |_: MouseEvent| {
                            Msg::ClearState(device)
                        })}
                    >
                        <span class="icon backspace" />
                    </button>
                </div>

                <div class="midi-controls">{controls}</div>
            </div>
        }
    }

    /// Every control port on the desk, and what each of them is doing.
    ///
    /// **An empty traffic window has several readings and the page could not
    /// tell them apart.** No control port at all, one whose rule names hardware
    /// that is not plugged in, one fed from a link and waiting, or one that is
    /// patched and simply silent -- only the last is a fault, and until this
    /// list existed they all drew the same blank. The window says what has
    /// *arrived*; this says what is *there*, which is the half that makes the
    /// blank legible.
    ///
    /// **It lists control ports rather than devices, and that is the change.**
    /// It used to list named devices and lean on the role to say which of them
    /// this window would never show. There is no role: what this window shows
    /// is what arrives on a control port, so what it has to list is the control
    /// ports. An ordinary MIDI channel never appears here however well it is
    /// working, and its traffic is read off its own strip's MIDI meter.
    fn device_list(&self, ctx: &Context<Self>) -> Html {
        let _ = ctx;

        let ports = self
            .global
            .ports()
            .borrow()
            .values()
            .filter(|port| {
                port.direction == api::Direction::Input
                    && controllers::is_connected(&self.global, port.id)
            })
            .map(|port| (port.id, port.name.clone()))
            .collect::<Vec<_>>();

        let offers = midi_devices::offers_of(&self.global);

        let named = ports
            .iter()
            .map(|(id, name)| {
                let id = *id;

                // What the port's own rules look for, which is how it finds its
                // hardware -- the same rules the routing window edits, read
                // here so the two cannot disagree about what is patched.
                let rules = self
                    .global
                    .graph_links()
                    .borrow()
                    .values()
                    .filter(|link| link.port == id && link.enabled)
                    .map(|link| link.rule.clone())
                    .collect::<Vec<_>>();

                // Whether anything has ever arrived on it this run, which is
                // what tells a port that is patched and silent from one that is
                // working.
                let heard = self
                    .sources
                    .iter()
                    .any(|source| source.state.iter().any(|state| state.port == id));

                // **Order matters, and each answer rules out the ones below.**
                // A port with no rule is not unplugged -- there is nothing here
                // for a rule to match, because what feeds it comes over a link
                // (see `api::Subscription::local`), so reading it as unplugged
                // would report a fault where there is a working arrangement.
                let (state, hint) = if rules.is_empty() {
                    ("linked", "midi-devices-linked")
                } else if !rules.iter().any(|rule| offers.iter().any(|o| o.matched(rule))) {
                    ("unplugged", "midi-devices-unplugged")
                } else if heard {
                    ("listening", "midi-devices-listening")
                } else {
                    ("silent", "midi-devices-silent-port")
                };

                html! {
                    <div
                        class="form-field"
                        data-test="midi-devices-row"
                        data-state={state}
                        key={id.to_string()}
                    >
                        <span class="form-label">{name.clone()}</span>
                        <span class="form-value">
                            <span class="form-hint">{self.l10n.text(hint)}</span>
                        </span>
                    </div>
                }
            })
            .collect::<Html>();

        let empty = ports.is_empty();

        html! {
            <div class="midi-devices" data-test="midi-devices">
                <div class="columns midi-devices-head">
                    <h3 class="form-heading fill">{self.l10n.text("midi-devices-title")}</h3>

                    // **No add press here, and its absence is the point.** A
                    // control port is a port of the desk: it is made where
                    // ports are made and patched where ports are patched, and
                    // an offer to conjure one from this window would be a
                    // second door onto the same thing that could disagree with
                    // the first. The empty state below says where the door is.
                </div>

                if empty {
                    <p class="config-empty" data-test="midi-devices-none">
                        {self.l10n.text("midi-devices-none")}
                    </p>
                } else {
                    {named}
                }
            </div>
        }
    }

    /// One control of one source, as it stands.
    fn control(&self, state: &api::MidiState, now: u64) -> Html {
        let control = state.control;

        // Moving, held, or neither. Two different facts and deliberately two
        // attributes: a key can be down and not moving (which is most of a held
        // chord), and a knob moving is never held.
        let moving = now.saturating_sub(state.at) <= MOVING_MS;

        html! {
            <div
                class="midi-control"
                data-test="midi-control"
                data-kind={control.kind.key()}
                data-held={state.held.to_string()}
                data-moving={moving.to_string()}
                key={format!("{}:{}:{}", control.channel, control.kind.key(), control.number)}
            >
                <span class="midi-control-name">{self.names(control)}</span>
                <span class="midi-control-value">{value_of(state)}</span>

                // What the number *is*, drawn as the position it is. A knob at
                // 100 and a knob at 3 are two numbers to read and one picture to
                // glance at, which is the whole of what this half of the window
                // is for.
                <span class="midi-control-bar" aria-hidden="true">
                    <span class="midi-control-fill" style={fill_of(state)} />
                </span>
            </div>
        }
    }

    /// What one control is called: the channel a person's manual counts from
    /// one, then the kind and its number.
    fn names(&self, control: api::MidiControl) -> String {
        let key = match control.kind {
            api::MidiControlKind::Note => "midi-control-note",
            api::MidiControlKind::Controller => "midi-control-controller",
            api::MidiControlKind::Aftertouch => "midi-control-aftertouch",
            api::MidiControlKind::Pressure => "midi-control-pressure",
            api::MidiControlKind::Bend => "midi-control-bend",
            api::MidiControlKind::Program => "midi-control-program",
        };

        self.l10n.msg(
            key,
            &args([
                // Counted from one for a person and from zero on the wire, which
                // is the one translation this window has to make: every
                // controller's manual says "channel 1".
                ("channel", (control.channel + 1).to_string()),
                ("number", control.number.to_string()),
            ]),
        )
    }

    /// One message, as it arrived.
    fn line(&self, event: &api::MidiEvent) -> Html {
        let message = api::MidiMessage::read(&event.data);

        // The reading, and then the bytes it was read from. Both, because the
        // whole point of a monitor is to be checked: a reading nobody can
        // compare against the wire is one that has to be believed.
        let said = match message {
            api::MidiMessage::Voice { control, value, .. } => {
                let name = self.names(control);
                let shown = match control.kind {
                    api::MidiControlKind::Bend => value - api::BEND_CENTRE,
                    _ => value,
                };

                format!("{name} = {shown}")
            }
            api::MidiMessage::System { status } => self.l10n.msg(
                "midi-monitor-system",
                &args([("status", format!("{status:02x}"))]),
            ),
            api::MidiMessage::Unknown => self.l10n.text("midi-monitor-unreadable").to_string(),
        };

        html! {
            <div
                class="midi-line"
                data-test="midi-line"
                data-device={event.controller.to_string()}
                key={event.seq.to_string()}
            >
                <span class="midi-at">{clock(event.at)}</span>
                <span class="midi-device">{self.label(event.controller)}</span>
                // Which of the controller's ears spoke, beside the name rather
                // than instead of it: the controller is what a mapping names and
                // the port is what answers "why is nothing arriving" on a
                // controller heard on two.
                //
                // **Drawn empty rather than left out** where there is no port
                // -- a controller fed over a link has none. A line is a row of a
                // grid, and a column that came and went would put every line
                // after it out of step with the ones above.
                <span class="midi-ear" data-test="midi-ear">
                    {self.ear(event.port).unwrap_or_default()}
                </span>
                <span class="midi-said">{said}</span>
                <span class="midi-bytes">{bytes(event)}</span>
            </div>
        }
    }

    /// What to call one controller on a log line.
    ///
    /// Read off the fold rather than out of the desk's own controllers, so a line
    /// and the row above it never disagree about a name — and a controller that
    /// has since been removed keeps whatever the fold last called it.
    fn label(&self, controller: api::ControllerId) -> String {
        self.sources
            .iter()
            .find(|source| source.controller == controller)
            .map(|source| source.label.clone())
            .unwrap_or_else(|| controller.to_string())
    }

    /// What to call the port one line came in on, or nothing where it came over
    /// a link and has none.
    ///
    /// **On the line as well as the controller**, which is what answers *why is
    /// nothing arriving* on a controller heard on two ports: the row says which
    /// controller, and this says which of its ears spoke.
    fn ear(&self, port: api::PortId) -> Option<String> {
        if port.is_empty() {
            return None;
        }

        Some(
            self.global
                .ports()
                .borrow()
                .get(&port)
                .map(|port| port.name.clone())
                .unwrap_or_else(|| port.to_string()),
        )
    }

    /// Whether the list is at its foot, which is the whole of what following is.
    fn at_bottom(&self) -> bool {
        let Some(list) = self.list.cast::<Element>() else {
            return self.follow;
        };

        let seen = f64::from(list.scroll_top()) + f64::from(list.client_height());
        seen >= f64::from(list.scroll_height()) - AT_BOTTOM
    }
}

/// What one control reads as.
///
/// A bend is signed about its centre, because that is what a wheel *is*: the
/// number on the wire counts from zero and rest is the middle of it, so a
/// reading of 8192 for a wheel nobody is touching is a reading that has to be
/// worked out before it can be used.
fn value_of(state: &api::MidiState) -> String {
    match state.control.kind {
        api::MidiControlKind::Bend => {
            let value = state.value - api::BEND_CENTRE;
            format!("{value:+}")
        }
        _ => state.value.to_string(),
    }
}

/// How far along the bar the value sits, as the style that draws it.
///
/// Written as a percentage rather than measured, so it costs no layout read and
/// follows the row's own width; a bend is measured from its centre for the
/// reason [`value_of`] states.
fn fill_of(state: &api::MidiState) -> String {
    let full = match state.control.kind {
        api::MidiControlKind::Bend => f64::from(api::BEND_CENTRE * 2 - 1),
        _ => 127.0,
    };

    let at = (f64::from(state.value) / full).clamp(0.0, 1.0) * 100.0;
    format!("width: {at:.1}%")
}

/// The message as it arrived, and how much of it there was.
///
/// Everything a controller sends is three bytes, so the length only ever shows on a
/// sysex — where the head is what somebody compares against a manual and the
/// rest is a dump. A message that was cut says so rather than reading as a short
/// one; see [`api::MIDI_EVENT_BYTES`].
fn bytes(event: &api::MidiEvent) -> String {
    let mut out = String::new();

    for (index, byte) in event.data.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }

        out.push_str(&format!("{byte:02x}"));
    }

    if event.len as usize > event.data.len() {
        out.push_str(&format!(" …{}", event.len));
    }

    out
}

/// When a message arrived, in the reader's own zone.
///
/// The browser is the one end that knows what that zone is, exactly as it is for
/// a log line — and to the millisecond, because what is being read here is
/// *order and spacing*: two messages a millisecond apart are one gesture, and
/// two a second apart are two.
fn clock(at: u64) -> String {
    let date = js_sys::Date::new(&JsValue::from_f64(at as f64));

    format!(
        "{:02}:{:02}:{:02}.{:03}",
        date.get_hours(),
        date.get_minutes(),
        date.get_seconds(),
        date.get_milliseconds(),
    )
}
