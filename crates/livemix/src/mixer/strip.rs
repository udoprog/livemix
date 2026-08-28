//! The per-target channel strip: the gains a signal passes through, and the
//! metering and analysis taken from it.

use std::sync::Arc;

use api::{Insertion, MAX_CHANNELS, MeterLevels};

use crate::audio_math as math;
use crate::gain_smoother::GainSmoother;
use crate::meter::PeakMeter;
use crate::shared::{AtomicMeter, AtomicPolarity, AtomicSpectrum, AtomicState, AtomicValue, State};
use crate::spectrum::{SpectrumConfig, SpectrumEngine, SpectrumRing};

/// What one message shows on a MIDI meter, in `0.0..=1.0`.
pub(crate) fn event_velocity(kind: u32, data: &[u8]) -> f32 {
    /// What a message with no velocity to read shows: all of it.
    const FULL: f32 = 1.0;

    if kind != super::notes::MIDI_1_0 {
        return FULL;
    }

    let [status, rest @ ..] = data else {
        return FULL;
    };

    // Running status: a message continuing one this was not given. Read as a
    // status byte its first data byte would be a nonsense channel and kind, so
    // it is left alone exactly as `Notes::observe` leaves it.
    if *status < 0x80 {
        return FULL;
    }

    match (status & 0xf0, rest) {
        // Note-off and note-on together: the velocity byte is in the same place
        // in both, and a note-on of velocity zero is a note-off that this does
        // not have to special-case, because the arithmetic below already puts
        // it at the bottom of the scale rather than at the reserved zero.
        (0x80 | 0x90, [_, velocity, ..]) => (f32::from(velocity & 0x7f) + 1.0) / 128.0,
        _ => FULL,
    }
}

/// Gain, mute and solo for a single target, mirrored from shared state.
#[derive(Default, Clone)]
pub(crate) struct Dynamics {
    pub(crate) gain: GainSmoother,
    pub(crate) cue: GainSmoother,
    pending_gain: f32,
    pending_cue: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
    pub(crate) solo_safe: bool,
    pub(crate) control: Option<Arc<AtomicState>>,
    pub(crate) dcas: Vec<Arc<AtomicState>>,
}

/// One strip's state and every DCA riding it, resolved into the single set of
/// values the rest of the cycle reads.
struct Folded {
    gain: f32,
    cue: f32,
    mute: bool,
    solo: bool,
    solo_safe: bool,
}

impl Dynamics {
    /// The gain this fader is heading for: its own, or silence while muted.
    #[inline]
    pub(crate) fn target(gain: f32, mute: bool) -> f32 {
        if mute { 0.0 } else { gain }
    }

    /// This strip's own state, folded together with every DCA riding it: the
    /// gain to head for, and whether it counts as muted, as soloed, and as solo
    /// safe.
    #[inline]
    fn fold(&self, state: State) -> Folded {
        let mut folded = Folded {
            gain: Self::target(state.gain, state.mute),
            // The cue takes every fader in the stack at its position and none of
            // their mutes, so a strip silenced by a DCA is still findable.
            cue: state.gain,
            mute: state.mute,
            solo: state.solo,
            solo_safe: state.solo_safe,
        };

        for dca in &self.dcas {
            let d = dca.load();
            folded.gain *= Self::target(d.gain, d.mute);
            folded.cue *= d.gain;
            folded.mute |= d.mute;
            folded.solo |= d.solo;
            folded.solo_safe |= d.solo_safe;
        }

        folded
    }

    /// Pull the latest control state, without touching a smoother.
    #[inline]
    pub(crate) fn poll(&mut self) {
        let Some(control) = &self.control else {
            return;
        };

        let folded = self.fold(control.load());

        self.pending_gain = folded.gain;
        self.pending_cue = folded.cue;
        self.mute = folded.mute;
        self.solo = folded.solo;
        self.solo_safe = folded.solo_safe;
    }

    /// Whether this strip feeds the solo cue.
    #[inline]
    pub(crate) fn cued(&self) -> bool {
        self.solo || self.solo_safe
    }

    /// Advance the smoothers by the wall-clock time of a single process cycle,
    /// towards the targets [`Dynamics::poll`] established.
    #[inline]
    pub(crate) fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32, dim: f32) {
        if self.control.is_some() {
            // Folded into the fader's own target rather than applied at each
            // point the strip is delivered to, so that everything downstream
            // (routes, meters, chains) sees it without knowing solo exists, and
            // so that it *ramps* rather than stepping at a block edge.
            self.gain.set_target(self.pending_gain * dim);
            // Deliberately not dimmed: a strip that is dimmed is one that was
            // not soloed, so it never reaches the cue to begin with, and dimming
            // the cue would be wrong in the case where it somehow did.
            self.cue.set_target(self.pending_cue);
        }

        self.gain
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
        self.cue
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
    }

    /// Adopt the set of DCAs riding this strip.
    pub(crate) fn set_dcas(&mut self, dcas: &[Arc<AtomicState>]) -> bool {
        if self.dcas.len() == dcas.len()
            && self.dcas.iter().zip(dcas).all(|(a, b)| Arc::ptr_eq(a, b))
        {
            return false;
        }

        self.dcas.clear();
        self.dcas.extend(dcas.iter().cloned());
        true
    }

    /// The gain at the start and at the end of the current block, mute
    /// included.
    #[inline]
    pub(crate) fn ramp(&self) -> (f32, f32) {
        (self.gain.previous(), self.gain.current())
    }

    /// The same, for the solo cue: this fader's position with mute left out.
    #[inline]
    pub(crate) fn cue_ramp(&self) -> (f32, f32) {
        (self.cue.previous(), self.cue.current())
    }

    /// Whether this target is muted *and* has finished fading down to it.
    #[inline]
    pub(crate) fn is_muted(&self) -> bool {
        self.mute && self.gain.previous() == 0.0 && self.gain.current() == 0.0
    }

    /// Adopt the shared control handle and the state published alongside it. A
    /// freshly seen target snaps to its gain, an existing one ramps to it.
    pub(crate) fn attach(&mut self, control: &Arc<AtomicState>, state: State, snap: bool) {
        // A target seen for the first time is already muted or not; there is no
        // previous signal for a fade to be continuous with, so it starts where
        // it belongs.
        let folded = self.fold(state);

        // A strip attached mid-solo snaps to where its own fader belongs rather
        // than to where an in-place solo would leave it, and the next cycle
        // ramps it down. Snapping into a dim would be a strip appearing already
        // pulled away, with nothing to say why.
        if snap {
            self.gain.reset(folded.gain);
            self.cue.reset(folded.cue);
        } else {
            self.gain.set_target(folded.gain);
            self.cue.set_target(folded.cue);
        }

        self.control = Some(control.clone());
        self.pending_gain = folded.gain;
        self.pending_cue = folded.cue;
        self.mute = folded.mute;
        self.solo = folded.solo;
        self.solo_safe = folded.solo_safe;
    }
}

/// The input trim of a port, mirrored from shared state.
#[derive(Default, Clone)]
pub(crate) struct Trim {
    pub(crate) gain: GainSmoother,
    pub(crate) control: Option<Arc<AtomicValue>>,
}

impl Trim {
    /// Pull the latest trim and advance the smoother by one process cycle.
    #[inline]
    pub(crate) fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32) {
        if let Some(control) = &self.control {
            self.gain.set_target(control.load());
        }

        self.gain
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
    }

    /// The trim at the start and at the end of the current block.
    #[inline]
    pub(crate) fn ramp(&self) -> (f32, f32) {
        (self.gain.previous(), self.gain.current())
    }

    /// Adopt the shared trim cell and the value published alongside it. A
    /// freshly seen port snaps to its trim, an existing one ramps to it.
    pub(crate) fn attach(&mut self, control: &Arc<AtomicValue>, trim: f32, snap: bool) {
        if snap {
            self.gain.reset(trim);
        } else {
            self.gain.set_target(trim);
        }

        self.control = Some(control.clone());
    }
}

/// Which of an input port's channels are inverted, mirrored from shared state.
#[derive(Default, Clone)]
pub(crate) struct Polarity {
    signs: [GainSmoother; MAX_CHANNELS],
    control: Option<Arc<AtomicPolarity>>,
}

impl Polarity {
    /// Pull the latest polarity and advance every channel's smoother by one
    /// process cycle.
    #[inline]
    pub(crate) fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32) {
        if let Some(control) = &self.control {
            let polarity = control.load();

            for (channel, sign) in self.signs.iter_mut().enumerate() {
                sign.set_target(polarity.gain(channel));
            }
        }

        for sign in &mut self.signs {
            sign.advance_with_default_alpha(cycle_nanos, smoothing_alpha);
        }
    }

    /// The sign applied to `channel` at the start and at the end of the current
    /// block. A channel beyond what this can hold is never inverted, so it
    /// passes through untouched.
    #[inline]
    pub(crate) fn ramp(&self, channel: usize) -> (f32, f32) {
        let Some(sign) = self.signs.get(channel) else {
            return (1.0, 1.0);
        };

        (sign.previous(), sign.current())
    }

    /// Adopt the shared polarity cell and the value published alongside it. A
    /// freshly seen port snaps to its polarity, an existing one ramps to it,
    /// so a port appearing already inverted does not fade in through zero.
    pub(crate) fn attach(
        &mut self,
        control: &Arc<AtomicPolarity>,
        polarity: api::Polarity,
        snap: bool,
    ) {
        for (channel, sign) in self.signs.iter_mut().enumerate() {
            let gain = polarity.gain(channel);

            if snap {
                sign.reset(gain);
            } else {
                sign.set_target(gain);
            }
        }

        self.control = Some(control.clone());
    }
}

/// The balance of a stereo target, mirrored from shared state.
#[derive(Clone)]
pub(crate) struct Balance {
    pub(crate) value: GainSmoother,
    pub(crate) control: Option<Arc<AtomicValue>>,
}

impl Default for Balance {
    #[inline]
    fn default() -> Self {
        Self {
            value: GainSmoother::new(0.0),
            control: None,
        }
    }
}

impl Balance {
    /// Pull the latest balance and advance the smoother by one process cycle.
    #[inline]
    pub(crate) fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32) {
        if let Some(control) = &self.control {
            self.value.set_target(control.load());
        }

        self.value
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
    }

    /// The gain this balance applies to `channel` at the start and at the end of
    /// the current block. A signal narrower than a stereo pair has no sides to
    /// balance, so it passes through untouched.
    #[inline]
    pub(crate) fn ramp(&self, channel: usize, channels: usize) -> (f32, f32) {
        if channels < 2 {
            return (1.0, 1.0);
        }

        (
            api::balance_gain(self.value.previous(), channel),
            api::balance_gain(self.value.current(), channel),
        )
    }

    /// Adopt the shared balance cell and the value published alongside it. A
    /// freshly seen target snaps to its balance, an existing one ramps to it.
    pub(crate) fn attach(&mut self, control: &Arc<AtomicValue>, balance: f32, snap: bool) {
        if snap {
            self.value.reset(balance);
        } else {
            self.value.set_target(balance);
        }

        self.control = Some(control.clone());
    }
}

/// One filter bank, at one point in the signal flow.
#[derive(Default, Clone)]
pub(crate) struct SpectrumTap {
    pub(crate) rings: [SpectrumRing; MAX_CHANNELS],
    pub(crate) channels: usize,
    pub(crate) idle_channels: usize,
    pub(crate) idling: bool,
    pub(crate) cell: Option<Arc<AtomicSpectrum>>,
}

/// Peak metering and optional frequency-domain analysis of a single signal.
#[derive(Default, Clone)]
pub(crate) struct Analysis {
    pub(crate) meters: [PeakMeter; MAX_CHANNELS],
    pub(crate) midi: PeakMeter,
    pub(crate) meter_cell: Option<Arc<AtomicMeter>>,
    pub(crate) insertion: Insertion,
    pub(crate) configured: bool,
    pub(crate) channels: usize,
    pub(crate) taps: [Option<SpectrumTap>; Insertion::TAPS],
    pub(crate) cells: Option<[Arc<AtomicSpectrum>; Insertion::TAPS]>,
}

impl SpectrumTap {
    /// A bank publishing to `cell`, with its storage provisioned before the
    /// process callback can reach it.
    pub(crate) fn new(cell: Option<Arc<AtomicSpectrum>>) -> Self {
        let mut tap = Self {
            cell,
            ..Self::default()
        };

        tap.reserve();
        tap
    }

    /// Provision this bank's storage before the process callback can reach it.
    fn reserve(&mut self) {
        for ring in &mut self.rings {
            ring.reserve();
        }
    }

    /// Forget what this bank was fed last cycle, without touching its filters.
    #[inline]
    pub(crate) fn begin_cycle(&mut self) {
        self.channels = 0;
        self.idling = false;
    }

    /// Fold one channel of a block into this bank, scaled as it accumulates.
    pub(crate) fn feed(
        &mut self,
        channel: usize,
        block: &[f32],
        scale: f32,
        config: &SpectrumConfig,
    ) {
        let Some(ring) = self.rings.get_mut(channel) else {
            return;
        };

        if scale == 1.0 {
            ring.push(block, config);
        } else {
            ring.push_scaled(block, scale, config);
        }

        self.channels = self.channels.max(channel + 1);
        self.idle_channels = self.idle_channels.max(channel + 1);
    }

    /// Advance this bank over a cycle that fed it nothing. See
    /// [`Analysis::idle`].
    pub(crate) fn idle(&mut self, duration: usize, config: &SpectrumConfig) {
        if self.channels != 0 || self.idle_channels == 0 {
            return;
        }

        for channel in 0..self.idle_channels.min(MAX_CHANNELS) {
            let Some(ring) = self.rings.get_mut(channel) else {
                break;
            };

            ring.push_silence(duration, config);
        }

        self.channels = self.idle_channels;
        self.idling = true;
    }

    /// Publish every channel that has advanced by a full hop. See
    /// [`Analysis::compute`].
    pub(crate) fn compute(&mut self, engine: &mut SpectrumEngine) {
        let mut ready = 0;

        for channel in 0..self.channels.min(MAX_CHANNELS) {
            let Some(ring) = self.rings.get_mut(channel) else {
                break;
            };

            if !ring.take_ready() {
                break;
            }

            engine.analyze(ring, channel);
            ready = channel + 1;
        }

        if ready == 0 {
            return;
        }

        if let Some(cell) = &self.cell {
            cell.store(engine.mags(ready), ready, engine.bands());
        }

        // A bank that has been running down to silence has now published a
        // frame at the floor. There is nothing below it to decay to, so it
        // stops being advanced until real audio reaches it again.
        if self.idling && self.rings.iter().take(ready).all(SpectrumRing::is_silent) {
            self.idle_channels = 0;
        }
    }
}

impl Analysis {
    /// Establish exactly which points are wanted, allocating a bank for each and
    /// dropping the banks for points nothing asks for any more.
    pub(crate) fn set_taps(&mut self, wanted: [bool; Insertion::TAPS]) {
        // The strip's own toggle reads where its meter does, and is a want like
        // any other rather than a case of its own.
        let mut wanted = wanted;

        if self.configured {
            wanted[self.insertion.tap_index()] = true;
        }

        for (index, (tap, wanted)) in self.taps.iter_mut().zip(wanted).enumerate() {
            match (tap.is_some(), wanted) {
                (false, true) => {
                    let cell = self.cells.as_ref().map(|cells| cells[index].clone());
                    *tap = Some(SpectrumTap::new(cell));
                }
                (true, false) => *tap = None,
                _ => {}
            }
        }
    }

    /// Release every channel's meter over the elapsed cycle, before this cycle's
    /// peak is folded in during processing.
    /// Say how hard the cycle's loudest message was played, which is the whole
    /// of what a MIDI meter reads.
    #[inline]
    pub(crate) fn mark_event(&mut self, velocity: f32) {
        self.midi.attack(velocity);
    }

    #[inline]
    pub(crate) fn decay(&mut self, multiplier: f32) {
        let idle = self.taps.iter().flatten().any(|tap| tap.idle_channels != 0);

        if self.meter_cell.is_none() && !idle {
            self.channels = 0;
            self.reset_cycle();
            return;
        }

        for meter in &mut self.meters {
            meter.decay_by(multiplier);
        }

        // The same release, so the band falls back at the rate everything else
        // on the desk does; see [`Analysis::mark_event`].
        self.midi.decay_by(multiplier);

        self.channels = 0;
        self.reset_cycle();
    }

    /// Forget what each bank was fed last cycle, without touching its filters.
    #[inline]
    fn reset_cycle(&mut self) {
        for tap in self.taps.iter_mut().flatten() {
            tap.begin_cycle();
        }
    }

    /// Whether anything reads the signal at the point `at`.
    #[inline]
    pub(crate) fn taps(&self, at: Insertion) -> bool {
        self.meters_at(at) || self.taps[at.tap_index()].is_some()
    }

    /// Whether the *meter* reads the signal at the point `at`.
    #[inline]
    pub(crate) fn meters_at(&self, at: Insertion) -> bool {
        self.insertion.tap_index() == at.tap_index()
    }

    /// The scale a tap at `at` applies, given the fader `gain` of the signal
    /// being tapped: a post-fader tap includes the fader, a pre-fader tap does
    /// not.
    #[inline]
    pub(crate) fn tap(&self, at: Insertion, gain: f32) -> f32 {
        if at.is_post_fader() { gain.abs() } else { 1.0 }
    }

    /// Fold `block`, channel `channel` of the signal at `at` scaled by `scale`,
    /// into the meter if the meter reads there, and into the bank at that point
    /// if one exists.
    pub(crate) fn feed(
        &mut self,
        at: Insertion,
        channel: usize,
        block: &[f32],
        scale: f32,
        config: &SpectrumConfig,
    ) {
        if self.meters_at(at) {
            self.feed_meter(channel, block, scale);
        }

        let Some(tap) = self.taps[at.tap_index()].as_mut() else {
            return;
        };

        tap.feed(channel, block, scale, config);
    }

    /// Advance every bank over a cycle that fed it nothing.
    pub(crate) fn idle(&mut self, duration: usize, config: &SpectrumConfig) {
        for tap in self.taps.iter_mut().flatten() {
            tap.idle(duration, config);
        }
    }

    /// Fold `block` into the channel's meter, leaving every bank alone.
    pub(crate) fn feed_meter(&mut self, channel: usize, block: &[f32], scale: f32) {
        let Some(meter) = self.meters.get_mut(channel) else {
            return;
        };

        let peak = math::peak_abs(block);
        meter.attack(peak * scale);

        self.channels = self.channels.max(channel + 1);
    }

    /// Publish the current meter levels to their shared cell for the UI.
    #[inline]
    pub(crate) fn publish(&self) {
        if let Some(cell) = &self.meter_cell {
            cell.store(MeterLevels {
                left: self.meters[0].level(),
                right: self.meters[1].level(),
                midi: self.midi.level(),
            });
        }
    }

    /// Publish every channel of every bank whose logarithmic filter bank has
    /// advanced by a full hop. Costs nothing where nothing is analysing.
    pub(crate) fn compute(&mut self, engine: &mut SpectrumEngine) {
        for tap in self.taps.iter_mut().flatten() {
            tap.compute(engine);
        }
    }

    /// Adopt the shared cells and settings published for this target.
    pub(crate) fn attach(
        &mut self,
        meter: &Arc<AtomicMeter>,
        spectra: &[Arc<AtomicSpectrum>; Insertion::TAPS],
        insertion: Insertion,
        analyze: bool,
    ) {
        self.meter_cell = Some(meter.clone());
        self.insertion = insertion;
        self.configured = analyze;

        for (tap, cell) in self.taps.iter_mut().zip(spectra) {
            if let Some(tap) = tap {
                tap.cell = Some(cell.clone());
            }
        }

        self.cells = Some(spectra.clone());

        // The strip's own analyzer exists from the moment it is attached, rather
        // than waiting for the next reconciliation of the views. Whatever a view
        // had already asked for is kept: re-attaching a target is not a reason to
        // restart a filter bank somebody is watching.
        let existing = std::array::from_fn(|index| self.taps[index].is_some());
        self.set_taps(existing);
    }

    pub(crate) fn clear(&mut self) {
        self.meters = [PeakMeter::default(); MAX_CHANNELS];
        self.midi = PeakMeter::default();
        self.meter_cell = None;
        self.insertion = Insertion::PostFaderEffects;
        self.configured = false;
        self.channels = 0;
        self.taps = Default::default();
        self.cells = None;
    }
}
