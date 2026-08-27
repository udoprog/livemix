//! Naming one control, wherever in the mixer it lives, and reading it back.
//!
//! Every surface in livemix draws controls that belong to it: a strip draws its
//! own fader, an effects window draws its own parameters. A control *surface*
//! draws controls that belong somewhere else, so it needs a way to name one that
//! survives being written to the database and read back by another browser an
//! hour later. That name is [`api::ControlAddress`], and it lives in `api`
//! because the server has to act on one too: a MIDI mapping is a stored address
//! moved with no browser necessarily connected. Its text spelling is
//! [`fmt::Display`], and it is what a stored cell holds, what the right-click
//! menu copies, and what rides the DOM as `data-control` so a press can be
//! resolved back to the control under it.
//!
//! **What is here is the drawing of one**, which is [`ControlAddressExt`]: what
//! a control is worth, what it is called, which widget it wears, which notices
//! it has to listen to. None of that is needed to move a fader, and all of it
//! needs the browser's model.
//!
//! The resolver below is one exhaustive match rather than a trait with an impl
//! per control. A control added later must then be a compile error at every arm
//! that has to answer for it — which is the argument `Glide::glide` and
//! `Level::ALL` are written under — where a trait would let one be added and
//! quietly answer for nothing.

use api::{
    BusId, ChainHost, ControlAddress, ControlStrip, DcaId, Direction, Insertion, PluginKind,
    PortId, StripControl,
};
use dsp::Unit;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::{Block, Meter, Readout, Rotary, Scale, Slider, StripTarget, tap_glyph};
use crate::gain;
use crate::knob::Knob;
use crate::l10n::{L10n, args};
use crate::param;
use crate::state::{Change, Fader, Global, Listener};
use crate::wheel::Notch;

/// One notch of the wheel over a thousand-step travel. The same notch the strip
/// fader and a plugin slider already take, so the gesture goes the same distance
/// wherever on the surface it is made.
const FINE_NOTCH: Notch = Notch::new(5);

/// One notch on something counted in whole steps: a tap point, a choice, a
/// switch.
const STEP_NOTCH: Notch = Notch::new(1);

/// One notch of trim, which is worked in tenths of a decibel and so steps by a
/// whole one — the same distance the strip's own trim knob travels per notch.
/// The ten is [`gain::TRIM_PER_DB`], which is a float and cannot be cast here.
const TRIM_NOTCH: Notch = Notch::new(10);

/// What a control is drawn as.
///
/// Every address has one of these it wears by default ([`ControlAddress::
/// default_widget`]); a cell may override it with any the address will honestly
/// answer to ([`ControlAddress::widgets`]). A fader standing for a mute is not
/// among them: a control that cannot act is removed rather than offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Widget {
    /// A vertical throw, drawn with the meters it is read against — which is the
    /// mixer's own group and not a fader on its own. What anything sweeping a
    /// level wears by default.
    Fader,
    /// A dial, which says its value in the space of its own diameter. What a
    /// correction read at a glance wears: trim, balance, and every plugin
    /// parameter, since a chain has more parameters than a surface has width.
    Knob,
    /// A switch, lit while what it switches is on.
    Toggle,
    /// A press that does one thing: step a tap point round its four places, or
    /// a choice round its names.
    Button,
    /// The value and nothing else. A reading, never a control.
    Readout,
    /// The level passing the strip this control is on. Also a reading.
    Meter,
}

impl Widget {
    /// Every widget, in the order a menu offers them.
    pub(crate) const ALL: [Widget; 6] = [
        Widget::Fader,
        Widget::Knob,
        Widget::Toggle,
        Widget::Button,
        Widget::Readout,
        Widget::Meter,
    ];

    /// The word this widget is stored and drawn under.
    ///
    /// One word for both, so a stored cell cannot come to name a widget
    /// differently from the button that set it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Widget::Fader => "fader",
            Widget::Knob => "knob",
            Widget::Toggle => "toggle",
            Widget::Button => "button",
            Widget::Readout => "readout",
            Widget::Meter => "meter",
        }
    }

    /// A widget name this build has none of answers `None`, and the cell falls
    /// back to its address's default rather than being dropped: a widget added
    /// later must not take the control with it.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Widget::ALL.into_iter().find(|w| w.name() == name)
    }

    /// How many squares of a surface one of these is worth when it lands.
    ///
    /// A fader is two rows tall and everything else is a square, because a
    /// fader is the one widget read along its own length: what it says is where
    /// the thumb stands against the meter beside it, and a throw one square long
    /// says that at a resolution nobody can read or set. A knob, a switch, a
    /// button and a readout are each as legible in one square as in four.
    ///
    /// Only where a cell *lands*. Anything can be dragged to any size after
    /// that, and how tall a square is in the first place is the surface's row
    /// count — this is the answer for somebody who has set neither.
    ///
    /// Exhaustive with no `_`, so a widget added later has to be put on one side
    /// or the other before it compiles.
    pub(crate) fn span(self) -> (usize, usize) {
        match self {
            Widget::Fader => (1, 2),
            Widget::Knob | Widget::Toggle | Widget::Button | Widget::Readout | Widget::Meter => {
                (1, 1)
            }
        }
    }
}

/// Everything the browser does with an address that the server has no use for.
///
/// The address itself is [`api::ControlAddress`] — one type, one codec, one
/// spelling, because two copies of a grammar kept in step by hand is one of them
/// drifting and one of them already had. What is here is the half that never
/// crossed the boundary in the first place: what a control is *worth*, what it
/// is called, which widgets it can honestly wear, and which notices it has to
/// listen to. None of that is needed to move a fader, and all of it needs the
/// browser's model.
///
/// A trait because the address is another crate's. It reads as a method, which
/// is what it was.
pub(crate) trait ControlAddressExt {
    /// Read everything a cell drawing this control needs, or `None` when what it
    /// names is not there — a port removed, a plugin deleted, or a control its
    /// strip does not carry (a DCA has no trim, an input has no monitor).
    ///
    /// One value rather than five accessors, because this is exactly what a
    /// cell's redraw check compares: a field read separately at render time is
    /// one the comparison cannot see, and that is the documented bug where a
    /// control goes on showing a value that has changed.
    fn read(self, global: &Global) -> Option<Reading>;

    /// Move it, in the same integer steps [`Self::read`] answers with.
    fn write(self, global: &Global, position: i32);

    /// What this control wears when the cell holding it says nothing.
    fn default_widget(self) -> Widget;

    /// The widgets this control can honestly wear, which is what the menu
    /// offers.
    fn widgets(self) -> &'static [Widget];

    /// How far one notch of the wheel moves it.
    fn notch(self) -> Notch;

    /// The strip this control sits on, when it sits on one. What the meter
    /// beside a fader reads, and what a cell's tint is taken from.
    fn strip(self) -> Option<StripTarget>;

    /// Whether a change naming one port is one this control draws from.
    fn watches_port(self, change: Change<PortId>) -> bool;

    /// Whether a change naming one bus is one this control draws from.
    fn watches_bus(self, change: Change<BusId>) -> bool;

    /// Whether a change naming one DCA is one this control draws from.
    fn watches_dca(self, change: Change<DcaId>) -> bool;

    /// Whether a change to one chain is one this control draws from.
    fn watches_plugins(self, change: Change<ChainHost>) -> bool;

    /// What a plugin parameter is measured in, where this is one. What decides
    /// which widgets it can wear and how far a notch of the wheel moves it.
    fn unit(self) -> Option<Unit>;
}

impl ControlAddressExt for ControlAddress {
    fn read(self, global: &Global) -> Option<Reading> {
        match self {
            ControlAddress::Strip { strip, control } => {
                read_strip(global, strip_target(strip), control)
            }
            // Always there, and never lit. A panic is a press rather than a
            // state: what it puts right is on the far side of a MIDI cable and
            // livemix cannot see it, so there is nothing for the button to
            // report back — and a light that could not be put out would be the
            // control lying about itself.
            //
            // It reads the same whether or not livemix believes a note is
            // playing, which is the one thing about it that has to be true. It
            // is reached for when the desk is already wrong, and a control that
            // dimmed itself when the tracker said there was nothing to stop
            // would be inert in exactly the case where the tracker is what
            // broke.
            ControlAddress::Global { control } => Some(Reading {
                position: 0,
                min: 0,
                max: 1,
                detent: 0,
                text: String::new(),
                on: false,
                label: global_label(control).to_owned(),
                channels: 0,
                midi: false,
                audio: false,
                readout: None,
            }),
            ControlAddress::Param {
                host,
                plugin: plugin_id,
                key,
            } => {
                let plugins = global.plugins().borrow();
                let plugin = plugins.chain(host).iter().find(|p| p.id == plugin_id)?;
                let desc = plugin.params().iter().find(|p| key.matches(p.key))?;
                let value = plugin.value(desc);

                Some(Reading {
                    position: param::position_of(desc, value),
                    min: 0,
                    max: param::steps(desc),
                    detent: param::position_of(desc, desc.default),
                    text: param::format_value(desc, value),
                    on: value >= 0.5,
                    label: param::label_of(&key.to_string()),
                    // A parameter is inside a chain rather than on a strip, so
                    // there is no signal of its own to meter beside it.
                    channels: 0,
                    midi: false,
                    audio: false,
                    // Against the *live* plugin, not the descriptor tables: two
                    // plugins may spell a key the same and mean different ranges
                    // by it, and a readout resolved from the tables would then
                    // print a reverb's number under an equalizer's knob.
                    readout: Some(Readout::Param(desc)),
                })
            }
        }
    }

    /// Move it, in the same integer steps [`Self::read`] answers with, so a
    /// widget never converts a unit. Every conversion stays in [`crate::gain`]
    /// and [`crate::param`] with this as their only caller here.
    ///
    /// Whatever this control is *beside* is read out of the model now rather
    /// than taken from a [`Reading`] captured when the cell was drawn. Gain,
    /// mute and solo travel together in one request, so a mute written against
    /// a gain the hand has since moved past would put the fader back — the
    /// documented failure where pressing solo restates a stale gain.
    fn write(self, global: &Global, position: i32) {
        match self {
            ControlAddress::Strip { strip, control } => {
                write_strip(global, strip_target(strip), control, position)
            }
            // On the way down and not on the way back up, which is the same
            // rule the server applies to a pad's note-off: see
            // `livemix::shared::control`.
            ControlAddress::Global {
                control: api::GlobalControl::MidiPanic,
            } => {
                if position != 0 {
                    global.midi_panic();
                }
            }
            ControlAddress::Param {
                host,
                plugin: plugin_id,
                key,
            } => {
                // The descriptor tables are `'static`, so this outlives the
                // borrow — which has to be given up before writing, since the
                // mutator applies to the same model it was read from.
                let desc = {
                    let plugins = global.plugins().borrow();

                    let Some(plugin) = plugins.chain(host).iter().find(|p| p.id == plugin_id)
                    else {
                        return;
                    };

                    let Some(desc) = plugin.params().iter().find(|p| key.matches(p.key)) else {
                        return;
                    };

                    desc
                };

                let value = param::value_at(desc, position);
                global.set_plugin_setting(host, plugin_id, desc.key, desc.encode(value));
            }
        }
    }

    /// What this control wears when the cell holding it says nothing.
    ///
    /// Pure: it depends on what the control *is*, never on what it is worth, so
    /// a cell does not change shape as the mix moves.
    fn default_widget(self) -> Widget {
        match self {
            ControlAddress::Strip { strip: _, control } => match control {
                StripControl::Gain => Widget::Fader,
                StripControl::Trim | StripControl::Balance => Widget::Knob,
                StripControl::Tap => Widget::Button,
                StripControl::Mute
                | StripControl::Solo
                | StripControl::SoloSafe
                | StripControl::Polarity { .. }
                | StripControl::Analyze
                | StripControl::Record
                | StripControl::Monitor => Widget::Toggle,
            },
            // A press, so a button. A toggle would draw a state it does not
            // have; see [`Self::read`].
            ControlAddress::Global { control: _ } => Widget::Button,
            ControlAddress::Param { .. } => match self.unit() {
                Some(Unit::Bool) => Widget::Toggle,
                Some(Unit::Choice(_)) => Widget::Button,
                _ => Widget::Knob,
            },
        }
    }

    /// The widgets this control can honestly wear, which is what the menu
    /// offers. A switch has no travel for a fader to sweep, and a fader is not a
    /// thing to be pressed, so neither is on the other's list.
    fn widgets(self) -> &'static [Widget] {
        const SWEEPING: &[Widget] = &[Widget::Fader, Widget::Knob, Widget::Readout, Widget::Meter];
        const SWEEPING_DRY: &[Widget] = &[Widget::Fader, Widget::Knob, Widget::Readout];
        const SWITCHING: &[Widget] = &[Widget::Toggle, Widget::Button, Widget::Readout];
        const STEPPING: &[Widget] = &[Widget::Button, Widget::Knob, Widget::Readout];
        /// Places with names rather than a travel, so no dial: a pointer aimed
        /// at "Pre-fader + FX" says less than the words already do.
        const NAMED: &[Widget] = &[Widget::Button, Widget::Readout];
        /// A press with nothing to report back, so there is one honest way to
        /// draw it and the menu offers no choice at all.
        const PRESSING: &[Widget] = &[Widget::Button];

        match self {
            // A fader is the one control with a meter to be read against, which
            // is why it is the one offered one.
            ControlAddress::Strip {
                strip: _,
                control: StripControl::Gain,
            } => SWEEPING,
            ControlAddress::Strip {
                strip: _,
                control: StripControl::Trim | StripControl::Balance,
            } => SWEEPING_DRY,
            ControlAddress::Strip {
                strip: _,
                control: StripControl::Tap,
            } => NAMED,
            ControlAddress::Strip { .. } => SWITCHING,
            // Pressed and nothing else. A readout of a control that never
            // reports anything would be a cell drawn permanently blank.
            ControlAddress::Global { control: _ } => PRESSING,
            ControlAddress::Param { .. } => match self.unit() {
                Some(Unit::Bool) => SWITCHING,
                // A choice has names too, but a count is a number on a travel.
                Some(Unit::Choice(_)) => NAMED,
                Some(Unit::Count) => STEPPING,
                _ => SWEEPING_DRY,
            },
        }
    }

    /// How far one notch of the wheel moves it. Shift is the fine pass over the
    /// same travel, which [`Notch`] answers for every caller alike.
    fn notch(self) -> Notch {
        match self {
            ControlAddress::Strip {
                strip: _,
                control: StripControl::Gain | StripControl::Balance,
            } => FINE_NOTCH,
            ControlAddress::Strip {
                strip: _,
                control: StripControl::Trim,
            } => TRIM_NOTCH,
            // A switch and a tap point count places, and there are never many.
            ControlAddress::Strip { .. } | ControlAddress::Global { control: _ } => STEP_NOTCH,
            ControlAddress::Param { .. } => match self.unit() {
                Some(Unit::Bool | Unit::Choice(_) | Unit::Count) => STEP_NOTCH,
                _ => FINE_NOTCH,
            },
        }
    }

    /// The strip this control sits on, when it sits on one. What the meter
    /// beside a fader reads, and what a cell's tint is taken from.
    fn strip(self) -> Option<StripTarget> {
        match self {
            ControlAddress::Strip { strip, control: _ } => Some(strip_target(strip)),
            ControlAddress::Param { .. } | ControlAddress::Global { control: _ } => None,
        }
    }

    /// The descriptor behind a parameter address, resolved against whichever
    /// plugin kind can carry that key.
    ///
    /// Answered from the descriptor tables rather than from the model, so it
    /// holds for a cell drawn before its plugin has arrived. Where two kinds
    /// spell a parameter the same the first is taken, which is what makes this
    /// safe only for the questions that do not depend on the range — the *shape*
    /// of the control rather than its travel. [`Self::read`] resolves against
    /// the live plugin, which is where the range comes from.
    fn unit(self) -> Option<Unit> {
        let ControlAddress::Param {
            host: _,
            plugin: _,
            key,
        } = self
        else {
            return None;
        };

        PluginKind::ALL
            .iter()
            .flat_map(|&kind| dsp::descriptor(kind).params)
            .find(|p| key.matches(p.key))
            .map(|p| p.unit)
    }

    /// Whether a change naming one port is one this control draws from.
    ///
    /// Asked *before* anything is read, which is the whole point: a bus's change
    /// notice fires for every send feeding it, so a surface of cells that all
    /// re-read on every notice is the twenty-four-rereads-per-tick problem
    /// [`crate::components::Strip`] already avoids this way.
    fn watches_port(self, change: Change<PortId>) -> bool {
        let Change::One(id) = change else {
            return true;
        };

        match self {
            ControlAddress::Strip {
                strip: ControlStrip::Port { direction: _, port },
                control: _,
            } => port == id,
            ControlAddress::Strip {
                strip: ControlStrip::Send { bus: _, port },
                control: _,
            } => port == id,
            ControlAddress::Strip { .. } => false,
            ControlAddress::Param {
                host: ChainHost::Port { id: host },
                ..
            } => host == id,
            ControlAddress::Param { .. } | ControlAddress::Global { control: _ } => false,
        }
    }

    /// Whether a change naming one bus is one this control draws from. See
    /// [`Self::watches_port`].
    fn watches_bus(self, change: Change<BusId>) -> bool {
        let Change::One(id) = change else {
            return true;
        };

        match self {
            ControlAddress::Strip {
                strip: ControlStrip::Send { bus, port: _ },
                control: _,
            } => bus == id,
            ControlAddress::Strip {
                strip: ControlStrip::Bus { bus },
                control: _,
            } => bus == id,
            ControlAddress::Strip { .. } => false,
            ControlAddress::Param {
                host: ChainHost::Bus { id: host },
                ..
            } => host == id,
            ControlAddress::Param { .. } | ControlAddress::Global { control: _ } => false,
        }
    }

    /// Whether a change naming one DCA is one this control draws from. See
    /// [`Self::watches_port`].
    fn watches_dca(self, change: Change<DcaId>) -> bool {
        let Change::One(id) = change else {
            return true;
        };

        matches!(self, ControlAddress::Strip { strip: ControlStrip::Dca { dca }, control: _ } if dca == id)
    }

    /// Whether a change to one chain is one this control draws from. Only a
    /// parameter is: a strip's own controls are not in its chain.
    fn watches_plugins(self, change: Change<ChainHost>) -> bool {
        let Change::One(host) = change else {
            return matches!(self, ControlAddress::Param { .. });
        };

        matches!(self, ControlAddress::Param { host: mine, .. } if mine == host)
    }
}

/// What one control is worth right now, and everything a widget needs to draw
/// it. See [`ControlAddress::read`] for why it is one value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Reading {
    /// The position, in the integer steps this control is worked in.
    pub(crate) position: i32,
    pub(crate) min: i32,
    pub(crate) max: i32,
    /// Where a double-click returns to, and what the control reads as neutral
    /// when it colours itself.
    pub(crate) detent: i32,
    /// What this position reads as, already in the control's own unit.
    pub(crate) text: String,
    /// Whether it is lit, for the controls that switch rather than sweep.
    pub(crate) on: bool,
    /// What the control is called, on a cell with room for a word. Carried here
    /// rather than read at render time because it comes from a different part of
    /// the model than the value does, and a redraw check can only see what it
    /// holds.
    pub(crate) label: String,
    /// How many meters the strip behind this control has, which is one per
    /// channel — and `0` for a control with no strip behind it at all, which is
    /// every plugin parameter. A fader is drawn with its meters exactly as the
    /// mixer draws one, so this is as much a part of what a cell looks like as
    /// the position is, and it is here for the same reason everything else is:
    /// a redraw check can only see what it holds.
    pub(crate) channels: usize,
    /// Whether the strip behind this control carries MIDI, which decides how its
    /// meters read a level; see `MeterProps::midi`.
    ///
    /// Here beside `channels` and filled in the same place for the same reason:
    /// it is a fact about the strip rather than about the control, and a redraw
    /// check can only see what the reading holds.
    ///
    /// **A surface cell drew an audio meter for a MIDI strip until this
    /// existed**, while the very same strip in the mixer drew the flat yellow
    /// band — the two views of one control disagreeing about what it carries,
    /// which is the drift `StripTarget` exists to have ended.
    pub(crate) midi: bool,
    /// Whether it carries samples, which is drawn as the ordinary bar.
    ///
    /// **Two flags rather than one**, for the reason `Strip`'s `Look` has two:
    /// a channel may come to carry both, and asking "MIDI *or* audio" has no
    /// answer for an instrument. Nothing produces that yet, so these are always
    /// opposites today.
    pub(crate) audio: bool,
    /// How a knob drawn for this control prints its position, or `None` for one
    /// with no continuous travel to print. A cell asked to draw a knob for such
    /// a control falls back to the bare readout rather than turning a switch
    /// into a dial — which [`ControlAddress::widgets`] already refuses to offer,
    /// so this only catches a cell stored by some other build.
    pub(crate) readout: Option<Readout>,
}

/// The surface's name for a strip an address names.
///
/// The other half of [`StripTarget::strip`], and total in this direction too:
/// every strip an address can name is one the surface draws. What it cannot say
/// is which *route* was pressed to reach it, and it does not have to — a control
/// on a direct out is the source strip's control, which is the normalizing
/// `StripTarget::strip` already did on the way in.
fn strip_target(strip: ControlStrip) -> StripTarget {
    match strip {
        ControlStrip::Port {
            direction,
            port: id,
        } => StripTarget::Port(direction, id),
        ControlStrip::Send { bus, port } => StripTarget::Send(bus, port),
        ControlStrip::Bus { bus: id } => StripTarget::Bus(id),
        ControlStrip::Dca { dca: id } => StripTarget::Dca(id),
    }
}

/// The tap points this strip offers.
///
/// Four where there are chains for a point to sit either side of, and the two
/// fader-relative ones otherwise — which is the same question
/// [`crate::components::insertion_toggle`] and `fader_toggle` are told apart by,
/// asked here so a cell and the strip's own menu cannot come to offer different
/// places.
fn tap_points(target: StripTarget) -> &'static [Insertion] {
    static AROUND_CHAINS: [Insertion; 4] = Insertion::ALL;
    static FADER_ONLY: [Insertion; 2] = Insertion::CHAINS;

    match target {
        StripTarget::Port(..) | StripTarget::Bus(_) => &AROUND_CHAINS,
        // A route has no meter of its own to place at all — it reads the far
        // end's — so this is never asked of one. The two fader-relative points
        // are the answer that claims least where it is.
        StripTarget::Send(..)
        | StripTarget::Dca(_)
        | StripTarget::BusOut(..)
        | StripTarget::Direct(..) => &FADER_ONLY,
    }
}

/// A boolean control's reading, said once for the eight of them.
///
/// Every one of these leaves `channels` at nothing and [`read_strip`] fills it
/// in once per strip, which is where it is known: it is a fact about the strip
/// the control sits on rather than about the control, and stating it in each of
/// the five constructors below would be stating it five times.
fn switch(on: bool, label: String) -> Reading {
    Reading {
        position: i32::from(on),
        min: 0,
        max: 1,
        detent: 0,
        text: if on { "on" } else { "off" }.to_owned(),
        on,
        label,
        channels: 0,
        midi: false,
        audio: false,
        readout: None,
    }
}

fn fader_reading(fader: Fader, label: String) -> Reading {
    let position = gain::from_gain(fader.gain, gain::FADER_STEPS) as i32;

    Reading {
        position,
        min: 0,
        max: gain::FADER_MAX as i32,
        detent: gain::UNARY as i32,
        text: format!("{} dB", gain::to_db(fader.gain)),
        // A muted fader is not a fader at zero, and a cell drawn as a switch for
        // one should say the thing that is actually off.
        on: !fader.mute,
        label,
        channels: 0,
        midi: false,
        audio: false,
        readout: Some(Readout::Gain),
    }
}

fn trim_reading(trim: f32, label: String) -> Reading {
    let position = gain::trim_from_gain(trim);

    Reading {
        position,
        min: gain::TRIM_MIN,
        max: gain::TRIM_MAX,
        detent: 0,
        text: format!("{} dB", gain::to_trim_db(position)),
        on: position != 0,
        label,
        channels: 0,
        midi: false,
        audio: false,
        readout: Some(Readout::TrimDb),
    }
}

fn balance_reading(balance: f32, label: String) -> Reading {
    let position = gain::balance_from_value(balance);

    Reading {
        position,
        min: gain::BALANCE_MIN,
        max: gain::BALANCE_MAX,
        detent: 0,
        text: gain::to_balance_label(position).to_string(),
        on: position != 0,
        label,
        channels: 0,
        midi: false,
        audio: false,
        readout: Some(Readout::Balance),
    }
}

fn tap_reading(target: StripTarget, meter: Insertion, label: String) -> Reading {
    let points = tap_points(target);
    let position = points.iter().position(|&p| p == meter).unwrap_or(0);

    Reading {
        position: position as i32,
        min: 0,
        max: points.len().saturating_sub(1) as i32,
        detent: 0,
        text: meter.label().to_owned(),
        on: true,
        label,
        channels: 0,
        midi: false,
        audio: false,
        // Four named places, not a travel. A dial pointing at "Pre-fader + FX"
        // says less than the words do, which is why a tap is never offered one.
        readout: None,
    }
}

/// Read one control off one strip.
///
/// Every arm that answers `None` is a control the strip does not carry, which is
/// what a cell draws as a placeholder rather than as a defaulted zero: a DCA has
/// no trim to be at unity, and saying it does would be a lie a fader is happy to
/// tell.
fn read_strip(global: &Global, target: StripTarget, control: StripControl) -> Option<Reading> {
    match target {
        StripTarget::Port(direction, port_id) => {
            let ports = global.ports().borrow();
            let port = ports.get(&port_id)?;
            let name = port.name.clone();
            let input = matches!(direction, Direction::Input);

            let reading = match control {
                StripControl::Gain => fader_reading(port.fader, name),
                StripControl::Mute => switch(port.fader.mute, name),
                StripControl::Solo => switch(port.fader.solo, name),
                StripControl::SoloSafe => switch(port.solo_safe, name),
                StripControl::Analyze => switch(port.analyze, name),
                StripControl::Record => switch(port.record, name),
                StripControl::Tap => tap_reading(target, port.meter, name),
                // Trim and polarity sit at the head of a capture strip, and an
                // output has nothing ahead of its strip to correct.
                StripControl::Trim if input => trim_reading(port.trim, name),
                StripControl::Polarity { channel } if input && channel < port.kind.channels() => {
                    switch(port.polarity.inverted(channel), name)
                }
                // Only an output port can be somewhere the cue is heard.
                StripControl::Monitor if !input => switch(port.monitor, name),
                StripControl::Balance if port.kind.is_stereo() => {
                    balance_reading(port.balance, name)
                }
                _ => return None,
            };

            Some(Reading {
                channels: port.kind.channels(),
                midi: port.signal.is_midi(),
                audio: !port.signal.is_midi(),
                ..reading
            })
        }
        StripTarget::Send(bus_id, port_id) => {
            let buses = global.buses().borrow();
            let bus = buses.get(&bus_id)?;
            let ports = global.ports().borrow();
            let from = ports.get(&port_id)?;
            let name = from.name.clone();
            let send = bus.inputs.get(&port_id)?;

            let reading = match control {
                StripControl::Gain => fader_reading(send.fader, name),
                StripControl::Mute => switch(send.fader.mute, name),
                StripControl::Solo => switch(send.fader.solo, name),
                StripControl::SoloSafe => switch(send.solo_safe, name),
                StripControl::Analyze => switch(send.analyze, name),
                StripControl::Tap => tap_reading(target, send.meter, name),
                // A route is balanced across the channels it is delivered into,
                // so it is the bus that has to have two of them.
                StripControl::Balance if bus.kind.is_stereo() => {
                    balance_reading(send.balance, name)
                }
                _ => return None,
            };

            // A send is metered where it is taken from, so its meters are the
            // source port's — the same reading the strip standing for this send
            // shows, since it is the same signal on its way through.
            Some(Reading {
                channels: from.kind.channels(),
                // A send is metered where it is taken from, so what it carries
                // is the source port's answer too.
                midi: from.signal.is_midi(),
                audio: !from.signal.is_midi(),
                ..reading
            })
        }
        StripTarget::Bus(bus_id) => {
            let buses = global.buses().borrow();
            let bus = buses.get(&bus_id)?;
            let name = bus.name.clone();

            let reading = match control {
                StripControl::Gain => fader_reading(bus.fader, name),
                StripControl::Mute => switch(bus.fader.mute, name),
                StripControl::Solo => switch(bus.fader.solo, name),
                StripControl::SoloSafe => switch(bus.solo_safe, name),
                StripControl::Analyze => switch(bus.analyze, name),
                StripControl::Record => switch(bus.record, name),
                StripControl::Tap => tap_reading(target, bus.meter, name),
                StripControl::Balance if bus.kind.is_stereo() => balance_reading(bus.balance, name),
                _ => return None,
            };

            Some(Reading {
                channels: bus.kind.channels(),
                midi: bus.signal.is_midi(),
                audio: !bus.signal.is_midi(),
                ..reading
            })
        }
        StripTarget::Dca(dca_id) => {
            let dcas = global.dcas().borrow();
            let dca = dcas.get(&dca_id)?;
            let name = dca.name.clone();

            // Nothing passes through a DCA, so it has no signal to meter, to
            // analyze, to trim or to place between two channels it does not
            // have. It is a fader, a mute, a solo, and where it stands in a cue.
            let reading = match control {
                StripControl::Gain => fader_reading(dca.fader, name),
                StripControl::Mute => switch(dca.fader.mute, name),
                StripControl::Solo => switch(dca.fader.solo, name),
                StripControl::SoloSafe => switch(dca.solo_safe, name),
                _ => return None,
            };

            // One meter all the same, and it will read nothing. A DCA's fader is
            // read against it exactly as every other fader is, which is why the
            // mixer keeps the meter on a DCA strip and dims it rather than
            // dropping it: what would go with it is the scale beside the fader.
            Some(Reading {
                channels: 1,
                // Nothing passes through a DCA, so there is nothing for it to
                // carry: its meter reads nothing whichever mapping it uses.
                midi: false,
                audio: true,
                ..reading
            })
        }
        // **A route carries no control at all**, so a surface can hold no cell
        // for one: it has no fader, no mute, no solo, no analyzer and no tap
        // point, and the one thing it does have — whether it is wired — is not a
        // `StripControl`. None of its buttons is right-clickable onto a surface
        // for exactly that reason, so this is never reached from a press; it is
        // reached from a *stored* cell, which is why the honest answer is that
        // there is nothing to read rather than a defaulted zero.
        StripTarget::BusOut(..) | StripTarget::Direct(..) => None,
    }
}

/// Write one control on one strip.
///
/// The fader trio reads the other two out of the model as it writes, for the
/// reason [`ControlAddress::write`] states. Everything else is a mutator of its
/// own on [`Global`], which is where the knowledge of how a change is applied,
/// announced and sent already lives — this only chooses between them.
fn write_strip(global: &Global, target: StripTarget, control: StripControl, position: i32) {
    // **A route has no fader**, so the four controls below that name one simply
    // do not act. A surface cannot hold a cell for one either — a route is not
    // drawn with any of these buttons on it, so there is nothing to right-click
    // onto a surface in the first place — which makes this the belt to that
    // braces rather than a state anything can reach.
    let control_target = target.control();

    // Gain, mute and solo travel in one request, so whichever of the three is
    // being written needs the other two as they are *now*.
    let fader = |global: &Global| -> Option<Fader> {
        match target {
            StripTarget::Port(_, id) => Some(global.ports().borrow().get(&id)?.fader),
            StripTarget::Send(bus, port) => {
                Some(global.buses().borrow().get(&bus)?.inputs.get(&port)?.fader)
            }
            StripTarget::Bus(id) => Some(global.buses().borrow().get(&id)?.fader),
            StripTarget::Dca(id) => Some(global.dcas().borrow().get(&id)?.fader),
            StripTarget::BusOut(..) | StripTarget::Direct(..) => None,
        }
    };

    match control {
        StripControl::Gain => {
            let (Some(control_target), Some(fader)) = (control_target, fader(global)) else {
                return;
            };

            let gain = gain::to_gain(position.max(0) as u32, gain::FADER_STEPS);
            global.update_state(control_target, gain, fader.mute, fader.solo);
        }
        StripControl::Mute => {
            let (Some(control_target), Some(fader)) = (control_target, fader(global)) else {
                return;
            };

            global.update_state(control_target, fader.gain, position != 0, fader.solo);
        }
        StripControl::Solo => {
            let (Some(control_target), Some(fader)) = (control_target, fader(global)) else {
                return;
            };

            global.update_state(control_target, fader.gain, fader.mute, position != 0);
        }
        StripControl::SoloSafe => {
            if let Some(control_target) = control_target {
                global.set_solo_safe(control_target, position != 0);
            }
        }
        StripControl::Trim => {
            if let StripTarget::Port(_, id) = target {
                let knob = position.clamp(gain::TRIM_MIN, gain::TRIM_MAX);
                global.set_port_trim(id, gain::trim_to_gain(knob));
            }
        }
        StripControl::Balance => {
            let knob = position.clamp(gain::BALANCE_MIN, gain::BALANCE_MAX);
            let balance = gain::balance_to_value(knob);

            match target {
                StripTarget::Port(_, id) => global.set_port_balance(id, balance),
                StripTarget::Send(bus, port) => global.set_bus_input_balance(bus, port, balance),
                StripTarget::Bus(id) => global.set_bus_balance(id, balance),
                // Neither has one; see `read_strip`, which offers no control on
                // a route at all.
                StripTarget::Dca(_) | StripTarget::BusOut(..) | StripTarget::Direct(..) => {}
            }
        }
        StripControl::Polarity { channel } => {
            if let StripTarget::Port(_, id) = target {
                global.set_port_polarity(id, channel, position != 0);
            }
        }
        StripControl::Analyze => {
            let analyze = position != 0;

            match target {
                StripTarget::Port(_, id) => global.set_port_analyze(id, analyze),
                StripTarget::Send(bus, port) => global.set_bus_input_analyze(bus, port, analyze),
                StripTarget::Bus(id) => global.set_bus_analyze(id, analyze),
                StripTarget::Dca(_) | StripTarget::BusOut(..) | StripTarget::Direct(..) => {}
            }
        }
        StripControl::Record => {
            // A send and a DCA have no `TrackTarget`, which is the same answer
            // `read_strip` gives by not offering this control on either.
            if let Some(track) = target.track() {
                global.set_strip_record(track, position != 0);
            }
        }
        StripControl::Tap => {
            let points = tap_points(target);

            let Some(&meter) = points.get(position.clamp(0, i32::MAX) as usize) else {
                return;
            };

            match target {
                StripTarget::Port(_, id) => global.set_port_meter(id, meter),
                StripTarget::Send(bus, port) => global.set_bus_input_meter(bus, port, meter),
                StripTarget::Bus(id) => global.set_bus_meter(id, meter),
                StripTarget::Dca(_) | StripTarget::BusOut(..) | StripTarget::Direct(..) => {}
            }
        }
        StripControl::Monitor => {
            if let StripTarget::Port(_, id) = target {
                global.set_port_monitor(id, position != 0);
            }
        }
    }
}

/// What one control *is*, in the three lengths the application asks for it.
///
/// **A cell has to say what it holds.** A strip says it by where a control
/// stands — a knob at the head of the strip under a name band is that strip's
/// trim, and nothing else it could be — where a surface is a grid of squares
/// somebody arranged, and two of them borrowed from one strip read as the same
/// control drawn twice. So a borrowed control carries its own name, and it is
/// the mixer's: the caption under a knob on a surface is the caption under the
/// same knob on the strip it came from.
///
/// One function for all three because they are one answer at different lengths,
/// and a control named in three places is a control that comes to be called
/// three things.
pub(crate) struct Named {
    /// The few characters a knob prints under its dial — `TRIM`, `BAL`,
    /// `FADER` — which is exactly what the mixer's own knobs print. `None` for
    /// a control no knob is drawn for, where the cell falls back to the reading.
    pub(crate) caption: Option<AttrValue>,
    /// A word for it, which heads a menu about it and titles the knob.
    pub(crate) name: AttrValue,
    /// The sentence saying what it does and what moving it costs.
    ///
    /// Carried *behind* a menu's heading rather than across it: a popover is
    /// sized by what is in it, and a sentence explaining a row of buttons is
    /// several times wider than the buttons. See [`crate::ui::ContextMenu`]'s
    /// `help`.
    pub(crate) hint: AttrValue,
}

/// What a control is called. See [`Named`].
///
/// The words are the ones already on the strip wherever the strip has one —
/// `strip-mute`, `config-monitor`, `strip-polarity-title` — because a second key
/// saying *Mute* is a second key that can be translated differently, which is
/// the argument [`Control`] holds its `l10n` under. Only the controls the strip
/// names with a sentence rather than a word needed one of their own.
pub(crate) fn named(address: ControlAddress, look: &Reading, l10n: &L10n) -> Named {
    let (target, control) = match address {
        ControlAddress::Strip {
            strip: target,
            control,
        } => (target, control),
        // A parameter is named by the plugin that declares it, and there is one
        // name: the dial prints it, the menu is headed by it. What differs per
        // plugin is the *range*, which is why the descriptor is resolved live —
        // see [`ControlAddress::Param`].
        ControlAddress::Param { .. } => {
            let name = AttrValue::from(look.label.clone());

            return Named {
                caption: Some(name.clone()),
                name,
                hint: l10n.text("control-param-hint"),
            };
        }
        // Named the way a parameter is — out of the reading rather than out of
        // the string table — so the word is spelled once, where the control is
        // read. See [`global_label`].
        ControlAddress::Global { control } => {
            let name = AttrValue::from(look.label.clone());

            return Named {
                caption: Some(name.clone()),
                name,
                hint: l10n.text(match control {
                    api::GlobalControl::MidiPanic => "control-midi-panic-hint",
                }),
            };
        }
    };

    let (caption, name, hint) = match control {
        StripControl::Gain => (
            Some("strip-chain-fader"),
            "control-gain",
            "strip-chain-fader-hint",
        ),
        StripControl::Mute => (Some("strip-mute-label"), "strip-mute", "control-mute-hint"),
        StripControl::Solo => (Some("strip-solo-label"), "strip-solo", "control-solo-hint"),
        StripControl::SoloSafe => (None, "config-solo-safe", "config-solo-safe-hint"),
        StripControl::Trim => (Some("strip-trim-label"), "control-trim", "strip-trim"),
        StripControl::Balance => (
            Some("strip-balance-label"),
            "control-balance",
            "strip-balance",
        ),
        StripControl::Analyze => (None, "control-analyze", "strip-analyze"),
        StripControl::Tap => (None, "control-tap", "control-tap-hint"),
        StripControl::Monitor => (None, "config-monitor", "config-monitor-hint"),
        StripControl::Record => (
            Some("strip-record-label"),
            "control-record",
            "control-record-hint",
        ),
        // The one control that is per channel, so it is the one whose name has
        // to say which. The channel is named the way the strip's own buttons
        // name it (`channel_name`), or a menu and the button it was taken from
        // would call one channel two things.
        StripControl::Polarity { channel } => {
            let channel = channel_name(look.channels, channel, l10n);

            return Named {
                caption: None,
                name: AttrValue::from(
                    l10n.msg("control-polarity", &args([("channel", &*channel)])),
                ),
                hint: l10n.text("control-polarity-hint"),
            };
        }
    };

    // A route reads the far end's level, so a tap on one says what *travels*
    // rather than where the meter is read — two questions the strip is careful
    // to keep apart, and a menu that borrowed the meter's wording would put them
    // back together.
    let hint = match (control, target) {
        (StripControl::Tap, ControlStrip::Send { .. }) => "control-source-tap-hint",
        _ => hint,
    };

    Named {
        caption: caption.map(|key| l10n.text(key)),
        name: l10n.text(name),
        hint: l10n.text(hint),
    }
}

/// What one channel of a strip is called.
///
/// Lifted out of the strip's polarity buttons so a control borrowed onto a
/// surface is about the same channel by the same word. A layout wider than a
/// pair has no side to name, so it is numbered instead — from one, because that
/// is how the rest of the application counts channels to a reader.
pub(crate) fn channel_name(channels: usize, channel: usize, l10n: &L10n) -> AttrValue {
    if channels > 2 {
        return AttrValue::from(
            l10n.msg("strip-polarity-channel-n", &args([("index", channel + 1)])),
        );
    }

    l10n.text(match (channels, channel) {
        (1, _) => "strip-polarity-channel-mono",
        (2, 0) => "strip-polarity-channel-left",
        (2, 1) => "strip-polarity-channel-right",
        _ => "strip-polarity-channel-n",
    })
}

/// How one control is drawn: the class the stylesheet tints from, what the
/// button is called, and what stands inside it. See [`face`].
struct Face {
    class: &'static str,
    title: AttrValue,
    body: Html,
}

/// The strip's own drawing of one control.
///
/// One answer for both surfaces, which is the whole claim a control surface
/// makes: a mute on a surface and the mute on the strip it was taken from are
/// one control, not two pictures of one value. Drawn any other way there are two
/// drawings to keep in step, and the pair drift — which is the argument [`Block`]
/// itself was lifted out of [`crate::components::Strip`] under, and the reason
/// the tints it is drawn with moved out of the mixer's stylesheet with it.
///
/// The *purpose class* is what is shared and the `data-test` is not: a class is
/// a styling decision, where a test name is a promise to a browser test. So a
/// cell is still `control-toggle` to whatever finds it, and is tinted as the
/// mute it is.
fn face(address: ControlAddress, look: &Reading, l10n: &L10n) -> Face {
    /// The value and nothing else, for a control livemix draws no button of its
    /// own for anywhere: every plugin parameter, and anything a stored cell from
    /// some other build has asked to be pressed that this build sweeps.
    fn value(look: &Reading) -> Face {
        Face {
            class: "control-plain",
            title: AttrValue::from(look.label.clone()),
            body: html! { <span class="control-value">{&look.text}</span> },
        }
    }

    /// A glyph on a block, which is what nine of the strip's ten buttons are.
    fn glyph(class: &'static str, title: AttrValue, icon: &'static str) -> Face {
        Face {
            class,
            title,
            body: html! { <span class={classes!("icon", icon)} /> },
        }
    }

    let ControlAddress::Strip {
        strip: target,
        control,
    } = address
    else {
        return value(look);
    };

    // **The title is the control's own hint, not a word beside it.** A button on
    // a surface is a square with a glyph on it and nothing around it saying what
    // strip it came from or what pressing it costs — which is the whole of what
    // the strip supplies by standing it in a column under a name band. See
    // [`Named`].
    let title = named(address, look, l10n).hint;

    match control {
        StripControl::Mute => Face {
            class: "mute",
            title,
            body: html! { {l10n.text("strip-mute-label")} },
        },
        StripControl::Solo => Face {
            class: "solo",
            title,
            body: html! { {l10n.text("strip-solo-label")} },
        },
        StripControl::SoloSafe => glyph(
            "solo-safe",
            title,
            if look.on { "lock-closed" } else { "lock-open" },
        ),
        StripControl::Analyze => glyph("analyze", title, "chart-bar"),
        StripControl::Record => glyph("record", title, "record-circle"),
        StripControl::Monitor => glyph(
            "monitor",
            title,
            if look.on {
                "speaker-wave"
            } else {
                "speaker-x-mark"
            },
        ),
        // The glyph is the state here rather than a colour saying it twice: a
        // circle with a line through it against one with a level row of dots.
        StripControl::Polarity { .. } => glyph(
            "polarity",
            title,
            if look.on {
                "minus-circle"
            } else {
                "ellipsis-horizontal-circle"
            },
        ),
        // The tap glyph *is* the answer: the same strip drawn four ways, with
        // the caret where the point is. So the button says where it reads
        // without being pressed, exactly as it does on a strip — which is the
        // one control here whose picture depends on what it is worth, and the
        // reason this is resolved against the points rather than against the
        // reading's text.
        StripControl::Tap => Face {
            class: "meter-tap",
            title,
            body: match tap_points(strip_target(target)).get(look.position.max(0) as usize) {
                Some(&insertion) => tap_glyph(insertion),
                None => html! { <span class="control-value">{&look.text}</span> },
            },
        },
        // Swept rather than pressed, so no strip anywhere has a button for one.
        // Only a cell stored by a build offering more than `widgets` does can ask
        // for this, and what it gets is the reading.
        StripControl::Gain | StripControl::Trim | StripControl::Balance => value(look),
    }
}

/// The meters beside a borrowed control, in one run to its right.
///
/// The meters are the *strip's*, not the control's: what is being read is the
/// signal the control sits on. A strip nothing passes through keeps them and
/// dims them, for the reason the mixer does — a fader is read by how far up its
/// own meter the bar is, and the scale goes with the meter.
///
/// **The same run the mixer draws**, down to the mono strip's single wide bar;
/// see `components::Strip` for why they are all on one side. A surface cell and
/// a strip are two drawings of one control, and a meter that stood somewhere
/// else on one of them would be the pair disagreeing about what a channel is.
fn meters(target: StripTarget, channels: usize, midi: bool, audio: bool) -> Html {
    let dim = classes!((!target.signal()).then_some("unavailable"));

    // **The run decides which bars there are**, the same shape the mixer strip
    // draws: a flag that recoloured the one bar reads identically while a
    // channel is one thing or the other, and has nowhere to put the second when
    // a channel carries both. See `Strip`'s own run for the whole argument.
    html! {
        <meters class={classes!((channels < 2).then_some("mono"))}>
            if audio {
                { for (0..channels.max(1)).map(|channel| html! {
                    <Meter
                        sample_source={target.sample()}
                        {channel}
                        midi=false
                        class={dim.clone()} />
                }) }
            }

            if midi {
                <Meter
                    sample_source={target.sample()}
                    channel={0usize}
                    midi=true
                    class={dim.clone()} />
            }
        </meters>
    }
}

/// One borrowed control, drawn on a surface that is not its own.
///
/// Three props, for the reason [`crate::components::Strip`] has three: a cell is
/// *told* which control it is and how it is drawn, and reads everything else out
/// of the model against that. Being handed the value instead would mean the
/// surface knowing, per cell, what that control means and how to write it — two
/// places knowing what a mute is, which is the drift `StripTarget` exists to
/// have ended.
pub(crate) struct Control {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What the buttons are called, and the two of them whose whole label is a
    /// word — a mute's `M` and a solo's `S`, which are the strip's own strings
    /// rather than a second pair that could be translated differently.
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    _plugins: Listener<Change<ChainHost>>,
    _midi_learn: Listener<()>,
    /// Whether livemix is waiting for a control surface to move, aimed here.
    ///
    /// The cell is the only feedback there is while armed, on purpose: a modal
    /// would cover the mixer, and what somebody needs to see is *which* control
    /// is waiting, which is a thing only the control can say.
    learning: bool,
    /// Everything `view` draws, compared against the model to decide a redraw.
    /// Everything, for the reason `Strip::Look` states: a value read straight
    /// out of the model at render time is one this comparison cannot see.
    look: Option<Reading>,
    /// The position under the hand, which is ahead of the model for the whole of
    /// a drag. See [`Knob`].
    knob: Knob<i32>,
    presses: Presses,
}

pub(crate) enum ControlMsg {
    /// The model moved, somewhere this cell might be reading from.
    Changed,
    /// A position this cell has been moved to.
    Set(i32),
    /// Flip whatever this control switches. Carries what it is *on* rather than
    /// what it would set, so the callback is built once and never rebuilt.
    Toggle,
    /// Step to the next place, wrapping. What a button does to a tap point or a
    /// choice, which are places rather than a travel.
    Step,
    SetGlobal(Global),
    SetL10n(L10n),
}

/// The presses, built in `create` so a render never rebuilds them.
struct Presses {
    set: Callback<i32>,
    toggle: Callback<MouseEvent>,
    step: Callback<MouseEvent>,
}

impl Presses {
    fn new(link: &html::Scope<Control>) -> Self {
        Self {
            set: link.callback(ControlMsg::Set),
            toggle: link.callback(|_: MouseEvent| ControlMsg::Toggle),
            step: link.callback(|_: MouseEvent| ControlMsg::Step),
        }
    }
}

#[derive(Properties, Clone, Copy, PartialEq)]
pub(crate) struct ControlProps {
    /// Which control this is. Everything else is read against it.
    pub(crate) address: ControlAddress,
    /// What it is drawn as, already resolved by the caller against the cell's
    /// override and the address's default — so this never has to ask what it
    /// would otherwise be.
    pub(crate) widget: Widget,
    /// Whether it can be worked. A surface being *arranged* renders every cell
    /// inert, which is what stops a press being both a fader move and a cell
    /// move at once.
    #[prop_or_default]
    pub(crate) disabled: bool,
}

impl Component for Control {
    type Message = ControlMsg;
    type Properties = ControlProps;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) = link
            .context::<Global>(link.callback(ControlMsg::SetGlobal))
            .expect_throw("missing global");

        let (l10n, _l10n_handle) = link
            .context::<L10n>(link.callback(ControlMsg::SetL10n))
            .expect_throw("missing l10n");

        let address = ctx.props().address;

        // Filtered by the address *before* anything is read. A bus's notice
        // fires for every send feeding it, so a surface whose every cell rereads
        // on every notice is the same twenty-four-rereads-per-tick a strip
        // already avoids this way.
        let _ports = global.on_ports(link.batch_callback(move |change| {
            address.watches_port(change).then_some(ControlMsg::Changed)
        }));

        let _buses = global.on_buses(link.batch_callback(move |change| {
            address.watches_bus(change).then_some(ControlMsg::Changed)
        }));

        let _dcas = global.on_dcas(link.batch_callback(move |change| {
            address.watches_dca(change).then_some(ControlMsg::Changed)
        }));

        let _plugins = global.on_plugins(link.batch_callback(move |change| {
            address
                .watches_plugins(change)
                .then_some(ControlMsg::Changed)
        }));

        // Unfiltered, unlike the four above: one control at a time is armed, so
        // this fires twice a gesture at most, and there is nothing to filter
        // against without comparing the token this cell would have to build.
        let _midi_learn = global.on_midi_learn(link.callback(|()| ControlMsg::Changed));

        let learning = learning(&global, address);
        let look = address.read(&global);
        let knob = Knob::new(look.as_ref().map_or(0, |r| r.position));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _ports,
            _buses,
            _dcas,
            _plugins,
            _midi_learn,
            learning,
            look,
            knob,
            presses: Presses::new(link),
        }
    }

    /// Both halves, and the second is easy to forget: what this draws depends on
    /// the model *and* on what it has been told to draw. Answering only from the
    /// model leaves a cell whose widget has been changed still drawn the old way
    /// until something unrelated happens to render it — the same "button does
    /// nothing" as everywhere else, one layer down.
    fn changed(&mut self, ctx: &Context<Self>, old: &ControlProps) -> bool {
        let moved = self.reread(ctx);
        moved || ctx.props() != old
    }

    fn update(&mut self, ctx: &Context<Self>, msg: ControlMsg) -> bool {
        let address = ctx.props().address;

        match msg {
            ControlMsg::Changed => self.reread(ctx),
            ControlMsg::SetGlobal(global) => {
                self.global = global;
                self.reread(ctx)
            }
            ControlMsg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            ControlMsg::Set(position) => {
                let Some(look) = &self.look else {
                    return false;
                };

                let position = position.clamp(look.min, look.max);

                if !self.knob.set(position) {
                    return false;
                }

                address.write(&self.global, position);
                true
            }
            // Read back out of the model rather than off the `Reading` this cell
            // was drawn with: what a control said when it was drawn may not be
            // true by the time it is pressed.
            ControlMsg::Toggle => {
                let Some(look) = address.read(&self.global) else {
                    return false;
                };

                address.write(&self.global, i32::from(!look.on));
                false
            }
            ControlMsg::Step => {
                let Some(look) = address.read(&self.global) else {
                    return false;
                };

                let next = if look.position >= look.max {
                    look.min
                } else {
                    look.position + 1
                };

                address.write(&self.global, next);
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let address = props.address;

        // A cell outliving what it names says so rather than drawing a defaulted
        // zero: a fader sitting at unity for a port that is gone is a lie a
        // fader is happy to tell. The token is the label, because it is the one
        // thing still known about the control, and it is what the menu would
        // copy for a bug report.
        let Some(look) = &self.look else {
            return html! {
                <cell class="control control-missing" data-test="control-missing">
                    <span class="control-label">{address.to_string()}</span>
                </cell>
            };
        };

        let presses = &self.presses;

        let body = match props.widget {
            // The fader and the meters it is read against, which is the group a
            // strip draws and not a fader on its own: a fader is read by how far
            // up its own meter the bar is, so one drawn without it is a fader
            // that cannot be read. A cell asked for a meter *alone* is the same
            // group with the fader left out — which is a reading, and the one
            // thing on a surface that is not a control.
            Widget::Fader => {
                let slider = html! {
                    <Slider
                        value={self.knob.get()}
                        min={look.min}
                        max={look.max}
                        detent={look.detent}
                        // Whether the travel is marked in decibels is the same
                        // question as whether the reading is printed in them, so
                        // it is asked once: a plugin's parameter is on its
                        // descriptor's own steps and has no scale to name.
                        scale={match look.readout {
                            Some(Readout::Gain) => Scale::Fader,
                            _ => Scale::Plain,
                        }}
                        notch={address.notch()}
                        disabled={props.disabled}
                        address={Some(address)}
                        title={look.text.clone()}
                        onchange={presses.set.clone()} />
                };

                match address.strip() {
                    Some(target) => html! {
                        <controls class="control-fader">
                            {slider}
                            {meters(target, look.channels, look.midi, look.audio)}
                        </controls>
                    },
                    // A plugin's parameter is inside a chain rather than on a
                    // strip, so there is no signal of its own to read it against.
                    None => html! {
                        <controls class="control-fader">{slider}</controls>
                    },
                }
            }
            // A control with no travel to print cannot be a dial, so it falls
            // back to the bare reading. `widgets` never offers this, so only a
            // cell stored by another build can arrive here.
            Widget::Knob => match look.readout {
                Some(readout) => {
                    // **The same caption the mixer prints, under the same dial.**
                    // The value was here, which read as the only thing the cell
                    // said about itself — a trim, a balance and a fader borrowed
                    // from one strip were three knobs over three numbers, with
                    // the strip's name above each and nothing anywhere saying
                    // which was which. The reading has its own place already
                    // (`.rotary-bubble`, and the hover title), where the caption
                    // had none. A control with no caption of its own keeps the
                    // reading rather than going bare.
                    let named = named(address, look, &self.l10n);
                    let caption = named
                        .caption
                        .unwrap_or_else(|| AttrValue::from(look.text.clone()));

                    html! {
                        <Rotary
                            value={self.knob.get()}
                            min={look.min}
                            max={look.max}
                            detent={look.detent}
                            label={caption}
                            name={named.name}
                            {readout}
                            step={address.notch().coarse()}
                            disabled={props.disabled}
                            // A cell is a size somebody chose on purpose, which
                            // is the one place a knob is given a box rather than
                            // being one; see `Rotary`'s `fill`. It is the same
                            // thing `.control-fader` says for the fader.
                            fill={true}
                            address={Some(address)}
                            onchange={presses.set.clone()} />
                    }
                }
                None => readout_of(look),
            },
            // The strip's own button, tint, glyph and all. See [`face`].
            Widget::Toggle => {
                let face = face(address, look, &self.l10n);

                Block::new(face.class, "control-toggle", face.title)
                    .body(face.body)
                    .pressed(look.on)
                    .unavailable(props.disabled)
                    .address(address, &self.global)
                    .onclick(presses.toggle.clone())
                    .render()
            }
            Widget::Button => {
                let face = face(address, look, &self.l10n);

                Block::new(face.class, "control-step", face.title)
                    .body(face.body)
                    .unavailable(props.disabled)
                    .address(address, &self.global)
                    .onclick(presses.step.clone())
                    .render()
            }
            Widget::Readout => readout_of(look),
            // A control with no strip behind it has nothing to meter, which is
            // why `widgets` offers this only to a fader.
            Widget::Meter => match address.strip() {
                Some(target) => html! {
                    <controls class="control-fader">
                        {meters(target, look.channels, look.midi, look.audio)}
                    </controls>
                },
                None => Html::default(),
            },
        };

        html! {
            // On the cell as well as on whatever is drawn inside it. The widgets
            // that are *readings* — a bare readout, a meter — carry nothing of
            // their own to walk up from, so without this a cell drawn as one
            // could not be right-clicked, and the menu that would change it back
            // to something else is reached by right-clicking it.
            <cell
                class={classes!("control", self.learning.then_some("learning"))}
                data-test="control"
                data-learning={self.learning.then(|| "true".to_string())}
                data-widget={props.widget.name()}
                data-control={address.to_string()}
            >
                <span class="control-label">{&look.label}</span>
                {body}
            </cell>
        }
    }
}

impl Control {
    /// Re-read the model, reporting whether anything this cell draws has moved.
    ///
    /// The position is *offered* to the knob rather than assigned: a value of
    /// ours coming back is the model catching up, and anything else arriving
    /// mid-drag is somewhere the control has already been.
    fn reread(&mut self, ctx: &Context<Self>) -> bool {
        let address = ctx.props().address;
        let look = address.read(&self.global);

        let mut moved = match &look {
            Some(look) => self.knob.offer(look.position),
            None => false,
        };

        let learning = learning(&self.global, address);

        if self.learning != learning {
            self.learning = learning;
            moved = true;
        }

        if self.look == look {
            return moved;
        }

        self.look = look;
        true
    }
}

/// Whether what livemix is waiting to learn is this control.
fn learning(global: &Global, address: ControlAddress) -> bool {
    *global.midi_learn().borrow() == Some(address)
}

/// What a control of the desk is called.
///
/// Not out of the string table, which is the arrangement a plugin parameter is
/// already on and for the same reason: the name goes into a [`Reading`], and a
/// reading is taken where there is no localizer to hand. One word, spelled here,
/// so the cell label and the menu heading cannot come to disagree.
pub(crate) fn global_label(control: api::GlobalControl) -> &'static str {
    match control {
        api::GlobalControl::MidiPanic => "Panic",
    }
}

/// The value, and nothing else.
fn readout_of(look: &Reading) -> Html {
    html! { <readout class="control-readout">{&look.text}</readout> }
}

#[cfg(test)]
mod tests {
    use api::{BusId, ChainHost, DcaId, Direction, PluginId, PluginKind, PortId};

    use super::{ControlAddress, ControlAddressExt, ControlStrip, StripControl, Widget};

    /// **Every parameter a shipped plugin declares is a key an address can
    /// name.** A descriptor key is parsed as a [`api::ConfigKey`] — the same
    /// path type this project already stores a plugin setting under — so a
    /// plugin declaring a key that is not a `ConfigField` is a row that cannot
    /// be right-clicked and a parameter that cannot be learned. That is
    /// tolerable for a plugin loaded later and would be a bug in a shipped one,
    /// so this is where it is caught.
    #[test]
    fn every_shipped_parameter_key_is_an_address() {
        assert!("nonesuch".parse::<api::ConfigKey>().is_err());

        for &kind in PluginKind::ALL {
            for p in dsp::descriptor(kind).params {
                let key = p
                    .key
                    .parse::<api::ConfigKey>()
                    .unwrap_or_else(|_| panic!("{kind:?} declares {}, which is not a key", p.key));

                assert!(key.matches(p.key));
            }
        }
    }

    /// [`ControlAddress::unit`] answers from the descriptor tables rather than
    /// from the model, taking the first plugin that spells a key — which is only
    /// safe while every plugin sharing a key agrees what kind of thing it is. A
    /// `mix` that was a percentage on the reverb and a switch on something else
    /// would put the wrong sort of control on the surface, and it would be right
    /// half the time, which is the worst way for it to be wrong.
    #[test]
    fn a_shared_parameter_key_means_one_kind_of_thing() {
        let mut seen: Vec<(&'static str, dsp::Unit)> = Vec::new();

        for &kind in PluginKind::ALL {
            for p in dsp::descriptor(kind).params {
                match seen.iter().find(|(key, _)| *key == p.key) {
                    Some((key, unit)) => assert_eq!(
                        *unit, p.unit,
                        "{key} is one kind of thing on one plugin and another on {kind:?}"
                    ),
                    None => seen.push((p.key, p.unit)),
                }
            }
        }
    }

    /// A widget name round trips, and one this build has never heard of answers
    /// `None` so the cell falls back to its default rather than disappearing.
    #[test]
    fn a_widget_name_round_trips() {
        for widget in Widget::ALL {
            assert_eq!(Widget::from_name(widget.name()), Some(widget));
        }

        assert_eq!(Widget::from_name("holograph"), None);
    }

    /// Whatever a control is drawn as, it must be something the control can
    /// actually do — and its default has to be on its own list, or the menu
    /// would open with nothing lit.
    #[test]
    fn a_default_widget_is_one_the_control_offers() {
        let key: api::ConfigKey = "mix".parse().expect("every build has a reverb");

        let strips = [
            ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(1),
            },
            ControlStrip::Port {
                direction: Direction::Output,
                port: PortId::new(2),
            },
            ControlStrip::Send {
                bus: BusId::new(1),
                port: PortId::new(1),
            },
            ControlStrip::Bus { bus: BusId::new(1) },
            ControlStrip::Dca { dca: DcaId::new(1) },
        ];

        let controls = [
            StripControl::Gain,
            StripControl::Mute,
            StripControl::Solo,
            StripControl::SoloSafe,
            StripControl::Trim,
            StripControl::Balance,
            StripControl::Polarity { channel: 0 },
            StripControl::Analyze,
            StripControl::Record,
            StripControl::Tap,
            StripControl::Monitor,
        ];

        let addresses = strips
            .into_iter()
            .flat_map(|target| {
                controls
                    .into_iter()
                    .map(move |control| ControlAddress::Strip {
                        strip: target,
                        control,
                    })
            })
            .chain([ControlAddress::Param {
                host: ChainHost::Port { id: PortId::new(1) },
                plugin: PluginId::new(1),
                key,
            }]);

        for address in addresses {
            let default = address.default_widget();

            assert!(
                address.widgets().contains(&default),
                "{address} defaults to {} it does not offer",
                default.name()
            );
        }
    }
}
