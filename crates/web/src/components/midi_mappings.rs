//! Every MIDI mapping there is, in one list.
//!
//! **This is the only place a mapping made by learning can be understood.**
//! Learning says "this knob, that control" and never says *which* knob: the
//! message it bound is a channel and a controller number that nobody chose and
//! nothing else shows. That is fine right up until two knobs send the same
//! controller on the same channel, at which point the desk does something
//! inexplicable and there is nowhere to look.
//!
//! So the row says all four things: the control it drives, the device it
//! listens to, the message it answers, and how it reads that message.
//!
//! # It reads and writes the setting directly
//!
//! A mapping is a keyed row in the global config table (see
//! [`api::MidiMapping`]), which every browser already holds and already watches
//! — so listing them needs no endpoint, and changing one needs no endpoint
//! either: the row is decoded, the field is moved, and the whole mapping is
//! written back the way any other setting is. The server acts on what it reads
//! from the table, so it needs no telling.
//!
//! # The mode is the one field worth editing here
//!
//! Learning cannot tell an endless encoder from a knob with a stop — both send
//! a controller message, and the difference is what the numbers *mean* — so it
//! assumes the commoner one and this is where that is corrected. Take-over is
//! beside it for a related reason: pickup never moves anything unexpectedly,
//! which also means it feels broken until you know why, and somebody who does
//! not want it needs to be able to see that it is on.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::components::{
    Choice, Confirm, ControlAddress, ControlAddressExt, Note, NumberField, Select, controllers,
    named,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{OpenWindows, Ticker, WindowKind};

/// How long after a message a mapping still reads as *being touched*, in
/// milliseconds.
///
/// The traffic window's own answer, deliberately the same number: the two
/// windows are showing one fact, and a row that stopped glowing while the same
/// control was still marked as moving next door would be the desk disagreeing
/// with itself about what is happening right now.
const MOVING_MS: u64 = 400;

/// How often this window asks what the controllers are doing.
///
/// The traffic window's own rate, and for its reason: a knob being turned is
/// something somebody is doing now, and a row that lit a second late would read
/// as one that does not light. Nobody has this window open while not looking at
/// it, so the cost is paid exactly when it is wanted.
const POLL_MS: i32 = 100;

pub(crate) enum Msg {
    /// A setting moved, which may or may not be one of these.
    Changed,
    SetMode(api::MidiBindingId, api::MidiMode),
    SetTakeover(api::MidiBindingId, api::Takeover),
    /// What one mapping listens for, set by hand rather than learned.
    ///
    /// **Learning needs the device in your hands and a control to arm on.**
    /// Somebody reading a controller's manual, or fixing a mapping that listens
    /// for the wrong thing, has neither — and until now the only way to change
    /// what a mapping answers to was to make it again.
    SetTrigger(api::MidiBindingId, api::Trigger),
    /// Put the question up against the press that asked it, or take it down.
    ArmClear(Option<api::MidiBindingId>),
    Clear(api::MidiBindingId),
    /// Point every mapping naming a removed control port at one that exists.
    ///
    /// The whole group at once, because they were one port: re-attaching them
    /// one at a time would be the same answer given N times, and a half-moved
    /// group is a state nobody asked for.
    Reattach(api::ControllerId, api::ControllerId),
    /// Go to the controller a mapping names, which is where whatever is wrong with
    /// it is put right.
    ShowController,
    /// The clock says ask what the controllers are doing.
    Poll,
    /// And the answer.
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
    /// Where the mark on a dead row goes: the page a controller is joined on,
    /// which is where every reason a row is dead is put right.
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    _configs: Listener<Change<api::ConfigKey>>,
    /// Redrawn when a *port* moves as well, because a row is headed by the name
    /// of the control it drives and that name is the strip's.
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    /// Every source and what it is doing, as the desk last folded it.
    ///
    /// **So a row can light up while the control it listens for is being
    /// touched.** Mapping a controller by hand means reading a manual and typing
    /// numbers, and the only way to find out whether the number was right was to
    /// try the knob and watch something else move. This is the same reading the
    /// traffic window draws, brought to the row that is being filled in.
    sources: Vec<api::MidiSource>,
    /// The newest stamp any source carries, which is what "just now" is measured
    /// against. The *server's* clock: the two machines are as often as not
    /// different ones, and a browser an hour ahead would light nothing.
    now: u64,
    /// The clock this window asks on, and the one-at-a-time guard with it.
    ticker: Ticker,
    /// Which row has its removal question up, if any.
    confirm_clear: Option<api::MidiBindingId>,
    /// The press the question is placed against, so the row being forgotten is
    /// still on screen beside it. One `NodeRef` and not one per row: only one
    /// question is up at a time, and the ref is taken by whichever row armed it.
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
            // second, partial idea of what a mapping is.
            Msg::SetMode(id, mode) => {
                self.write(id, |mapping| mapping.mode = mode);
                false
            }
            Msg::SetTrigger(id, trigger) => {
                self.write(id, |mapping| mapping.trigger = trigger);
                // As with the two above: the write comes back as a config change
                // and redraws then, so saying yes here would draw the row once
                // against what it used to say.
                false
            }
            Msg::SetTakeover(id, takeover) => {
                self.write(id, |mapping| mapping.takeover = takeover);
                false
            }
            Msg::ArmClear(armed) => {
                self.confirm_clear = armed;
                true
            }
            Msg::Clear(id) => {
                self.confirm_clear = None;
                self.global
                    .remove_config(api::MidiMapping::key(id), api::MidiMapping::SCOPE);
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
                    self.write(id, |mapping| mapping.controller = to);
                }

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let mappings = self.mappings();

        let rows = mappings.into_iter().map(|(id, mapping)| {
            let control = self.control_name(mapping.control);

            // The question this row's trash press puts up, drawn only by the
            // row that armed it: `Confirm` places itself against the button, so
            // it belongs in the row rather than at the foot of the table.
            let armed = self.confirm_clear == Some(id);

            let confirm = armed.then(|| {
                html! {
                    <Confirm
                        prompt={self.l10n.text("midi-clear-prompt")}
                        cost={self.l10n.msg(
                            "midi-clear-cost",
                            &args([("control", control.to_string())]),
                        )}
                        action={self.l10n.text("midi-clear")}
                        anchor={self.clear_anchor.clone()}
                        onconfirm={link.callback(move |()| Msg::Clear(id))}
                        oncancel={link.callback(|()| Msg::ArmClear(None))}
                        test="midi-clear-confirm"
                    />
                }
            });

            let modes = api::MidiMode::ALL
                .iter()
                .map(|&mode| {
                    Choice::new(mode, self.l10n.text(mode_key(mode)))
                        .key(mode.short())
                        // **The label names the encoding; the hint says what to
                        // look for.** Three of these are encoder dialects whose
                        // names are a manufacturer's word for how a step is
                        // spelled, which is not something anybody can read off
                        // the knob in front of them.
                        .hint(self.l10n.text(mode_hint_key(mode)))
                })
                .collect::<Vec<_>>();

            let takeovers = api::Takeover::ALL
                .iter()
                .map(|&takeover| {
                    Choice::new(takeover, self.l10n.text(takeover_key(takeover)))
                        .key(takeover.short())
                })
                .collect::<Vec<_>>();

            // Only where the mode has two positions to be between. A switch is
            // pressed and a control with no travel has nothing to catch up to,
            // so offering a take-over rule for one would be a control that does
            // nothing whichever way it is set.
            let sweeping = matches!(mapping.mode, api::MidiMode::Absolute);

            // Copied out so each press can send the whole trigger with one field
            // moved: a `Trigger` is a handful of fields and setting one means
            // saying what the others still are.
            let trigger = mapping.trigger;

            // The MCU vocabulary, offered as it is laid out. Built per row
            // rather than once, which is what every other `Select` on this row
            // already does: the options carry the row's own callbacks.
            let kinds = api::McuKind::ALL
                .into_iter()
                .map(|kind| Choice::new(kind, self.l10n.text(mcu_kind_key(kind))))
                .collect::<Vec<_>>();

            // Nine, because the ninth fader is the master. Offered on every
            // kind, since a controller with fewer strips than the protocol has
            // simply never sends the ones it has not got -- where a list that
            // guessed how many to show would be this window deciding what
            // hardware somebody owns.
            let strips = (0..=api::McuControl::MASTER)
                .map(|strip| {
                    let label = match strip == api::McuControl::MASTER {
                        true => self.l10n.text("midi-mcu-master-strip"),
                        false => AttrValue::from((strip + 1).to_string()),
                    };

                    Choice::new(strip, label)
                })
                .collect::<Vec<_>>();

            html! {
                <div
                    class="entity-row"
                    key={id.to_string()}
                    data-touched={self.touched(&mapping).to_string()}
                >
                    <div class="entity-name" data-test="midi-control">{control}</div>
                    <div class="entity-cell midi-mapping">
                        // **One mark with one meaning: this will never receive
                        // anything.** The reasons differ -- the controller is
                        // gone, it is joined to nothing on the way in, or it
                        // has no connection left speaking this mapping's own
                        // protocol -- and a state per reason would be three
                        // marks to learn for one answer somebody can act on.
                        // What they have in common is that the row is dead and
                        // the controller is where it is brought back.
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

                        // The controller's own pair, beside what this row listens
                        // for: a mapping that is not moving is either a wrong
                        // number or a controller saying nothing, and until these
                        // were here the row could not tell somebody which.
                        <controllers::ControllerMeters controller={mapping.controller} />

                        <span class="midi-listens" data-test="midi-listens">
                            {self.listens(&mapping)}
                        </span>

                        // **What it listens for, by hand.** Learning needs the
                        // device in your hands and a control to arm on; somebody
                        // reading a controller's manual, or fixing a mapping that
                        // answers to the wrong thing, has neither. Until now the
                        // only way to change this was to make the mapping again.
                        //
                        // **A named control is picked, not typed**, which is the
                        // whole difference MCU makes: the assignment is the
                        // protocol's, so there is no channel and no number to
                        // get wrong -- there is a kind and a strip, and every
                        // pairing of those is a control that exists.
                        if let Some(mcu) = mapping.trigger.mcu {
                            <Select<api::McuKind>
                                current={mcu.kind}
                                options={kinds}
                                prompt={self.l10n.text("midi-trigger-mcu-kind")}
                                test="midi-trigger-mcu-kind"
                                onchange={link.callback(move |kind| {
                                    Msg::SetTrigger(id, api::Trigger {
                                        mcu: Some(api::McuControl { kind, ..mcu }),
                                        ..trigger
                                    })
                                })} />

                            <Select<u8>
                                current={mcu.strip}
                                options={strips}
                                prompt={self.l10n.text("midi-trigger-mcu-strip")}
                                test="midi-trigger-mcu-strip"
                                onchange={link.callback(move |strip| {
                                    Msg::SetTrigger(id, api::Trigger {
                                        mcu: Some(api::McuControl { strip, ..mcu }),
                                        ..trigger
                                    })
                                })} />
                        } else {
                            // Note or controller first, because it decides what
                            // the number beside it *means*: the same 7 is a
                            // middle-ish key or the volume controller depending
                            // on this, and a number field with no answer to that
                            // is a field nobody can fill in correctly.
                            <button
                                type="button"
                                class="btn"
                                data-test="midi-trigger-note"
                                aria-pressed={mapping.trigger.note.to_string()}
                                title={self.l10n.text("midi-trigger-note-hint")}
                                onclick={link.callback(move |_: MouseEvent| {
                                    Msg::SetTrigger(id, api::Trigger {
                                        note: !trigger.note,
                                        ..trigger
                                    })
                                })}
                            >
                                {self.l10n.text(if mapping.trigger.note {
                                    "midi-trigger-note"
                                } else {
                                    "midi-trigger-controller"
                                })}
                            </button>

                            // **Counted from one, as every controller's manual
                            // counts them**, and from zero on the wire. This
                            // window is the one place that has to translate.
                            <NumberField<u8>
                                value={Some(mapping.trigger.channel + 1)}
                                min={1u8}
                                max={16u8}
                                title={self.l10n.text("midi-trigger-channel-hint")}
                                test="midi-trigger-channel"
                                on_commit={link.callback(move |channel: u8| {
                                    Msg::SetTrigger(id, api::Trigger {
                                        channel: channel.saturating_sub(1),
                                        ..trigger
                                    })
                                })} />

                            <NumberField<u8>
                                value={Some(mapping.trigger.controller)}
                                min={0u8}
                                max={127u8}
                                title={self.l10n.text("midi-trigger-number-hint")}
                                test="midi-trigger-number"
                                on_commit={link.callback(move |number: u8| {
                                    Msg::SetTrigger(id, api::Trigger {
                                        controller: number,
                                        ..trigger
                                    })
                                })} />
                        }

                        <Select<api::MidiMode>
                            current={mapping.mode}
                            options={modes}
                            prompt={self.l10n.text("midi-mode")}
                            test="midi-mode"
                            onchange={link.callback(move |mode| Msg::SetMode(id, mode))} />

                        if sweeping {
                            <Select<api::Takeover>
                                current={mapping.takeover}
                                options={takeovers}
                                prompt={self.l10n.text("midi-takeover")}
                                test="midi-takeover"
                                onchange={link.callback(move |t| Msg::SetTakeover(id, t))} />
                        }
                    </div>
                    <div class="entity-actions">
                        // **Asked before it happens.** A learned mapping is a
                        // manual read and numbers typed, or a knob swept with
                        // the window armed; forgetting one costs that again,
                        // and there is nothing to press to get it back.
                        <button
                            ref={armed.then(|| self.clear_anchor.clone()).unwrap_or_default()}
                            type="button"
                            class="entity-action"
                            title={self.l10n.text("midi-clear-hint")}
                            data-test="midi-clear"
                            onclick={link.callback(move |_: MouseEvent| Msg::ArmClear(Some(id)))}
                        >
                            <span class="icon trash" />
                        </button>
                    </div>

                    {confirm}
                </div>
            }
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

                <div class="entity-table form-wide" data-test="midi-table">
                    if empty {
                        <span class="entity-empty">{self.l10n.text("midi-mappings-empty")}</span>
                    } else {
                        { for rows }
                    }
                </div>
            </div>
        }
    }
}

impl MidiMappings {
    /// Every mapping this desk holds, in a stable order.
    ///
    /// By identifier, which is random — so the order means nothing, and that is
    /// the point: it does not move under somebody reading it when an unrelated
    /// mapping is added. Sorting by control would, since a control's name is a
    /// strip's and a strip can be renamed.
    fn mappings(&self) -> Vec<(api::MidiBindingId, api::MidiMapping)> {
        let mut mappings = self
            .global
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

        mappings.sort_by_key(|&(id, _)| id);

        mappings
    }

    /// Why this mapping can never receive anything, or `None` where it can.
    ///
    /// **Three reasons and one answer.** A controller that has been removed, one
    /// joined to nothing on the way in, and one whose remaining controls
    /// connections all speak a protocol this mapping is not written in are the
    /// same fact from the row's point of view: nothing will ever arrive here.
    /// The reason is carried only for the hover, since what somebody does about
    /// it is the same in all three cases.
    ///
    /// **A controller fed over a link is not deaf**, and that is the case worth
    /// stating: it is joined to no port of this desk *by construction*, because
    /// what feeds it arrives from the machine sharing it. Reading it as broken
    /// would put a warning on every mapping of every borrowed controller.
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
        let wanted = match mapping.trigger.mcu.is_some() {
            true => api::MidiProtocol::Mcu,
            false => api::MidiProtocol::Raw,
        };

        if held.protocol != wanted {
            return Some("midi-deaf-protocol");
        }

        None
    }

    /// Every controller on this desk, with what it is called.
    ///
    /// What a mapping can name, and so what an orphaned one can be re-attached
    /// to. A controller joined to nothing is in here all the same: that is one
    /// somebody has made and not yet wired, which is a state rather than an
    /// absence — and its mappings work the moment a port is joined to it.
    fn control_ports(&self) -> Vec<(api::ControllerId, String)> {
        controllers::controllers(&self.global)
            .into_iter()
            .map(|(id, held)| (id, controllers::label(id, &held)))
            .collect()
    }

    /// The removed control ports mappings still name, each with how many name
    /// it.
    ///
    /// **A live list, not a historical one.** A control port is a port of the
    /// desk and removing one removes it — there is no marked-gone state to fall
    /// back on, the way a device row had — so every mapping that named it is
    /// left pointing at nothing the moment the strip goes.
    ///
    /// The desk cannot work out which controller that was: what named the hardware
    /// was the port's own rule and it went with the port. It can only ask,
    /// which is what the offer beside them does.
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

    /// Move one field of one mapping and write the whole thing back.
    fn write(&self, id: api::MidiBindingId, edit: impl FnOnce(&mut api::MidiMapping)) {
        let key = api::MidiMapping::key(id);

        let Some(mut mapping) = self
            .global
            .configs()
            .borrow()
            .get(&key)
            .and_then(api::MidiMapping::decode)
        else {
            return;
        };

        edit(&mut mapping);

        if let Some(payload) = mapping.encode() {
            self.global
                .set_config(key, payload, api::MidiMapping::SCOPE);
        }
    }

    /// What the control this drives is called.
    ///
    /// The same name the right-click menu heads itself with, read through the
    /// same resolver, so the window and the menu cannot come to call one control
    /// two things. A control that is gone has no name and is drawn as its
    /// address — which is what a mapping outliving its strip looks like, and
    /// says plainly that the row is still there to be cleared.
    fn control_name(&self, address: ControlAddress) -> AttrValue {
        let Some(reading) = address.read(&self.global) else {
            return AttrValue::from(address.to_string());
        };

        let named = named(address, &reading, &self.l10n);

        match address.strip() {
            Some(_) => AttrValue::from(self.l10n.msg(
                "control-subject",
                &args([
                    ("control", named.name.to_string()),
                    ("strip", reading.label.clone()),
                ]),
            )),
            None => named.name,
        }
    }

    /// The message this mapping answers, as a person would read it off a
    /// controller's manual: the device, then what it sent.
    /// Whether the control this mapping listens for is being touched right now.
    ///
    /// **What makes a mapping typed by hand checkable.** Reading a controller's
    /// manual gives you a channel and a number; the only way to find out whether
    /// they were the right ones was to try the knob and watch for something else
    /// to move. Now the row itself answers, so a controller can be mapped out by
    /// sweeping it.
    ///
    /// Matched on the *trigger* rather than on the mapping having fired, which
    /// is the distinction that makes it useful while the numbers are still
    /// wrong: a mapping whose channel is off by one is not firing, and what
    /// somebody needs to see is that the desk heard the knob and this row is not
    /// the one that answers to it.
    ///
    /// **Silent for a MIDI channel that is not a control port**, along with
    /// everything else in the traffic window: that path never reaches
    /// `on_midi_message`. A mapping against one will not light however hard the
    /// key is struck, which is worth knowing before reading a dark row as a
    /// wrong number.
    fn touched(&self, mapping: &api::MidiMapping) -> bool {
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
        let wanted = match mapping.trigger.mcu {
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
        let by_channel = wanted.kind == api::MidiControlKind::Bend || mapping.trigger.mcu.is_none();

        // **The controller's own row**, which is what a source is now: a mapping
        // names a controller, and the fold is grouped by the controller that read the
        // message rather than by the port it crossed. That is the same answer
        // the port list used to reach for by hand.
        self.sources
            .iter()
            .filter(|source| source.controller == mapping.controller)
            .any(|source| {
                source.state.iter().any(|state| {
                    state.control.kind == wanted.kind
                        && state.control.number == wanted.number
                        && (!by_channel || state.control.channel == wanted.channel)
                        && self.now.saturating_sub(state.at) <= MOVING_MS
                })
            })
    }

    /// What one named MCU control is called, in words.
    ///
    /// The kind and the strip, counted from one as every controller's manual
    /// counts them — and the ninth fader is the master, which has no strip
    /// number to give.
    fn mcu_name(&self, mcu: api::McuControl) -> String {
        let kind = self.l10n.text(mcu_kind_key(mcu.kind));

        if mcu.kind == api::McuKind::Fader && mcu.strip == api::McuControl::MASTER {
            return self
                .l10n
                .msg("midi-mcu-master", &args([("kind", kind.to_string())]))
                .to_string();
        }

        self.l10n
            .msg(
                "midi-mcu-strip",
                &args([
                    ("kind", kind.to_string()),
                    ("strip", (mcu.strip + 1).to_string()),
                ]),
            )
            .to_string()
    }

    fn listens(&self, mapping: &api::MidiMapping) -> String {
        let device = controllers::controllers(&self.global)
            .into_iter()
            .find(|&(id, _)| id == mapping.controller)
            .map(|(id, held)| controllers::label(id, &held))
            // Nothing at all is a mapping whose controller has been removed — the
            // orphans, which are offered re-attachment above. The identifier is
            // what they have left, and it is what groups them.
            .unwrap_or_else(|| mapping.controller.to_string());

        // **A named control says its name and nothing else.** A channel and a
        // number are what a raw trigger has instead of a name; spelling an MCU
        // fader out as "bend on channel 4" would be the address it was decoded
        // *from*, which is the thing this window exists to stop somebody having
        // to read.
        if let Some(mcu) = mapping.trigger.mcu {
            return self.l10n.msg(
                "midi-listens-mcu",
                &args([("device", device), ("control", self.mcu_name(mcu))]),
            );
        }

        // Channels are counted from one for a person and from zero on the wire,
        // which is the one place this window has to translate: every controller's
        // manual says "channel 1".
        let channel = mapping.trigger.channel + 1;

        let what = if mapping.trigger.note {
            "midi-listens-note"
        } else {
            "midi-listens-controller"
        };

        self.l10n.msg(
            what,
            &args([
                ("device", device),
                ("number", mapping.trigger.controller.to_string()),
                ("channel", channel.to_string()),
            ]),
        )
    }
}

/// The l10n key naming one MCU control kind. A `match` rather than a formatted
/// key, for the reason the mode's own is one: a kind added later is a compile
/// error here rather than a string nobody notices is missing.
fn mcu_kind_key(kind: api::McuKind) -> &'static str {
    match kind {
        api::McuKind::Fader => "midi-mcu-fader",
        api::McuKind::VPot => "midi-mcu-vpot",
        api::McuKind::VPotPress => "midi-mcu-vpot-press",
        api::McuKind::RecArm => "midi-mcu-rec-arm",
        api::McuKind::Solo => "midi-mcu-solo",
        api::McuKind::Mute => "midi-mcu-mute",
        api::McuKind::Select => "midi-mcu-select",
        api::McuKind::FaderTouch => "midi-mcu-fader-touch",
    }
}

/// The l10n key naming one mode. A `match` rather than a formatted key, so a
/// mode added later is a compile error here rather than a missing string.
/// What each mode does, for the hover; see [`Choice::hint`].
fn mode_hint_key(mode: api::MidiMode) -> &'static str {
    match mode {
        api::MidiMode::Absolute => "midi-mode-absolute-hint",
        api::MidiMode::Toggle => "midi-mode-toggle-hint",
        api::MidiMode::Momentary => "midi-mode-momentary-hint",
        api::MidiMode::RelativeTwos => "midi-mode-relative-twos-hint",
        api::MidiMode::RelativeSigned => "midi-mode-relative-signed-hint",
        api::MidiMode::RelativeOffset => "midi-mode-relative-offset-hint",
    }
}

fn mode_key(mode: api::MidiMode) -> &'static str {
    match mode {
        api::MidiMode::Absolute => "midi-mode-absolute",
        api::MidiMode::RelativeTwos => "midi-mode-relative-twos",
        api::MidiMode::RelativeSigned => "midi-mode-relative-signed",
        api::MidiMode::RelativeOffset => "midi-mode-relative-offset",
        api::MidiMode::Toggle => "midi-mode-toggle",
        api::MidiMode::Momentary => "midi-mode-momentary",
    }
}

fn takeover_key(takeover: api::Takeover) -> &'static str {
    match takeover {
        api::Takeover::Now => "midi-takeover-now",
        api::Takeover::Pickup => "midi-takeover-pickup",
        api::Takeover::Scale => "midi-takeover-scale",
    }
}
