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
    Choice, ControlAddress, ControlAddressExt, Note, NumberField, Select, named,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::Ticker;

/// How long after a message a mapping still reads as *being touched*, in
/// milliseconds.
///
/// The traffic window's own answer, deliberately the same number: the two
/// windows are showing one fact, and a row that stopped glowing while the same
/// control was still marked as moving next door would be the desk disagreeing
/// with itself about what is happening right now.
const MOVING_MS: u64 = 400;

/// How often this window asks what the surfaces are doing.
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
    /// Somebody reading a surface's manual, or fixing a mapping that listens
    /// for the wrong thing, has neither — and until now the only way to change
    /// what a mapping answers to was to make it again.
    SetTrigger(api::MidiBindingId, api::Trigger),
    Clear(api::MidiBindingId),
    /// Point every mapping naming a dead device at a device that exists.
    ///
    /// The whole group at once, because they were one device: re-attaching them
    /// one at a time would be the same answer given N times, and a half-moved
    /// group is a state nobody asked for.
    Reattach(api::MidiDeviceId, api::MidiDeviceId),
    /// The clock says ask what the surfaces are doing.
    Poll,
    /// And the answer.
    Arrived(api::MidiMonitorResponse),
    SetGlobal(Global),
    SetL10n(L10n),
}

pub(crate) struct MidiMappings {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    _configs: Listener<Change<api::ConfigKey>>,
    /// Redrawn when a *port* moves as well, because a row is headed by the name
    /// of the control it drives and that name is the strip's.
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    /// Every source and what it is doing, as the desk last folded it.
    ///
    /// **So a row can light up while the control it listens for is being
    /// touched.** Mapping a surface by hand means reading a manual and typing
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
            _configs,
            _ports,
            _buses,
            _dcas,
            sources: Vec::new(),
            now: 0,
            ticker,
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.ticker.stop();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Changed => true,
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
            Msg::Clear(id) => {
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
                    .filter(|(_, mapping)| mapping.device == dead)
                    .map(|(id, _)| id)
                    .collect::<Vec<_>>();

                for id in orphans {
                    self.write(id, |mapping| mapping.device = to);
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
            // moved: a `Trigger` is three fields and setting one means saying
            // what the other two still are.
            let trigger = mapping.trigger;

            html! {
                <div
                    class="data-row"
                    key={id.to_string()}
                    data-touched={self.touched(&mapping).to_string()}
                >
                    <div class="data-key" data-test="midi-control">{control}</div>
                    <div class="data-value midi-mapping">
                        <span class="midi-listens" data-test="midi-listens">
                            {self.listens(&mapping)}
                        </span>

                        // **What it listens for, by hand.** Learning needs the
                        // device in your hands and a control to arm on; somebody
                        // reading a surface's manual, or fixing a mapping that
                        // answers to the wrong thing, has neither. Until now the
                        // only way to change this was to make the mapping again.
                        //
                        // Note or controller first, because it decides what the
                        // number beside it *means*: the same 7 is a middle-ish
                        // key or the volume controller depending on this, and a
                        // number field with no answer to that is a field nobody
                        // can fill in correctly.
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

                        // **Counted from one, as every surface's manual counts
                        // them**, and from zero on the wire. This window is the
                        // one place that has to translate.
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
                    <div class="data-actions">
                        <button
                            class="btn danger"
                            title={self.l10n.text("midi-clear-hint")}
                            data-test="midi-clear"
                            onclick={link.callback(move |_: MouseEvent| Msg::Clear(id))}
                        >
                            {self.l10n.text("midi-clear")}
                        </button>
                    </div>
                </div>
            }
        });

        let empty = self.mappings().is_empty();

        // **Repairing a fixed, historical population**, which is why it is a
        // section that appears and then never comes back rather than a
        // permanent part of the window. Nothing can join this list any more:
        // removing a device marks it now, so its mappings keep working the
        // moment it is restored. What is here was orphaned by the older
        // behaviour, and the desk cannot tell what these devices were — only
        // the person can.
        let devices = self.devices();

        let orphans = self
            .orphans()
            .into_iter()
            .map(|(dead, count)| {
                let options = devices
                    .iter()
                    .map(|(id, device)| {
                        Choice::new(*id, AttrValue::from(device.label(*id))).key(id.to_string())
                    })
                    .collect::<Vec<_>>();

                html! {
                    <div class="data-row" key={dead.to_string()} data-test="midi-orphans">
                        <div class="data-key">{
                            self.l10n.msg(
                                "midi-orphaned",
                                &args([
                                    ("device", dead.to_string()),
                                    ("count", count.to_string()),
                                ]),
                            )
                        }</div>
                        <div class="data-value">
                            // `current` is the dead identifier, which is none of the
                            // options on purpose: the button then names nothing,
                            // which is the honest reading. There is no current
                            // answer here — that is the whole problem being
                            // repaired — and pre-selecting a device would be the
                            // desk guessing, which is the one thing it cannot do.
                            <Select<api::MidiDeviceId>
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

                    <div class="data-table form-wide" data-test="midi-orphan-table">
                        { for orphans }
                    </div>
                }

                <div class="data-table actionable form-wide" data-test="midi-table">
                    if empty {
                        <span class="data-empty">{self.l10n.text("midi-mappings-empty")}</span>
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

    /// Every device row this desk holds, retired ones included.
    ///
    /// **Retired ones included on purpose.** A device that was retired still
    /// exists, so a mapping naming it is not an orphan and must not be offered
    /// re-attachment — the answer there is to restore the device, which brings
    /// its mappings back with it. Only a mapping naming a row that is *not
    /// there at all* has lost something unrecoverable.
    fn devices(&self) -> Vec<(api::MidiDeviceId, api::MidiDevice)> {
        self.global
            .configs()
            .borrow()
            .iter()
            .filter_map(|(key, payload)| {
                Some((
                    api::MidiDevice::id_of(key)?,
                    api::MidiDevice::decode(payload)?,
                ))
            })
            .collect()
    }

    /// The dead identifiers mappings still name, each with how many name it.
    ///
    /// **This is a closed set, not a growing one.** A device removed today is
    /// *marked* gone and keeps its row, so nothing new can join this list. What
    /// is in it was orphaned by the older behaviour, which deleted the row and
    /// took the only record of which hardware an identifier meant with it — the
    /// rule lived nowhere else, and config rows are not in the undo history.
    ///
    /// So the desk cannot work out what these were. It can only ask, which is
    /// what the offer beside them does.
    fn orphans(&self) -> Vec<(api::MidiDeviceId, usize)> {
        let devices = self.devices();

        let mut dead = self
            .mappings()
            .into_iter()
            .map(|(_, mapping)| mapping.device)
            .filter(|device| !devices.iter().any(|(id, _)| id == device))
            .fold(
                std::collections::BTreeMap::<api::MidiDeviceId, usize>::new(),
                |mut counts, device| {
                    *counts.entry(device).or_default() += 1;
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
    /// surface's manual: the device, then what it sent.
    /// Whether the control this mapping listens for is being touched right now.
    ///
    /// **What makes a mapping typed by hand checkable.** Reading a surface's
    /// manual gives you a channel and a number; the only way to find out whether
    /// they were the right ones was to try the knob and watch for something else
    /// to move. Now the row itself answers, so a surface can be mapped out by
    /// sweeping it.
    ///
    /// Matched on the *trigger* rather than on the mapping having fired, which
    /// is the distinction that makes it useful while the numbers are still
    /// wrong: a mapping whose channel is off by one is not firing, and what
    /// somebody needs to see is that the desk heard the knob and this row is not
    /// the one that answers to it.
    ///
    /// **Silent for a device in the Port role**, along with everything else in
    /// the traffic window: that path never reaches `on_midi_message`. A mapping
    /// against one will not light however hard the key is struck, which is worth
    /// knowing before reading a dark row as a wrong number.
    fn touched(&self, mapping: &api::MidiMapping) -> bool {
        let Some(source) = self
            .sources
            .iter()
            .find(|source| source.device == mapping.device)
        else {
            return false;
        };

        let wanted = match mapping.trigger.note {
            true => api::MidiControlKind::Note,
            false => api::MidiControlKind::Controller,
        };

        source.state.iter().any(|state| {
            state.control.kind == wanted
                && state.control.channel == mapping.trigger.channel
                && state.control.number == mapping.trigger.controller
                && self.now.saturating_sub(state.at) <= MOVING_MS
        })
    }

    fn listens(&self, mapping: &api::MidiMapping) -> String {
        let device = self
            .global
            .configs()
            .borrow()
            .get(&api::MidiDevice::key(mapping.device))
            .and_then(api::MidiDevice::decode)
            // **`label` rather than `name` alone.** A device added from the
            // settings page is stored *unnamed* — that page draws what the graph
            // calls it — so reading `name` fell through to the identifier for
            // nearly every device there is, and this window said `jSxCfswO-8Y`
            // where it could have said `Minilab3`. The same fault the desk's own
            // ports had; see `api::MidiDevice::label`.
            .map(|d| d.label(mapping.device))
            // Nothing at all is a mapping whose device row is gone — the
            // orphans, which are offered re-attachment above. The identifier is
            // what they have left, and it is what groups them.
            .unwrap_or_else(|| mapping.device.to_string());

        // Channels are counted from one for a person and from zero on the wire,
        // which is the one place this window has to translate: every surface's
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
