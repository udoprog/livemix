//! **One mapping, with room to say all of it.**
//!
//! The list next door is a table: a row per mapping, the few things worth
//! comparing down a column, and the switch worth flipping without opening
//! anything. Everything else is here, because everything else is a *form* --
//! which message, read how, over how much of the travel -- and a form standing
//! in a row is what turned that list into a wall of controls nobody could read
//! across.
//!
//! # What it edits and how
//!
//! A mapping is a keyed row in the global config table, so this reads and writes
//! the setting directly (`midi_mappings::edit`): the row is decoded, the field
//! is moved, and the whole mapping goes back the way any other setting does. The
//! server acts on what it reads from the table, so it needs no telling.
//!
//! # The range wants the control, not the mapping
//!
//! How far a mapping reaches is a fraction of a travel that belongs to the
//! *control*, and what that travel is is only knowable from the address: a fader
//! is a thousand steps, a trim is six hundred tenths of a decibel, and a plugin
//! parameter's is its descriptor's. So the range half of this form is drawn only
//! where the control it names can still be read, and it says so rather than
//! offering two number fields against a travel nobody knows.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::components::{
    AddressField, Choice, Confirm, ControlAddress, ControlAddressExt, NumberField, RangeStrip,
    Select, Switch, controllers, mcu, midi_mappings, named,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{Help, OpenWindows, Ticker, WindowKind, copy};

/// How often the traffic is asked for while a note is being picked, in
/// milliseconds. The mappings window's own, and for its reason: a note being
/// pressed is something somebody is doing *now*.
const POLL_MS: i32 = 100;

/// How long after a message a note still reads as sounding, in milliseconds.
const MOVING_MS: u64 = 400;

/// **One trigger read in a protocol**, keeping the half that is not in force.
///
/// `Trigger` holds both a raw channel-and-number and a remembered MCU control,
/// and `raw` says which answers; see `api::Trigger::raw`. So switching protocol
/// is not a conversion and nothing is thrown away -- an MCU trigger given a raw
/// controller keeps its control for the day it goes back.
///
/// **An MCU trigger has to name a control**, since one naming none listens to
/// nothing. The first fader is the plainest thing to land on and every part of
/// it is pickable from the rows below.
pub(crate) fn trigger_for(protocol: api::MidiProtocol, trigger: api::Trigger) -> api::Trigger {
    let mcu = protocol == api::MidiProtocol::Mcu;

    api::Trigger {
        raw: !mcu,
        mcu: trigger.mcu.or(mcu.then_some(api::McuControl {
            kind: api::McuKind::Fader,
            strip: 0,
        })),
        ..trigger
    }
}

pub(crate) enum Msg {
    Changed,
    SetEnabled(bool),
    SetController(api::ControllerId),
    SetTrigger(api::Trigger),
    Learn,
    Poll,
    Arrived(api::MidiMonitorResponse),
    SetMode(api::MidiMode),
    SetTakeover(api::Takeover),
    SetRange(Option<api::MidiRange>),
    /// What is in the address field, which is text: half an address is a
    /// perfectly good thing to be holding while one is being typed.
    TypeAddress(String),
    Copy,
    ShowControl,
    ArmClear(bool),
    Clear,
    SetGlobal(Global),
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) id: api::MidiBindingId,
}

pub(crate) struct MidiMappingConfig {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    _configs: Listener<Change<api::ConfigKey>>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    confirm_clear: bool,
    clear_anchor: NodeRef,
    /// **What is being typed into the address field**, or `None` where it is
    /// showing the mapping's own address.
    ///
    /// Held rather than written straight through, because most of what a person
    /// types on the way to an address is not one -- and a mapping rewritten at
    /// every keystroke would be pointed at nothing for as long as it took.
    typing: Option<AttrValue>,
    /// **What each of this controller's controls is doing**, polled the way the
    /// mappings window polls it, so a note being held can be lit in the list a
    /// note is picked from. Only asked for while that list is on screen; see
    /// `Msg::Poll`.
    sources: Vec<api::MidiSource>,
    now: u64,
    ticker: Ticker,
}

impl Component for MidiMappingConfig {
    type Message = Msg;
    type Properties = Props;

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

        // The mapping is a config row; the control it names is a port or a bus,
        // and what that control is called and how far it travels is what half
        // this form is drawn against.
        let ticker = Ticker::every(ctx, POLL_MS, || Msg::Poll);

        let _configs = global.on_config(link.callback(|_| Msg::Changed));
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _buses = global.on_buses(link.callback(|_| Msg::Changed));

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
            confirm_clear: false,
            clear_anchor: NodeRef::default(),
            typing: None,
            sources: Vec::new(),
            now: 0,
            ticker,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let id = ctx.props().id;

        // Written whole and redrawn by the config topic coming back, which is
        // why none of these say yes: saying yes here would draw the form once
        // against what it used to say. See `midi_mappings::edit`.
        match msg {
            Msg::Changed => true,
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::SetEnabled(enabled) => {
                midi_mappings::edit(&self.global, id, |m| m.enabled = enabled);
                false
            }
            // **The trigger follows the controller.** A mapping moved to a
            // controller of the other protocol would otherwise go on describing
            // a message that controller cannot send, which is a mapping that
            // silently never fires. Only the half in force moves; both are kept,
            // so moving back finds what was there.
            Msg::SetController(controller) => {
                let protocol = controllers::held(&self.global, controller)
                    .map(|held| held.protocol)
                    .unwrap_or_default();

                midi_mappings::edit(&self.global, id, |m| {
                    m.controller = controller;
                    m.trigger = trigger_for(protocol, m.trigger);
                });

                false
            }
            Msg::SetTrigger(trigger) => {
                midi_mappings::edit(&self.global, id, |m| m.trigger = trigger);
                false
            }
            // **Listen for whatever is moved next, and write it here.**
            //
            // The desk already had this, armed from a control's own menu -- but
            // that arming *makes* a mapping, so a person with a mapping already
            // open and the wrong trigger in it had to go to the control, learn a
            // second mapping onto it, and delete the first. Armed against this
            // binding it replaces the trigger and leaves everything else alone.
            //
            // A press while it is already armed lets go, so the button is the way
            // out as well as the way in: an arming lapses on its own, but thirty
            // seconds is a long time to be unable to touch a surface.
            // **Only while a note is being picked.** Every other row of this
            // form is a stored fact, and asking the desk what is moving ten times
            // a second to draw a form that cannot use the answer would be a
            // window costing something for nothing.
            Msg::Poll => {
                if !self.wants_traffic(ctx) || !self.ticker.claim() {
                    return false;
                }

                self.global
                    .midi_monitor(0, ctx.link().callback(Msg::Arrived));

                false
            }
            // The reasoning here is `midi_mappings`', which does the same thing
            // for the same reason: the desk's clock rather than the newest stamp,
            // and both clocks, because going dark is a redraw too.
            Msg::Arrived(response) => {
                self.ticker.release();

                let now = response.now;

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
            Msg::Learn => {
                let armed = self.learning(ctx);

                let control = self.mapping(ctx).map(|m| m.control);

                self.global.set_midi_learn_into(
                    armed.then_some(None).unwrap_or(control),
                    (!armed).then_some(id),
                );

                false
            }
            Msg::SetMode(mode) => {
                midi_mappings::edit(&self.global, id, |m| m.mode = mode);
                false
            }
            Msg::SetTakeover(takeover) => {
                midi_mappings::edit(&self.global, id, |m| m.takeover = takeover);
                false
            }
            Msg::SetRange(range) => {
                midi_mappings::edit(&self.global, id, |m| m.range = range);
                false
            }
            // **Written only when it is an address that names something.** Most
            // of what is typed on the way to one is not, and a mapping rewritten
            // at every keystroke would be pointed at nothing for as long as it
            // took to finish. What is held meanwhile is the text.
            Msg::TypeAddress(text) => {
                match text.parse::<ControlAddress>() {
                    Ok(control) if control.read(&self.global).is_some() => {
                        midi_mappings::edit(&self.global, id, |m| m.control = control);

                        // The field goes back to showing the mapping's own
                        // address, which is now this one -- so a picked address
                        // is drawn the way the desk spells it rather than the
                        // way it was typed.
                        self.typing = None;
                    }
                    _ => self.typing = Some(text.into()),
                }

                true
            }
            Msg::Copy => {
                if let Some(mapping) = self.mapping(ctx) {
                    copy(&mapping.control.to_string());
                }

                false
            }
            // The window the control lives in, so a mapping answering to the
            // wrong thing can be looked at rather than only read about.
            Msg::ShowControl => {
                let Some(mapping) = self.mapping(ctx) else {
                    return false;
                };

                if let Some(kind) = window_of(mapping.control) {
                    self.open_windows.show(kind);
                }

                false
            }
            Msg::ArmClear(armed) => {
                self.confirm_clear = armed;
                true
            }
            // The window goes with the mapping: it is a form aimed at one row,
            // and a form over a row that no longer exists has nothing to say.
            Msg::Clear => {
                self.confirm_clear = false;
                midi_mappings::clear(&self.global, id);
                self.open_windows.close(WindowKind::MidiMapping(id));
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let Some(mapping) = self.mapping(ctx) else {
            return html! {
                <p class="config-empty">{self.l10n.text("midi-config-gone")}</p>
            };
        };

        html! {
            <div class="form" data-test="midi-config">
                {self.subject(ctx, &mapping)}
                {self.listens(ctx, &mapping)}
                {self.reading(ctx, &mapping)}
                {self.range(ctx, &mapping)}
                {self.actions(ctx)}
            </div>
        }
    }
}

impl MidiMappingConfig {
    /// The mapping this form is aimed at, or nothing where it has been forgotten
    /// since the window was opened.
    /// Whether this mapping is the one the desk is waiting to write into.
    ///
    /// Read off the control it names rather than kept here: learning is a mode
    /// the *server* is in, and a second browser arming something else has to take
    /// this press's light with it.
    /// Whether this form is drawing anything the traffic could light up, which
    /// is the note list and nothing else.
    fn wants_traffic(&self, ctx: &Context<Self>) -> bool {
        self.mapping(ctx)
            .is_some_and(|m| m.trigger.mcu().is_none() && m.trigger.note)
    }

    /// **Whether this note is sounding on the mapping's own controller.**
    ///
    /// Keyed by the controller rather than by the port, which is what a source is
    /// and what a mapping names. The channel is not compared: a person hunting
    /// for a note presses it, and which channel their surface sends on is the
    /// thing they are least likely to know.
    fn sounding(&self, controller: api::ControllerId, note: u8) -> bool {
        self.sources
            .iter()
            .filter(|source| source.subject == api::MidiSubject::Controller { id: controller })
            .any(|source| {
                source.state.iter().any(|state| {
                    state.control.kind == api::MidiControlKind::Note
                        && state.control.number == note
                        && self.now.saturating_sub(state.at) <= MOVING_MS
                })
            })
    }

    fn learning(&self, ctx: &Context<Self>) -> bool {
        let armed = *self.global.midi_learn().borrow();

        armed.is_some() && armed == self.mapping(ctx).map(|m| m.control)
    }

    fn mapping(&self, ctx: &Context<Self>) -> Option<api::MidiMapping> {
        self.global
            .configs()
            .borrow()
            .get(&api::MidiMapping::key(ctx.props().id))
            .and_then(api::MidiMapping::decode)
    }

    /// **What it moves, and the address it moves it by.**
    ///
    /// Both, because they answer different questions: the name says which fader
    /// on which channel, and the address is what is compared against a cell, a
    /// log line or another mapping when two of them disagree. It is monospaced
    /// and it can be copied, for the same reason the control menu's own *copy
    /// address* exists.
    fn subject(&self, ctx: &Context<Self>, mapping: &api::MidiMapping) -> Html {
        let link = ctx.link();
        let address = mapping.control;

        let (name, gone) = match address.read(&self.global) {
            Some(reading) => (
                control_name(&self.global, address, &reading, &self.l10n),
                false,
            ),
            None => (AttrValue::from(address.to_string()), true),
        };

        html! {
            <>
            <div class="form-field">
                <span class="form-label">{self.l10n.text("midi-config-control")}</span>
                <span class="form-value" data-test="midi-config-control">{name}</span>
            </div>

            <div class="form-field">
                <span class="form-label">{self.l10n.text("midi-config-address")}</span>

                <span class="segmented">
                    // **Typed rather than read-only**, which is what lets a
                    // mapping be built by hand rather than only learned: a
                    // mapping made from the ghost has no control until one is
                    // named here. It offers what the desk actually holds and
                    // marks an address that names nothing; see
                    // `components::address_field`.
                    <AddressField
                        value={self.typing.clone().unwrap_or_else(|| address.to_string().into())}
                        test="midi-config-address"
                        onchange={link.callback(Msg::TypeAddress)}
                    />

                    <button
                        type="button"
                        class="btn"
                        data-test="midi-config-copy"
                        title={self.l10n.text("control-copy-address")}
                        onclick={link.callback(|_: MouseEvent| Msg::Copy)}
                    >
                        <span class="icon clipboard" />
                    </button>

                    if window_of(address).is_some() {
                        <button
                            type="button"
                            class="btn"
                            data-test="midi-config-show"
                            title={self.l10n.text("midi-config-show-hint")}
                            onclick={link.callback(|_: MouseEvent| Msg::ShowControl)}
                        >
                            <span class="icon arrow-top-right-on-square" />
                        </button>
                    }
                </span>
            </div>

            if gone {
                <span class="form-mistake" data-test="midi-config-missing">
                    {self.l10n.text("midi-config-missing")}
                </span>
            }

            // The same switch the row carries, here because this is the form
            // that says all of a mapping and leaving one field out of it would
            // make the two disagree about what a mapping is.
            <div class="form-field">
                <span class="form-label">{self.l10n.text("midi-config-enabled")}</span>
                <Switch
                    on={mapping.enabled}
                    test="midi-config-enabled"
                    title={self.l10n.text("midi-enabled-hint")}
                    onchange={link.callback(Msg::SetEnabled)} />
            </div>
            </>
        }
    }

    /// **Which controller, and which message of it.**
    fn listens(&self, ctx: &Context<Self>, mapping: &api::MidiMapping) -> Html {
        let link = ctx.link();
        let trigger = mapping.trigger;

        let devices = controllers::controllers(&self.global)
            .into_iter()
            .map(|(id, held)| {
                Choice::new(id, AttrValue::from(controllers::label(id, &held))).key(id.to_string())
            })
            .collect::<Vec<_>>();

        let learning = self.learning(ctx);

        html! {
            <>
            <span class="form-heading">{self.l10n.text("midi-config-listens")}</span>

            // **The press that fills the rows below in by being shown.** Every
            // row under this says the same thing a gesture on the surface says,
            // and typing a channel and a number out of a manual is the slow way
            // to say it.
            <div class="form-field">
                <span class="form-label">
                    {self.l10n.text("midi-config-learn")}
                    <Help text={self.l10n.text("midi-config-learn-hint")} />
                </span>
                <button
                    type="button"
                    class={classes!("form-toggle", learning.then_some("active"))}
                    data-test="midi-config-learn"
                    aria-pressed={learning.to_string()}
                    title={self.l10n.text("midi-config-learn-hint")}
                    onclick={link.callback(|_: MouseEvent| Msg::Learn)}
                >
                    <span class={classes!("icon", if learning { "x-mark" } else { "signal" })} />
                    <span>{self.l10n.text(match learning {
                        true => "midi-config-learn-waiting",
                        false => "midi-config-learn-press",
                    })}</span>
                </button>
            </div>

            <div class="form-field">
                <span class="form-label">{self.l10n.text("midi-config-controller")}</span>
                <Select<api::ControllerId>
                    current={mapping.controller}
                    options={devices}
                    prompt={self.l10n.text("midi-config-controller")}
                    test="midi-config-controller"
                    onchange={link.callback(Msg::SetController)} />
            </div>

            // **Which of the two halves is in force, and it can be changed.**
            // A mapping learned from an MCU surface used to be stuck in MCU for
            // good: the form picked its half from `trigger.mcu` and nothing
            // moved it. Both halves are kept either way, so flipping to look and
            // flipping back loses nothing; see `api::Trigger::raw`.
            //
            // **A select rather than a switch**, because these are two
            // vocabularies and not a thing against its own absence -- the form
            // draws a different set of rows under each, which is the tell. See
            // `components::switch`, which says the same rule from the other
            // side.
            //
            // **Asked as `trigger.mcu()` and not as `!trigger.raw`.** They
            // differ in exactly one state -- no MCU control remembered and `raw`
            // false, which is what `Trigger::default()` is -- and the body below
            // has always asked the first. Asking the second here is what had a
            // hand-built mapping say MCU and draw the raw fields.
            <div class="form-field">
                <span class="form-label">
                    {self.l10n.text("midi-trigger-mode")}
                    <Help text={self.l10n.text("midi-trigger-mode-hint")} />
                </span>
                <Select<api::MidiProtocol>
                    current={match trigger.mcu().is_some() {
                        true => api::MidiProtocol::Mcu,
                        false => api::MidiProtocol::Raw,
                    }}
                    options={api::MidiProtocol::ALL
                        .into_iter()
                        .map(|protocol| Choice::new(
                            protocol,
                            self.l10n.text(controllers::protocol_key(protocol)),
                        ))
                        .collect::<Vec<_>>()}
                    prompt={self.l10n.text("midi-trigger-mode")}
                    test="midi-trigger-mode"
                    onchange={link.callback(move |protocol: api::MidiProtocol| {
                        Msg::SetTrigger(trigger_for(protocol, trigger))
                    })} />
            </div>

            if let Some(mcu) = trigger.mcu() {
                {self.mcu_trigger(ctx, trigger, mcu)}
            } else {
                {self.raw_trigger(ctx, trigger, mapping.controller)}
            }
            </>
        }
    }

    /// **A named control is picked, not typed**, which is the whole difference
    /// MCU makes: the assignment is the protocol's, so there is no channel and
    /// no number to get wrong. There is a block, a control on it, and -- where
    /// the control is one of a run -- which of the run.
    fn mcu_trigger(
        &self,
        ctx: &Context<Self>,
        trigger: api::Trigger,
        mcu: api::McuControl,
    ) -> Html {
        let link = ctx.link();

        let groups = api::McuGroup::ALL
            .into_iter()
            .map(|group| Choice::new(group, self.l10n.text(mcu::group_key(group))))
            .collect::<Vec<_>>();

        let kinds = mcu
            .kind
            .group()
            .kinds()
            .map(|kind| Choice::new(kind, self.l10n.text(mcu::kind_key(kind))))
            .collect::<Vec<_>>();

        // As many as the protocol has of this control, which is nine for a
        // fader because the ninth is the master. A control that is not one of a
        // run has no strip to be wrong about.
        let strips = (0..mcu.kind.count())
            .map(|strip| {
                let label = match strip == api::McuControl::MASTER {
                    true => self.l10n.text("midi-mcu-master-strip"),
                    false => AttrValue::from((strip + 1).to_string()),
                };

                Choice::new(strip, label)
            })
            .collect::<Vec<_>>();

        html! {
            <>
            <div class="form-field">
                <span class="form-label">
                    {self.l10n.text("midi-trigger-mcu-group")}
                    <Help text={self.l10n.text("midi-trigger-mcu-group-hint")} />
                </span>
                <Select<api::McuGroup>
                    current={mcu.kind.group()}
                    options={groups}
                    prompt={self.l10n.text("midi-trigger-mcu-group")}
                    test="midi-trigger-mcu-group"
                    onchange={link.callback(move |group: api::McuGroup| {
                        // The first control of the block, because a block is
                        // chosen to get at what is on it: leaving the old
                        // control standing would be a press that changed
                        // nothing and said nothing about why.
                        let kind = group.kinds().next().unwrap_or(mcu.kind);

                        Msg::SetTrigger(api::Trigger {
                            mcu: Some(mcu::clamped(api::McuControl { kind, ..mcu })),
                            ..trigger
                        })
                    })} />
            </div>

            <div class="form-field">
                <span class="form-label">
                    {self.l10n.text("midi-trigger-mcu-kind")}
                    <Help text={self.l10n.text("midi-trigger-mcu-kind-hint")} />
                </span>
                <Select<api::McuKind>
                    current={mcu.kind}
                    options={kinds}
                    prompt={self.l10n.text("midi-trigger-mcu-kind")}
                    test="midi-trigger-mcu-kind"
                    onchange={link.callback(move |kind| {
                        // Brought back into range, since the run moved to may be
                        // shorter than the one moved from: strip 6 of the play
                        // key is a mapping that answers to nothing.
                        Msg::SetTrigger(api::Trigger {
                            mcu: Some(mcu::clamped(api::McuControl { kind, ..mcu })),
                            ..trigger
                        })
                    })} />
            </div>

            if mcu.numbered() {
                <div class="form-field">
                    <span class="form-label">{self.l10n.text("midi-trigger-mcu-strip")}</span>
                    <Select<u8>
                        current={mcu.strip}
                        options={strips}
                        prompt={self.l10n.text("midi-trigger-mcu-strip")}
                        test="midi-trigger-mcu-strip"
                        onchange={link.callback(move |strip| {
                            Msg::SetTrigger(api::Trigger {
                                mcu: Some(api::McuControl { strip, ..mcu }),
                                ..trigger
                            })
                        })} />
                </div>
            }
            </>
        }
    }

    /// **What it listens for, by hand.** Learning needs the device in your hands
    /// and a control to arm on; somebody reading a controller's manual, or
    /// fixing a mapping that answers to the wrong thing, has neither.
    fn raw_trigger(
        &self,
        ctx: &Context<Self>,
        trigger: api::Trigger,
        controller: api::ControllerId,
    ) -> Html {
        let link = ctx.link();

        html! {
            <>
            // Note or controller first, because it decides what the number
            // beside it *means*: the same 7 is a middle-ish key or the volume
            // controller depending on this.
            // **A select, for the reason the protocol row above it is one.** A
            // note and a control change are two kinds of message, not a thing
            // against its own absence, and the field under this means a different
            // number depending which is chosen -- which is the tell. See
            // `components::switch`, which states the rule.
            <div class="form-field">
                <span class="form-label">
                    {self.l10n.text("midi-config-kind")}
                    <Help text={self.l10n.text("midi-trigger-note-hint")} />
                </span>
                <Select<bool>
                    current={trigger.note}
                    options={vec![
                        Choice::new(false, self.l10n.text("midi-trigger-controller")),
                        Choice::new(true, self.l10n.text("midi-trigger-note")),
                    ]}
                    prompt={self.l10n.text("midi-config-kind")}
                    test="midi-trigger-note"
                    onchange={link.callback(move |note: bool| {
                        Msg::SetTrigger(api::Trigger { note, ..trigger })
                    })} />
            </div>

            // Counted from one, as every controller's manual counts them, and
            // from zero on the wire. This window is the one place that has to
            // translate.
            <div class="form-field">
                <span class="form-label">{self.l10n.text("midi-config-channel")}</span>
                <NumberField<u8>
                    value={Some(trigger.channel + 1)}
                    min={1u8}
                    max={16u8}
                    title={self.l10n.text("midi-trigger-channel-hint")}
                    test="midi-trigger-channel"
                    on_commit={link.callback(move |channel: u8| {
                        Msg::SetTrigger(api::Trigger {
                            channel: channel.saturating_sub(1),
                            ..trigger
                        })
                    })} />
            </div>

            // **A note is picked as a note, and a control as a number.** The
            // same seven bits mean a pitch under one answer and a controller
            // under the other, and only one of the two has names somebody knows
            // it by. A hundred and twenty-eight is more answers than a `Select`
            // is meant to hold -- its own doc says a hundred wants a field to
            // type in -- and it is worth the exception here, because the note
            // being pressed lights up in the list.
            if trigger.note {
                <div class="form-field">
                    <span class="form-label">
                        {self.l10n.text("midi-config-note")}
                        <Help text={self.l10n.text("midi-trigger-note-number-hint")} />
                    </span>
                    <Select<u8>
                        current={trigger.controller.min(127)}
                        options={(0..=127u8)
                            .map(|note| {
                                let choice = Choice::new(
                                    note,
                                    AttrValue::from(api::note_name(note)),
                                );

                                match self.sounding(controller, note) {
                                    true => choice.live(),
                                    false => choice,
                                }
                            })
                            .collect::<Vec<_>>()}
                        prompt={self.l10n.text("midi-config-note")}
                        test="midi-trigger-number"
                        onchange={link.callback(move |note: u8| {
                            Msg::SetTrigger(api::Trigger {
                                controller: note,
                                ..trigger
                            })
                        })} />
                </div>
            } else {
                <div class="form-field">
                    <span class="form-label">{self.l10n.text("midi-config-number")}</span>
                    <NumberField<u8>
                        value={Some(trigger.controller)}
                        min={0u8}
                        max={127u8}
                        title={self.l10n.text("midi-trigger-number-hint")}
                        test="midi-trigger-number"
                        on_commit={link.callback(move |number: u8| {
                            Msg::SetTrigger(api::Trigger {
                                controller: number,
                                ..trigger
                            })
                        })} />
                </div>
            }
            </>
        }
    }

    /// **How the number is read.** Learning cannot tell an endless encoder from
    /// a knob with a stop -- both send a controller message, and the difference
    /// is what the numbers *mean* -- so it assumes the commoner one and this is
    /// where that is corrected.
    fn reading(&self, ctx: &Context<Self>, mapping: &api::MidiMapping) -> Html {
        let link = ctx.link();

        let modes = api::MidiMode::ALL
            .into_iter()
            .map(|mode| {
                Choice::new(mode, self.l10n.text(midi_mappings::mode_key(mode)))
                    .hint(self.l10n.text(midi_mappings::mode_hint_key(mode)))
                    .key(mode.short())
            })
            .collect::<Vec<_>>();

        let takeovers = api::Takeover::ALL
            .into_iter()
            .map(|takeover| {
                Choice::new(
                    takeover,
                    self.l10n.text(midi_mappings::takeover_key(takeover)),
                )
                .key(takeover.short())
            })
            .collect::<Vec<_>>();

        // Only where the mode has two positions to be between. A switch is
        // pressed and a control with no travel has nothing to catch up to, so
        // offering a take-over rule for one would be a control that does nothing
        // whichever way it is set.
        let sweeping = mapping.mode.is_absolute();

        html! {
            <>
            <span class="form-heading">{self.l10n.text("midi-config-reading")}</span>

            <div class="form-field">
                <span class="form-label">{self.l10n.text("midi-mode")}</span>
                <Select<api::MidiMode>
                    current={mapping.mode}
                    options={modes}
                    prompt={self.l10n.text("midi-mode")}
                    test="midi-mode"
                    onchange={link.callback(Msg::SetMode)} />
            </div>

            if sweeping {
                <div class="form-field">
                    <span class="form-label">
                        {self.l10n.text("midi-takeover")}
                        <Help text={self.l10n.text("midi-takeover-hint")} />
                    </span>
                    <Select<api::Takeover>
                        current={mapping.takeover}
                        options={takeovers}
                        prompt={self.l10n.text("midi-takeover")}
                        test="midi-takeover"
                        onchange={link.callback(Msg::SetTakeover)} />
                </div>
            }
            </>
        }
    }

    /// **How much of the control's travel it reaches.**
    ///
    /// Drawn against the control rather than in the abstract: the two ends are
    /// numbers on that control's own travel, and the strip is the same one the
    /// control itself carries -- one drawing, so what is set here is what is
    /// seen there.
    fn range(&self, ctx: &Context<Self>, mapping: &api::MidiMapping) -> Html {
        let link = ctx.link();
        let address = mapping.control;

        let Some(reading) = address.read(&self.global) else {
            return Html::default();
        };

        // A switch has one step of travel and nothing to narrow.
        if reading.max.saturating_sub(reading.min) <= 1 {
            return Html::default();
        }

        let span = (reading.min, reading.max);
        let range = mapping.range.unwrap_or(api::MidiRange::whole(span));
        let (low, high) = range.within(span);
        let narrowed = mapping.range.is_some();

        html! {
            <>
            <span class="form-heading">{self.l10n.text("midi-config-range")}</span>

            <div class="form-field">
                <span class="form-label">{self.l10n.text("midi-config-range-low")}</span>
                <NumberField<i32>
                    value={Some(low)}
                    min={span.0}
                    max={span.1}
                    title={self.l10n.text("midi-config-range-low-hint")}
                    test="midi-range-low"
                    on_commit={link.callback(move |low| {
                        Msg::SetRange(Some(api::MidiRange { low, high }))
                    })} />
            </div>

            <div class="form-field">
                <span class="form-label">{self.l10n.text("midi-config-range-high")}</span>
                <NumberField<i32>
                    value={Some(high)}
                    min={span.0}
                    max={span.1}
                    title={self.l10n.text("midi-config-range-high-hint")}
                    test="midi-range-high"
                    on_commit={link.callback(move |high| {
                        Msg::SetRange(Some(api::MidiRange { low, high }))
                    })} />
            </div>

            <div class="form-wide midi-range-preview" data-test="midi-range-preview">
                <RangeStrip {address} min={span.0} max={span.1} always=true />
            </div>

            <div class="form-field">
                <span class="form-label">{self.l10n.text("midi-config-invert")}</span>
                <Switch
                    on={high < low}
                    test="midi-range-invert"
                    title={self.l10n.text("midi-config-invert-hint")}
                    onchange={link.callback(move |_| {
                        // The two ends swapped rather than a flag set: which way
                        // round they are *is* the inversion, which is what makes
                        // it one fact rather than two that can disagree.
                        Msg::SetRange(Some(api::MidiRange {
                            low: high,
                            high: low,
                        }))
                    })} />
            </div>

            if narrowed {
                <button
                    type="button"
                    class="btn form-wide"
                    data-test="midi-range-whole"
                    onclick={link.callback(|_: MouseEvent| Msg::SetRange(None))}
                >
                    {self.l10n.text("midi-config-range-whole")}
                </button>
            }
            </>
        }
    }

    /// Forgetting the mapping, asked about first.
    fn actions(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        html! {
            <>
            <button
                ref={self.clear_anchor.clone()}
                type="button"
                class="btn btn-danger form-wide"
                data-test="midi-config-clear"
                onclick={link.callback(|_: MouseEvent| Msg::ArmClear(true))}
            >
                <span class="icon trash" />
                <span>{self.l10n.text("midi-clear")}</span>
            </button>

            if self.confirm_clear {
                <Confirm
                    prompt={self.l10n.text("midi-clear")}
                    cost={self.l10n.text("midi-clear-cost")}
                    action={self.l10n.text("midi-clear-action")}
                    anchor={self.clear_anchor.clone()}
                    test="midi-clear-confirm"
                    onconfirm={link.callback(|()| Msg::Clear)}
                    oncancel={link.callback(|()| Msg::ArmClear(false))} />
            }
            </>
        }
    }
}

/// **What a mapping's control is called**, said the way the control menu heads
/// itself: what it is, then which strip it is on.
pub(crate) fn control_name(
    global: &Global,
    address: ControlAddress,
    reading: &crate::components::control::Reading,
    l10n: &L10n,
) -> AttrValue {
    let _ = global;
    let named = named(address, reading, l10n);

    match address.strip() {
        Some(_) => AttrValue::from(l10n.msg(
            "control-subject",
            &args([
                ("control", named.name.to_string()),
                ("strip", reading.label.clone()),
            ]),
        )),
        // A parameter, a lane, an effect and a crossing all name themselves
        // fully already -- there is no strip to add.
        None => named.name,
    }
}

/// The window a control is looked at in, where there is one to open. A crossing
/// is the routing matrix, an effect and its parameters are the effect's own
/// window, and a lane is the track editor.
fn window_of(address: ControlAddress) -> Option<WindowKind> {
    Some(match address {
        ControlAddress::Route { .. } => WindowKind::Routing(Default::default()),
        ControlAddress::Track { .. } => WindowKind::Tracks,
        ControlAddress::Param { host, plugin, .. }
        | ControlAddress::Plugin { host, plugin, .. } => WindowKind::Plugin(host, plugin),
        // A strip is drawn on every mixer there is, so there is no one window
        // that is *the* place it lives; the desk is already showing it.
        ControlAddress::Strip { .. } | ControlAddress::Global { .. } => return None,
    })
}
