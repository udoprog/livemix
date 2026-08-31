//! Every MIDI mapping there is, as a table.
//!
//! **This is the only place a mapping made by learning can be understood.**
//! Learning says "this knob, that control" and never says *which* knob: the
//! message it bound is a channel and a controller number that nobody chose and
//! nothing else shows. That is fine right up until two knobs send the same
//! controller on the same channel, at which point the desk does something
//! inexplicable and there is nowhere to look.
//!
//! # A table, and a form somewhere else
//!
//! It was a row of eight controls per mapping, which is a form standing where a
//! row goes: every field of every mapping was on screen at once, so nothing
//! could be compared down a column and the one thing somebody opens this to find
//! -- *what else answers to this knob* -- was the hardest thing on it to see.
//!
//! So the row is what a row is for: what it moves, what it listens to, and
//! whether it is on. Everything else is a press away, in
//! [`crate::components::MidiMappingConfig`], which has the room to lay it out as
//! the form it is.
//!
//! **Both halves of what a row says are named.** The control has a name *and* an
//! address: the name says which fader on which channel, and the address is what
//! is compared against a cell, a log line or another mapping when two of them
//! disagree.
//!
//! # It reads and writes the setting directly
//!
//! A mapping is a keyed row in the global config table (see
//! [`api::MidiMapping`]), which every browser already holds and already watches
//! — so listing them needs no endpoint, and changing one needs no endpoint
//! either: the row is decoded, the field is moved, and the whole mapping is
//! written back the way any other setting is. The server acts on what it reads
//! from the table, so it needs no telling.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::components::{
    Choice, Confirm, ControlAddress, ControlAddressExt, ControllerMenu, Note, Select, Switch,
    controllers, mcu, midi_mapping_config,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{OpenWindows, Ticker, WindowKind};

/// **What one trigger listens for, without naming the controller.**
///
/// A row stands under a heading that has already said which controller it is,
/// so this names the trigger and nothing else.
pub(crate) fn reads_as(l10n: &L10n, trigger: api::Trigger) -> String {
    if let Some(mcu) = trigger.mcu() {
        return mcu::name(l10n, mcu).to_string();
    }

    let what = match trigger.note {
        true => "midi-reads-note",
        false => "midi-reads-controller",
    };

    l10n.msg(
        what,
        &args([
            ("number", trigger.controller.to_string()),
            ("channel", (trigger.channel + 1).to_string()),
        ]),
    )
}

/// **Every mapping this desk holds, in a stable order.**
///
/// A mapping is a keyed row in the global config table, which every browser
/// already holds and already watches -- so reading them needs no endpoint and
/// writing one needs none either. Here rather than on the window because three
/// other things read them now: the strip a ranged control draws, the menu that
/// counts what answers to a control, and the window itself.
pub(crate) fn mappings(global: &Global) -> Vec<(api::MidiBindingId, api::MidiMapping)> {
    let mut out = global
        .configs()
        .borrow()
        .iter()
        .filter_map(|(key, payload)| {
            Some((
                api::MidiMapping::id_of(key)?,
                api::MidiMapping::decode(payload)?,
            ))
        })
        .collect::<Vec<_>>();

    out.sort_by_key(|&(id, _)| id);
    out
}

/// The mappings that move one control. Usually none, occasionally one, and the
/// case worth drawing for is two.
pub(crate) fn mappings_of(
    global: &Global,
    address: ControlAddress,
) -> Vec<(api::MidiBindingId, api::MidiMapping)> {
    mappings(global)
        .into_iter()
        .filter(|(_, mapping)| mapping.control == address)
        .collect()
}

/// **Move one field of one mapping and write the whole thing back.**
///
/// The row is decoded, the field is moved, and the mapping is written the way
/// any other setting is. The server acts on what it reads from the table, so it
/// needs no telling.
pub(crate) fn edit(
    global: &Global,
    id: api::MidiBindingId,
    edit: impl FnOnce(&mut api::MidiMapping),
) {
    let key = api::MidiMapping::key(id);

    let Some(mut mapping) = global
        .configs()
        .borrow()
        .get(&key)
        .and_then(api::MidiMapping::decode)
    else {
        return;
    };

    edit(&mut mapping);

    if let Some(payload) = mapping.encode() {
        global.set_config(key, payload, api::MidiMapping::SCOPE);
    }
}

/// Forget one mapping.
pub(crate) fn clear(global: &Global, id: api::MidiBindingId) {
    global.remove_config(api::MidiMapping::key(id), api::MidiMapping::SCOPE);
}

/// How long after a message a mapping still reads as *being touched*, in
/// milliseconds.
const MOVING_MS: u64 = 400;

/// How often this window asks what the controllers are doing.
const POLL_MS: i32 = 100;

pub(crate) enum Msg {
    Changed,
    SetEnabled(api::MidiBindingId, bool),
    Configure(api::MidiBindingId),
    ControllerMenu(Option<(api::ControllerId, (f64, f64))>),
    /// Make a mapping by hand: one that names nothing yet and is switched off
    /// until it does.
    Add,
    /// Show one controller's mappings, or all of them again.
    Narrow(Option<api::ControllerId>),
    ArmClear(Option<api::MidiBindingId>),
    Clear(api::MidiBindingId),
    Reattach(api::ControllerId, api::ControllerId),
    ShowController,
    Poll,
    Arrived(api::MidiMonitorResponse),
    SetGlobal(Global),
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
}

pub(crate) struct MidiMappings {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    _configs: Listener<Change<api::ConfigKey>>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    sources: Vec<api::MidiSource>,
    now: u64,
    ticker: Ticker,
    confirm_clear: Option<api::MidiBindingId>,
    /// Which controller's menu is open, and where the pointer was.
    controller_menu: Option<(api::ControllerId, (f64, f64))>,
    clear_anchor: NodeRef,
}

impl Component for MidiMappings {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) = link
            .context::<Global>(link.callback(Msg::SetGlobal))
            .expect("missing global");

        let (l10n, _l10n_handle) = link
            .context::<L10n>(link.callback(Msg::SetL10n))
            .expect("missing l10n");

        let (open_windows, _open_windows_handle) = link
            .context::<OpenWindows>(link.callback(Msg::SetOpenWindows))
            .expect("missing open windows");

        let _configs = global.on_config(link.callback(|_| Msg::Changed));
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _buses = global.on_buses(link.callback(|_| Msg::Changed));
        let _dcas = global.on_dcas(link.callback(|_| Msg::Changed));

        // Faster than the log's second, because a knob being turned is something
        // somebody is doing *now*: a row that lit a second late would read as one
        // that does not light at all. Asked for straight away rather than waited
        // a tick for, so a window opened mid-sweep is already showing it.
        let ticker = Ticker::every(ctx, POLL_MS, || Msg::Poll);
        link.send_message(Msg::Poll);

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            _configs,
            _ports,
            _buses,
            _dcas,
            sources: Vec::new(),
            now: 0,
            ticker,
            confirm_clear: None,
            controller_menu: None,
            clear_anchor: NodeRef::default(),
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.ticker.stop();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::ShowController => {
                self.open_windows.show(WindowKind::Controllers);
                false
            }
            Msg::Poll => {
                if !self.ticker.claim() {
                    return false;
                }

                // Everything it holds rather than what is new since last time:
                // this window wants *where each control stands*, which is a fold
                // the desk keeps, and not the log of how it got there.
                self.global
                    .midi_monitor(0, ctx.link().callback(Msg::Arrived));
                false
            }
            Msg::Arrived(response) => {
                self.ticker.release();

                // **The desk's clock, not the newest stamp we can see.** Taking
                // the newest `at` as the present gives a clock that only advances
                // when a message arrives, so a knob swept once and let go stays
                // lit for as long as nothing else moves -- which is exactly the
                // case somebody is watching for.
                let now = response.now;

                // **The clock moves every poll even when nothing else does**,
                // and a row stops being lit by the clock running on rather than
                // by anything arriving — so that has to redraw too. Only while
                // something is still within the window, or an idle desk would
                // redraw ten times a second saying the same thing.
                // **Both clocks, because going dark is a redraw too.** Asking
                // only whether anything is lit *now* means the poll that ends
                // the last one is the poll that decides nothing changed, and the
                // row stays lit for ever. What matters is whether anything was
                // lit under either reading.
                let lit = |at: u64| {
                    self.sources
                        .iter()
                        .flat_map(|source| source.state.iter())
                        .any(|state| at.saturating_sub(state.at) <= MOVING_MS)
                };

                let watching = lit(now) || lit(self.now);

                let moved = self.sources != response.sources || (self.now != now && watching);

                self.sources = response.sources;
                self.now = now;
                moved
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            // Read, moved and written whole. A mapping is one stored value, so
            // writing back a field of it would mean the browser holding a
            // second, partial idea of what a mapping is. The write comes back
            // as a config change and redraws then, so saying yes here would
            // draw the row once against what it used to say.
            Msg::SetEnabled(id, enabled) => {
                edit(&self.global, id, |mapping| mapping.enabled = enabled);
                false
            }
            // **A window per mapping, keyed by it.** The form is aimed at one
            // row and is a different form for each, so two of them open at once
            // is two windows rather than one that changes what it is about.
            Msg::ControllerMenu(at) => {
                self.controller_menu = at;
                true
            }
            Msg::Configure(id) => {
                self.open_windows.show(WindowKind::MidiMapping(id));
                false
            }
            // **A mapping is a config row, so making one needs no endpoint.**
            // The identifier is drawn here rather than handed out by the desk,
            // exactly as `write_mapping` draws one when learning.
            //
            // It arrives naming nothing and **switched off**: it cannot move
            // anything until it is told what to move, and a half-built mapping
            // that was live would be one waiting to answer the first message
            // that happened to match its empty trigger. Learning sets `enabled`
            // because a mapping made by learning is finished the moment it is
            // made; this one is not.
            Msg::Add => {
                let id = api::MidiBindingId::new(crate::ui::random_u64());

                // The first controller there is, which is the right guess on a
                // desk with one and a starting point on a desk with several. The
                // form's own picker is where it is corrected.
                let controller = controllers::controllers(&self.global).into_iter().next();

                // **Read the way that controller is read.** A mapping made by
                // hand on an MCU surface opened describing a raw message,
                // because a default trigger is a raw one -- so the form offered
                // a channel and a number for a surface whose assignment is the
                // protocol's.
                let protocol = controller
                    .as_ref()
                    .map(|(_, held)| held.protocol)
                    .unwrap_or_default();

                let mapping = api::MidiMapping {
                    controller: controller.map(|(id, _)| id).unwrap_or_default(),
                    control: api::ControlAddress::Global {
                        control: api::GlobalControl::Play,
                    },
                    trigger: midi_mapping_config::trigger_for(protocol, api::Trigger::default()),
                    mode: api::MidiMode::Absolute,
                    takeover: api::Takeover::default(),
                    range: None,
                    enabled: false,
                };

                if let Some(payload) = mapping.encode() {
                    self.global.set_config(
                        api::MidiMapping::key(id),
                        payload,
                        api::MidiMapping::SCOPE,
                    );
                }

                // Straight into the form, which is where the two things it does
                // not yet know are said.
                self.open_windows.show(WindowKind::MidiMapping(id));
                false
            }
            Msg::Narrow(controller) => {
                self.global.set_midi_filter(controller);
                true
            }
            Msg::ArmClear(armed) => {
                self.confirm_clear = armed;
                true
            }
            Msg::Clear(id) => {
                self.confirm_clear = None;
                clear(&self.global, id);
                // The form aimed at it goes too: a window over a row that no
                // longer exists has nothing to say.
                self.open_windows.close(WindowKind::MidiMapping(id));
                false
            }
            Msg::Reattach(dead, to) => {
                // Collected before writing rather than written while iterating:
                // each write goes through the same config table this is reading,
                // and a borrow held across it is the deadlock nobody sees until
                // somebody has four orphans instead of one.
                let orphans = self
                    .mappings()
                    .into_iter()
                    .filter(|(_, mapping)| mapping.controller == dead)
                    .map(|(id, _)| id)
                    .collect::<Vec<_>>();

                for id in orphans {
                    edit(&self.global, id, |mapping| mapping.controller = to);
                }

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let mappings = self.mappings();

        // **Grouped by the controller that moves them.** A flat run sorted by
        // an identifier nobody chose puts two mappings on one surface at
        // opposite ends of the table, and the thing a reader wants to slice
        // this by is exactly the controller. The heading wears the
        // controller's own colour, which is what tells one surface from
        // another wherever it is named.
        // **Narrowed to one controller, where somebody asked for that.** The
        // groups below are what made this less urgent -- one surface's mappings
        // are already a contiguous run -- but on a desk with many controllers,
        // being shown only the one is different from scrolling to it.
        let narrowed = *self.global.midi_filter().borrow();

        let groups = {
            let known = controllers::controllers(&self.global);

            let mut groups: Vec<(api::ControllerId, Vec<_>)> = Vec::new();

            for (id, mapping) in mappings {
                if narrowed.is_some_and(|only| only != mapping.controller) {
                    continue;
                }

                match groups
                    .iter_mut()
                    .find(|(held, _)| *held == mapping.controller)
                {
                    Some((_, run)) => run.push((id, mapping)),
                    None => groups.push((mapping.controller, vec![(id, mapping)])),
                }
            }

            // By what each is called, so the order is one a reader can predict
            // rather than the order the mappings happened to be made in. A
            // controller this desk no longer holds sorts last under its own
            // identifier: it is the orphan case, and it belongs at the end.
            groups.sort_by_key(|(id, _)| {
                let name = known
                    .iter()
                    .find(|(held, _)| held == id)
                    .map(|(held, holding)| controllers::label(*held, holding));

                (name.is_none(), name.unwrap_or_else(|| id.to_string()))
            });

            groups
        };

        let rows = groups.into_iter().flat_map(|(controller, run)| {
            let held = controllers::held(&self.global, controller);

            let name = held
                .as_ref()
                .map(|held| controllers::label(controller, held))
                .unwrap_or_else(|| self.l10n.text("midi-group-gone").to_string());

            let style = held.map(|held| held.style().port_style().to_string());

            let heading = html! {
                <span
                    class="entity-heading midi-group"
                    data-test="midi-group"
                    data-controller={controller.to_string()}
                    {style}
                    // **The heading names a controller, so it opens one's
                    // menu.** The same menu the controllers page and the traffic
                    // log wear; see `components::controller_menu`.
                    oncontextmenu={link.callback(move |e: MouseEvent| {
                        e.prevent_default();
                        e.stop_propagation();

                        Msg::ControllerMenu(Some((
                            controller,
                            (f64::from(e.client_x()), f64::from(e.client_y())),
                        )))
                    })}
                    title={self.l10n.text("controller-menu-open")}
                >
                    <span class="midi-group-name">{name}</span>
                    // **Under the name, and the same meter the routing window
                    // draws.** Both windows have always called this component;
                    // the difference was one prop, so this drew `Meter` where
                    // routing draws `LineMeter` -- and nothing styled
                    // `.controller-meters` at all, so it took whatever width the
                    // heading had left over and came out a sliver.
                    <controllers::ControllerMeters {controller} line=true />
                </span>
            };

            std::iter::once(heading).chain(run.into_iter().map(|(id, mapping)| {
            let address = mapping.control;
            let control = self.control_name(address);

            // The question this row's trash press puts up, drawn only by the
            // row that armed it: `Confirm` places itself against the button, so
            // it belongs in the row rather than at the foot of the table.
            let armed = self.confirm_clear == Some(id);

            // Read once: the row wants it as a flag and the meter as a level.
            let touched = self.touched(&mapping);

            let confirm = armed.then(|| {
                html! {
                    <Confirm
                        prompt={self.l10n.text("midi-clear-prompt")}
                        cost={self.l10n.msg(
                            "midi-clear-cost-of",
                            &args([("control", control.to_string())]),
                        )}
                        action={self.l10n.text("midi-clear-action")}
                        anchor={self.clear_anchor.clone()}
                        test="midi-clear-confirm"
                        onconfirm={link.callback(move |()| Msg::Clear(id))}
                        oncancel={link.callback(|()| Msg::ArmClear(None))} />
                }
            });

            let enabled = mapping.enabled;

            html! {
                <div
                    class="entity-row midi-row"
                    key={id.to_string()}
                    data-test="midi-row"
                    data-touched={touched.is_some().to_string()}
                    data-enabled={enabled.to_string()}
                >
                    // **The standard MIDI meter, for a mapping that has been
                    // hit.** This was a thin line down the row's edge -- enough
                    // to say *something arrived* and nothing about what. The
                    // velocity was already being polled and thrown away.
                    //
                    // Fed a level rather than a sample source, since a mapping
                    // has neither: what a meter reads is the fold the traffic
                    // monitor keeps, which is where the velocity already is. The
                    // fall is this window's poll rather than the samples stream,
                    // so it is `MOVING_MS` wide; see `Tracks::touched`.
                    <span
                        class="midi-hit"
                        data-test="midi-hit"
                        style={touched.map(|level| {
                            format!("--midi-hit: {:.3}", level.clamp(0.0, 1.0))
                        })}
                    />
                    <div class="entity-name midi-subject">
                        <span class="midi-subject-name" data-test="midi-control">{control}</span>
                        <span
                            class="midi-subject-address"
                            data-test="midi-address"
                            title={address.to_string()}
                        >
                            {address.to_string()}
                        </span>
                    </div>

                    <div class="entity-cell midi-mapping">
                        if let Some(why) = self.deaf(&mapping) {
                            <button
                                type="button"
                                class="btn btn-bare"
                                data-test="midi-deaf"
                                title={self.l10n.text(why)}
                                onclick={link.callback(|_: MouseEvent| Msg::ShowController)}
                            >
                                <span class="icon exclamation-triangle danger" />
                            </button>
                        }

                        // **What it listens for, and not which controller.**
                        // The heading above the run has already said that, and
                        // saying it on every row is the same name printed once
                        // per mapping.
                        <span class="midi-listens" data-test="midi-listens">
                            {reads_as(&self.l10n, mapping.trigger)}
                        </span>
                    </div>

                    <div class="entity-cell midi-reading" data-test="midi-reading">
                        <span>{self.l10n.text(mode_key(mapping.mode))}</span>

                        if let Some(range) = mapping.range {
                            <span
                                class="midi-narrowed"
                                data-test="midi-narrowed"
                                title={self.l10n.text("midi-narrowed-hint")}
                            >
                                {self.l10n.msg("midi-narrowed", &args([
                                    ("low", range.low.to_string()),
                                    ("high", range.high.to_string()),
                                ]))}
                            </span>
                        }
                    </div>

                    <div class="entity-cell midi-switch">
                        <Switch
                            on={enabled}
                            test="midi-enabled"
                            title={self.l10n.text("midi-enabled-hint")}
                            onchange={link.callback(move |on| Msg::SetEnabled(id, on))} />
                    </div>

                    // **One run, the way the controllers page draws its row's
                    // presses.** Two loose buttons here read as two separate
                    // things to aim at; the same pair on a controller is a
                    // segmented group, and a row of one kind of table should
                    // not be built differently from a row of another.
                    //
                    // The cog is the settings glyph everywhere on this desk --
                    // the controllers row uses `cog-6-tooth` for the same act --
                    // and it was `adjustments-horizontal` here, which reads as
                    // "levels" and is wanted by the control menu's range row.
                    <div class="entity-actions">
                        <div class="segmented">
                            <button
                                type="button"
                                class="btn"
                                title={self.l10n.text("midi-configure-hint")}
                                data-test="midi-configure"
                                onclick={link.callback(move |_: MouseEvent| Msg::Configure(id))}
                            >
                                <span class="icon cog-6-tooth" />
                            </button>

                            <button
                                ref={armed.then(|| self.clear_anchor.clone()).unwrap_or_default()}
                                type="button"
                                class="btn"
                                title={self.l10n.text("midi-clear-hint")}
                                data-test="midi-clear"
                                onclick={link.callback(move |_: MouseEvent| Msg::ArmClear(Some(id)))}
                            >
                                <span class="icon trash" />
                            </button>
                        </div>
                    </div>

                    {confirm}
                </div>
            }
            }))
        });

        let empty = self.mappings().is_empty();

        // **Repairing mappings whose control port was removed.** The port is
        // what named the hardware, so the desk cannot tell what these were —
        // only the person can, which is what the offer asks.
        let devices = self.control_ports();

        let orphans = self
            .orphans()
            .into_iter()
            .map(|(dead, count)| {
                let options = devices
                    .iter()
                    .map(|(id, name)| {
                        Choice::new(*id, AttrValue::from(name.clone())).key(id.to_string())
                    })
                    .collect::<Vec<_>>();

                html! {
                    <div class="entity-row" key={dead.to_string()} data-test="midi-orphans">
                        <div class="entity-name">{
                            self.l10n.msg(
                                "midi-orphaned",
                                &args([
                                    ("device", dead.to_string()),
                                    ("count", count.to_string()),
                                ]),
                            )
                        }</div>
                        <div class="entity-cell">
                            // `current` is the dead identifier, which is none of the
                            // options on purpose: the button then names nothing,
                            // which is the honest reading. There is no current
                            // answer here — that is the whole problem being
                            // repaired — and pre-selecting a device would be the
                            // desk guessing, which is the one thing it cannot do.
                            <Select<api::ControllerId>
                                current={dead}
                                options={options}
                                prompt={self.l10n.text("midi-reattach")}
                                test="midi-reattach"
                                onchange={link.callback(move |to| Msg::Reattach(dead, to))} />
                        </div>
                    </div>
                }
            })
            .collect::<Vec<_>>();

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("midi-mappings-hint")}
                    detail={self.l10n.text("midi-mappings-hint-detail")}
                />

                // **What the window is narrowed to, and the way out of it.**
                // A filter that cannot be seen is a window that has silently
                // stopped showing things; the clear wears `backspace`, which
                // is what clearing is drawn as everywhere here.
                if let Some(only) = narrowed {
                    <div class="form-wide midi-filter" data-test="midi-filter">
                        <span>{self.l10n.msg(
                            "midi-filtered",
                            &args([("device", self.controller_name(only))]),
                        )}</span>

                        <button
                            type="button"
                            class="btn"
                            data-test="midi-filter-clear"
                            title={self.l10n.text("window-clear-filter")}
                            onclick={link.callback(|_: MouseEvent| Msg::Narrow(None))}
                        >
                            <span class="icon backspace" aria-hidden="true" />
                        </button>
                    </div>
                }

                if !orphans.is_empty() {
                    <Note
                        text={self.l10n.text("midi-orphaned-hint")}
                        detail={self.l10n.text("midi-orphaned-hint-detail")}
                    />

                    <div
                        class="entity-table form-wide"
                        data-test="midi-orphan-table"
                        // Two columns and no presses: what was lost, and the
                        // controller it is being pointed at.
                        style="--entity-columns: auto minmax(0, 1fr);"
                    >
                        { for orphans }
                    </div>
                }

                <div
                    class="entity-table form-wide"
                    data-test="midi-table"
                    // What it moves, what it listens to, how it is read, the
                    // switch, and the presses. Only the first two are allowed
                    // to give: a mode is a word, a switch is a switch, and a
                    // column of presses that moves is a column that stops being
                    // one.
                    // The meter first, then what it moves, what it listens for,
                    // and the presses. A column of its own rather than a mark on
                    // the name, so nothing's reading loses contrast to it.
                    style="--entity-columns: auto minmax(0, 1.2fr) minmax(0, 1fr) auto auto auto;"
                >
                    if empty {
                        <span class="entity-empty">{self.l10n.text("midi-mappings-empty")}</span>
                    } else {
                        { for rows }
                    }

                    // **Where the next mapping goes.** Learning is still the
                    // ordinary way to make one -- point at a control and move a
                    // knob -- and this is the other way: a mapping built by
                    // hand, for a control that is awkward to right-click or a
                    // knob that is not to hand. It arrives naming nothing and
                    // switched off, and the form is where it is told what to
                    // move and what to listen for.
                    <button
                        type="button"
                        class="entity-ghost"
                        data-test="midi-add"
                        title={self.l10n.text("midi-add-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Add)}
                    >
                        <span class="icon plus" />
                    </button>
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

impl MidiMappings {
    /// Every mapping this desk holds, in a stable order.
    fn mappings(&self) -> Vec<(api::MidiBindingId, api::MidiMapping)> {
        mappings(&self.global)
    }

    /// What one controller is called, for the line saying what the window is
    /// narrowed to.
    fn controller_name(&self, controller: api::ControllerId) -> String {
        controllers::held(&self.global, controller)
            .map(|held| controllers::label(controller, &held))
            .unwrap_or_else(|| controller.to_string())
    }

    /// Why this mapping can never receive anything, or `None` where it can.
    fn deaf(&self, mapping: &api::MidiMapping) -> Option<&'static str> {
        let Some(held) = controllers::controllers(&self.global)
            .into_iter()
            .find(|&(id, _)| id == mapping.controller)
            .map(|(_, held)| held)
        else {
            // The controller has been removed. Offered re-attachment further up
            // as well, which is the group answer; the mark is the row's own.
            return Some("midi-deaf-gone");
        };

        // Nothing local to be joined to, and nothing wrong with that.
        if controllers::is_subscribed(&self.global, mapping.controller) {
            return None;
        }

        // **The controller's own ear**, which is the whole of what it hears on: a
        // controller owns its ports, so there is no list to walk, no port that
        // could belong to something else, and no reading of the port table to
        // be wrong about.
        if held.side(api::Direction::Input).is_none() {
            return Some("midi-deaf-unjoined");
        }

        // And it has to be read in the language this row is written in. A
        // mapping learned over MCU names a fader, and a controller switched back to
        // raw has nothing that will ever say so.
        let wanted = match mapping.trigger.mcu().is_some() {
            true => api::MidiProtocol::Mcu,
            false => api::MidiProtocol::Raw,
        };

        if held.protocol != wanted {
            return Some("midi-deaf-protocol");
        }

        None
    }

    /// Every controller on this desk, with what it is called.
    fn control_ports(&self) -> Vec<(api::ControllerId, String)> {
        controllers::controllers(&self.global)
            .into_iter()
            .map(|(id, held)| (id, controllers::label(id, &held)))
            .collect()
    }

    /// The removed control ports mappings still name, each with how many name
    /// it.
    fn orphans(&self) -> Vec<(api::ControllerId, usize)> {
        let ports = self.control_ports();

        let mut dead = self
            .mappings()
            .into_iter()
            .map(|(_, mapping)| mapping.controller)
            .filter(|held| !ports.iter().any(|(id, _)| id == held))
            .fold(
                std::collections::BTreeMap::<api::ControllerId, usize>::new(),
                |mut counts, held| {
                    *counts.entry(held).or_default() += 1;
                    counts
                },
            )
            .into_iter()
            .collect::<Vec<_>>();

        dead.sort_by_key(|&(id, _)| id);
        dead
    }

    /// What the control this drives is called.
    fn control_name(&self, address: ControlAddress) -> AttrValue {
        let Some(reading) = address.read(&self.global) else {
            return AttrValue::from(address.to_string());
        };

        midi_mapping_config::control_name(&self.global, address, &reading, &self.l10n)
    }

    /// The message this mapping answers, as a person would read it off a
    /// controller's manual: the device, then what it sent.
    /// Whether the control this mapping listens for is being touched right now.
    /// **How hard the control this mapping listens for was last hit**, as a
    /// fraction of its travel, and `None` where nothing has arrived recently.
    ///
    /// The value was always here and was being thrown away: this answered a
    /// boolean, drawn as a line down the row's leading edge. A MIDI meter shows
    /// the velocity, and the velocity is what the fold already holds.
    fn touched(&self, mapping: &api::MidiMapping) -> Option<f32> {
        // **What the trigger looks like in the monitor.** The traffic window
        // folds what arrived into a `MidiControl` and keeps no bytes, so a
        // named MCU control is compared by the raw control it appears as --
        // which is `McuControl::control`, the same table `decode` reads the
        // other way round.
        //
        // A V-pot and a button carry no channel of their own in that reading,
        // and neither does an MCU trigger: the channel *is* the strip on a
        // fader and is not part of the address anywhere else. So the channel is
        // compared only where the raw form puts one there.
        let wanted = match mapping.trigger.mcu() {
            Some(mcu) => mcu.control(),
            None => api::MidiControl {
                channel: mapping.trigger.channel,
                kind: match mapping.trigger.note {
                    true => api::MidiControlKind::Note,
                    false => api::MidiControlKind::Controller,
                },
                number: mapping.trigger.controller,
            },
        };

        // A bend is one control per channel, so the channel is its address; a
        // note and a controller are numbered and MCU does not use the channel
        // to tell two of them apart.
        let by_channel =
            wanted.kind == api::MidiControlKind::Bend || mapping.trigger.mcu().is_none();

        // **The controller's own row**, which is what a source is now: a mapping
        // names a controller, and the fold is grouped by the controller that read the
        // message rather than by the port it crossed. That is the same answer
        // the port list used to reach for by hand.
        self.sources
            .iter()
            .filter(|source| {
                source.subject
                    == api::MidiSubject::Controller {
                        id: mapping.controller,
                    }
            })
            .find_map(|source| {
                source.state.iter().find(|state| {
                    state.control.kind == wanted.kind
                        && state.control.number == wanted.number
                        && (!by_channel || state.control.channel == wanted.channel)
                        && self.now.saturating_sub(state.at) <= MOVING_MS
                })
            })
            .map(|state| {
                // As a fraction of what the message can carry. A fader on an MCU
                // surface is fourteen bits and everything else is seven, which
                // is the same question `apply_wide` asks of a mapping's trigger.
                let full = match mapping.trigger.mcu() {
                    Some(mcu) => mcu.span(),
                    None => api::midi_binding::MIDI_MAX,
                };

                state.value as f32 / full.max(1) as f32
            })
    }
}

/// The l10n key naming one mode. A `match` rather than a formatted key, so a
/// mode added later is a compile error here rather than a missing string.
/// What each mode does, for the hover; see [`Choice::hint`].
pub(crate) fn mode_hint_key(mode: api::MidiMode) -> &'static str {
    match mode {
        api::MidiMode::Absolute => "midi-mode-absolute-hint",
        api::MidiMode::Toggle => "midi-mode-toggle-hint",
        api::MidiMode::Momentary => "midi-mode-momentary-hint",
        api::MidiMode::RelativeTwos => "midi-mode-relative-twos-hint",
        api::MidiMode::RelativeSigned => "midi-mode-relative-signed-hint",
        api::MidiMode::RelativeOffset => "midi-mode-relative-offset-hint",
    }
}

pub(crate) fn mode_key(mode: api::MidiMode) -> &'static str {
    match mode {
        api::MidiMode::Absolute => "midi-mode-absolute",
        api::MidiMode::RelativeTwos => "midi-mode-relative-twos",
        api::MidiMode::RelativeSigned => "midi-mode-relative-signed",
        api::MidiMode::RelativeOffset => "midi-mode-relative-offset",
        api::MidiMode::Toggle => "midi-mode-toggle",
        api::MidiMode::Momentary => "midi-mode-momentary",
    }
}

pub(crate) fn takeover_key(takeover: api::Takeover) -> &'static str {
    match takeover {
        api::Takeover::Now => "midi-takeover-now",
        api::Takeover::Pickup => "midi-takeover-pickup",
        api::Takeover::Scale => "midi-takeover-scale",
    }
}
