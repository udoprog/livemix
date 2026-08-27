//! The per-target channel strip: the gains a signal passes through, and the
//! metering and analysis taken from it.
//!
//! Every one of these mirrors a lock-free cell owned by shared state and is
//! polled once per cycle rather than reacted to per change, so a knob drag
//! never contends with the audio thread.

use std::sync::Arc;

use api::{Insertion, MAX_CHANNELS, MeterLevels};

use crate::audio_math as math;
use crate::gain_smoother::GainSmoother;
use crate::meter::PeakMeter;
use crate::shared::{AtomicMeter, AtomicPolarity, AtomicSpectrum, AtomicState, AtomicValue, State};
use crate::spectrum::{SpectrumConfig, SpectrumEngine, SpectrumRing};

/// What one message shows on a MIDI meter, in `0.0..=1.0`.
///
/// **Zero is never returned, and that is the point of this function.** "Nothing
/// arrived this cycle" and "something arrived carrying no velocity" are
/// different readings that have to stay different, because the second maxes the
/// bar out — and MIDI velocity `0` already means note-off, so a raw velocity
/// cannot carry both. Every message answers strictly greater than zero here,
/// which leaves exact zero to mean the one thing this never says. See
/// [`Analysis::mark_event`], which is only called where a message did arrive.
///
/// **A velocity of `v` reads as `(v + 1) / 128` rather than `v / 127`.** That
/// is what keeps a note-off — or a note-on of velocity zero, which is the same
/// message by another name — off the reserved value while still reading as the
/// quietest thing on the scale. A release *is* an event, and a meter that went
/// blank on one would be hiding the half of a keyboard's traffic that says a
/// chord was let go.
///
/// **Only a note has a velocity.** A controller's value is a knob's position
/// and not how hard anything was played: reading it as a height would draw a
/// knob wound to zero as an event that never happened, and a fader swept down
/// as a signal fading out. So a note answers with its velocity and everything
/// else — controller, bend, program, pressure, clock — answers full, which is
/// the user's "an event carrying no velocity maxes the bar" said in the one
/// place that can tell the two apart.
///
/// **Only raw MIDI 1.0 is read, for [`notes`]' reason and with its
/// consequence.** A UMP packet is a different encoding that this does not
/// decode, so it answers full rather than being guessed at — which is the safe
/// way to be wrong here: the bar still says a message arrived and only its
/// height is unearned, where a guess at an encoding could invent a quiet note
/// out of a packet header.
///
/// [`notes`]: super::notes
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
///
/// The lock-free `control` handle is polled once per process cycle rather than
/// reacted to per change, so a fast gain-knob drag never contends on the shared
/// `ports`/`buses` lock or wakes this backend: only the latest value is
/// observed and the smoother ramps towards it, avoiding clicks.
///
/// Mute is not a separate switch over that gain but the gain's target while it
/// is engaged, so muting and unmuting are ordinary fader moves and ramp like
/// one. `mute` itself is kept only to tell a fader that is *at* zero from one
/// that has been *muted* to zero, which is the difference between a level and a
/// guarantee. See [`Dynamics::is_muted`].
///
/// A DCA is folded in here rather than being a stage of its own, which is what a
/// DCA *is*: not something the signal passes through, but something that moves
/// this fader. Its gain multiplies into the same smoothed target, so a DCA move
/// ramps exactly as a fader move does; its mute and its solo are read as this
/// strip's own, so nothing downstream has to know a DCA exists.
#[derive(Default, Clone)]
pub(crate) struct Dynamics {
    pub(crate) gain: GainSmoother,
    /// The same fader with mute left out, for the solo cue.
    ///
    /// Solo is a way of *finding* a signal, so muting a strip must not stop you
    /// hearing it when you solo it: putting a channel on PFL to hear what is on
    /// it is the reason mute and cue are separate switches at all.
    ///
    /// A second smoother rather than dividing the mute back out afterwards,
    /// because mute is the fader's *target*: once it has been folded in there is
    /// no gain left to recover. It is smoothed for the same reason the other one
    /// is: a cue that stepped when the strip was unmuted would click.
    pub(crate) cue: GainSmoother,
    /// Where this fader is heading, folded from its own state and every DCA
    /// riding it, but ahead of anything an in-place solo does to it.
    ///
    /// Held rather than handed straight to the smoother because polling and
    /// advancing are two passes: what an in-place solo does to *this* strip
    /// depends on whether any *other* one is soloed, which is not known until
    /// every strip has been polled. See [`Dynamics::poll`].
    pending_gain: f32,
    /// The same for the cue, which no dim ever reaches.
    pending_cue: f32,
    /// Whether this strip is muted, by its own switch or by any DCA riding it.
    pub(crate) mute: bool,
    /// Whether this strip is soloed, by its own switch or by any DCA riding it.
    pub(crate) solo: bool,
    /// Whether this strip is exempt from an in-place solo, by its own switch or
    /// by any DCA riding it.
    ///
    /// A reverb return or a talkback that vanished the moment anything else was
    /// soloed in place would take the thing being auditioned with it, which is
    /// the one case solo in place gets wrong without this.
    pub(crate) solo_safe: bool,
    pub(crate) control: Option<Arc<AtomicState>>,
    /// The DCAs riding this strip.
    ///
    /// Rebuilt on the control plane whenever an assignment changes, so the cycle
    /// costs one relaxed load per DCA and never touches the allocator. Almost
    /// always empty, and a strip under one DCA is the common case beyond that.
    pub(crate) dcas: Vec<Arc<AtomicState>>,
}

/// One strip's state and every DCA riding it, resolved into the single set of
/// values the rest of the cycle reads.
///
/// A struct rather than the tuple this used to be, because it grew a fifth
/// member and a five-tuple of `(f32, f32, bool, bool, bool)` is three booleans
/// nothing stops being swapped for each other.
struct Folded {
    gain: f32,
    cue: f32,
    mute: bool,
    solo: bool,
    solo_safe: bool,
}

impl Dynamics {
    /// The gain this fader is heading for: its own, or silence while muted.
    ///
    /// Mute is the fader's *target* rather than a branch over its output. A
    /// mute that stepped the gain to zero at a block boundary is the same
    /// discontinuity as an unsmoothed fader move, and clicks for the same
    /// reason, so it goes through the same smoother, and every consumer that
    /// already interpolates the fader across the block fades through a mute
    /// without knowing mute exists.
    #[inline]
    pub(crate) fn target(gain: f32, mute: bool) -> f32 {
        if mute { 0.0 } else { gain }
    }

    /// This strip's own state, folded together with every DCA riding it: the
    /// gain to head for, and whether it counts as muted, as soloed, and as solo
    /// safe.
    ///
    /// A DCA's gain multiplies, so several riding one strip compose the way
    /// stacked faders do. Its mute, solo and solo safe are `or`ed rather than
    /// multiplied, because all three are statements about the strip rather than
    /// levels: a DCA mute silences what is under it whatever those strips say,
    /// soloing a DCA is soloing each of them, and making one safe is exempting
    /// each of them, which is what puts a whole group of returns out of the way
    /// of an in-place solo in one press.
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
    ///
    /// The first of the two passes [`super::Processor::advance_dynamics`] makes
    /// over every strip. It exists because an in-place solo pulls down every
    /// strip that is neither soloed nor safe, and *whether anything is soloed at
    /// all* is only known once every strip has been read, so a single pass
    /// would have to set this strip's target before it could know what that
    /// target should be, and would be answering with the previous cycle's solo.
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
    ///
    /// Solo safe is not only an exemption from an in-place solo: a reverb return
    /// or a talkback wants to be *in* the cue as well, since a channel auditioned
    /// without its return is not what it sounds like.
    #[inline]
    pub(crate) fn cued(&self) -> bool {
        self.solo || self.solo_safe
    }

    /// Advance the smoothers by the wall-clock time of a single process cycle,
    /// towards the targets [`Dynamics::poll`] established.
    ///
    /// `dim` is what an in-place solo does to this strip, and is unity for all
    /// but the strips it silences. Which those are is not this type's to decide:
    /// it depends on what the strip is routed through, so it is settled in
    /// [`super::Processor::advance_dynamics`], which can see the graph.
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
    ///
    /// Runs on the control plane, where an allocation is free, and answers
    /// whether anything actually changed so a reconcile that restates the same
    /// membership does not churn the vector. The smoother is left alone: the
    /// next cycle folds the new set in and ramps to it, so putting a strip under
    /// a DCA that is pulled down fades rather than steps.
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
    ///
    /// See [`Dynamics::cue`] for why the cue does not follow a mute.
    #[inline]
    pub(crate) fn cue_ramp(&self) -> (f32, f32) {
        (self.cue.previous(), self.cue.current())
    }

    /// Whether this target is muted *and* has finished fading down to it.
    ///
    /// This is the point at which the mute is complete rather than under way:
    /// what the fader feeds can be skipped outright rather than multiplied by
    /// zero, and what has already been produced from it can be replaced with
    /// silence outright.
    ///
    /// A mute that is still fading deliberately does not qualify, because
    /// dropping it part-way through would reintroduce the very step the fade
    /// exists to avoid. Neither does a fader merely resting at zero, which is a
    /// level rather than a mute and leaves a pre-fader tap reading as it
    /// should.
    ///
    /// Nor does a strip pulled all the way down by an in-place solo, for exactly
    /// that reason: the dim is a level, and the strip goes on being mixed and
    /// metered at it. Skipping one would leave its pre-fader taps reading
    /// nothing, which is the wrong answer for a strip that is merely not the one
    /// being listened to.
    #[inline]
    pub(crate) fn is_muted(&self) -> bool {
        self.mute && self.gain.previous() == 0.0 && self.gain.current() == 0.0
    }

    /// Adopt the shared control handle and the state published alongside it. A
    /// freshly seen target snaps to its gain, an existing one ramps to it.
    ///
    /// The DCAs riding this strip are already in place by the time this runs
    /// (see [`Dynamics::set_dcas`]), so what a fresh target snaps to is where it
    /// actually belongs rather than where its own fader alone would put it.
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
///
/// Trim is polled from its own lock-free cell once per cycle, exactly like
/// [`Dynamics`], and ramped by the same smoother so a knob drag never clicks.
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
///
/// Polled exactly like a [`Trim`], and ramped for a reason it makes sharper than
/// any other control here: installing a sign outright is a full-scale
/// discontinuity, the loudest splice a signal can be given. Ramping from `+1` to
/// `-1` passes through zero, which is a fade down and back up again: the flip
/// is inaudible except as the momentary dip that makes it so.
///
/// A smoother per channel, because the two sides flip independently: what a
/// polarity switch is usually fixing is one side of a pair arriving from a
/// preamp that disagrees with the other.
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
///
/// Polled and ramped exactly like a [`Trim`], but its neutral is the centre
/// rather than unity, and what it yields is a gain per channel rather than one
/// gain for the whole signal.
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
///
/// A bank is *stateful* (each ring carries its own filter memory), so a target
/// analysed at two points needs two of these. There is no reading a different
/// block from one bank.
#[derive(Default, Clone)]
pub(crate) struct SpectrumTap {
    /// Fractional-octave filter bank per channel.
    pub(crate) rings: [SpectrumRing; MAX_CHANNELS],
    /// How many channels were fed this cycle.
    ///
    /// Recounted every cycle rather than configured, so a target that changes
    /// layout, or stops being processed at all, publishes exactly the channels
    /// it actually produced, with no separate plumbing to keep in step.
    pub(crate) channels: usize,
    /// How many channels the analyzer last saw audio on, which is how many it
    /// runs down to silence when the signal stops. Zero once it has finished
    /// doing so, which is what makes an idle target cost nothing.
    pub(crate) idle_channels: usize,
    /// Whether this cycle's samples were the silence injected by
    /// [`Analysis::idle`] rather than real audio.
    pub(crate) idling: bool,
    /// Lock-free cell the spectrum magnitudes are published to for the UI.
    pub(crate) cell: Option<Arc<AtomicSpectrum>>,
}

/// Peak metering and optional frequency-domain analysis of a single signal.
///
/// A stereo target is metered and analyzed a channel at a time, which is what
/// the mixer shows as a pair of meters beside one fader, and what the RTA draws
/// as a trace per side.
///
/// The meter has one tap point and the analyzer has as many as anything asks
/// for. They were the same point for as long as the only analyzer was the
/// strip's own; a view can now ask for any of the four independently of where
/// the meter reads.
///
/// A *plugin's* analyzer is not among them. It has to read the signal leaving
/// that plugin, and these four sit around the whole chain, so a plugin in the
/// middle of one has no point here to be offered. Its bank lives on its own
/// chain slot instead; see [`crate::plugins::Chain::set_taps`] and
/// [`api::SampleTarget::Plugin`].
#[derive(Default, Clone)]
pub(crate) struct Analysis {
    /// Peak-meter envelope per channel, advanced inline while processing. A mono
    /// target only ever attacks the first, leaving the second at silence.
    pub(crate) meters: [PeakMeter; MAX_CHANNELS],
    /// **How hard this target was last played, beside the channels rather than
    /// among them.** A channel may carry samples and be played into at once, so
    /// an event's velocity cannot go in `meters[0]` without two writers fighting
    /// over one number. See [`Analysis::mark_event`].
    ///
    /// Released by the same multiplier the channels are, which is what makes
    /// the band say *how long ago* rather than only *whether*.
    pub(crate) midi: PeakMeter,
    /// Lock-free cell the meter levels are published to for the UI.
    pub(crate) meter_cell: Option<Arc<AtomicMeter>>,
    /// Where the *meter* taps its signal, which is the strip's own setting.
    pub(crate) insertion: Insertion,
    /// Whether the target's persistent RTA toggle is enabled. It reads where the
    /// meter does.
    pub(crate) configured: bool,
    /// How many channels the meter was fed this cycle.
    pub(crate) channels: usize,
    /// One bank per point anything is analysing this strip at, indexed by
    /// [`Insertion::tap_index`]. A point nothing asks for holds nothing and
    /// costs nothing.
    pub(crate) taps: [Option<SpectrumTap>; Insertion::TAPS],
    /// Where each point publishes, held whether or not a bank exists for it.
    ///
    /// Kept rather than handed to a bank at birth because banks come and go as
    /// views open and close, and one allocated after the target was attached
    /// still has to have somewhere to publish.
    pub(crate) cells: Option<[Arc<AtomicSpectrum>; Insertion::TAPS]>,
}

impl SpectrumTap {
    /// A bank publishing to `cell`, with its storage provisioned before the
    /// process callback can reach it.
    ///
    /// Control plane only: this allocates.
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
    ///
    /// The ring is linear in the signal, so applying the scale here is exact and
    /// a scaled copy of the block is never materialized.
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
    ///
    /// Control plane only: this allocates. A bank that survives keeps its filter
    /// memory, so a view opening elsewhere on the same strip does not restart
    /// the analyzer the strip's own RTA was already running.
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
    ///
    /// **A level has no meaning here, so the bar is a light with ballistics on
    /// it.** A note's velocity is how hard it was played rather than how loud
    /// anything is, and a controller has no loudness at all — so what the bar
    /// says is *something came through, this hard*, pinned to the reading and
    /// then released at the rate the desk releases everything else. That is
    /// what makes it legible beside an audio meter rather than a blinking light
    /// next to one.
    ///
    /// **This was a flag, and the bar was pinned to full for any message at
    /// all.** What it could say was that something arrived and how long ago;
    /// what the desk was asked for is how hard, which is the one thing a
    /// sequence does carry. `velocity` is [`event_velocity`]'s reading, and its
    /// reserved zero is why this is only called where something actually
    /// arrived.
    ///
    /// [`PeakMeter::attack`] is already instantaneous, so there is no attack to
    /// skip: an event is a moment, and easing up to a velocity over a few
    /// milliseconds would describe the desk's settings rather than the signal.
    ///
    /// **Its own envelope, not `meters[0]`.** It was the first channel's, which
    /// is right for a MIDI-only port and wrong the moment a channel carries
    /// both: an audio level and a velocity would be two writers on one number,
    /// and the strip draws them as two bars. A sequence has no channels of its
    /// own to take, so nothing is lost by moving it out.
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
    ///
    /// A host offers each of its four points in turn and feeds the ones that
    /// answer here, so a stage nothing taps costs a comparison. Two points that
    /// a host cannot tell apart (either side of a chain that is empty) are the
    /// same block, and [`Insertion::tap_index`] gives them the same slot.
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
    ///
    /// Used where the faded signal is never written anywhere and the tap has to
    /// account for the fader itself: a peak and a filter bank are both linear
    /// in the signal, so scaling as they accumulate is exact.
    #[inline]
    pub(crate) fn tap(&self, at: Insertion, gain: f32) -> f32 {
        if at.is_post_fader() { gain.abs() } else { 1.0 }
    }

    /// Fold `block`, channel `channel` of the signal at `at` scaled by `scale`,
    /// into the meter if the meter reads there, and into the bank at that point
    /// if one exists.
    ///
    /// A peak scales linearly (`peak(x * g) == peak(x) * |g|`) and the ring
    /// applies the scale as it accumulates, so a scaled copy of the block is
    /// never materialized.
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
    ///
    /// A target stops being fed for all sorts of ordinary reasons: an input
    /// that lost its format, a route whose source went muted, a bus whose only
    /// destination was busy. Its filter bank would then hold whatever was
    /// playing at the time indefinitely, so the UI would show a spectrum frozen
    /// on a signal that stopped. Running the same number of samples of silence
    /// through it instead lets it fall to the floor exactly as it would have if
    /// the signal had simply gone quiet, and once it is there [`Analysis::compute`]
    /// stops it, so an idle target settles back to costing nothing.
    pub(crate) fn idle(&mut self, duration: usize, config: &SpectrumConfig) {
        for tap in self.taps.iter_mut().flatten() {
            tap.idle(duration, config);
        }
    }

    /// Fold `block` into the channel's meter, leaving every bank alone.
    ///
    /// The meter half of [`Analysis::feed`], which is all a target that nothing
    /// is analysing pays for.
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
    ///
    /// The channels are fed the same number of samples each cycle, so they come
    /// ready together; a channel that is not is simply left out of the count
    /// rather than publishing a window that is not full yet.
    pub(crate) fn compute(&mut self, engine: &mut SpectrumEngine) {
        for tap in self.taps.iter_mut().flatten() {
            tap.compute(engine);
        }
    }

    /// Adopt the shared cells and settings published for this target.
    ///
    /// One spectrum cell per point, because a frame carries each separately;
    /// they are handed over together so a bank allocated later still has
    /// somewhere to publish.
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
