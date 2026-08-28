//! Turning a seven-bit number into a move.
//!
//! **A control surface's hardware is several different things wearing one
//! envelope.** Every one of them arrives as a controller message carrying a
//! value from 0 to 127, and what that value *means* depends on what sent it: a
//! fader with a stop is saying where it is, an endless encoder is saying which
//! way it just turned, and a button is saying that it was pressed. Nothing in
//! the message says which — so it is a choice on the binding rather than
//! something to work out at the far end, and getting it wrong is not subtle.
//!
//! # Why relative is three modes and not one
//!
//! An endless encoder sends a *delta*, and there are three spellings of a signed
//! seven-bit number in the wild: two's complement, sign-and-magnitude, and
//! offset-64. A surface sends exactly one of them and never says which. They
//! agree closely enough near zero that guessing looks right — one detent left is
//! 127, 65 and 63 respectively, and two of those are "a small negative number"
//! however you read them — and then disagree completely the moment the encoder is
//! turned quickly. So the dialect is asked for, once, rather than sniffed.
//!
//! # Why absolute needs a take-over rule
//!
//! The hardware has a position and the mix has a position and they are not the
//! same. A fader sitting at the bottom of a control surface, mapped to a channel
//! sitting at −6 dB, will throw that channel to silence the instant anybody
//! brushes it. Every desk that has ever had motorless faders has an answer to
//! this, and there are two worth having; see [`Takeover`].

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

/// The largest value a controller message carries.
pub const MIDI_MAX: i32 = 127;

/// What kind of thing is sending, and so what its value means.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub enum MidiMode {
    /// A control that has a position: a fader, or a knob with a stop.
    ///
    /// The value *is* where the control is, across the whole travel of whatever
    /// it drives. Subject to [`Takeover`], because the two positions start out
    /// disagreeing.
    #[default]
    Absolute,
    /// An endless encoder, in two's complement: 1..63 is clockwise, 127 down to
    /// 65 is anticlockwise.
    RelativeTwos,
    /// An endless encoder, in sign-and-magnitude: the top bit is the direction,
    /// so 65 is one step back and 1 is one step forward.
    RelativeSigned,
    /// An endless encoder, offset by 64: 64 is nothing, 65 is one step forward,
    /// 63 is one step back.
    RelativeOffset,
    /// A press flips a switch. What a mute button wants.
    Toggle,
    /// The switch follows the button: held down is on. What a talkback wants.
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
    ///
    /// Zero is a real answer: an encoder that has not moved says so, and the
    /// three dialects each have a value that means it.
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
    /// Take the control's value at once, wherever it is, and move the mix to
    /// meet it.
    ///
    /// **The default, and chosen from the desk.** The other two each give
    /// something up that a player notices: `Pickup` leaves the fader dead until
    /// it catches, and `Scale` never quite agrees with the number on the
    /// hardware. This gives up the one thing that turns out to matter least --
    /// the mix jumps when the fader is first touched -- and buys the two that
    /// matter most: the control is never dead, and where the hardware is *is*
    /// where the mix is, from the first message onward.
    ///
    /// It is what the user asked for after the first fader touch of every run
    /// felt like lag rather than like a fader waiting to be caught. A jump is
    /// at least a thing that visibly happened; a dead fader is
    /// indistinguishable from a broken one.
    #[default]
    Now,
    /// Ignore the control until it passes where the mix already is, and take
    /// over from there.
    ///
    /// **Nothing ever jumps, and that is the whole of what it is for**: the
    /// fader is dead until it reaches the value it is standing in for, and then
    /// it is live. The cost is that it *feels* broken until you know why --
    /// which is why the mapping window names it, and why the name has to say
    /// that the fader does nothing rather than only that it is waiting.
    ///
    /// It was the default until a player met it, reported the first touch of
    /// every fader as MIDI lag, and was measured against a control path under
    /// four milliseconds end to end. Kept, because somebody mixing against a
    /// running desk may well want a control that cannot surprise them.
    Pickup,
    /// Move by the same proportion of the remaining travel, so the two converge
    /// without ever jumping.
    ///
    /// Nothing is dead and nothing leaps: pushing the control up moves the mix
    /// up, by less than the control moved, and the further it goes the closer
    /// the two get. What it gives up is that the number on the hardware is never
    /// quite the number in the mix.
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

/// Whether an absolute control has caught up with the mix yet.
///
/// Held per binding rather than worked out per message, because it is a fact
/// about a *gesture*: there is nothing in a single message that says whether a
/// control has caught up, only the run of them.
///
/// **Once taken over it stays taken over, and that is deliberate rather than
/// unfinished.** This doc used to say a grip loosened again "when the mix moves
/// without it". Nothing ever implemented that, and when it was put to a desk in
/// the terms that decide it -- a fader driving a gain, the same gain then
/// dragged with a mouse, then the fader reached for again -- the answer was
/// that it should take over immediately and let the gain jump. A grip that
/// loosened would make that fader dead a second time, which is the complaint
/// this whole area exists to have fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    /// The control has not passed the mix's value yet, so it is not driving
    /// anything.
    ///
    /// **It remembers where the control last was**, and that is what makes
    /// pickup work at all. A seven-bit controller driving a thousand-step fader
    /// moves eight steps at a time, so it will nearly always *cross* the mix's
    /// value rather than land on it — a rule that waited for equality would
    /// leave the fader dead for the whole of its travel and catch only by luck.
    /// What is watched for is the crossing, which needs the previous position.
    ///
    /// `None` is a control that has not been touched since the mix last moved:
    /// there is nothing to have crossed from, so the first message only records
    /// where it is.
    Loose { last: Option<i32> },
    /// The control is driving.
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
///
/// **Two answers, because every message says something about the grip and only
/// some of them ask for a move.** A fader being nudged while it has not caught
/// up moves nothing — but where it now is has to be remembered, or the crossing
/// that would catch it can never be seen. Folding those into one `Option` would
/// mean either forgetting the position or writing the mix's own value back to
/// it, and the second is a fader restating the mix at message rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    /// Where the control should end up, in the same integer steps
    /// `ControlAddress` is moved in, or `None` for a message that asks for no
    /// move at all.
    pub position: Option<i32>,
    /// Whether the control is now driving, and where it was. The caller stores
    /// this back against the binding.
    pub grip: Grip,
}

/// Turn one message into a move, or into nothing.
///
/// `current` is where the mix is *now*, in the control's own steps, and `span`
/// is its full travel. Both are asked for rather than assumed, because a fader
/// runs 0..1000 and a trim runs -200..400 and a switch runs 0..1.
///
/// The message is read as seven bits, which is what a controller and a note
/// carry and so what all but one kind of message on a desk says. See
/// [`apply_wide`] for the exception.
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
///
/// `full` is the largest value the *message* can carry, which is
/// [`MIDI_MAX`] for everything but an MCU fader: that is a pitch bend, so it
/// says fourteen bits and its top is [`crate::McuControl::span`]. Reading one
/// against 127 would put a fader at the top of its travel within the first
/// hundredth of an inch and leave the rest of the throw doing nothing.
///
/// Only the *absolute* reading uses it. A relative mode is a step rather than a
/// position and every dialect of one is seven bits wide, and a toggle asks only
/// whether the value is zero.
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
            let step = ((high - low) / MIDI_MAX).max(1);

            Outcome {
                position: Some((current + delta * step).clamp(low, high)),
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

                    // **Crossing counts too, and is the usual case.** Seven bits
                    // over a thousand-step travel moves eight steps at a time,
                    // so a fader pushed past the mix's value will step over it
                    // rather than onto it. Waiting for equality would leave the
                    // control dead for the whole of its travel and catch only by
                    // luck.
                    //
                    // Which side it started on is not something anybody knows,
                    // so what is watched for is the *sign changing* rather than
                    // one particular direction.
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
    ///
    /// Written against an untouched grip on purpose -- the state in which
    /// `Pickup` moves nothing at all -- because that is the state every mapping
    /// starts in and the one a player meets first.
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
    ///
    /// That is exactly why the dialect is asked for rather than sniffed: one
    /// detent back reads as a small negative in two of the three however you
    /// squint at it, so a guess looks right until somebody spins the encoder.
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
    ///
    /// The case that matters and the one an equality test quietly gets wrong:
    /// seven bits over a thousand-step travel moves about eight steps at a time,
    /// so a fader pushed past the mix's value steps *over* it. Waiting to land
    /// on it leaves the control dead for the whole of its travel and catches
    /// only by luck.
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
    ///
    /// The first message only says where the hardware is. Treating that as a
    /// crossing would make every mapped fader catch on the first message it
    /// received, which is the jump this exists to prevent — arriving by another
    /// door.
    #[test]
    fn the_first_message_is_not_a_crossing() {
        let out = pickup(Grip::UNTOUCHED, 127, 0);
        assert_eq!(out.position, None);
        assert_eq!(out.grip, Grip::Loose { last: Some(1000) });
    }

    /// **A scaling fader is never dead and never jumps**, and it converges.
    ///
    /// The other answer: what it gives up is that the number on the hardware is
    /// never quite the number in the mix, which is the trade somebody picks it
    /// for.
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
    ///
    /// The same encoder should take about as many turns to run a fader as a
    /// fader takes inches, and exactly one detent to flip a switch — so the step
    /// is scaled to what it is driving rather than being one raw unit.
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
