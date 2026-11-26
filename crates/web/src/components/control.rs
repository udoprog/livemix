//! Naming one control, wherever in the mixer it lives, and reading it back.

use api::{
    BusId, ChainHost, ControlAddress, ControlStrip, DcaId, Direction, Insertion, MeterTaps,
    PluginKind, PortId, StripControl, TrackControl,
};
use dsp::Unit;

use yew::prelude::*;

use crate::class;
use crate::components::{
    Block, Choice, Face as SelectFace, Fader, Meter, Readout, Rotary, Scale, Select, Slider,
    StripTarget, dca_carries, tap_glyph,
};
use crate::ctx::link_ctx;
use crate::gain;
use crate::knob::Knob;
use crate::l10n::{Phrases, args};
use crate::param;
use crate::state::{self, Change, Global, Listener};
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

/// How many places a choice may hold and still be worth a press. A button
/// cycles, so the last place costs a press for every place before it: six
/// waveforms is a ride nobody counts, and the seventeen a MIDI channel holds -
/// omni and the sixteen channels - is sixteen presses to the last of them. A
/// longer choice is drawn as a menu instead.
const CYCLED_PLACES: usize = 8;

/// What a control is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Widget {
    Fader,
    Slider,
    Knob,
    Toggle,
    Button,
    Menu,
    Readout,
    Meter,
}

impl Widget {
    /// Every widget, in the order a menu offers them.
    pub(crate) const ALL: [Widget; 8] = [
        Widget::Fader,
        Widget::Slider,
        Widget::Knob,
        Widget::Toggle,
        Widget::Button,
        Widget::Menu,
        Widget::Readout,
        Widget::Meter,
    ];

    /// The word this widget is stored and drawn under.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Widget::Fader => "fader",
            Widget::Slider => "slider",
            Widget::Knob => "knob",
            Widget::Toggle => "toggle",
            Widget::Button => "button",
            Widget::Menu => "menu",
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

    /// How many squares of a surface one of these is worth when it lands. A
    /// fader is ridden along its height and a slider along its width, so each
    /// asks for a square more in the direction it is read: one square of either
    /// is a throw too short to set or to read.
    pub(crate) fn span(self) -> (usize, usize) {
        match self {
            Widget::Fader => (1, 2),
            Widget::Slider => (2, 1),
            Widget::Knob
            | Widget::Toggle
            | Widget::Button
            | Widget::Menu
            | Widget::Readout
            | Widget::Meter => (1, 1),
        }
    }
}

/// Everything the browser does with an address that the server has no use for.
pub(crate) trait ControlAddressExt {
    /// Read everything a cell drawing this control needs, or `None` when what it
    /// names is not there — a port removed, a plugin deleted, or a control its
    /// strip does not carry (a DCA has no trim, an input has no monitor).
    ///
    /// `l10n` is wanted because [`Reading::label`] is always a word a person
    /// reads, and an effect names itself with a message key.
    fn read(self, global: &Global, l10n: &Phrases) -> Option<Reading>;

    /// Move it, in the same integer steps [`Self::read`] answers with.
    fn write(self, global: &Global, position: i32);

    /// What this control wears when the cell holding it says nothing.
    fn default_widget(self) -> Widget;

    /// The widgets this control can honestly wear, which is what the menu
    /// offers.
    fn widgets(self) -> &'static [Widget];

    /// The places this control names, in the order it steps through them, or
    /// `None` for a control whose travel has no names to list. What
    /// [`Widget::Menu`] offers.
    fn places(self) -> Option<&'static [&'static str]>;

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
    fn read(self, global: &Global, l10n: &Phrases) -> Option<Reading> {
        match self {
            ControlAddress::Strip { strip, control } => read_strip(global, strip.into(), control),
            ControlAddress::Global { control } => {
                let label = l10n.text(global_label(control)).to_string();

                let on = match control {
                    api::GlobalControl::MidiPanic | api::GlobalControl::Rewind => false,
                    api::GlobalControl::Play => global.transport().borrow().transport.playing,
                    api::GlobalControl::Stop => !global.transport().borrow().transport.playing,
                    api::GlobalControl::Record => global.transport().borrow().transport.armed,
                    api::GlobalControl::ReturnOnStop => global.tracks_config().return_on_stop,
                };

                Some(switch(on, label))
            }
            ControlAddress::Track { track, control } => {
                let tracks = global.tracks().borrow();
                let held = tracks.get(&track)?;
                let label = held.name.clone();

                Some(match control {
                    TrackControl::Arm => switch(held.armed, label),
                    TrackControl::Mute => switch(held.muted, label),
                    TrackControl::Solo => switch(held.soloed, label),
                    TrackControl::Gain => Reading {
                        position: gain::from_gain(held.gain, gain::FADER_STEPS) as i32,
                        min: 0,
                        max: gain::FADER_MAX as i32,
                        detent: gain::UNARY as i32,
                        text: format!("{} dB", gain::to_db(held.gain)),
                        on: !held.muted,
                        label,
                        channels: 0,
                        midi: false,
                        audio: false,
                        readout: None,
                    },
                })
            }
            ControlAddress::Plugin {
                host,
                plugin: plugin_id,
                control: api::PluginControl::Enabled,
            } => {
                let plugins = global.plugins().borrow();
                let plugin = plugins.chain(host).iter().find(|p| p.id == plugin_id)?;

                Some(switch(plugin.enabled, plugin.title(l10n).to_string()))
            }
            ControlAddress::Route { route } => {
                let on = crate::components::routing::route_on(global, route)?;
                Some(switch(
                    on,
                    crate::components::routing::route_label(global, l10n, route),
                ))
            }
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
                    detent: param::position_of(desc, desc.default_f32()),
                    text: param::format_value(desc, value),
                    on: plugin.is_on(desc),
                    label: param::label_of(&key.to_string()),
                    channels: 0,
                    midi: false,
                    audio: false,
                    readout: Some(Readout::Param(desc)),
                })
            }
        }
    }

    /// Move it, in the same integer steps [`Self::read`] answers with, so a
    /// widget never converts a unit. Every conversion stays in [`crate::gain`]
    /// and [`crate::param`] with this as their only caller here.
    fn write(self, global: &Global, position: i32) {
        match self {
            ControlAddress::Strip { strip, control } => {
                write_strip(global, strip.into(), control, position)
            }
            ControlAddress::Global { control } => write_global(global, control, position),
            ControlAddress::Param {
                host,
                plugin: plugin_id,
                key,
            } => {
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

                let value = param::setting_at(desc, position);
                global.set_plugin_setting(host, plugin_id, desc.key, desc.encode_setting(value));
            }
            ControlAddress::Track { track, control } => {
                let Some(held) = global
                    .tracks()
                    .borrow()
                    .get(&track)
                    .map(|t| (t.gain, t.muted, t.soloed))
                else {
                    return;
                };

                let (gain, muted, soloed) = held;
                let on = position != 0;

                match control {
                    TrackControl::Arm => global.set_track_arm(track, on),
                    TrackControl::Mute => global.set_track_state(track, gain, on, soloed),
                    TrackControl::Solo => global.set_track_state(track, gain, muted, on),
                    TrackControl::Gain => {
                        let knob = position.clamp(0, gain::FADER_MAX as i32) as u32;
                        let moved = gain::to_gain(knob, gain::FADER_STEPS);
                        global.set_track_state(track, moved, muted, soloed)
                    }
                }
            }
            ControlAddress::Plugin {
                host,
                plugin,
                control: api::PluginControl::Enabled,
            } => global.set_plugin_enabled(host, plugin, position != 0),
            ControlAddress::Route { route } => {
                _ = crate::components::routing::write_route(global, route, position != 0);
            }
        }
    }

    /// What this control wears when the cell holding it says nothing.
    fn default_widget(self) -> Widget {
        match self {
            ControlAddress::Strip { strip: _, control } => match control {
                StripControl::Gain => Widget::Fader,
                StripControl::Trim | StripControl::OutputGain | StripControl::Balance => {
                    Widget::Knob
                }
                StripControl::Tap => Widget::Button,
                StripControl::Mute
                | StripControl::Solo
                | StripControl::Polarity { .. }
                | StripControl::Analyze
                | StripControl::Record
                | StripControl::Monitor => Widget::Toggle,
            },
            ControlAddress::Global {
                control: api::GlobalControl::MidiPanic | api::GlobalControl::Rewind,
            } => Widget::Button,
            ControlAddress::Global { control: _ } => Widget::Toggle,
            ControlAddress::Track {
                track: _,
                control: TrackControl::Gain,
            } => Widget::Knob,
            ControlAddress::Track { .. }
            | ControlAddress::Plugin { .. }
            | ControlAddress::Route { .. } => Widget::Toggle,
            ControlAddress::Param { .. } => match self.unit() {
                Some(Unit::Bool) => Widget::Toggle,
                Some(Unit::Choice(names)) => match names.len() > CYCLED_PLACES {
                    true => Widget::Menu,
                    false => Widget::Button,
                },
                _ => Widget::Knob,
            },
        }
    }

    /// The widgets this control can honestly wear, which is what the menu
    /// offers. A switch has no travel for a fader to sweep, and a fader is not a
    /// thing to be pressed, so neither is on the other's list.
    fn widgets(self) -> &'static [Widget] {
        const SWEEPING: &[Widget] = &[
            Widget::Fader,
            Widget::Slider,
            Widget::Knob,
            Widget::Readout,
            Widget::Meter,
        ];
        const SWEEPING_DRY: &[Widget] =
            &[Widget::Fader, Widget::Slider, Widget::Knob, Widget::Readout];
        const SWITCHING: &[Widget] = &[Widget::Toggle, Widget::Button, Widget::Readout];
        const STEPPING: &[Widget] = &[
            Widget::Button,
            Widget::Slider,
            Widget::Knob,
            Widget::Readout,
        ];
        /// Places with names rather than a travel, so no dial: a pointer aimed
        /// at "Pre-fader + FX" says less than the words already do.
        const NAMED: &[Widget] = &[Widget::Button, Widget::Readout];
        /// The same, where the places are listed rather than ridden through.
        /// The menu leads whatever the length, and the button stays on the list
        /// for anyone who would rather press a short choice along.
        const PICKING: &[Widget] = &[Widget::Menu, Widget::Button, Widget::Readout];
        /// A press with nothing to report back, so there is one honest way to
        /// draw it and the menu offers no choice at all.
        const PRESSING: &[Widget] = &[Widget::Button];

        match self {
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
            ControlAddress::Global {
                control: api::GlobalControl::MidiPanic | api::GlobalControl::Rewind,
            } => PRESSING,
            ControlAddress::Global { control: _ } => SWITCHING,
            ControlAddress::Track {
                track: _,
                control: TrackControl::Gain,
            } => SWEEPING_DRY,
            ControlAddress::Track { .. }
            | ControlAddress::Plugin { .. }
            | ControlAddress::Route { .. } => SWITCHING,
            ControlAddress::Param { .. } => match self.unit() {
                Some(Unit::Bool) => SWITCHING,
                Some(Unit::Choice(_)) => PICKING,
                Some(Unit::Count | Unit::Semitones) => STEPPING,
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
            ControlAddress::Track {
                track: _,
                control: TrackControl::Gain,
            } => FINE_NOTCH,
            ControlAddress::Strip { .. }
            | ControlAddress::Global { control: _ }
            | ControlAddress::Track { .. }
            | ControlAddress::Plugin { .. }
            | ControlAddress::Route { .. } => STEP_NOTCH,
            ControlAddress::Param { .. } => match self.unit() {
                Some(Unit::Bool | Unit::Choice(_) | Unit::Count | Unit::Semitones) => STEP_NOTCH,
                _ => FINE_NOTCH,
            },
        }
    }

    /// The places this control names, which is a parameter's choices and
    /// nothing else: every other control is either a travel or a switch.
    fn places(self) -> Option<&'static [&'static str]> {
        match self.unit() {
            Some(Unit::Choice(names)) => Some(names),
            _ => None,
        }
    }

    /// The strip this control sits on, when it sits on one. What the meter
    /// beside a fader reads, and what a cell's tint is taken from.
    fn strip(self) -> Option<StripTarget> {
        match self {
            ControlAddress::Strip { strip, control: _ } => Some(strip.into()),
            ControlAddress::Param { .. }
            | ControlAddress::Plugin { .. }
            | ControlAddress::Track { .. }
            | ControlAddress::Route { .. }
            | ControlAddress::Global { control: _ } => None,
        }
    }

    /// The descriptor behind a parameter address, resolved against whichever
    /// plugin kind can carry that key.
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
            }
            | ControlAddress::Plugin {
                host: ChainHost::Port { id: host },
                ..
            } => host == id,
            ControlAddress::Route { route } => route_ports(route).contains(&id),
            ControlAddress::Param { .. }
            | ControlAddress::Plugin { .. }
            | ControlAddress::Track { .. }
            | ControlAddress::Global { control: _ } => false,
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
            }
            | ControlAddress::Plugin {
                host: ChainHost::Bus { id: host },
                ..
            } => host == id,
            ControlAddress::Route { route } => route_buses(route).contains(&id),
            ControlAddress::Param { .. }
            | ControlAddress::Plugin { .. }
            | ControlAddress::Track { .. }
            | ControlAddress::Global { control: _ } => false,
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

    /// Whether a change to one chain is one this control draws from. A strip's
    /// own controls are not in its chain, so what watches a chain is what is
    /// *in* one: a parameter, an effect's power switch, and the two crossings
    /// that name an effect.
    fn watches_plugins(self, change: Change<ChainHost>) -> bool {
        let mine = match self {
            ControlAddress::Param { host, .. } | ControlAddress::Plugin { host, .. } => host,
            ControlAddress::Route {
                route:
                    api::RouteAddress::Key { host, .. }
                    | api::RouteAddress::Tap { host, .. }
                    | api::RouteAddress::Chain { host, .. }
                    | api::RouteAddress::Feed { host, .. },
            } => host,
            _ => return false,
        };

        let Change::One(host) = change else {
            return true;
        };

        mine == host
    }
}

/// This desk's own ports one crossing names, of which there are at most two.
fn route_ports(route: api::RouteAddress) -> Vec<PortId> {
    match route {
        api::RouteAddress::Send { port, .. }
        | api::RouteAddress::Deliver { port, .. }
        | api::RouteAddress::Link { port, .. } => vec![port],
        api::RouteAddress::Direct { source, port, .. } => vec![source, port],
        api::RouteAddress::Key { host, port, .. } => match host {
            ChainHost::Port { id } => vec![id, port],
            ChainHost::Bus { .. } => vec![port],
        },
        api::RouteAddress::Tap { host, target, .. } => {
            let mut ports = Vec::new();

            if let ChainHost::Port { id } = host {
                ports.push(id);
            }

            ports.extend(target.port());
            ports
        }
        api::RouteAddress::Chain { host, .. } | api::RouteAddress::Feed { host, .. } => {
            match host {
                ChainHost::Port { id } => vec![id],
                ChainHost::Bus { .. } => Vec::new(),
            }
        }
    }
}

/// The buses one crossing names. See [`route_ports`].
fn route_buses(route: api::RouteAddress) -> Vec<BusId> {
    match route {
        api::RouteAddress::Send { bus, .. } | api::RouteAddress::Deliver { bus, .. } => vec![bus],
        api::RouteAddress::Key { host, .. }
        | api::RouteAddress::Chain { host, .. }
        | api::RouteAddress::Feed { host, .. } => match host {
            ChainHost::Bus { id } => vec![id],
            ChainHost::Port { .. } => Vec::new(),
        },
        api::RouteAddress::Tap { host, target, .. } => {
            let mut buses = Vec::new();

            if let ChainHost::Bus { id } = host {
                buses.push(id);
            }

            buses.extend(target.bus());
            buses
        }
        api::RouteAddress::Direct { .. } | api::RouteAddress::Link { .. } => Vec::new(),
    }
}

/// What one control is worth right now, and everything a widget needs to draw
/// it. See [`ControlAddress::read`] for why it is one value.
///
/// `midi` and `audio` say which meter bands there are, and they follow what the
/// channel is *configured* to carry, exactly as `strip::Look` answers it: a MIDI
/// band where MIDI is enabled, an audio band where there is an audio layout, and
/// no setting for either. So a band on a surface neither appears nor vanishes as
/// routing changes. A DCA's width, arrangement and desktop configuration do not
/// describe a signal. Its meter bands come from `dca_carries`, which sums what
/// its targets are set up to carry.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Reading {
    pub(crate) position: i32,
    pub(crate) min: i32,
    pub(crate) max: i32,
    pub(crate) detent: i32,
    pub(crate) text: String,
    pub(crate) on: bool,
    pub(crate) label: String,
    pub(crate) channels: usize,
    pub(crate) midi: bool,
    pub(crate) audio: bool,
    pub(crate) readout: Option<Readout>,
}

/// A boolean control's reading, said once for the eight of them.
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

fn fader_reading(fader: state::Fader, label: String) -> Reading {
    let position = gain::from_gain(fader.gain, gain::FADER_STEPS) as i32;

    Reading {
        position,
        min: 0,
        max: gain::FADER_MAX as i32,
        detent: gain::UNARY as i32,
        text: format!("{} dB", gain::to_db(fader.gain)),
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

/// The same knob the input trim wears, reading an output port's gain: the two
/// share a travel, so they share the arithmetic that places the pointer.
fn output_gain_reading(output_gain: f32, label: String) -> Reading {
    trim_reading(output_gain, label)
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

/// Where a strip taps its signal, as the slot the control sits at and the words
/// that stand beside it. Both are read off the point the strip itself puts the
/// meter at rather than off the meter as stored, since a strip does not offer
/// every insertion there is: the sentinel is on no strip's list, and a strip
/// with no chains to sit around offers neither of the points that name one. An
/// insertion off the list would otherwise fall to the first slot while the
/// words went on naming the tap it was asked about, drawing one tap and saying
/// another.
fn tap_reading(target: StripTarget, meter: Insertion, label: String) -> Reading {
    let points = target.tap_points();
    let meter = target.tap_point(meter);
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
        readout: None,
    }
}

/// Read one control off one strip.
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
                StripControl::Analyze => switch(port.analyze, name),
                StripControl::Record => switch(port.record, name),
                StripControl::Tap => tap_reading(target, port.meter.primary(), name),
                StripControl::Trim if input => trim_reading(port.trim, name),
                StripControl::OutputGain if !input => output_gain_reading(port.output_gain, name),
                StripControl::Polarity { channel } if input && channel < port.kind.channels() => {
                    switch(port.polarity.inverted(channel), name)
                }
                StripControl::Monitor if !input => switch(port.monitor, name),
                StripControl::Balance if port.kind.is_stereo() => {
                    balance_reading(port.balance, name)
                }
                _ => return None,
            };

            let carries = port.capabilities();

            Some(Reading {
                channels: port.kind.channels(),
                midi: carries.events,
                audio: carries.audio,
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
                StripControl::Analyze => switch(send.analyze, name),
                StripControl::Tap => tap_reading(target, send.meter, name),
                StripControl::Balance if bus.kind.is_stereo() => {
                    balance_reading(send.balance, name)
                }
                _ => return None,
            };

            let carries = from.capabilities();

            Some(Reading {
                channels: from.kind.channels(),
                midi: carries.events,
                audio: carries.audio,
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
                StripControl::Analyze => switch(bus.analyze, name),
                StripControl::Record => switch(bus.record, name),
                StripControl::Tap => tap_reading(target, bus.meter.primary(), name),
                StripControl::Balance if bus.kind.is_stereo() => balance_reading(bus.balance, name),
                _ => return None,
            };

            let carries = bus.capabilities();

            Some(Reading {
                channels: bus.kind.channels(),
                midi: carries.events,
                audio: carries.audio,
                ..reading
            })
        }
        StripTarget::Dca(dca_id) => {
            let dcas = global.dcas().borrow();
            let dca = dcas.get(&dca_id)?;
            let name = dca.name.clone();

            let reading = match control {
                StripControl::Gain => fader_reading(dca.fader, name),
                StripControl::Mute => switch(dca.fader.mute, name),
                StripControl::Solo => switch(dca.fader.solo, name),
                _ => return None,
            };

            Some(Reading {
                channels: 1,
                midi: false,
                audio: dca_carries(global, dca).audio,
                ..reading
            })
        }
        StripTarget::BusOut(..) | StripTarget::Direct(..) => None,
    }
}

/// Write one control on one strip.
fn write_strip(global: &Global, target: StripTarget, control: StripControl, position: i32) {
    let control_target = target.control();

    let fader = |global: &Global| -> Option<state::Fader> {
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
        StripControl::Trim => {
            if let StripTarget::Port(_, id) = target {
                let knob = position.clamp(gain::TRIM_MIN, gain::TRIM_MAX);
                global.set_port_trim(id, gain::trim_to_gain(knob));
            }
        }
        StripControl::OutputGain => {
            if let StripTarget::Port(_, id) = target {
                let knob = position.clamp(gain::TRIM_MIN, gain::TRIM_MAX);
                global.set_port_output_gain(id, gain::trim_to_gain(knob));
            }
        }
        StripControl::Balance => {
            let knob = position.clamp(gain::BALANCE_MIN, gain::BALANCE_MAX);
            let balance = gain::balance_to_value(knob);

            match target {
                StripTarget::Port(_, id) => global.set_port_balance(id, balance),
                StripTarget::Send(bus, port) => global.set_bus_input_balance(bus, port, balance),
                StripTarget::Bus(id) => global.set_bus_balance(id, balance),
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
            if let Some(track) = target.track() {
                global.set_strip_record(track, position != 0);
            }
        }
        StripControl::Tap => {
            let points = target.tap_points();

            let Some(&meter) = points.get(position.clamp(0, i32::MAX) as usize) else {
                return;
            };

            match target {
                StripTarget::Port(_, id) => global.set_port_meter(id, MeterTaps::single(meter)),
                StripTarget::Send(bus, port) => global.set_bus_input_meter(bus, port, meter),
                StripTarget::Bus(id) => global.set_bus_meter(id, MeterTaps::single(meter)),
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
pub(crate) struct Named {
    pub(crate) caption: Option<AttrValue>,
    pub(crate) name: AttrValue,
    pub(crate) hint: AttrValue,
}

/// What a control is called. See [`Named`].
pub(crate) fn named(address: ControlAddress, look: &Reading, l10n: &Phrases) -> Named {
    let (target, control) = match address {
        ControlAddress::Strip {
            strip: target,
            control,
        } => (target, control),
        ControlAddress::Param { .. } => {
            let name = AttrValue::from(look.label.clone());

            return Named {
                caption: Some(name.clone()),
                name,
                hint: l10n.text("control-param-hint").into(),
            };
        }
        ControlAddress::Global { control } => {
            let name = AttrValue::from(look.label.clone());

            return Named {
                caption: Some(name.clone()),
                name,
                hint: l10n.text(global_hint(control)).into(),
            };
        }
        ControlAddress::Track { track: _, control } => {
            let key = match control {
                api::TrackControl::Arm => "control-track-arm",
                api::TrackControl::Mute => "control-track-mute",
                api::TrackControl::Solo => "control-track-solo",
                api::TrackControl::Gain => "control-track-gain",
            };

            return Named {
                caption: Some(l10n.text(key).into()),
                name: l10n
                    .msg(
                        "control-subject",
                        &args([
                            ("control", l10n.text(key).to_string()),
                            ("strip", look.label.clone()),
                        ]),
                    )
                    .into(),
                hint: l10n.text("control-track-hint").into(),
            };
        }
        ControlAddress::Plugin {
            control: api::PluginControl::Enabled,
            ..
        } => {
            return Named {
                caption: Some(l10n.text("control-effect-enabled").into()),
                name: l10n
                    .msg(
                        "control-subject",
                        &args([
                            ("control", l10n.text("control-effect-enabled").to_string()),
                            ("strip", look.label.clone()),
                        ]),
                    )
                    .into(),
                hint: l10n.text("control-effect-enabled-hint").into(),
            };
        }
        ControlAddress::Route { .. } => {
            let name = AttrValue::from(look.label.clone());

            return Named {
                caption: Some(l10n.text("control-crossing").into()),
                name,
                hint: l10n.text("control-crossing-hint").into(),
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
        StripControl::Trim => (Some("strip-trim-label"), "control-trim", "strip-trim"),
        StripControl::OutputGain => (
            Some("strip-output-gain-label"),
            "control-output-gain",
            "strip-output-gain",
        ),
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
        StripControl::Polarity { channel } => {
            let channel = channel_name(look.channels, channel, l10n);

            return Named {
                caption: None,
                name: AttrValue::from(
                    l10n.msg("control-polarity", &args([("channel", &*channel)])),
                ),
                hint: l10n.text("control-polarity-hint").into(),
            };
        }
    };

    let hint = match (control, target) {
        (StripControl::Tap, ControlStrip::Send { .. }) => "control-source-tap-hint",
        _ => hint,
    };

    Named {
        caption: caption.map(|key| l10n.text(key).into()),
        name: l10n.text(name).into(),
        hint: l10n.text(hint).into(),
    }
}

/// What one channel of a strip is called.
pub(crate) fn channel_name(channels: usize, channel: usize, l10n: &Phrases) -> AttrValue {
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
    .into()
}

/// The same channel, as short as a switch's own label can hold rather than as
/// the sentence [`channel_name`] reads at length.
pub(crate) fn channel_short_name(channels: usize, channel: usize, l10n: &Phrases) -> AttrValue {
    if channels > 2 {
        return AttrValue::from(l10n.msg(
            "strip-polarity-channel-n-short",
            &args([("index", channel + 1)]),
        ));
    }

    l10n.text(match (channels, channel) {
        (1, _) => "strip-polarity-channel-mono-short",
        (2, 0) => "strip-polarity-channel-left-short",
        (2, 1) => "strip-polarity-channel-right-short",
        _ => "strip-polarity-channel-n-short",
    })
    .into()
}

/// How one control is drawn: the class the stylesheet tints from, what the
/// button is called, and what stands inside it. See [`face`].
struct Face {
    class: &'static str,
    title: AttrValue,
    body: Html,
}

/// The strip's own drawing of one control.
fn face(address: ControlAddress, look: &Reading, l10n: &Phrases) -> Face {
    /// The value and nothing else, for a control livemix draws no button of its
    /// own for anywhere: every plugin parameter, and anything a stored cell from
    /// some other build has asked to be pressed that this build sweeps.
    fn value(look: &Reading) -> Face {
        Face {
            class: class::CONTROL_PLAIN,
            title: AttrValue::from(look.label.clone()),
            body: html! { <span class={class::CONTROL_VALUE}>{&look.text}</span> },
        }
    }

    /// A glyph on a block, which is what nine of the strip's ten buttons are.
    fn glyph(class: &'static str, title: AttrValue, icon: &'static str) -> Face {
        Face {
            class,
            title,
            body: html! { <icon name={icon} /> },
        }
    }

    let ControlAddress::Strip {
        strip: target,
        control,
    } = address
    else {
        return value(look);
    };

    let title = named(address, look, l10n).hint;

    match control {
        StripControl::Mute => Face {
            class: class::MUTE,
            title,
            body: html! { {l10n.text("strip-mute-label")} },
        },
        StripControl::Solo => Face {
            class: class::SOLO,
            title,
            body: html! { {l10n.text("strip-solo-label")} },
        },
        StripControl::Analyze => glyph(class::ANALYZE, title, "chart-bar"),
        StripControl::Record => glyph(class::RECORD, title, "record-circle"),
        StripControl::Monitor => glyph(
            class::MONITOR,
            title,
            if look.on {
                "speaker-wave"
            } else {
                "speaker-x-mark"
            },
        ),
        StripControl::Polarity { .. } => glyph(
            class::POLARITY,
            title,
            if look.on {
                "minus-circle"
            } else {
                "ellipsis-horizontal-circle"
            },
        ),
        StripControl::Tap => Face {
            class: class::METER_TAP,
            title,
            body: match StripTarget::from(target)
                .tap_points()
                .get(look.position.max(0) as usize)
            {
                Some(&insertion) => tap_glyph(insertion),
                None => html! { <span class={class::CONTROL_VALUE}>{&look.text}</span> },
            },
        },
        StripControl::Gain
        | StripControl::Trim
        | StripControl::OutputGain
        | StripControl::Balance => value(look),
    }
}

/// The meters beside a borrowed control, in one run to its right.
fn meters(target: StripTarget, channels: usize, midi: bool, audio: bool, l10n: &Phrases) -> Html {
    let dim = classes!((!target.signal()).then_some(class::UNAVAILABLE));

    let why = (!target.signal()).then(|| AttrValue::from(l10n.text("control-dca-unmetered")));

    html! {
        <meters class={classes!((channels < 2).then_some(class::MONO))}>
            if audio {
                { for (0..channels.max(1)).map(|channel| html! {
                    <Meter
                        sample_source={target.sample()}
                        {channel}
                        midi=false
                        title={why.clone()}
                        class={dim.clone()} />
                }) }
            }

            if midi {
                <Meter
                    sample_source={target.sample()}
                    channel={0usize}
                    midi=true
                    title={why.clone()}
                    class={dim.clone()} />
            }
        </meters>
    }
}

/// One borrowed control, drawn on a surface that is not its own.
pub(crate) struct Control {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    _plugins: Listener<Change<ChainHost>>,
    _midi_learn: Listener<()>,
    learning: bool,
    look: Option<Reading>,
    knob: Knob<i32>,
    presses: Presses,
}

pub(crate) enum ControlMsg {
    Changed,
    Set(i32),
    Toggle,
    Step,
    SetGlobal(Global),
    SetL10n(Phrases),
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

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ControlProps {
    pub(crate) address: ControlAddress,
    pub(crate) widget: Widget,
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// Why this control is greyed. A borrowed control is greyed by the surface
    /// it stands on rather than by anything it knows, so the reason travels
    /// with the flag that greys it.
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
}

impl Component for Control {
    type Message = ControlMsg;
    type Properties = ControlProps;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(ControlMsg::SetGlobal));

        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(link, link.callback(ControlMsg::SetL10n));

        let address = ctx.props().address;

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

        let _midi_learn = global.on_midi_learn(link.callback(|()| ControlMsg::Changed));

        let learning = learning(&global, address);
        let look = address.read(&global, &l10n);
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
            ControlMsg::Toggle => {
                let Some(look) = address.read(&self.global, &self.l10n) else {
                    return false;
                };

                address.write(&self.global, i32::from(!look.on));
                false
            }
            ControlMsg::Step => {
                let Some(look) = address.read(&self.global, &self.l10n) else {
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

        let Some(look) = &self.look else {
            return html! {
                <cell class={classes!(class::CONTROL, class::CONTROL_MISSING)} data-test="control-missing">
                    <span class={class::CONTROL_LABEL}>{address.to_string()}</span>
                </cell>
            };
        };

        let presses = &self.presses;

        let reading = |text: &str| match &props.title {
            Some(why) => why.clone(),
            None => AttrValue::from(text.to_owned()),
        };

        let body = match props.widget {
            Widget::Fader => {
                let slider = html! {
                    <Fader
                        value={self.knob.get()}
                        min={look.min}
                        max={look.max}
                        detent={look.detent}
                        scale={match look.readout {
                            Some(Readout::Gain) => Scale::Fader,
                            _ => Scale::Plain,
                        }}
                        notch={address.notch()}
                        disabled={props.disabled}
                        address={Some(address)}
                        title={reading(&look.text)}
                        onchange={presses.set.clone()} />
                };

                match address.strip() {
                    Some(target) => html! {
                        <controls class={class::CONTROL_FADER}>
                            {slider}
                            {meters(target, look.channels, look.midi, look.audio, &self.l10n)}
                        </controls>
                    },
                    None => html! {
                        <controls class={class::CONTROL_FADER}>{slider}</controls>
                    },
                }
            }
            Widget::Slider => html! {
                <>
                    <controls class={class::CONTROL_SLIDER}>
                        <Slider
                            value={self.knob.get()}
                            min={look.min}
                            max={look.max}
                            detent={look.detent}
                            notch={address.notch()}
                            disabled={props.disabled}
                            address={Some(address)}
                            title={reading(&look.text)}
                            reading={AttrValue::from(look.text.clone())}
                            onchange={presses.set.clone()} />
                    </controls>
                    {readout_of(look)}
                </>
            },
            Widget::Knob => match look.readout {
                Some(readout) => {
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
                            title={props.title.clone()}
                            fill={true}
                            address={Some(address)}
                            onchange={presses.set.clone()} />
                    }
                }
                None => readout_of(look),
            },
            Widget::Toggle => {
                let face = face(address, look, &self.l10n);

                Block::new(face.class, "control-toggle", reading(&face.title))
                    .body(face.body)
                    .pressed(look.on)
                    .unavailable(props.disabled)
                    .address(address, &self.global)
                    .onclick(presses.toggle.clone())
                    .render()
            }
            Widget::Button => {
                let face = face(address, look, &self.l10n);

                Block::new(face.class, "control-step", reading(&face.title))
                    .body(face.body)
                    .unavailable(props.disabled)
                    .address(address, &self.global)
                    .onclick(presses.step.clone())
                    .render()
            }
            Widget::Menu => match address.places() {
                Some(names) => {
                    let options = names
                        .iter()
                        .enumerate()
                        .map(|(place, name)| {
                            Choice::new(place as i32, AttrValue::from(*name)).key(*name)
                        })
                        .collect::<Vec<_>>();

                    let title = reading(&look.label);
                    let text = look.text.clone();
                    let global = self.global.clone();

                    let button = Callback::from(move |face: SelectFace| {
                        Block::new(class::CONTROL_PLAIN, "control-select", title.clone())
                            .body(html! { <span class={class::CONTROL_VALUE}>{&text}</span> })
                            .active(face.open)
                            .unavailable(face.disabled)
                            .anchor(face.anchor)
                            .onclick(face.onclick)
                            .address(address, &global)
                            .render()
                    });

                    html! {
                        <Select<i32>
                            soft=false
                            current={look.position}
                            {options}
                            {button}
                            prompt={AttrValue::from(look.label.clone())}
                            disabled={props.disabled}
                            address={Some(address)}
                            onchange={presses.set.clone()} />
                    }
                }
                None => readout_of(look),
            },
            Widget::Readout => readout_of(look),
            Widget::Meter => match address.strip() {
                Some(target) => html! {
                    <controls class={class::CONTROL_FADER}>
                        {meters(target, look.channels, look.midi, look.audio, &self.l10n)}
                    </controls>
                },
                None => Html::default(),
            },
        };

        html! {
            <cell
                class={classes!(class::CONTROL, self.learning.then_some(class::LEARNING))}
                data-test="control"
                data-learning={self.learning.then(|| "true".to_string())}
                data-widget={props.widget.name()}
                data-control={address.to_string()}
            >
                <span class={class::CONTROL_LABEL}>{&look.label}</span>
                {body}
            </cell>
        }
    }
}

impl Control {
    /// Re-read the model, reporting whether anything this cell draws has moved.
    fn reread(&mut self, ctx: &Context<Self>) -> bool {
        let address = ctx.props().address;
        let look = address.read(&self.global, &self.l10n);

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

/// **Work a control of the desk itself.** The browser's half of
/// `SharedState::apply_global`, and it has to reach the same place: a mapping
/// and a press on the toolbar are one decision made against two copies.
fn write_global(global: &Global, control: api::GlobalControl, position: i32) {
    let on = position != 0;

    match control {
        api::GlobalControl::MidiPanic => {
            if on {
                global.midi_panic();
            }
        }
        api::GlobalControl::Play => {
            if on {
                global.set_transport(api::TransportCommand::Play);
            }
        }
        api::GlobalControl::Stop => {
            if on {
                global.set_transport(api::TransportCommand::Stop);
            }
        }
        api::GlobalControl::Rewind => {
            if on {
                global.set_transport(api::TransportCommand::Seek { position: 0 });
            }
        }
        api::GlobalControl::Record => {
            if global.transport().borrow().transport.armed != on {
                global.set_transport(api::TransportCommand::Record);
            }
        }
        api::GlobalControl::ReturnOnStop => {
            let mut config = global.tracks_config();

            if config.return_on_stop == on {
                return;
            }

            config.return_on_stop = on;

            if let Some(payload) = config.encode() {
                global.set_config(api::TracksConfig::KEY, payload, api::TracksConfig::SCOPE);
            }
        }
    }
}

/// The message a control of the desk is named by. A key rather than the word
/// itself: it becomes [`Reading::label`], which is read straight off a surface
/// cell, so it has to be a word in the language the surface is in.
pub(crate) fn global_label(control: api::GlobalControl) -> &'static str {
    match control {
        api::GlobalControl::MidiPanic => "control-midi-panic",
        api::GlobalControl::Play => "control-play",
        api::GlobalControl::Stop => "control-stop",
        api::GlobalControl::Record => "control-transport-record",
        api::GlobalControl::Rewind => "control-rewind",
        api::GlobalControl::ReturnOnStop => "control-return-on-stop",
    }
}

/// The hint behind a desk control's name; see [`global_label`], which answers
/// with a key from the same family.
fn global_hint(control: api::GlobalControl) -> &'static str {
    match control {
        api::GlobalControl::MidiPanic => "control-midi-panic-hint",
        api::GlobalControl::Play => "control-play-hint",
        api::GlobalControl::Stop => "control-stop-hint",
        api::GlobalControl::Record => "control-transport-record-hint",
        api::GlobalControl::Rewind => "control-rewind-hint",
        api::GlobalControl::ReturnOnStop => "control-return-on-stop-hint",
    }
}

/// The value, and nothing else.
fn readout_of(look: &Reading) -> Html {
    html! { <readout class={class::CONTROL_READOUT}>{&look.text}</readout> }
}

#[cfg(test)]
mod tests {
    use api::{BusId, ChainHost, DcaId, Direction, Insertion, PluginId, PluginKind, PortId};

    use crate::components::Flow;

    use crate::l10n::Locale;

    use super::{
        ControlAddress, ControlAddressExt, ControlStrip, StripControl, StripTarget, Widget,
        global_hint, global_label, tap_reading,
    };

    /// **Both halves of a desk control's words exist.** The sweep pairs the
    /// catalog against the keys the sources spell, and these two are built by a
    /// match rather than spelled at a call, so a variant added to
    /// [`api::GlobalControl`] without a line in the catalog would reach a
    /// surface cell as its own key instead. Asserted over every variant, since
    /// the point is the one the sweep cannot make.
    #[test]
    fn every_desk_control_is_named_and_explained() {
        let l10n = crate::l10n::phrases(Locale::EN_US);

        for control in api::GlobalControl::ALL {
            for key in [global_label(control), global_hint(control)] {
                assert!(
                    l10n.try_text(key).is_some(),
                    "{control:?} names {key}, which is missing"
                );
            }
        }
    }

    /// **A tap's slot and its words are one fact rather than two.** The slot is
    /// where the control draws and the words are what is read beside it, and a
    /// meter the strip does not offer -- the never-written sentinel, or an FX
    /// point on a strip that has no chains to sit around -- used to fall to the
    /// first slot while keeping the words of the tap it was asked about. Stated
    /// as the one equation, since two separate facts about where the sentinel
    /// lands are what drifted apart in the first place.
    #[test]
    fn a_tap_is_drawn_at_the_point_it_names() {
        let targets = [
            StripTarget::Port(Direction::Input, PortId::new(1)),
            StripTarget::Port(Direction::Output, PortId::new(2)),
            StripTarget::Send(BusId::new(1), PortId::new(1)),
            StripTarget::Bus(BusId::new(1)),
            StripTarget::Dca(DcaId::new(1)),
            StripTarget::BusOut(BusId::new(1), PortId::new(2), Flow::Sends),
            StripTarget::Direct(PortId::new(1), PortId::new(2), Flow::Receives),
        ];

        for target in targets {
            for meter in Insertion::ALL.into_iter().chain([Insertion::Unknown]) {
                let look = tap_reading(target, meter, String::new());
                let slot = target.tap_points()[look.position as usize];

                assert_eq!(
                    slot.label(),
                    look.text,
                    "{target:?} draws {meter:?} at {slot:?} and calls it {}",
                    look.text
                );
            }
        }
    }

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

    /// **A choice is pressed round while that is a short ride, and picked from
    /// a menu once it is not.** Six waveforms are five presses at worst; the
    /// seventeen channels a synthesizer listens on are sixteen. Either way the
    /// menu is on the list, so a short choice can still be given one.
    #[test]
    fn a_long_choice_is_drawn_as_a_menu_and_a_short_one_as_a_button() {
        fn param(key: &str) -> ControlAddress {
            ControlAddress::Param {
                host: ChainHost::Port { id: PortId::new(1) },
                plugin: PluginId::new(1),
                key: key.parse().expect("every build has a synthesizer"),
            }
        }

        let channel = param("midi-channel");
        let waveform = param("waveform");

        assert_eq!(channel.places().map(<[&str]>::len), Some(17));
        assert_eq!(waveform.places().map(<[&str]>::len), Some(6));

        assert_eq!(channel.default_widget(), Widget::Menu);
        assert_eq!(waveform.default_widget(), Widget::Button);

        assert!(channel.widgets().contains(&Widget::Menu));
        assert!(waveform.widgets().contains(&Widget::Menu));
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
