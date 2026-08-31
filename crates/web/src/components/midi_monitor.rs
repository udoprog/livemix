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
//! # In whose language
//!
//! A message is drawn as what it *is* wherever the desk knows: a connection
//! somebody said speaks Mackie Control is read in that vocabulary, so the
//! transport key reads as "Play" and the third fader as "Fader 3" rather than
//! as note 94 and a bend on channel 3. That is the whole reason
//! the protocol is a setting on the controller: a raw connection cannot be
//! read this way, because on a raw connection the assignment is the
//! controller's own and nothing on the wire says what it is.
//!
//! **The bytes are beside every line either way**, and the reading can be
//! turned off (`midi-monitor-raw`). Both for the same reason: a monitor exists
//! to be checked, and the case it has to answer is the one where the decoding
//! is what is doubted -- a controller told to speak MCU that does not, or a
//! control this vocabulary numbers differently than the hardware in somebody's
//! hands. A window that could only show its own reading would be a window that
//! cannot be argued with.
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
use crate::components::midi_devices::{self};
use crate::components::{ControllerMenu, controllers, mcu, midi_mappings};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{OpenWindows, Ticker, WindowKind};
use api::ValueExt;

/// **A stable word for one source**, which is what a browser test finds a row
/// by and what a key is built from. Not what a person reads: that is the port's
/// or the controller's own name, which somebody can change.
fn subject_key(subject: api::MidiSubject) -> String {
    match subject {
        api::MidiSubject::Controller { id } => format!("controller:{id}"),
        api::MidiSubject::Port { id } => format!("port:{id}"),
    }
}

/// How often the traffic is asked for, in milliseconds.
const POLL_MS: i32 = 100;

/// How many messages this window keeps.
const KEEP_EVENTS: usize = 2_000;

/// How close to the bottom still counts as being at the bottom, in pixels. The
/// log window's own, and for the reason stated there: a browser's scroll
/// arithmetic is fractional.
const AT_BOTTOM: f64 = 4.0;

/// How long after a message a control still reads as *moving*, in milliseconds.
const MOVING_MS: u64 = 400;

pub(crate) enum Msg {
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    Poll,
    Arrived(api::MidiMonitorResponse),
    Reconnected,
    Only(Option<api::MidiSubject>),
    Clear,
    Cleared(api::ClearMidiMonitorResponse),
    ToggleRaw,
    ToggleLogging,
    ControllerMenu(Option<(api::ControllerId, (f64, f64))>),
    ShowMapping(api::MidiBindingId),
    ClearState(api::MidiSubject),
    Detach(api::PortId),
    SetFollow(bool),
    Scrolled,
    Changed,
    Ignore,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {}

pub(crate) struct MidiMonitor {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    _connection: Listener<()>,
    _ports: Listener<Change<api::PortId>>,
    _graph: Listener<()>,
    _config: Listener<Change<api::ConfigKey>>,
    events: VecDeque<api::MidiEvent>,
    sources: Vec<api::MidiSource>,
    after: u64,
    missed: u64,
    now: u64,
    only: Option<api::MidiSubject>,
    follow: bool,
    raw: bool,
    /// Which controller's menu is open, and where the pointer was. The same menu
    /// the mappings window and the controllers page wear.
    controller_menu: Option<(api::ControllerId, (f64, f64))>,
    list: NodeRef,
    scroll: bool,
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

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context::<OpenWindows>(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

        let _connection = global.on_connection(ctx.link().callback(|()| Msg::Reconnected));

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        // Only the rows this window draws, because every other config write on
        // the desk would redraw it for nothing: the controllers, and the
        // watches that are the other thing opening an ear. `Change::All` is
        // everything restated at once, which the list has to read again
        // whatever it holds.
        let _config =
            global.on_config(
                ctx.link()
                    .callback(|change: Change<api::ConfigKey>| match &change {
                        // And the switch that says whether the desk is writing
                        // any of this down, which is drawn on this window's own
                        // bar: without it the press would change the setting and
                        // nothing here would redraw to say so.
                        Change::One(key)
                            if api::Controller::id_of(key).is_none()
                                && api::MidiWatch::port_of(key).is_none()
                                && *key != api::ConfigKey::field(api::ConfigField::MidiLog) =>
                        {
                            Msg::Ignore
                        }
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
            open_windows,
            _open_windows_handle,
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
            raw: false,
            controller_menu: None,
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
            // Letting go of a watch, which closes the ear the desk opened for
            // it. What it has already heard stays in the log: the traffic is
            // what somebody was chasing, and losing it on the press that stops
            // listening would be the one moment it matters.
            Msg::Detach(port) => {
                self.global
                    .remove_config(api::MidiWatch::key(port), api::MidiWatch::SCOPE);

                false
            }
            Msg::ClearState(subject) => {
                // Nothing is thrown away here either, and for the reason the
                // log's own clear gives: the desk holds the fold, and the next
                // poll is what says it has gone.
                self.global.clear_controller_state(subject);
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
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::ControllerMenu(at) => {
                self.controller_menu = at;
                true
            }
            Msg::ShowMapping(id) => {
                self.open_windows.show(WindowKind::MidiMapping(id));
                false
            }
            Msg::ToggleRaw => {
                self.raw = !self.raw;
                true
            }
            // **Written to the desk, not held here.** What it switches off is the
            // desk's own writing-down -- one ring on the server that every
            // browser reads -- so a per-window flag would say off while the desk
            // went on filling it. See `SharedState::midi_logging`.
            Msg::ToggleLogging => {
                let key = api::ConfigKey::field(api::ConfigField::MidiLog);
                let logging = self.logging();

                self.global.set_config(
                    key,
                    api::Value::i64(i64::from(!logging)),
                    api::ConfigScope::Global,
                );

                false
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

        // **Which controllers are read in the surface's own vocabulary.** Looked
        // up once for the whole draw rather than per line: the controllers are
        // a config scan, and there is one of these for every message in the
        // window.
        let speaking = self.mcu_sources();

        // And what the draw actually decodes with, which is nothing at all
        // where somebody has asked for the wire.
        let named: &[api::ControllerId] = match self.raw {
            true => &[],
            false => &speaking,
        };

        // **The filter narrows both halves.** The whole window becomes about
        // one controller, which is why somebody narrowed it: a list of controllers
        // left standing over a log showing one of them is the window half
        // answering the question it was asked.
        let listed = self
            .sources
            .iter()
            .filter(|source| self.only.is_none_or(|only| source.subject == only))
            .collect::<Vec<_>>();

        // **Empty when nothing has been heard, and it says so by being empty.**
        // What stood here was three sentences explaining what the window listens
        // to, which the list of devices above already answers -- and it stood
        // where the rows go, so it was read once and in the way ever after.
        let sources = listed
            .into_iter()
            .map(|source| self.source(ctx, source, now, named))
            .collect::<Html>();

        let shown = self
            .events
            .iter()
            .filter(|event| self.only.is_none_or(|only| event.subject == only))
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
            shown
                .into_iter()
                .map(|event| self.line(ctx, event, named))
                .collect()
        };

        html! {
            <div class="rows midi-monitor-page">
                {self.device_list(ctx)}

                <div class="midi-sources" data-test="midi-sources">
                    {sources}
                </div>

                <div class="midi-monitor-bar">
                    <span class="form-hint" data-test="midi-monitor-count">{count}</span>
                    {missed}

                    // **The reading, or the wire.** The window's own answer is
                    // the reading; this is for the case where the reading is
                    // what is doubted, which is a real one -- a controller
                    // told to speak MCU that does not, or a control this
                    // vocabulary numbers differently than the hardware does.
                    // The bytes are beside every line either way, so what this
                    // turns off is an interpretation and never a fact.
                    //
                    // Inert rather than absent where nothing on the desk is
                    // read that way, which is the rule the presses beside it
                    // keep and for their reason: a bar that reflowed would
                    // move the other presses under the pointer.
                    <button
                        type="button"
                        class={classes!("form-toggle", self.raw.then_some("active"))}
                        data-test="midi-monitor-raw"
                        aria-pressed={self.raw.to_string()}
                        disabled={speaking.is_empty()}
                        title={self.l10n.text("midi-monitor-raw-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::ToggleRaw)}
                    >
                        {self.l10n.text("midi-monitor-raw")}
                    </button>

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

                    // **Stop writing them down at all.** Distinct from Follow
                    // beside it, which only stops the list scrolling: this stops
                    // the desk keeping anything, which is what somebody wants
                    // when a surface is chattering and they are reading
                    // something else.
                    <button
                        type="button"
                        class={classes!("form-toggle", self.logging().then_some("active"))}
                        data-test="midi-monitor-logging"
                        aria-pressed={self.logging().to_string()}
                        title={self.l10n.text("midi-monitor-logging-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::ToggleLogging)}
                    >
                        {self.l10n.text("midi-monitor-logging")}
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

                if let Some((controller, at)) = self.controller_menu {
                    <ControllerMenu
                        {controller}
                        {at}
                        on_close={link.callback(|()| Msg::ControllerMenu(None))} />
                }
            </div>
        }
    }
}

impl MidiMonitor {
    /// Take what the server answered with.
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
    fn source(
        &self,
        ctx: &Context<Self>,
        source: &api::MidiSource,
        now: u64,
        named: &[api::ControllerId],
    ) -> Html {
        let device = source.subject;
        let only = self.only == Some(device);

        // Only a controller is read in a vocabulary. A watched port has nobody
        // to say what its numbers mean, which is what makes it raw.
        let named = device.controller().is_some_and(|id| named.contains(&id));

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
                .map(|state| self.control(state, now, named))
                .collect()
        };

        // **The colour it was given, looked up rather than sent.** The browser
        // holds the controllers itself and draws every other view of one from that
        // row, so a colour on the wire would be a second copy to keep in step.
        // A controller that has been removed keeps its name, which the server
        // resolved, and wears the default.
        // A watched port wears its own colour, which is the row the desk holds
        // for it: a port is drawn in that colour everywhere else on the desk.
        let style = match device {
            api::MidiSubject::Controller { id } => controllers::controllers(&self.global)
                .into_iter()
                .find(|&(held, _)| held == id)
                .map(|(_, held)| held.style())
                .unwrap_or_default(),
            api::MidiSubject::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|port| port.style)
                .unwrap_or_default(),
        };

        html! {
            <div
                class="midi-source"
                data-test="midi-source"
                // **The left press narrows, so the menu is the right one.** The
                // row names a controller and everything that can be done to one
                // is on the menu the mappings window and the controllers page
                // also wear; see `components::controller_menu`. A watched port
                // is not a controller and gets none.
                oncontextmenu={device.controller().map(|id| {
                    ctx.link().callback(move |e: MouseEvent| {
                        e.prevent_default();
                        e.stop_propagation();

                        Msg::ControllerMenu(Some((
                            id,
                            (f64::from(e.client_x()), f64::from(e.client_y())),
                        )))
                    })
                })}
                data-subject={subject_key(device)}
                key={subject_key(device)}
            >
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
                        <span class="midi-source-name">{self.label(device)}</span>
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
                    // Only a controller has a pair of these: they are what it
                    // is saying and what it is being told, and a watched channel
                    // is not told anything.
                    if let api::MidiSubject::Controller { id } = device {
                        <controllers::ControllerMeters controller={id} />
                    }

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
    fn device_list(&self, ctx: &Context<Self>) -> Html {
        // **Both things that open an ear**, in one list, because the list
        // answers one question: what is this window listening to. A control
        // port is a controller's and a watched channel is somebody's press on a
        // strip, and either is a port whose traffic turns up above.
        let ports = self
            .global
            .ports()
            .borrow()
            .values()
            .filter(|port| {
                port.direction == api::Direction::Input
                    && (controllers::is_connected(&self.global, port.id) || self.watched(port.id))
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
                // **A port that is listening says so, and nothing more.** It used
                // to say whether anything had arrived as well, which the rows and
                // the log beneath it both already answer -- twice over, and in
                // more detail than a sentence on a row can. `data-state` keeps
                // the distinction for the stylesheet and the suite, since that
                // costs nothing and is not prose anybody reads.
                let (state, hint) = if rules.is_empty() {
                    ("linked", "midi-devices-linked")
                } else if !rules
                    .iter()
                    .any(|rule| offers.iter().any(|o| o.matched(rule)))
                {
                    ("unplugged", "midi-devices-unplugged")
                } else if heard {
                    ("listening", "midi-devices-listening")
                } else {
                    ("silent", "midi-devices-listening")
                };

                // **A watch is let go of from the list that says it is held.**
                // A controller's port has no such press: what holds that ear is
                // the controller, and taking it away is done where controllers
                // are. So the row says which of the two it is rather than
                // offering a press that would mean different things per row.
                let watched = self.watched(id);

                let detach = watched.then(|| {
                    html! {
                        <button
                            type="button"
                            class="btn"
                            data-test="midi-devices-detach"
                            data-port={id.to_string()}
                            title={self.l10n.text("midi-devices-detach-hint")}
                            onclick={ctx.link().callback(move |_: MouseEvent| {
                                Msg::Detach(id)
                            })}
                        >
                            <span class="icon x-mark" />
                        </button>
                    }
                });

                html! {
                    <div
                        class="form-field"
                        data-test="midi-devices-row"
                        data-state={state}
                        data-held={match watched {
                            true => "watch",
                            false => "controller",
                        }}
                        key={id.to_string()}
                    >
                        <span class="form-label">{name.clone()}</span>
                        <span class="form-value columns columns-center">
                            <span class="form-hint fill">{self.l10n.text(hint)}</span>
                            {detach}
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
    fn control(&self, state: &api::MidiState, now: u64, named: bool) -> Html {
        let control = state.control;

        // **The fold, read in the controller's own vocabulary.** The desk folds
        // by the raw control because that is all a raw connection has, so what
        // this half of the window holds for an MCU fader is a bend on channel
        // 3; `McuControl::of_control` is the same table `decode` reads, entered
        // from that side. Named here rather than sent named, so the two halves
        // of the window cannot come to disagree about one control.
        let mcu = named
            .then(|| api::McuControl::of_control(control))
            .flatten();

        // Moving, held, or neither. Two different facts and deliberately two
        // attributes: a key can be down and not moving (which is most of a held
        // chord), and a knob moving is never held.
        let moving = now.saturating_sub(state.at) <= MOVING_MS;

        html! {
            <div
                class="midi-control"
                data-test="midi-control"
                data-kind={control.kind.key()}
                // What it is in the vocabulary it was read in, which is what a
                // browser test and a stylesheet can ask about without knowing
                // what language the page is in. Absent on a raw connection,
                // where there is no such answer.
                data-mcu={mcu.map(|mcu| AttrValue::from(mcu.to_string()))}
                data-held={state.held.to_string()}
                data-moving={moving.to_string()}
                key={format!("{}:{}:{}", control.channel, control.kind.key(), control.number)}
            >
                <span class="midi-control-name">{self.name_of(control, mcu)}</span>
                <span class="midi-control-value">{value_of(state, mcu)}</span>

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

    /// What one control is called, in whichever vocabulary it was read in.
    fn name_of(&self, control: api::MidiControl, mcu: Option<api::McuControl>) -> String {
        match mcu {
            Some(mcu) => mcu::name(&self.l10n, mcu),
            None => self.names(control),
        }
    }

    /// Which controllers on this desk are read as Mackie Control.
    ///
    /// The controller rather than the port it arrived on: a controller reads
    /// every port it owns in one protocol (`api::Controller::protocol_of`), and
    /// a message is filed under the controller that read it rather than the
    /// port it crossed, so the port would be a second lookup answering the same
    /// question.
    fn mcu_sources(&self) -> Vec<api::ControllerId> {
        controllers::controllers(&self.global)
            .into_iter()
            .filter(|(_, held)| held.protocol == api::MidiProtocol::Mcu)
            .map(|(id, _)| id)
            .collect()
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
    /// Whether the desk is writing down what crosses its control ports. Absent
    /// means yes, which is what every desk did before the switch existed.
    fn logging(&self) -> bool {
        self.global
            .configs()
            .borrow()
            .get(&api::ConfigKey::field(api::ConfigField::MidiLog))
            .and_then(|value| value.as_bool())
            .unwrap_or(true)
    }

    fn line(
        &self,
        ctx: &Context<Self>,
        event: &api::MidiEvent,
        named: &[api::ControllerId],
    ) -> Html {
        // **What the controller meant, where somebody has said what language it
        // is speaking.** A message the vocabulary has not got falls through to
        // the raw reading rather than to nothing: an MCU surface is sent a
        // clock like any other, and "not in the vocabulary" is a worse answer
        // than "system message f8", which is true whatever the connection is.
        let mcu = event
            .subject
            .controller()
            .filter(|id| named.contains(id))
            .and_then(|_| api::McuControl::decode(&event.data));

        let message = api::MidiMessage::read(&event.data);

        // The reading, and then the bytes it was read from. Both, because the
        // whole point of a monitor is to be checked: a reading nobody can
        // compare against the wire is one that has to be believed.
        let said = match (mcu, message) {
            // A named control says the number it sent as the number it sent.
            // An MCU fader runs from zero to its top and is fourteen bits of
            // pitch bend only in how it is *spelled*, so the centring below --
            // which is what a bend means on a keyboard -- would draw a fader at
            // rest as being pushed to the bottom of its travel.
            (Some((control, value)), _) => {
                format!("{} = {}", mcu::name(&self.l10n, control), value)
            }
            (None, api::MidiMessage::Voice { control, value, .. }) => {
                let name = self.names(control);
                let shown = match control.kind {
                    api::MidiControlKind::Bend => value - api::BEND_CENTRE,
                    _ => value,
                };

                format!("{name} = {shown}")
            }
            (None, api::MidiMessage::System { status }) => self.l10n.msg(
                "midi-monitor-system",
                &args([("status", format!("{status:02x}"))]),
            ),
            (None, api::MidiMessage::Unknown) => {
                self.l10n.text("midi-monitor-unreadable").to_string()
            }
        };

        html! {
            <div
                class="midi-line"
                data-test="midi-line"
                data-device={subject_key(event.subject)}
                // The named control this line was read as, for the reader that
                // must not depend on what language the page is in; see the
                // fold's own.
                data-mcu={mcu.map(|(control, _)| AttrValue::from(control.to_string()))}
                key={event.seq.to_string()}
            >
                <span class="midi-at">{clock(event.at)}</span>
                {self.device(ctx, event.subject)}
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
                // **What answered it**, which is the question the window is most
                // often open to settle. A mapping that is switched off says so
                // rather than being left out: it matched, and that it did not act
                // is the interesting half.
                <span class="midi-answered" data-test="midi-answered">
                    { for self.answered(event).into_iter().map(|(id, mapping)| {
                        let off = !mapping.enabled;

                        html! {
                            <button
                                type="button"
                                class={classes!("midi-answer", off.then_some("off"))}
                                data-test="midi-answer"
                                data-mapping={id.to_string()}
                                data-enabled={mapping.enabled.to_string()}
                                title={self.l10n.text(match off {
                                    true => "midi-answered-off-hint",
                                    false => "midi-answered-hint",
                                })}
                                onclick={ctx.link().callback(move |e: MouseEvent| {
                                    e.stop_propagation();
                                    Msg::ShowMapping(id)
                                })}
                            >
                                <span class="icon link" aria-hidden="true" />
                                <span>{self.control_name(mapping.control)}</span>
                            </button>
                        }
                    }) }
                </span>
                <span class="midi-bytes">{bytes(event)}</span>
            </div>
        }
    }

    /// What the control a mapping drives is called, in the words every other
    /// window uses for it.
    fn control_name(&self, address: api::ControlAddress) -> AttrValue {
        let Some(reading) = crate::components::ControlAddressExt::read(address, &self.global)
        else {
            return AttrValue::from(address.to_string());
        };

        crate::components::midi_mapping_config::control_name(
            &self.global,
            address,
            &reading,
            &self.l10n,
        )
    }

    /// **Which mappings answered one message**, if any did.
    ///
    /// The window's whole reason is "I pressed it -- did it reach anything?", and
    /// nothing on a line said. Asked of the browser's own copy of the mappings
    /// with `Trigger::matches`, which is the same call the desk makes in
    /// `apply_midi_message`, entered from the other side.
    ///
    /// **A mapping switched off still matches**, and is reported. The desk checks
    /// `enabled` *after* it matches, so "this answers, and it is off" is a real
    /// state and exactly the one somebody has this window open to find.
    ///
    /// **More than one can match.** A controller may carry two mappings on one
    /// trigger and the desk moves both, so this answers a list rather than the
    /// first -- a line saying "a mapping" where there are two would be worse than
    /// saying nothing.
    ///
    /// Only for a line that is drawn: the log keeps thousands and redraws on a
    /// tick, and matching every kept line against every mapping every tick is a
    /// window that gets slower the longer it is left open.
    fn answered(&self, event: &api::MidiEvent) -> Vec<(api::MidiBindingId, api::MidiMapping)> {
        let Some(controller) = event.subject.controller() else {
            return Vec::new();
        };

        midi_mappings::mappings(&self.global)
            .into_iter()
            .filter(|(_, mapping)| mapping.controller == controller)
            .filter(|(_, mapping)| mapping.trigger.matches(&event.data).is_some())
            .collect()
    }

    /// **The controller a line belongs to: its name, its colour, and the way in
    /// to it.**
    ///
    /// A controller is drawn in its own colour wherever it is named -- the
    /// controllers page, the routing matrix, beside its mappings -- and this was
    /// the one named place that drew it plain.
    ///
    /// **The cell is a button only where there is something to open**, which is
    /// a controller this desk still holds: a watched port has no settings page
    /// of its own, and a controller removed since has none any more. Both draw
    /// the plain span, and both keep the same box -- a line is a row of a grid,
    /// and a column that changed shape per row would put every line after it out
    /// of step with the ones above.
    fn device(&self, ctx: &Context<Self>, subject: api::MidiSubject) -> Html {
        let name = self.label(subject);

        let held = match subject {
            api::MidiSubject::Controller { id } => {
                controllers::held(&self.global, id).map(|held| (id, held))
            }
            api::MidiSubject::Port { .. } => None,
        };

        let Some((id, held)) = held else {
            return html! { <span class="midi-device">{name}</span> };
        };

        // The inline style only *supplies* `--port-color`; `.midi-device` is
        // what reads it. See `_midi_monitor.scss`.
        let style = held.style().port_style().to_string();

        html! {
            <button
                type="button"
                class="midi-device midi-device-open"
                data-test="midi-device"
                data-controller={id.to_string()}
                {style}
                title={self.l10n.text("controller-menu-open")}
                onclick={ctx.link().callback(move |e: MouseEvent| {
                    Msg::ControllerMenu(Some((
                        id,
                        (f64::from(e.client_x()), f64::from(e.client_y())),
                    )))
                })}
            >
                {name}
            </button>
        }
    }

    /// What to call one controller on a log line.
    fn label(&self, subject: api::MidiSubject) -> String {
        // **A controller is named by what this browser holds**, which is what it
        // is called everywhere else it appears. The server's label was written
        // when the message arrived, so a controller renamed since kept its old
        // name on every line already in the log.
        if let api::MidiSubject::Controller { id } = subject
            && let Some(held) = controllers::held(&self.global, id)
        {
            return controllers::label(id, &held);
        }

        // A watched port is named by the desk's own row for it, which is what it
        // is called everywhere else. The server's label for one is its
        // identifier, which is the answer for a port that has since gone.
        if let api::MidiSubject::Port { id } = subject
            && let Some(name) = self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|p| p.name.clone())
            && !name.is_empty()
        {
            return name;
        }

        self.sources
            .iter()
            .find(|source| source.subject == subject)
            .map(|source| source.label.clone())
            .unwrap_or_else(|| subject_key(subject))
    }

    /// Whether this window has been asked to listen to one port; see
    /// [`api::MidiWatch`].
    fn watched(&self, port: api::PortId) -> bool {
        self.global
            .configs()
            .borrow()
            .get(&api::MidiWatch::key(port))
            .and_then(api::MidiWatch::decode)
            .is_some()
    }

    /// What to call the port one line came in on, or nothing where it came over
    /// a link and has none.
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
fn value_of(state: &api::MidiState, mcu: Option<api::McuControl>) -> String {
    // **A named control says what it sent.** A bend is signed because on a
    // keyboard it is a wheel that springs back to the middle; an MCU fader is
    // spelled as a bend and is nothing of the sort, and drawn as one it reads
    // as pushed all the way down when it is at rest.
    if mcu.is_some() {
        return state.value.to_string();
    }

    match state.control.kind {
        api::MidiControlKind::Bend => {
            let value = state.value - api::BEND_CENTRE;
            format!("{value:+}")
        }
        _ => state.value.to_string(),
    }
}

/// How far along the bar the value sits, as the style that draws it.
fn fill_of(state: &api::MidiState) -> String {
    let full = match state.control.kind {
        api::MidiControlKind::Bend => f64::from(api::BEND_CENTRE * 2 - 1),
        _ => 127.0,
    };

    let at = (f64::from(state.value) / full).clamp(0.0, 1.0) * 100.0;
    format!("width: {at:.1}%")
}

/// The message as it arrived, and how much of it there was.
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
