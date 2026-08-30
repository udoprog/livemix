//! Turning a seven-bit number into a move.
//!
//! A control surface's hardware is several things wearing one envelope: every one
//! arrives as a value from 0 to 127, and what it means depends on what sent it. A
//! fader is saying where it is, an endless encoder which way it turned, a button
//! that it was pressed. Nothing in the message says which, so it is a choice on
//! the binding.
//!
//! Relative is three modes because a signed seven-bit number has three spellings
//! in the wild — two's complement, sign-and-magnitude, offset-64 — and a surface
//! sends one without saying which. They agree near zero and disagree completely
//! once the encoder is turned quickly, so the dialect is asked for rather than
//! sniffed.
//!
//! Absolute needs a take-over rule because the hardware has a position and the mix
//! has a position: a fader at the bottom mapped to a channel at −6 dB throws it to
//! silence the instant anybody brushes it. See [`Takeover`].

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

/// The largest value a controller message carries.
pub const MIDI_MAX: i32 = 127;

/// What kind of thing is sending, and so what its value means.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub enum MidiMode {
    #[default]
    Absolute,
    RelativeTwos,
    RelativeSigned,
    RelativeOffset,
    Toggle,
    Momentary,
}

impl MidiMode {
    /// Every mode, in the order the mapping window offers them.
    pub const ALL: [MidiMode; 6] = [
        MidiMode::Absolute,
        MidiMode::RelativeTwos,
        MidiMode::RelativeSigned,
        MidiMode::RelativeOffset,
        MidiMode::Toggle,
        MidiMode::Momentary,
    ];

    /// A short, stable word for the mode.
    pub fn short(self) -> &'static str {
        match self {
            MidiMode::Absolute => "absolute",
            MidiMode::RelativeTwos => "relative-twos",
            MidiMode::RelativeSigned => "relative-signed",
            MidiMode::RelativeOffset => "relative-offset",
            MidiMode::Toggle => "toggle",
            MidiMode::Momentary => "momentary",
        }
    }

    /// Whether this mode reports a position rather than a change or a press.
    #[inline]
    pub fn is_absolute(self) -> bool {
        matches!(self, MidiMode::Absolute)
    }

    /// The step this value asks for, or `None` where the mode is not a relative
    /// one.
    pub fn delta(self, value: i32) -> Option<i32> {
        let value = value.clamp(0, MIDI_MAX);

        Some(match self {
            // 0..=63 forward, 64..=127 back as a two's complement negative.
            MidiMode::RelativeTwos => {
                if value >= 64 {
                    value - 128
                } else {
                    value
                }
            }
            // The top bit is the sign, the rest the size.
            MidiMode::RelativeSigned => {
                if value >= 64 {
                    -(value - 64)
                } else {
                    value
                }
            }
            MidiMode::RelativeOffset => value - 64,
            _ => return None,
        })
    }
}

impl fmt::Display for MidiMode {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl FromStr for MidiMode {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        MidiMode::ALL.into_iter().find(|m| m.short() == s).ok_or(())
    }
}

/// What an absolute control does about disagreeing with the mix.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub enum Takeover {
    #[default]
    Now,
    Pickup,
    Scale,
}

impl Takeover {
    pub const ALL: [Takeover; 3] = [Takeover::Now, Takeover::Pickup, Takeover::Scale];

    pub fn short(self) -> &'static str {
        match self {
            Takeover::Now => "now",
            Takeover::Pickup => "pickup",
            Takeover::Scale => "scale",
        }
    }
}

impl fmt::Display for Takeover {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

impl FromStr for Takeover {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Takeover::ALL.into_iter().find(|t| t.short() == s).ok_or(())
    }
}

/// **How much of a control's travel one mapping is allowed to reach.**
///
/// A control has a span - a fader is a thousand steps, a trim is six hundred
/// tenths of a decibel - and a mapping sweeps the whole of it unless somebody
/// narrows it. Narrowing is what makes a short throw useful: a fader given the
/// six decibels either side of unity moves the mix by an amount a hand can
/// place, where the same fader over the whole travel spends most of its length
/// in the range nobody mixes in.
///
/// Held in the control's own integer positions rather than as a fraction, so it
/// is the same number the form prints and the same number [`apply`] is handed.
/// It is stored on the mapping and therefore has to survive a control whose span
/// is not what it was when the range was set, which is what [`Self::within`] is
/// for: it clamps rather than refusing, an out-of-range end being a narrowing
/// that has lost its meaning rather than a mapping that should stop working.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub struct MidiRange {
    pub low: i32,
    pub high: i32,
}

impl MidiRange {
    /// The whole of a span, which is what a mapping nobody has narrowed sweeps.
    #[inline]
    pub fn whole(span: (i32, i32)) -> Self {
        Self {
            low: span.0,
            high: span.1,
        }
    }

    /// This range brought inside `span`.
    ///
    /// **The ends are not reordered.** A range whose low is above its high is a
    /// mapping somebody has inverted on purpose - a fader that closes as the
    /// hardware opens - and [`apply`] reads it that way round without needing to
    /// be told.
    pub fn within(self, span: (i32, i32)) -> (i32, i32) {
        let (min, max) = (span.0.min(span.1), span.0.max(span.1));
        (self.low.clamp(min, max), self.high.clamp(min, max))
    }

    /// Whether this says anything `span` does not already say.
    #[inline]
    pub fn narrows(self, span: (i32, i32)) -> bool {
        self.within(span) != span
    }
}

/// Whether an absolute control has caught up with the mix yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Loose { last: Option<i32> },
    Held,
}

impl Grip {
    /// A control nobody has touched since the mix last moved on its own.
    pub const UNTOUCHED: Grip = Grip::Loose { last: None };
}

impl Default for Grip {
    #[inline]
    fn default() -> Self {
        Grip::UNTOUCHED
    }
}

/// What one message asks for, given what the mix is already at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub position: Option<i32>,
    pub grip: Grip,
}

/// Turn one message into a move, or into nothing.
pub fn apply(
    mode: MidiMode,
    takeover: Takeover,
    grip: Grip,
    value: i32,
    current: i32,
    span: (i32, i32),
) -> Outcome {
    apply_wide(mode, takeover, grip, value, MIDI_MAX, current, span)
}

/// [`apply`], for a message that carries more than seven bits of value.
pub fn apply_wide(
    mode: MidiMode,
    takeover: Takeover,
    grip: Grip,
    value: i32,
    full: i32,
    current: i32,
    span: (i32, i32),
) -> Outcome {
    let (low, high) = span;
    let full = full.max(1);
    let value = value.clamp(0, full);

    match mode {
        MidiMode::Toggle => {
            // A press, not a release: a button sends both, and acting on both
            // would flip the switch twice per press and leave it where it was.
            if value == 0 {
                return Outcome {
                    position: None,
                    grip: Grip::Held,
                };
            }

            Outcome {
                position: Some(if current != 0 { 0 } else { 1 }),
                grip: Grip::Held,
            }
        }
        MidiMode::Momentary => Outcome {
            position: Some(i32::from(value != 0)),
            grip: Grip::Held,
        },
        MidiMode::RelativeTwos | MidiMode::RelativeSigned | MidiMode::RelativeOffset => {
            let Some(delta) = mode.delta(value) else {
                return Outcome {
                    position: None,
                    grip,
                };
            };

            if delta == 0 {
                return Outcome {
                    position: None,
                    grip: Grip::Held,
                };
            }

            // A detent is a step of the *travel*, not of the seven bits: an
            // encoder on a fader should take about as many turns as a fader
            // takes inches, and the same encoder on a switch should take one.
            //
            // Off the *width* of the span rather than off its ends, and clamped
            // to them sorted: a range may be given its ends the other way round
            // to invert the control, which makes `high - low` negative and would
            // otherwise both shrink every step to one and hand `clamp` a pair it
            // panics on. Turning the encoder forward then walks toward `high`
            // whichever end that is, which is what inverting it means.
            let (bottom, top) = (low.min(high), low.max(high));
            let step = ((top - bottom) / MIDI_MAX).max(1) * if high < low { -1 } else { 1 };

            Outcome {
                position: Some((current + delta * step).clamp(bottom, top)),
                // An encoder is always driving. It says how far to move rather
                // than where to be, so there is nothing for it to disagree with.
                grip: Grip::Held,
            }
        }
        MidiMode::Absolute => {
            let wanted = low + (value * (high - low)) / full;

            if grip == Grip::Held {
                return Outcome {
                    position: Some(wanted),
                    grip: Grip::Held,
                };
            }

            match takeover {
                // Nothing to decide: a control that takes over immediately has
                // no state to be in and nothing to disagree with, which is why
                // this is the same answer the `Held` branch above gives. The
                // difference is only that it never had to be earned.
                Takeover::Now => Outcome {
                    position: Some(wanted),
                    grip: Grip::Held,
                },
                Takeover::Pickup => {
                    let Grip::Loose { last } = grip else {
                        unreachable!("held is answered above")
                    };

                    // Landing on it counts, and is the easy case.
                    if wanted == current {
                        return Outcome {
                            position: Some(current),
                            grip: Grip::Held,
                        };
                    }

                    // Crossing counts too, and is the usual case: seven bits over a
                    // thousand-step travel moves eight at a time, so a fader steps
                    // over the mix's value rather than onto it. The sign changing is
                    // watched for, since which side it started on is unknown.
                    if let Some(last) = last
                        && (last < current) != (wanted < current)
                    {
                        return Outcome {
                            position: Some(wanted),
                            grip: Grip::Held,
                        };
                    }

                    // Nothing at all until it does — but remember where it is,
                    // because that is what the next message is measured against.
                    // This is the part that feels broken until you know why.
                    Outcome {
                        position: None,
                        grip: Grip::Loose { last: Some(wanted) },
                    }
                }
                Takeover::Scale => {
                    // Move toward what was asked for by the same proportion of
                    // the remaining travel — so the two converge, and the
                    // control is never dead and never jumps.
                    let position = current + (wanted - current) / 2;

                    // Halving stalls one step short when the gap is one. Landing
                    // is what makes this converge rather than approach forever.
                    let position = if position == current {
                        wanted
                    } else {
                        position
                    };

                    Outcome {
                        position: Some(position),
                        grip: if position == wanted {
                            Grip::Held
                        } else {
                            Grip::Loose { last: Some(wanted) }
                        },
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FADER: (i32, i32) = (0, 1000);
    const SWITCH: (i32, i32) = (0, 1);

    fn pickup(grip: Grip, value: i32, current: i32) -> Outcome {
        apply(
            MidiMode::Absolute,
            Takeover::Pickup,
            grip,
            value,
            current,
            FADER,
        )
    }

    /// **The default takes over from the first message, wherever the control
    /// is.** That is the whole of what it promises, and the reason it is the
    /// default: the mix moves to meet the hardware at once, so a fader is never
    /// dead and where the hardware stands is where the mix stands.
    #[test]
    fn taking_over_now_drives_from_the_first_message() {
        let outcome = apply(
            MidiMode::Absolute,
            Takeover::Now,
            Grip::UNTOUCHED,
            127,
            0,
            FADER,
        );

        assert_eq!(
            outcome.position,
            Some(1000),
            "the first message was ignored"
        );
        assert_eq!(outcome.grip, Grip::Held);

        // Nothing is waited for, so a control that disagrees with the mix by
        // the whole of its travel still drives on the message it disagrees on.
        let outcome = apply(
            MidiMode::Absolute,
            Takeover::Now,
            Grip::UNTOUCHED,
            0,
            1000,
            FADER,
        );

        assert_eq!(outcome.position, Some(0));
        assert_eq!(outcome.grip, Grip::Held);
    }

    /// **It is the default, and that is a fact worth asserting rather than
    /// assuming.** Three tests in `livemix` describe what a freshly-learned
    /// mapping does, and they only describe it because `write_mapping` stamps
    /// `Takeover::default()` onto every mapping it makes.
    #[test]
    fn taking_over_now_is_what_a_new_mapping_gets() {
        assert_eq!(Takeover::default(), Takeover::Now);
    }

    /// **The three relative dialects agree near zero and part company at speed.**
    #[test]
    fn the_relative_dialects_are_not_interchangeable() {
        // One step forward: all three agree, which is the trap.
        assert_eq!(MidiMode::RelativeTwos.delta(1), Some(1));
        assert_eq!(MidiMode::RelativeSigned.delta(1), Some(1));
        assert_eq!(MidiMode::RelativeOffset.delta(65), Some(1));

        // Ten steps back: three different numbers from three dialects.
        assert_eq!(MidiMode::RelativeTwos.delta(118), Some(-10));
        assert_eq!(MidiMode::RelativeSigned.delta(74), Some(-10));
        assert_eq!(MidiMode::RelativeOffset.delta(54), Some(-10));

        // And each has a value meaning "did not move".
        assert_eq!(MidiMode::RelativeTwos.delta(0), Some(0));
        assert_eq!(MidiMode::RelativeSigned.delta(0), Some(0));
        assert_eq!(MidiMode::RelativeOffset.delta(64), Some(0));

        // An absolute mode has no delta at all.
        assert_eq!(MidiMode::Absolute.delta(64), None);
        assert_eq!(MidiMode::Toggle.delta(64), None);
    }

    /// **A pickup fader catches by crossing, not by landing.**
    #[test]
    fn a_pickup_fader_catches_by_crossing() {
        // The mix is at 500, which no controller value lands on: 63 gives 496
        // and 64 gives 503.
        assert_eq!(63 * 1000 / MIDI_MAX, 496);
        assert_eq!(64 * 1000 / MIDI_MAX, 503);

        // Below it, nothing moves — but where the control is gets remembered.
        let first = pickup(Grip::UNTOUCHED, 63, 500);
        assert_eq!(first.position, None, "a loose fader moved the mix");
        assert_eq!(first.grip, Grip::Loose { last: Some(496) });

        // One step further and it has crossed, without ever landing on 500.
        let caught = pickup(first.grip, 64, 500);
        assert_eq!(caught.position, Some(503), "the crossing was not caught");
        assert_eq!(caught.grip, Grip::Held);
    }

    /// **A pickup fader does not jump.** The whole point: a control surface's
    /// fader at the bottom, mapped to a channel at half, must not throw that
    /// channel to silence when somebody brushes it.
    #[test]
    fn a_pickup_fader_does_not_jump() {
        let mut grip = Grip::UNTOUCHED;

        // Nudged around near the bottom while the mix sits at half.
        for value in [0, 5, 12, 3] {
            let out = pickup(grip, value, 500);
            assert_eq!(out.position, None, "{value} moved a mix it had not caught");
            grip = out.grip;
        }

        // Once it is driving it simply drives, both ends of the travel.
        let driving = pickup(Grip::Held, 127, 503);
        assert_eq!(driving.position, Some(1000));

        let driving = pickup(Grip::Held, 0, 1000);
        assert_eq!(driving.position, Some(0));
    }

    /// **A control that has never been touched cannot have crossed anything.**
    #[test]
    fn the_first_message_is_not_a_crossing() {
        let out = pickup(Grip::UNTOUCHED, 127, 0);
        assert_eq!(out.position, None);
        assert_eq!(out.grip, Grip::Loose { last: Some(1000) });
    }

    /// **A scaling fader is never dead and never jumps**, and it converges.
    #[test]
    fn a_scaling_fader_converges_without_jumping() {
        let mut current = 1000;
        let mut grip = Grip::UNTOUCHED;

        // The hardware is at the bottom and the mix is at the top.
        for _ in 0..64 {
            let out = apply(MidiMode::Absolute, Takeover::Scale, grip, 0, current, FADER);
            let Some(position) = out.position else { break };

            assert!(position <= current, "a scaling fader moved the wrong way");
            assert!(
                current - position <= (current + 1) / 2,
                "a scaling fader jumped: {current} to {position}"
            );

            current = position;
            grip = out.grip;

            if grip == Grip::Held {
                break;
            }
        }

        assert_eq!(current, 0, "a scaling fader never arrived");
        assert_eq!(grip, Grip::Held);
    }

    /// **A toggle acts on the press and ignores the release.** A button sends
    /// both; acting on both flips the switch twice and leaves it where it was,
    /// which is a mute button that does nothing.
    #[test]
    fn a_toggle_ignores_the_release() {
        let press = apply(
            MidiMode::Toggle,
            Takeover::Pickup,
            Grip::Held,
            127,
            0,
            SWITCH,
        );
        assert_eq!(press.position, Some(1));

        let release = apply(MidiMode::Toggle, Takeover::Pickup, Grip::Held, 0, 1, SWITCH);
        assert_eq!(release.position, None, "the release flipped it back");

        // Pressed again with the switch on, it goes off.
        let press = apply(
            MidiMode::Toggle,
            Takeover::Pickup,
            Grip::Held,
            127,
            1,
            SWITCH,
        );
        assert_eq!(press.position, Some(0));
    }

    /// A momentary switch follows the button rather than flipping on it.
    #[test]
    fn a_momentary_switch_follows_the_button() {
        let down = apply(
            MidiMode::Momentary,
            Takeover::Pickup,
            Grip::Held,
            127,
            0,
            SWITCH,
        );

        assert_eq!(down.position, Some(1));

        let up = apply(
            MidiMode::Momentary,
            Takeover::Pickup,
            Grip::Held,
            0,
            1,
            SWITCH,
        );
        assert_eq!(up.position, Some(0), "it stayed down");
    }

    /// **An encoder steps by a piece of the travel, not by a seven-bit count.**
    #[test]
    fn an_encoder_steps_by_the_travel_it_drives() {
        let step = |span| {
            apply(
                MidiMode::RelativeOffset,
                Takeover::Pickup,
                Grip::Held,
                65,
                0,
                span,
            )
            .position
        };

        // A fader takes about 127 detents end to end.
        assert_eq!(step(FADER), Some(1000 / MIDI_MAX));

        // A switch takes one.
        assert_eq!(step(SWITCH), Some(1));

        // And it clamps rather than running off either end.
        let over = apply(
            MidiMode::RelativeOffset,
            Takeover::Pickup,
            Grip::Held,
            127,
            990,
            FADER,
        );

        assert_eq!(over.position, Some(1000));
    }

    /// **An encoder never has to catch up.** It says how far to move rather than
    /// where to be, so there is nothing for it to disagree with — a take-over
    /// rule applied to one would leave it dead for no reason.
    #[test]
    fn an_encoder_does_not_wait_to_be_picked_up() {
        let out = apply(
            MidiMode::RelativeOffset,
            Takeover::Pickup,
            Grip::UNTOUCHED,
            65,
            500,
            FADER,
        );

        assert!(out.position.is_some(), "an encoder was made to wait");
        assert_eq!(out.grip, Grip::Held);
    }

    /// An encoder that did not move asks for nothing, rather than restating
    /// where the mix already is.
    #[test]
    fn an_encoder_that_did_not_move_asks_for_nothing() {
        for (mode, still) in [
            (MidiMode::RelativeTwos, 0),
            (MidiMode::RelativeSigned, 0),
            (MidiMode::RelativeOffset, 64),
        ] {
            let out = apply(mode, Takeover::Pickup, Grip::Held, still, 500, FADER);

            assert_eq!(
                out.position, None,
                "{mode} asked for a move it did not make"
            );
        }
    }
}
