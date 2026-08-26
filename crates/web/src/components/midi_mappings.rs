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
use crate::components::{Choice, ControlAddress, ControlAddressExt, Note, Select, named};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};

pub(crate) enum Msg {
    /// A setting moved, which may or may not be one of these.
    Changed,
    SetMode(api::MidiBindingId, api::MidiMode),
    SetTakeover(api::MidiBindingId, api::Takeover),
    Clear(api::MidiBindingId),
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

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _configs,
            _ports,
            _buses,
            _dcas,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Msg) -> bool {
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
            // Read, moved and written whole. A mapping is one stored value, so
            // writing back a field of it would mean the browser holding a
            // second, partial idea of what a mapping is.
            Msg::SetMode(id, mode) => {
                self.write(id, |mapping| mapping.mode = mode);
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
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let mappings = self.mappings();

        let rows = mappings.into_iter().map(|(id, mapping)| {
            let control = self.control_name(mapping.control);

            let modes = api::MidiMode::ALL
                .iter()
                .map(|&mode| Choice::new(mode, self.l10n.text(mode_key(mode))).key(mode.short()))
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

            html! {
                <div class="data-row" key={id.to_string()}>
                    <div class="data-key" data-test="midi-control">{control}</div>
                    <div class="data-value midi-mapping">
                        <span class="midi-listens" data-test="midi-listens">
                            {self.listens(&mapping)}
                        </span>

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

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("midi-mappings-hint")}
                    detail={self.l10n.text("midi-mappings-hint-detail")}
                />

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
    fn listens(&self, mapping: &api::MidiMapping) -> String {
        let device = self
            .global
            .configs()
            .borrow()
            .get(&api::MidiDevice::key(mapping.device))
            .and_then(api::MidiDevice::decode)
            .and_then(|d| d.name)
            // A device that has been removed leaves its mappings behind rather
            // than taking them: the row is what says why the knob stopped
            // working, and deleting it silently would be the desk hiding its own
            // answer.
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
        api::Takeover::Pickup => "midi-takeover-pickup",
        api::Takeover::Scale => "midi-takeover-scale",
    }
}
